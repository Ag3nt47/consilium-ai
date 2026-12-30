//! Runs a selected whole local model on another paired computer.
//!
//! Capabilities, prompts and replies stay inside PeerLink's authenticated, encrypted and
//! replay-safe channel. Provider keys and loopback HTTP endpoints never cross computers.

use crate::customai::ModelCapability;
use crate::peer_protocol::{PacketKind, PeerPacket};
use crate::store::TokenUsage;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

pub const REQUEST_KIND: &str = "model_request";
pub const RESPONSE_KIND: &str = "model_response";
pub const CANCEL_KIND: &str = "model_cancel";
/// Bounds decoded model content independently of PeerLink's wire-frame limit.
const MAX_CONTENT_BYTES: usize = 850_000;
/// Leaves room for PeerLink's authenticated packet fields around the shared-event payload.
const MAX_ENVELOPE_BYTES: usize = crate::peer_protocol::MAX_FRAME_BYTES - 4_096;
const MAX_REQUEST_AGE_MS: u64 = 120_000;
const MAX_EARLY_CANCELS: usize = 1_024;

#[derive(Debug, Serialize, Deserialize)]
struct ModelRequest {
    request_id: String,
    agent: String,
    model: String,
    system: String,
    prompt: String,
    /// The computer that asks chose this one by itself, so this one's own word counts (`mesh`).
    /// Without it the person chose this computer for the model.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    moved: bool,
}
#[derive(Debug, Serialize, Deserialize)]
struct ModelResponse {
    request_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reply: Option<PeerReply>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct ModelCancel {
    request_id: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct PeerReply {
    text: String,
    usage: Option<TokenUsage>,
    model: String,
}

struct Waiting {
    node_id: String,
    sender: oneshot::Sender<ModelResponse>,
}

static WAITING: OnceLock<Mutex<HashMap<String, Waiting>>> = OnceLock::new();

#[derive(Default)]
struct HostedRequests {
    active: HashMap<(String, String), CancellationToken>,
    /// A cancellation can overtake its reliable request packet. Retain it briefly so that the
    /// delayed request is refused instead of starting work after its caller has stopped.
    early_cancels: HashMap<(String, String), u64>,
}

static HOSTED: OnceLock<Mutex<HostedRequests>> = OnceLock::new();

fn waiting() -> &'static Mutex<HashMap<String, Waiting>> {
    WAITING.get_or_init(|| Mutex::new(HashMap::new()))
}

fn hosted() -> &'static Mutex<HostedRequests> {
    HOSTED.get_or_init(|| Mutex::new(HostedRequests::default()))
}

/// Whether a model here is answering a linked computer now.
pub(crate) fn hosting() -> bool {
    !hosted().lock().unwrap_or_else(|poisoned| poisoned.into_inner()).active.is_empty()
}

impl HostedRequests {
    fn prune_early_cancels(&mut self, now_ms: u64) {
        self.early_cancels
            .retain(|_, received_ms| now_ms.saturating_sub(*received_ms) <= MAX_REQUEST_AGE_MS);
    }

    fn register(
        &mut self,
        node_id: &str,
        request_id: &str,
        now_ms: u64,
    ) -> Option<CancellationToken> {
        self.prune_early_cancels(now_ms);
        let key = (node_id.to_string(), request_id.to_string());
        if self.early_cancels.remove(&key).is_some() || self.active.contains_key(&key) {
            return None;
        }
        let cancel = CancellationToken::new();
        self.active.insert(key, cancel.clone());
        Some(cancel)
    }

    fn cancel(&mut self, node_id: &str, request_id: &str, now_ms: u64) -> bool {
        self.prune_early_cancels(now_ms);
        let key = (node_id.to_string(), request_id.to_string());
        if let Some(cancel) = self.active.get(&key) {
            cancel.cancel();
            true
        } else {
            while !self.early_cancels.contains_key(&key)
                && self.early_cancels.len() >= MAX_EARLY_CANCELS
            {
                let Some(oldest) = self
                    .early_cancels
                    .iter()
                    .min_by_key(|(_, received_ms)| **received_ms)
                    .map(|(key, _)| key.clone())
                else {
                    break;
                };
                self.early_cancels.remove(&oldest);
            }
            self.early_cancels.insert(key, now_ms);
            false
        }
    }

