//! A larger window for a local model than the one Ollama loads it with by default.
//!
//! Ollama's default of 4,096 tokens holds little more than Consilium's instructions, and what
//! does not fit is dropped without a word. The endpoint shared with other servers takes no
//! window, so a model that needs a larger one is asked through Ollama's own (`/api/chat`), and
//! the answer is put back into the shape everything after it reads.
//!
//! Every request to that model must name the window, even the one that only keeps it loaded:
//! Ollama loads the model again at its default for one that does not (tried with Ollama 0.40).

use crate::ollama;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

/// What was settled for each model of each server, until Consilium restarts: the window to ask
/// for, or that its own is left alone.
static SETTLED: LazyLock<Mutex<HashMap<ServerModel, Option<usize>>>> = LazyLock::new(Default::default);

/// A server's address and the name of a model on it.
type ServerModel = (String, String);

fn root(base_url: &str) -> &str {
    base_url.trim_end_matches('/').trim_end_matches("/v1").trim_end_matches('/')
}

fn key(base_url: &str, model: &str) -> ServerModel {
    (root(base_url).to_owned(), model.to_owned())
}

/// The window to name in every request for `model`; None when it is asked for as it is loaded.
pub fn asked(base_url: &str, model: &str) -> Option<usize> {
    SETTLED.lock().unwrap().get(&key(base_url, model)).copied().flatten()
}

/// Ollama could not load the model that way (not enough memory, or a version that cannot):
/// it keeps its own window until Consilium restarts.
fn give_up(base_url: &str, model: &str) {
    SETTLED.lock().unwrap().insert(key(base_url, model), None);
}

/// The window to ask for, from what Ollama says about the model. None when whoever made the
/// model chose a window for it, or when it cannot hold more.
fn roomier(about: &Value, want: usize) -> Option<usize> {
    let chosen = about["parameters"].as_str().is_some_and(|set| set.lines().any(|line| line.trim_start().starts_with("num_ctx")));
    let holds = about["model_info"].as_object()?.iter().find(|(name, _)| name.ends_with(".context_length"))?.1.as_u64()?;
    (!chosen && holds >= want as u64).then_some(want)
}

/// The window `model` will have, given the one it is `loaded` with now. Only for an Ollama on
/// this computer, whose memory is known, and by the rule Consilium starts Ollama with.
pub async fn settle(base_url: &str, model: &str, loaded: usize) -> usize {
    if let Some(settled) = SETTLED.lock().unwrap().get(&key(base_url, model)) {
        return settled.unwrap_or(loaded);
    }
    if !crate::ollama_down::is_ollama_here(base_url) {
        return loaded;
    }
    let Ok(Some(want)) = tokio::task::spawn_blocking(ollama::serve_window).await else { return loaded };
    settle_at(base_url, model, loaded, want).await
}

async fn settle_at(base_url: &str, model: &str, loaded: usize, want: usize) -> usize {
    if loaded >= want {
        return loaded;
    }
    let about = async {
        let client = reqwest::Client::builder().user_agent("Consilium").timeout(Duration::from_secs(5)).build().ok()?;
        let answer = client.post(format!("{}/api/show", root(base_url))).json(&json!({ "model": model })).send().await.ok()?;
        crate::web_answer::json::<Value>(answer).await.ok()
    };
    // Not settled when Ollama did not say: it is asked again next time.
    let Some(about) = about.await else { return loaded };
    let window = roomier(&about, want);
    *SETTLED.lock().unwrap().entry(key(base_url, model)).or_insert(window) = window;
    window.unwrap_or(loaded)
}

/// The same request in the words of Ollama's own endpoint.
fn native(body: &Value, window: usize) -> Value {
    let mut options = json!({ "num_ctx": window });
    for (theirs, ours) in [("num_predict", "max_tokens"), ("temperature", "temperature"), ("stop", "stop")] {
        if let Some(value) = body.get(ours) {
            options[theirs] = value.clone();
        }
    }
    let mut request = json!({
        "model": body["model"], "messages": body["messages"], "options": options,
        "stream": body["stream"].as_bool().unwrap_or(false),
    });
    if body["reasoning_effort"] == "none" {
        request["think"] = json!(false);
    }
    if let Some(schema) = body["response_format"]["json_schema"].get("schema") {
        request["format"] = schema.clone();
    }
    request
}

/// Where and how to ask `base_url` for this chat completion. Its answer is read with
/// `completion`, or in pieces by `api_stream`.
pub fn request(client: &reqwest::Client, base_url: &str, body: &Value) -> reqwest::RequestBuilder {
    match body["model"].as_str().and_then(|model| asked(base_url, model)) {
        Some(window) => client.post(format!("{}/api/chat", root(base_url))).json(&native(body, window)),
        None => client.post(format!("{}/chat/completions", base_url.trim_end_matches('/'))).json(body),
    }
}

/// Whether a refused request was refused for its window. The model then goes back to its own,
/// and the error says so in the words that have the prompt fitted again (`context_retry_window`).
pub fn refused(base_url: &str, body: &Value, status: reqwest::StatusCode) -> Option<String> {
    let model = body["model"].as_str()?;
    asked(base_url, model).filter(|_| status.is_server_error() || status == reqwest::StatusCode::NOT_FOUND)?;
    give_up(base_url, model);
    Some(format!("Ollama could not load {model} with a larger window; it has its default context size ({} tokens)", crate::apiagent::OLLAMA_DEFAULT_WINDOW))
}

/// The token counts of a finished answer, under the names of the shared endpoint. Ollama leaves
/// a count of nothing out.
pub fn usage(answer: &Value) -> Value {
    let count = |name: &str| answer[name].as_u64().unwrap_or(0);
    let (prompt, reply) = (count("prompt_eval_count"), count("eval_count"));
    json!({ "prompt_tokens": prompt, "completion_tokens": reply, "total_tokens": prompt + reply })
}

/// Whether this is one object of an answer from Ollama's own endpoint.
pub fn is_native(answer: &Value) -> bool {
    answer["message"].is_object() && answer["done"].is_boolean()
}

/// A whole answer as a chat completion. One that is a completion already, or anything else, is
/// returned as it is.
pub fn completion(text: String) -> String {
    let Some(answer) = serde_json::from_str::<Value>(&text).ok().filter(is_native) else { return text };
    let mut message = json!({ "role": "assistant", "content": answer["message"]["content"] });
    if let Some(thought) = answer["message"]["thinking"].as_str().filter(|thought| !thought.is_empty()) {
        message["reasoning"] = json!(thought);
    }
    json!({ "choices": [{ "index": 0, "message": message, "finish_reason": answer["done_reason"] }], "usage": usage(&answer) }).to_string()
}

#[cfg(test)]
#[path = "ollama_window_tests.rs"]
mod tests;
