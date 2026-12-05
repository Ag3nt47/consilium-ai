//! Runs a selected whole local model on another paired computer.
//!
//! Capabilities, prompts and replies stay inside PeerLink's authenticated, encrypted and
//! replay-safe channel. Provider keys and loopback HTTP endpoints never cross computers.

use crate::customai::ModelCapability;
use crate::peer_protocol::{PacketKind, PeerPacket};
use crate::store::TokenUsage;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

pub const REQUEST_KIND: &str = "model_request";
pub const RESPONSE_KIND: &str = "model_response";
const MAX_REQUEST_CHARS: usize = 850_000;
const MAX_REPLY_CHARS: usize = 850_000;
const MAX_REQUEST_AGE_MS: u64 = 120_000;

#[derive(Debug, Serialize, Deserialize)]
struct ModelRequest {
    request_id: String,
    agent: String,
    model: String,
    system: String,
    prompt: String,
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

fn waiting() -> &'static Mutex<HashMap<String, Waiting>> {
    WAITING.get_or_init(|| Mutex::new(HashMap::new()))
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

#[allow(clippy::too_many_arguments)]
pub(crate) async fn run(
    node_id: &str,
    agent: &str,
    model: &str,
    system: &str,
    prompt: &str,
    cancel: &CancellationToken,
    timeout: Duration,
) -> Result<(String, Option<TokenUsage>, String), String> {
    let link = crate::link_handle().ok_or("No paired computers are available.")?;
    let request_id = uuid::Uuid::new_v4().to_string();
    let request = ModelRequest {
        request_id: request_id.clone(),
        agent: agent.to_string(),
        model: model.to_string(),
        system: system.to_string(),
        prompt: prompt.to_string(),
    };
    let text = serde_json::to_string(&request).map_err(|error| error.to_string())?;
    if text.chars().count() > MAX_REQUEST_CHARS {
        return Err("The local-model prompt is too large for paired-computer routing.".into());
    }

    let (sender, receiver) = oneshot::channel();
    waiting().lock().unwrap().insert(
        request_id.clone(),
        Waiting {
            node_id: node_id.to_string(),
            sender,
        },
    );
    if let Err(error) =
        link.send_connected_to(node_id, PacketKind::Chat, envelope(REQUEST_KIND, text))
    {
        waiting().lock().unwrap().remove(&request_id);
        return Err(format!("No compatible model host: {error}"));
    }

    let result = tokio::select! {
        response = receiver => response.map_err(|_| "The paired model host stopped before replying.".to_string()),
        _ = cancel.cancelled() => Err("stopped".into()),
        _ = tokio::time::sleep(timeout) => Err("The paired model host timed out.".into()),
    };
    waiting().lock().unwrap().remove(&request_id);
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
        && request
            .system
            .chars()
            .count()
            .saturating_add(request.prompt.chars().count())
            <= MAX_REQUEST_CHARS
}

fn request_is_fresh(timestamp_ms: u64, now_ms: u64) -> bool {
    timestamp_ms.abs_diff(now_ms) <= MAX_REQUEST_AGE_MS
}

fn send_response(node_id: &str, response: ModelResponse) {
    let Ok(text) = serde_json::to_string(&response) else {
        return;
    };
    if let Some(link) = crate::link_handle() {
        let _ = link.send_connected_to(node_id, PacketKind::Chat, envelope(RESPONSE_KIND, text));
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
    if !crate::customai::local_model_capabilities()
        .iter()
        .any(|capability| capability.agent == request.agent && capability.model == request.model)
    {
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
    let node_id = packet.node_id.clone();
    tauri::async_runtime::spawn(async move {
        let result = async {
            let agent = crate::agents::by_id(&request.agent)
                .ok_or("The model is no longer configured on its selected host.")?;
            let provider = crate::agents::provider_of(agent)
                .filter(|provider| provider.local)
                .ok_or("The selected host does not have that local model endpoint.")?;
            let cancel = CancellationToken::new();
            let window = crate::apiagent::local_window(provider).await;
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
        let response = match result {
            Ok((text, usage, model)) if text.chars().count() <= MAX_REPLY_CHARS => ModelResponse {
                request_id: request.request_id,
                reply: Some(PeerReply { text, usage, model }),
                error: None,
            },
            Ok(_) => ModelResponse {
                request_id: request.request_id,
                reply: None,
                error: Some("The paired model reply was too large to transfer safely.".into()),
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
    fn malformed_or_oversized_requests_are_rejected_before_inference() {
        let request = ModelRequest {
            request_id: uuid::Uuid::new_v4().to_string(),
            agent: "qwen".into(),
            model: "qwen:3b".into(),
            system: String::new(),
            prompt: "hello".into(),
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
}