    fn finish(&mut self, node_id: &str, request_id: &str) {
        self.active
            .remove(&(node_id.to_string(), request_id.to_string()));
    }
}

fn active_nodes() -> Vec<String> {
    crate::link_handle()
        .map(|link| {
            link.status()
                .peers
                .into_iter()
                .filter(|peer| peer.connected)
                .map(|peer| peer.node_id)
                .collect()
        })
        .unwrap_or_default()
}

fn local_node() -> String {
    crate::link_handle()
        .map(|link| link.node_id())
        .unwrap_or_default()
}

/// Returns the remote peer selected for this exact model, or `None` for local execution.
fn compatible_peer(
    selected: Option<&str>,
    local: &str,
    connected: &[String],
    capabilities: &HashMap<String, Vec<ModelCapability>>,
    agent: &str,
    model: &str,
) -> Result<Option<String>, String> {
    let Some(selected) = selected.filter(|selected| !selected.is_empty()) else {
        return Ok(None);
    };
    if selected == "local" || selected == local {
        return Ok(None);
    }
    let compatible = connected.iter().any(|node| node == selected)
        && capabilities.get(selected).is_some_and(|models| {
            models
                .iter()
                .any(|capability| capability.agent == agent && capability.model == model)
        });
    if compatible {
        Ok(Some(selected.to_string()))
    } else {
        Err(format!(
            "No compatible model host: the selected paired computer is disconnected or does not advertise {model}."
        ))
    }
}

pub(crate) fn selected_peer(agent: &str, model: &str) -> Result<Option<String>, String> {
    let selected = crate::customai::model_host(agent);
    compatible_peer(
        selected.as_deref(),
        &local_node(),
        &active_nodes(),
        &crate::peer_sync::peer_model_capabilities(),
        agent,
        model,
    )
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

/// JSON is nested twice (model message inside shared event inside authenticated packet), so raw
/// character or inner-JSON limits are insufficient: quotes, slashes and controls expand again.
fn transfer_envelope(kind: &str, text: String) -> Option<serde_json::Value> {
    let payload = envelope(kind, text);
    (serde_json::to_vec(&payload).ok()?.len() <= MAX_ENVELOPE_BYTES).then_some(payload)
}

fn send_cancel(node_id: &str, request_id: &str) {
    let Ok(text) = serde_json::to_string(&ModelCancel {
        request_id: request_id.to_string(),
    }) else {
        return;
    };
    if let Some(link) = crate::link_handle() {
        // Unlike a new inference request, cancellation remains useful after a disconnect: the
        // original reliable packet may also be waiting to resume. Queue both in the same channel.
        let _ = link.send_to(node_id, PacketKind::Chat, envelope(CANCEL_KIND, text));
    }
}

/// A connection that drops is usually back within seconds, and the answer then still comes. A host
/// gone for this long without a break is not waited for.
const GONE_AFTER: Duration = Duration::from_secs(90);
const LOOK_EVERY: Duration = Duration::from_secs(5);

/// Ends once `connected` has said no, at every look, for `gone_after`.
async fn gone(connected: impl Fn() -> bool, look_every: Duration, gone_after: Duration) {
    let mut since = None;
    loop {
        if connected() {
            since = None;
        } else if since.get_or_insert_with(Instant::now).elapsed() >= gone_after {
            return;
        }
        tokio::time::sleep(look_every).await;
    }
}

async fn await_response(
    receiver: oneshot::Receiver<ModelResponse>,
    cancel: &CancellationToken,
    timeout: Duration,
    host_gone: impl Future<Output = ()>,
) -> (Result<ModelResponse, String>, bool) {
    tokio::select! {
        biased;
        _ = cancel.cancelled() => (Err("stopped".into()), true),
        _ = tokio::time::sleep(timeout) => (Err("The paired model host timed out.".into()), true),
        response = receiver => (
            response.map_err(|_| "The paired model host stopped before replying.".to_string()),
            false,
        ),
        _ = host_gone => (
            Err("The paired computer that runs this model disconnected and did not come back, so its answer was given up. Ask again once it is connected, or choose another computer for this model.".into()),
            true,
        ),
    }
}

/// Moved answers that run here now.
static MOVED: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn moved_here() -> usize {
    MOVED.load(Ordering::SeqCst)
}

/// Holds the one place for a moved answer.
struct MovedPlace;

impl MovedPlace {
    fn take() -> Option<Self> {
        MOVED.compare_exchange(0, 1, Ordering::SeqCst, Ordering::SeqCst).ok().map(|_| MovedPlace)
    }
}

impl Drop for MovedPlace {
    fn drop(&mut self) {
        MOVED.store(0, Ordering::SeqCst);
    }
}

pub(crate) async fn run(
    node_id: &str,
    agent: &str,
    model: &str,
    system: &str,
    prompt: &str,
    cancel: &CancellationToken,
    timeout: Duration,
) -> Result<(String, Option<TokenUsage>, String), String> {
    send_and_wait(node_id, agent, model, system, prompt, cancel, timeout, false).await
}

/// `run` for a computer that `mesh` chose and not the person.
pub(crate) async fn run_moved(
    node_id: &str,
    agent: &str,
    model: &str,
    system: &str,
    prompt: &str,
    cancel: &CancellationToken,
    timeout: Duration,
) -> Result<(String, Option<TokenUsage>, String), String> {
    send_and_wait(node_id, agent, model, system, prompt, cancel, timeout, true).await
}

#[allow(clippy::too_many_arguments)]
async fn send_and_wait(
    node_id: &str,
    agent: &str,
    model: &str,
    system: &str,
    prompt: &str,
    cancel: &CancellationToken,
    timeout: Duration,
    moved: bool,
) -> Result<(String, Option<TokenUsage>, String), String> {
    let link = crate::link_handle().ok_or("No paired computers are available.")?;
    let request_id = uuid::Uuid::new_v4().to_string();
    let request = ModelRequest {
        request_id: request_id.clone(),
        agent: agent.to_string(),
        model: model.to_string(),
        system: system.to_string(),
        prompt: prompt.to_string(),
        moved,
    };
    let text = serde_json::to_string(&request).map_err(|error| error.to_string())?;
    if request.system.len().saturating_add(request.prompt.len()) > MAX_CONTENT_BYTES {
        return Err("The local-model prompt is too large for paired-computer routing.".into());
    }
    let payload = transfer_envelope(REQUEST_KIND, text)
        .ok_or("The local-model prompt is too large for paired-computer routing.")?;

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
        return Err(format!("No compatible model host: {error}"));
    }

    let host_gone = gone(|| active_nodes().iter().any(|node| node == node_id), LOOK_EVERY, GONE_AFTER);
    let (result, cancel_remote) = await_response(receiver, cancel, timeout, host_gone).await;
    waiting().lock().unwrap().remove(&request_id);
    if cancel_remote {
        send_cancel(node_id, &request_id);
    }
    let response = result?;
    if let Some(error) = response.error {
        return Err(error);
    }
    let reply = response
        .reply
        .ok_or("The paired model host returned no reply.")?;
    Ok((reply.text, reply.usage, reply.model))
}

