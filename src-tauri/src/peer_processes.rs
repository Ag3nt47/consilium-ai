//! Authenticated, on-demand remote process inventory transport over PeerLink.
//!
//! Requests and responses travel inside PeerLink's HMAC-authenticated, replay-safe channel
//! (`PacketKind::Chat` control envelopes) and are correlated per-request and per-peer node id.

use crate::peer_protocol::{PacketKind, PeerPacket};
use crate::pressure::ProcessInventory;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tokio::sync::oneshot;

pub const REQUEST_KIND: &str = "process_inventory_request";
pub const RESPONSE_KIND: &str = "process_inventory_response";

/// Leaves room for PeerLink's authenticated packet fields around the shared-event payload.
const MAX_ENVELOPE_BYTES: usize = crate::peer_protocol::MAX_FRAME_BYTES - 4_096;
const MAX_REQUEST_AGE_MS: u64 = 120_000;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_PROCESSES: usize = 4_096;
const MAX_ACTIVE_PER_PEER: usize = 8;
const MAX_ERROR_CHARS: usize = 500;

#[derive(Debug, Serialize, Deserialize)]
struct ProcessInventoryRequest {
    request_id: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct ProcessInventoryResponse {
    request_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    inventory: Option<ProcessInventory>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

struct Waiting {
    node_id: String,
    sender: oneshot::Sender<ProcessInventoryResponse>,
}

static WAITING: OnceLock<Mutex<HashMap<String, Waiting>>> = OnceLock::new();

#[derive(Default)]
struct ActiveRequests {
    in_flight: HashSet<(String, String)>,
}

static ACTIVE: OnceLock<Mutex<ActiveRequests>> = OnceLock::new();

fn waiting() -> &'static Mutex<HashMap<String, Waiting>> {
    WAITING.get_or_init(|| Mutex::new(HashMap::new()))
}

fn active() -> &'static Mutex<ActiveRequests> {
    ACTIVE.get_or_init(|| Mutex::new(ActiveRequests::default()))
}

impl ActiveRequests {
    fn register(&mut self, node_id: &str, request_id: &str) -> bool {
        let peer_count = self
            .in_flight
            .iter()
            .filter(|(peer, _)| peer == node_id)
            .count();
        if peer_count >= MAX_ACTIVE_PER_PEER {
            return false;
        }
        self.in_flight
            .insert((node_id.to_string(), request_id.to_string()))
    }

    fn finish(&mut self, node_id: &str, request_id: &str) {
        self.in_flight
            .remove(&(node_id.to_string(), request_id.to_string()));
    }
}

fn envelope(kind: &str, text: String) -> serde_json::Value {
    serde_json::json!({
        "conversation": "",
        "title": "",
        "id": uuid::Uuid::new_v4().to_string(),
        "sender": "system",
        "kind": kind,
        "to": [],
        "text": text,
    })
}

fn transfer_envelope(kind: &str, text: String) -> Option<serde_json::Value> {
    let payload = envelope(kind, text);
    (serde_json::to_vec(&payload).ok()?.len() <= MAX_ENVELOPE_BYTES).then_some(payload)
}

fn valid_request(request: &ProcessInventoryRequest) -> bool {
    uuid::Uuid::parse_str(&request.request_id).is_ok()
}

fn request_is_fresh(timestamp_ms: u64, now_ms: u64) -> bool {
    timestamp_ms.abs_diff(now_ms) <= MAX_REQUEST_AGE_MS
}

fn sanitize_text(raw: &str, max_chars: usize) -> String {
    raw.chars()
        .filter(|character| !character.is_control())
        .take(max_chars)
        .collect()
}

fn scrub_error(error: &str) -> String {
    let scrubbed = sanitize_text(&crate::redact::scrub(error), MAX_ERROR_CHARS);
    if scrubbed.is_empty() {
        "The paired computer failed to read its process inventory.".into()
    } else {
        scrubbed
    }
}