fn valid_request(request: &ModelRequest) -> bool {
    uuid::Uuid::parse_str(&request.request_id).is_ok()
        && !request.agent.is_empty()
        && request.agent.len() <= 64
        && request
            .agent
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric())
        && !request.model.is_empty()
        && request.model.len() <= 120
        && !request
            .model
            .chars()
            .any(|character| character.is_control() || character.is_whitespace())
        && request.system.len().saturating_add(request.prompt.len()) <= MAX_CONTENT_BYTES
}

fn request_is_fresh(timestamp_ms: u64, now_ms: u64) -> bool {
    timestamp_ms.abs_diff(now_ms) <= MAX_REQUEST_AGE_MS
}

fn response_payload(mut response: ModelResponse) -> Option<serde_json::Value> {
    let text = serde_json::to_string(&response).ok()?;
    if let Some(payload) = transfer_envelope(RESPONSE_KIND, text) {
        return Some(payload);
    }
    response.reply = None;
    response.error = Some("The paired model reply was too large to transfer safely.".into());
    transfer_envelope(RESPONSE_KIND, serde_json::to_string(&response).ok()?)
}

fn send_response(node_id: &str, response: ModelResponse) {
    let Some(payload) = response_payload(response) else {
        return;
    };
    if let Some(link) = crate::link_handle() {
        // Inference starts only while the selected host is connected, but a completed response is
        // still useful after a short outage. Queue it for this exact paired node until reconnect.
        let _ = link.send_to(node_id, PacketKind::Chat, payload);
    }
}

/// Starts one local inference request after `peer_sync` has accepted and deduplicated its
/// authenticated packet. The response is sent only to the requesting node.
pub(crate) fn take_request(packet: &PeerPacket, text: &str) {
    // A request admitted while connected can remain in PeerLink's reliable outbox if the
    // connection drops before acknowledgement. Never start that work after a later reconnect,
    // when the originating turn may already have timed out or been cancelled.
    if !request_is_fresh(packet.timestamp_ms, crate::store::now_ms()) {
        return;
    }
    let Ok(request) = serde_json::from_str::<ModelRequest>(text) else {
        return;
    };
    if !valid_request(&request) {
        return;
    }
    let Some(cancel) = hosted().lock().unwrap().register(
        &packet.node_id,
        &request.request_id,
        crate::store::now_ms(),
    ) else {
        return;
    };
    if !crate::customai::local_model_capabilities()
        .iter()
        .any(|capability| capability.agent == request.agent && capability.model == request.model)
    {
        hosted()
            .lock()
            .unwrap()
            .finish(&packet.node_id, &request.request_id);
        send_response(
            &packet.node_id,
            ModelResponse {
                request_id: request.request_id,
                reply: None,
                error: Some("The model is no longer configured on its selected host.".into()),
            },
        );
        return;
    }
    let place = if request.moved {
        // Asked now and not at the last heartbeat: a switch that is off since then is off.
        let place = crate::mesh::takes_work().then(MovedPlace::take).flatten();
        if place.is_none() {
            hosted().lock().unwrap().finish(&packet.node_id, &request.request_id);
            send_response(&packet.node_id, ModelResponse {
                request_id: request.request_id,
                reply: None,
                error: Some("That computer takes no moved work right now.".into()),
            });
            return;
        }
        place
    } else {
        None
    };
    let node_id = packet.node_id.clone();
    tauri::async_runtime::spawn(async move {
        let _place = place;
        let _answering = crate::mesh::Answering::here();
        let result = async {
            let agent = crate::agents::by_id(&request.agent)
                .ok_or("The model is no longer configured on its selected host.")?;
            let provider = crate::agents::provider_of(agent)
                .filter(|provider| provider.local)
                .ok_or("The selected host does not have that local model endpoint.")?;
            let window = tokio::select! {
                window = crate::apiagent::local_window(provider) => window,
                _ = cancel.cancelled() => return Err("stopped".into()),
            };
            crate::apiagent::run_here(
                agent.id,
                agent.name,
                provider,
                &request.system,
                &request.prompt,
                &cancel,
                crate::agents::RUN_TIMEOUT,
                window,
            )
            .await
        }
        .await;
        hosted()
            .lock()
            .unwrap()
            .finish(&node_id, &request.request_id);
        if cancel.is_cancelled() {
            return;
        }
        let response = match result {
            Ok((text, usage, model)) => ModelResponse {
                request_id: request.request_id,
                reply: Some(PeerReply { text, usage, model }),
                error: None,
            },
            Err(error) => ModelResponse {
                request_id: request.request_id,
                reply: None,
                error: Some(crate::redact::scrub(&error).chars().take(1_000).collect()),
            },
        };
        send_response(&node_id, response);
    });
}

/// Cancels only work belonging to the exact authenticated peer and request id. If cancellation
/// overtakes the reliable request packet, `HostedRequests` retains it until that request arrives.
pub(crate) fn take_cancel(packet: &PeerPacket, text: &str) {
    let Ok(cancel) = serde_json::from_str::<ModelCancel>(text) else {
        return;
    };
    if uuid::Uuid::parse_str(&cancel.request_id).is_err() {
        return;
    }
    hosted()
        .lock()
        .unwrap()
        .cancel(&packet.node_id, &cancel.request_id, crate::store::now_ms());
}