fn validate_and_sanitize_inventory(
    mut inventory: ProcessInventory,
) -> Result<ProcessInventory, String> {
    if inventory.processes.len() > MAX_PROCESSES {
        return Err("The paired computer's process inventory exceeded the entry limit.".into());
    }
    if !matches!(inventory.io_scope.as_str(), "all_io" | "disk_io") {
        return Err("The paired computer returned an invalid process inventory.".into());
    }
    if inventory.policy_rules.len() > crate::process_policy::MAX_POLICIES {
        return Err("The paired computer returned too many executable rules.".into());
    }
    let mut policy_keys = HashSet::new();
    for rule in &mut inventory.policy_rules {
        if !crate::process_policy::valid_executable(&rule.executable) || rule.revision == 0 || !policy_keys.insert(rule.executable.key.clone()) {
            return Err("The paired computer returned an invalid executable policy.".into());
        }
        rule.last_enforcement = rule.last_enforcement.as_deref().map(|detail| sanitize_text(detail, MAX_ERROR_CHARS));
    }
    for row in &mut inventory.processes {
        row.name = sanitize_text(&row.name, 160);
        row.status = row
            .status
            .as_deref()
            .map(|status| sanitize_text(status, 64))
            .filter(|status| !status.is_empty());
        row.cpu_percent = row
            .cpu_percent
            .filter(|value| value.is_finite())
            .map(|value| value.clamp(0.0, 100.0));
    }
    Ok(inventory)
}

fn response_payload(mut response: ProcessInventoryResponse) -> Option<serde_json::Value> {
    let text = serde_json::to_string(&response).ok()?;
    if let Some(payload) = transfer_envelope(RESPONSE_KIND, text) {
        return Some(payload);
    }
    response.inventory = None;
    response.error =
        Some("The paired computer's process inventory was too large to transfer safely.".into());
    transfer_envelope(RESPONSE_KIND, serde_json::to_string(&response).ok()?)
}

fn send_response(node_id: &str, response: ProcessInventoryResponse) {
    let Some(payload) = response_payload(response) else {
        return;
    };
    if let Some(link) = crate::link_handle() {
        let _ = link.send_connected_to(node_id, PacketKind::Chat, payload);
    }
}

async fn await_response(
    receiver: oneshot::Receiver<ProcessInventoryResponse>,
    timeout: Duration,
) -> Result<ProcessInventoryResponse, String> {
    match tokio::time::timeout(timeout, receiver).await {
        Ok(Ok(response)) => Ok(response),
        Ok(Err(_)) => {
            Err("The paired computer stopped before sending its process inventory.".into())
        }
        Err(_) => Err("The paired computer timed out before sending its process inventory.".into()),
    }
}

fn extract_inventory(response: ProcessInventoryResponse) -> Result<ProcessInventory, String> {
    if let Some(error) = response.error {
        return Err(scrub_error(&error));
    }
    let inventory = response
        .inventory
        .ok_or("The paired computer returned an empty process inventory response.")?;
    validate_and_sanitize_inventory(inventory)
}

/// Requests a live process inventory snapshot from one connected, paired peer computer.
pub(crate) async fn fetch(node_id: &str) -> Result<ProcessInventory, String> {
    fetch_with_timeout(node_id, REQUEST_TIMEOUT).await
}

async fn fetch_with_timeout(node_id: &str, timeout: Duration) -> Result<ProcessInventory, String> {
    let link = crate::link_handle()
        .filter(|link| link.enabled() && link.has_peers())
        .ok_or("No paired computers are available.")?;
    let node_id = node_id.trim();
    if node_id.is_empty() || node_id == link.node_id() {
        return Err("Choose a connected paired computer.".into());
    }
    let request_id = uuid::Uuid::new_v4().to_string();
    let text = serde_json::to_string(&ProcessInventoryRequest {
        request_id: request_id.clone(),
    })
    .map_err(|error| error.to_string())?;
    let payload = transfer_envelope(REQUEST_KIND, text)
        .ok_or("The process inventory request exceeded the transfer limit.")?;

    let (sender, receiver) = oneshot::channel();
    waiting().lock().unwrap().insert(
        request_id.clone(),
        Waiting {
            node_id: node_id.to_string(),
            sender,
        },
    );
    if let Err(error) = link.send_connected_to(node_id, PacketKind::Chat, payload) {
        waiting().lock().unwrap().remove(&request_id);
        return Err(format!("Could not reach the paired computer: {error}"));
    }

    let result = await_response(receiver, timeout).await;
    waiting().lock().unwrap().remove(&request_id);
    extract_inventory(result?)
}

/// Serves one authenticated process-inventory request after `peer_sync` has validated and
/// deduplicated its `PeerPacket`. The reply is sent only to the requesting node.
pub(crate) fn take_request(packet: &PeerPacket, text: &str) {
    if !request_is_fresh(packet.timestamp_ms, crate::store::now_ms()) {
        return;
    }
    let Ok(request) = serde_json::from_str::<ProcessInventoryRequest>(text) else {
        return;
    };
    if !valid_request(&request) {
        return;
    }
    if !active()
        .lock()
        .unwrap()
        .register(&packet.node_id, &request.request_id)
    {
        return;
    }
    let node_id = packet.node_id.clone();
    let request_id = request.request_id;
    tauri::async_runtime::spawn(async move {
        let result = tokio::task::spawn_blocking(crate::pressure::fresh_process_inventory)
            .await
            .map_err(|error| error.to_string())
            .and_then(|res| res);
        active().lock().unwrap().finish(&node_id, &request_id);
        let response = match result {
            Ok(inventory) => ProcessInventoryResponse {
                request_id,
                inventory: Some(inventory),
                error: None,
            },
            Err(error) => ProcessInventoryResponse {
                request_id,
                inventory: None,
                error: Some(scrub_error(&error)),
            },
        };
        send_response(&node_id, response);
    });
}