/// Completes only a request that is waiting for this exact authenticated peer node.
pub(crate) fn take_response(packet: &PeerPacket, text: &str) {
    let Ok(response) = serde_json::from_str::<ModelResponse>(text) else {
        return;
    };
    let waiting = {
        let mut waiting = waiting().lock().unwrap();
        if !waiting
            .get(&response.request_id)
            .is_some_and(|pending| pending.node_id == packet.node_id)
        {
            return;
        }
        waiting.remove(&response.request_id)
    };
    if let Some(waiting) = waiting {
        let _ = waiting.sender.send(response);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn capability(agent: &str, model: &str) -> ModelCapability {
        ModelCapability {
            agent: agent.into(),
            model: model.into(),
            runner: "ollama".into(),
        }
    }

    #[test]
    fn routing_fails_closed_without_one_connected_exact_capability() {
        let connected = vec!["windows".to_string()];
        let mut capabilities = HashMap::new();
        capabilities.insert("windows".into(), vec![capability("qwen", "qwen:3b")]);

        assert_eq!(
            compatible_peer(
                Some("windows"),
                "mac",
                &connected,
                &capabilities,
                "qwen",
                "qwen:3b"
            )
            .unwrap(),
            Some("windows".into())
        );
        assert_eq!(
            compatible_peer(None, "mac", &connected, &capabilities, "qwen", "qwen:3b").unwrap(),
            None
        );
        assert_eq!(
            compatible_peer(
                Some("local"),
                "mac",
                &connected,
                &capabilities,
                "qwen",
                "qwen:3b"
            )
            .unwrap(),
            None
        );
        assert!(compatible_peer(
            Some("offline"),
            "mac",
            &connected,
            &capabilities,
            "qwen",
            "qwen:3b"
        )
        .is_err());
        assert!(compatible_peer(
            Some("windows"),
            "mac",
            &connected,
            &capabilities,
            "qwen",
            "other"
        )
        .is_err());
    }

    #[test]
    fn a_moved_answer_says_so_and_only_one_runs_at_a_time() {
        let mut request = ModelRequest {
            request_id: "r".into(), agent: "qwen".into(), model: "qwen:3b".into(), system: String::new(), prompt: "hello".into(), moved: false,
        };
        // A computer chosen by hand gets the same words as before, so older versions agree on them.
        assert!(!serde_json::to_string(&request).unwrap().contains("moved"));
        request.moved = true;
        assert!(serde_json::from_str::<ModelRequest>(&serde_json::to_string(&request).unwrap()).unwrap().moved);
        let earlier = r#"{"request_id":"r","agent":"qwen","model":"qwen:3b","system":"","prompt":"hello"}"#;
        assert!(!serde_json::from_str::<ModelRequest>(earlier).unwrap().moved);

        let place = MovedPlace::take().unwrap();
        assert!(MovedPlace::take().is_none() && moved_here() == 1);
        drop(place);
        assert!(moved_here() == 0 && MovedPlace::take().is_some());
    }

    #[test]
    fn malformed_or_oversized_requests_are_rejected_before_inference() {
        let request = ModelRequest {
            request_id: uuid::Uuid::new_v4().to_string(),
            agent: "qwen".into(),
            model: "qwen:3b".into(),
            system: String::new(),
            prompt: "hello".into(),
            moved: false,
        };
        assert!(valid_request(&request));
        assert!(!valid_request(&ModelRequest {
            agent: "../qwen".into(),
            ..request
        }));
        assert!(request_is_fresh(1_000, 1_000 + MAX_REQUEST_AGE_MS));
        assert!(!request_is_fresh(1_000, 1_001 + MAX_REQUEST_AGE_MS));
        assert!(!request_is_fresh(1_001 + MAX_REQUEST_AGE_MS, 1_000));
    }

    #[test]
    fn serialized_transfer_limits_count_utf8_and_json_escaping() {
        let request = ModelRequest {
            request_id: uuid::Uuid::new_v4().to_string(),
            agent: "qwen".into(),
            model: "qwen:3b".into(),
            system: String::new(),
            prompt: "\\".repeat(MAX_CONTENT_BYTES / 2),
            moved: false,
        };
        assert!(valid_request(&request), "raw request bytes remain bounded");
        assert!(
            transfer_envelope(REQUEST_KIND, serde_json::to_string(&request).unwrap()).is_none(),
            "nested JSON escaping is measured before PeerLink admission",
        );

        let response = ModelResponse {
            request_id: request.request_id,
            reply: Some(PeerReply {
                text: "\\".repeat(MAX_CONTENT_BYTES / 2),
                usage: None,
                model: "qwen:3b".into(),
            }),
            error: None,
        };
        let payload = response_payload(response).expect("bounded fallback response");
        assert!(serde_json::to_vec(&payload).unwrap().len() <= MAX_ENVELOPE_BYTES);
        let decoded: ModelResponse =
            serde_json::from_str(payload["text"].as_str().unwrap()).unwrap();
        assert!(decoded.reply.is_none());
        assert_eq!(
            decoded.error.as_deref(),
            Some("The paired model reply was too large to transfer safely.")
        );
    }

    #[test]
    fn cancellation_before_request_delivery_prevents_hosted_inference() {
        let node = format!("early-{}", uuid::Uuid::new_v4());
        let request = uuid::Uuid::new_v4().to_string();
        let mut hosted = HostedRequests::default();

        assert!(!hosted.cancel(&node, &request, 1_000));
        assert!(hosted.register(&node, &request, 1_001).is_none());
        assert!(hosted.active.is_empty());
        assert!(hosted.early_cancels.is_empty());
    }

    #[test]
    fn a_full_early_cancel_cache_never_evicts_the_request_being_admitted() {
        let mut hosted = HostedRequests::default();
        let target = uuid::Uuid::new_v4().to_string();
        assert!(!hosted.cancel("requester", &target, 1_000));
        for index in 1..MAX_EARLY_CANCELS {
            assert!(!hosted.cancel("requester", &format!("cancel-{index}"), 1_000));
        }

        assert_eq!(hosted.early_cancels.len(), MAX_EARLY_CANCELS);
        assert!(hosted.register("requester", &target, 1_001).is_none());
        assert!(!hosted
            .early_cancels
            .contains_key(&("requester".into(), target)));
    }

    #[test]
    fn hosted_cancellation_is_scoped_to_authenticated_peer() {
        let request = uuid::Uuid::new_v4().to_string();
        let mut hosted = HostedRequests::default();
        let token = hosted.register("requester", &request, 1_000).unwrap();

        assert!(!hosted.cancel("bystander", &request, 1_001));
        assert!(!token.is_cancelled());
        assert!(hosted.cancel("requester", &request, 1_002));
        assert!(token.is_cancelled());
        hosted.finish("requester", &request);
        assert!(hosted.active.is_empty());
    }

    #[tokio::test]
    async fn a_host_that_stays_away_is_given_up_and_told_to_stop() {
        let (_sender, receiver) = oneshot::channel();
        let host_gone = gone(|| false, Duration::from_millis(10), Duration::from_millis(100));
        let (result, cancel_remote) =
            await_response(receiver, &CancellationToken::new(), Duration::from_secs(600), host_gone).await;
        assert!(result.unwrap_err().contains("disconnected and did not come back"));
        assert!(cancel_remote);
    }

    #[tokio::test]
    async fn a_host_that_comes_back_is_waited_for_from_the_start_again() {
        let started = Instant::now();
        let back = std::cell::Cell::new(false);
        // Away, there once after 300 ms, and away again.
        let connected = || started.elapsed() >= Duration::from_millis(300) && !back.replace(true);
        gone(connected, Duration::from_millis(10), Duration::from_millis(500)).await;
        assert!(back.get() && started.elapsed() >= Duration::from_millis(800), "{:?}", started.elapsed());
    }

    #[tokio::test]
    async fn an_answer_after_a_short_drop_still_counts() {
        let (sender, receiver) = oneshot::channel();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(200)).await;
            let _ = sender.send(ModelResponse { request_id: "r".into(), reply: None, error: Some("said".into()) });
        });
        let host_gone = gone(|| false, Duration::from_millis(10), GONE_AFTER);
        let (result, cancel_remote) =
            await_response(receiver, &CancellationToken::new(), Duration::from_secs(600), host_gone).await;
        assert_eq!(result.unwrap().error.as_deref(), Some("said"));
        assert!(!cancel_remote);
    }

    #[tokio::test]
    async fn stop_and_timeout_both_require_remote_cancellation() {
        let stopped = CancellationToken::new();
        stopped.cancel();
        let (_sender, receiver) = oneshot::channel();
        let (result, cancel_remote) =
            await_response(receiver, &stopped, Duration::from_secs(60), std::future::pending()).await;
        assert_eq!(result.unwrap_err(), "stopped");
        assert!(cancel_remote);

        let running = CancellationToken::new();
        let (_sender, receiver) = oneshot::channel();
        let (result, cancel_remote) = await_response(receiver, &running, Duration::ZERO, std::future::pending()).await;
        assert_eq!(result.unwrap_err(), "The paired model host timed out.");
        assert!(cancel_remote);
    }
}