/// Completes only a pending request that is waiting for this exact authenticated peer node.
pub(crate) fn take_response(packet: &PeerPacket, text: &str) {
    let Ok(mut response) = serde_json::from_str::<ProcessInventoryResponse>(text) else {
        return;
    };
    if uuid::Uuid::parse_str(&response.request_id).is_err() {
        return;
    }
    let pending = {
        let mut waiting = waiting().lock().unwrap();
        if !waiting
            .get(&response.request_id)
            .is_some_and(|pending| pending.node_id == packet.node_id)
        {
            return;
        }
        waiting.remove(&response.request_id)
    };
    if let Some(pending) = pending {
        if let Some(inventory) = response.inventory.take() {
            match validate_and_sanitize_inventory(inventory) {
                Ok(clean) => response.inventory = Some(clean),
                Err(error) => response.error = Some(error),
            }
        }
        let _ = pending.sender.send(response);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pressure::ProcessInventoryEntry;

    fn sample_entry(name: &str) -> ProcessInventoryEntry {
        ProcessInventoryEntry {
            pid: 42,
            parent_pid: Some(1),
            name: name.into(),
            start_time_secs: Some(1_700_000_000),
            cpu_percent: Some(3.5),
            cpu_interval_ms: Some(2_000),
            memory_bytes: Some(1_048_576),
            io_read_bytes: Some(100),
            io_write_bytes: Some(200),
            io_interval_ms: Some(2_000),
            status: Some("Run".into()),
        }
    }

    fn sample_inventory(processes: Vec<ProcessInventoryEntry>) -> ProcessInventory {
        ProcessInventory {
            generation: 7,
            sampled_at_ms: 1_700_000_123_000,
            interval_ms: Some(2_000),
            io_scope: "disk_io".into(),
            supports_stop: false,
            supports_policy: false,
            policy_rules: vec![],
            processes,
        }
    }

    fn signed_packet(node_id: &str, timestamp_ms: u64, text: &str) -> PeerPacket {
        let key = [7u8; 32];
        PeerPacket::signed(
            node_id,
            timestamp_ms,
            PacketKind::Chat,
            1,
            envelope(RESPONSE_KIND, text.into()),
            &key,
        )
        .unwrap()
    }

    #[test]
    fn request_validation_checks_uuid_and_freshness() {
        let valid = ProcessInventoryRequest {
            request_id: uuid::Uuid::new_v4().to_string(),
        };
        assert!(valid_request(&valid));
        assert!(!valid_request(&ProcessInventoryRequest {
            request_id: "../not-a-uuid".into(),
        }));
        assert!(request_is_fresh(10_000, 10_000 + MAX_REQUEST_AGE_MS));
        assert!(!request_is_fresh(10_000, 10_001 + MAX_REQUEST_AGE_MS));
        assert!(!request_is_fresh(10_001 + MAX_REQUEST_AGE_MS, 10_000));
    }

    #[test]
    fn oversized_response_degrades_to_bounded_error() {
        let request_id = uuid::Uuid::new_v4().to_string();
        let entry = sample_entry(&"x".repeat(160));
        let large = sample_inventory(vec![entry; 4_500]);
        let payload = response_payload(ProcessInventoryResponse {
            request_id: request_id.clone(),
            inventory: Some(large),
            error: None,
        })
        .expect("fallback error response fits envelope");
        assert!(serde_json::to_vec(&payload).unwrap().len() <= MAX_ENVELOPE_BYTES);
        let decoded: ProcessInventoryResponse =
            serde_json::from_str(payload["text"].as_str().unwrap()).unwrap();
        assert_eq!(decoded.request_id, request_id);
        assert!(decoded.inventory.is_none());
        assert!(decoded.error.as_deref().unwrap().contains("too large"));
    }

    #[test]
    fn response_sanitizes_control_chars_and_rejects_invalid_scope_or_count() {
        let mut entry = sample_entry("proc\x07\nname");
        entry.status = Some("Run\x1b[31m".into());
        entry.cpu_percent = Some(150.0);
        let clean = validate_and_sanitize_inventory(sample_inventory(vec![entry])).unwrap();
        assert_eq!(clean.processes[0].name, "procname");
        assert_eq!(clean.processes[0].status.as_deref(), Some("Run[31m"));
        assert_eq!(clean.processes[0].cpu_percent, Some(100.0));

        let mut bad_scope = sample_inventory(vec![]);
        bad_scope.io_scope = "root_shell".into();
        assert!(validate_and_sanitize_inventory(bad_scope).is_err());

        let too_many = sample_inventory(vec![sample_entry("p"); MAX_PROCESSES + 1]);
        assert!(validate_and_sanitize_inventory(too_many).is_err());
    }

    #[test]
    fn response_matching_is_bound_to_authenticated_peer_node() {
        let request_id = uuid::Uuid::new_v4().to_string();
        let (sender, mut receiver) = oneshot::channel();
        waiting().lock().unwrap().insert(
            request_id.clone(),
            Waiting {
                node_id: "node-windows".into(),
                sender,
            },
        );

        let body = serde_json::to_string(&ProcessInventoryResponse {
            request_id: request_id.clone(),
            inventory: Some(sample_inventory(vec![sample_entry("consilium")])),
            error: None,
        })
        .unwrap();

        let imposter = signed_packet("node-other", 1_000, &body);
        take_response(&imposter, &body);
        assert!(
            receiver.try_recv().is_err(),
            "an unrelated authenticated peer cannot fulfill a pending request"
        );
        assert!(waiting().lock().unwrap().contains_key(&request_id));

        let expected = signed_packet("node-windows", 1_000, &body);
        take_response(&expected, &body);
        let delivered = receiver
            .try_recv()
            .expect("expected peer completes request");
        let inventory = extract_inventory(delivered).unwrap();
        assert_eq!(inventory.processes[0].name, "consilium");
        assert!(!waiting().lock().unwrap().contains_key(&request_id));
    }

    #[test]
    fn active_requests_are_bounded_per_peer() {
        let mut active = ActiveRequests::default();
        for index in 0..MAX_ACTIVE_PER_PEER {
            assert!(active.register("peer-a", &format!("req-{index}")));
        }
        assert!(!active.register("peer-a", "req-overflow"));
        assert!(active.register("peer-b", "req-other"));
        active.finish("peer-a", "req-0");
        assert!(active.register("peer-a", "req-recovered"));
    }

    #[tokio::test]
    async fn await_response_times_out_cleanly() {
        let (_sender, receiver) = oneshot::channel::<ProcessInventoryResponse>();
        let error = await_response(receiver, Duration::ZERO).await.unwrap_err();
        assert!(error.contains("timed out"));
    }
}
