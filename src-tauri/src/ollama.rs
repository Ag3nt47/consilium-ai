//! Local Ollama model provider integration.
//!
//! Connects to an Ollama instance (default: `http://127.0.0.1:11434`), probes installed models
//! via `/api/tags`, and formats them for integration into Consilium's council.

use crate::web_answer;
use serde::{Deserialize, Serialize};
use std::time::Duration;

pub const DEFAULT_OLLAMA_URL: &str = "http://127.0.0.1:11434";
const PROBE_TIMEOUT: Duration = Duration::from_millis(1500);
/// A local power-on must refresh resident weights even when the disk is busy listing tags.
pub(crate) const LOCAL_STATUS_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OllamaTagModel {
    pub name: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub digest: String,
    #[serde(default)]
    pub details: Option<OllamaModelDetails>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct OllamaModelDetails {
    #[serde(default)]
    pub format: String,
    #[serde(default)]
    pub family: String,
    #[serde(default)]
    pub parameter_size: String,
    #[serde(default)]
    pub quantization_level: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct TagsResponse {
    #[serde(default)]
    models: Vec<OllamaTagModel>,
}

/// Normalizes and validates an Ollama endpoint URL.
/// Defaults to `http://127.0.0.1:11434` if not provided.
pub fn normalize_url(raw: Option<&str>) -> Result<String, String> {
    let url = raw.unwrap_or(DEFAULT_OLLAMA_URL).trim().trim_end_matches('/');
    if url.is_empty() {
        return Ok(DEFAULT_OLLAMA_URL.to_string());
    }
    // Leverage existing URL security validation from customai
    crate::customai::check_url(url)
}

/// Probes an Ollama daemon for installed models via its `/api/tags` endpoint.
pub async fn list_models(base_url: Option<&str>) -> Result<Vec<OllamaTagModel>, String> {
    query_models(base_url, "tags").await
}

/// Models whose weights are presently resident in this Ollama server.
pub(crate) async fn loaded_models(base_url: Option<&str>) -> Result<Vec<OllamaTagModel>, String> {
    query_models(base_url, "ps").await
}

async fn query_models(base_url: Option<&str>, route: &str) -> Result<Vec<OllamaTagModel>, String> {
    let url = normalize_url(base_url)?;
    let endpoint = format!("{url}/api/{route}");

    let client = reqwest::Client::builder().user_agent("Consilium");
    let client = if route == "ps" && crate::ollama_down::is_ollama_here(&url) {
        client.no_proxy().redirect(reqwest::redirect::Policy::none()).timeout(LOCAL_STATUS_TIMEOUT)
    } else {
        client.timeout(PROBE_TIMEOUT)
    };
    let client = client
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    let resp = client
        .get(&endpoint)
        .send()
        .await
        .map_err(|e| format!("could not reach Ollama at {url}: {e}"))?;

    let status = resp.status();
    if !status.is_success() {
        return Err(format!("Ollama at {url} returned HTTP {status}: {}", web_answer::refusal(resp).await));
    }
    let body = web_answer::text(resp).await.map_err(|why| format!("Ollama at {url}: {why}"))?;

    let parsed: TagsResponse = serde_json::from_str(&body)
        .map_err(|e| format!("invalid response from Ollama at {url}: {e}"))?;

    Ok(parsed.models)
}

/// The variable that sets the window Ollama loads models with.
pub const WINDOW_VARIABLE: &str = "OLLAMA_CONTEXT_LENGTH";
/// The window asked for when Consilium starts Ollama itself on a computer with room for it.
const SERVE_WINDOW: usize = 8192;

/// The window to start Ollama with, given whether the human already set one, this computer's
/// memory and its graphics memory (MB). Ollama's default of 4,096 tokens holds little more than
/// Consilium's instructions, so on a computer with 16 GB or more it is doubled, which costs a
/// 7B model about half a gigabyte. Never when the human set their own, and never on a computer
/// whose graphics memory makes Ollama choose 32,000 or more by itself.
fn serve_window_for(already_set: bool, total_memory_mb: u64, gpu_memory_mb: u64, gpu_shared: bool) -> Option<usize> {
    let ollama_picks_more = gpu_memory_mb >= 22 * 1024 || (gpu_shared && total_memory_mb >= 30 * 1024);
    (!already_set && total_memory_mb >= 15 * 1024 && !ollama_picks_more).then_some(SERVE_WINDOW)
}

/// `serve_window_for` this computer.
pub fn serve_window() -> Option<usize> {
    let machine = crate::local_scout::Machine::sample();
    serve_window_for(std::env::var_os(WINDOW_VARIABLE).is_some(), machine.total_memory_mb, machine.gpu_memory_mb, machine.gpu_shared)
}

/// How long Ollama keeps a warmed model loaded after the last ping. Renewed every `WARM_EVERY`,
/// so a council member's model stays loaded while Consilium is open and unloads soon after it
/// closes.
const KEEP_ALIVE: &str = "10m";
const WARM_EVERY: Duration = Duration::from_secs(4 * 60);

/// The native Ollama endpoint and model of a local council AI, from its OpenAI-style base URL
/// (`http://host:11434/v1`). None for an AI that isn't a local model with a set model.
pub fn warm_target(agent: &crate::agents::Agent) -> Option<(String, String)> {
    let p = agent.provider.filter(|p| p.local)?;
    let model = p.prefer.first()?.to_string();
    let base = p.base_url.trim_end_matches('/').trim_end_matches("/v1").trim_end_matches('/').to_string();
    Some((base, model))
}

/// Keeps the council's local models loaded while the app is open, so a prompt never waits for
/// a model to load from disk (Ollama unloads one after 5 idle minutes by default). Loading
/// without a prompt costs no generation.
pub fn keep_warm(config: std::sync::Arc<crate::config::Config>) {
    tauri::async_runtime::spawn(async move {
        let Ok(client) = reqwest::Client::builder().user_agent("Consilium").timeout(Duration::from_secs(300)).build() else { return };
        loop {
            let members = config.regular().members;
            let mut targets: Vec<(String, String)> = members
                .iter()
                .filter_map(|m| crate::agents::by_id(m))
                // A local model that is switched off must not be loaded into memory.
                .filter(|a| !crate::localpower::is_powered_off(a.id))
                .filter_map(warm_target)
                .collect();
            targets.dedup();
            for (base, model) in targets {
                // One at a time: loading two models at once on a small GPU only slows both.
                warm(&client, &base, &model).await;
            }
            tokio::time::sleep(WARM_EVERY).await;
        }
    });
}

/// Loads `model`, or keeps it loaded. When it turns out to have a window that is too small it
/// is loaded again right away, so that no prompt has to wait for that.
async fn warm(client: &reqwest::Client, base: &str, model: &str) {
    for _ in 0..2 {
        let window = crate::ollama_window::asked(base, model);
        let mut body = serde_json::json!({ "model": model, "keep_alive": KEEP_ALIVE });
        if let Some(window) = window {
            body["options"] = serde_json::json!({ "num_ctx": window });
        }
        let Ok(answer) = client.post(format!("{base}/api/generate")).json(&body).send().await else { return };
        if crate::ollama_window::refused(base, &body, answer.status()).is_some() {
            continue; // once more, with its own window
        }
        if window.is_some() || !answer.status().is_success() {
            return;
        }
        crate::apiagent::settle_window(base, model).await;
        if crate::ollama_window::asked(base, model).is_none() {
            return;
        }
    }
}

#[cfg(test)]
pub(crate) async fn warm_once(base: &str, model: &str) {
    warm(&reqwest::Client::new(), base, model).await;
}

#[cfg(test)]
mod window_tests {
    use super::*;

    #[tokio::test]
    async fn a_model_list_that_breaks_off_is_said_to_have_broken_off() {
        let base = web_answer::tests::serve(web_answer::tests::BROKEN_OFF, b"{\"models\":[", false).await;
        let why = list_models(Some(&base)).await.unwrap_err();
        assert!(why.contains("broke off") && !why.contains("invalid"), "{why}");
    }

    #[test]
    fn ollama_is_started_with_a_larger_window_only_where_that_is_safe() {
        assert_eq!(serve_window_for(false, 16 * 1024, 0, false), Some(8192));
        assert_eq!(serve_window_for(false, 32 * 1024, 12 * 1024, false), Some(8192));
        assert_eq!(serve_window_for(false, 16 * 1024, 0, true), Some(8192), "a 16 GB Mac");
        assert_eq!(serve_window_for(false, 8 * 1024, 0, false), None, "too little memory to spend on it");
        assert_eq!(serve_window_for(true, 64 * 1024, 0, false), None, "the human's own setting stands");
        assert_eq!(serve_window_for(false, 64 * 1024, 24 * 1024, false), None, "Ollama already picks 32,000 for this card");
        assert_eq!(serve_window_for(false, 36 * 1024, 0, true), None, "and for this Mac");
    }
}

#[cfg(test)]
mod warm_tests {
    #[test]
    fn warms_local_models_at_their_native_endpoint_only() {
        let local = crate::apiagent::Provider { base_url: "http://127.0.0.1:11434/v1/", env_var: "", key_page: "", prefer: &["qwen2.5-coder:7b"], family: "", local: true };
        let cloud = crate::apiagent::Provider { local: false, ..local };
        let a = |p: &'static crate::apiagent::Provider| crate::agents::Agent { id: "q", name: "Q", company: "", kind: crate::agents::Kind::CustomApi, provider: Some(p) };
        let (l, c): (&'static _, &'static _) = (Box::leak(Box::new(local)), Box::leak(Box::new(cloud)));
        assert_eq!(super::warm_target(&a(l)), Some(("http://127.0.0.1:11434".into(), "qwen2.5-coder:7b".into())));
        assert_eq!(super::warm_target(&a(c)), None);
    }
}

/// Formats a clean human-readable name from a model tag (e.g. "llama3.2:latest" -> "Llama3.2").
pub fn clean_name(tag: &str) -> String {
    let base = tag.split(':').next().unwrap_or(tag).trim();
    if base.is_empty() {
        return "Ollama".to_string();
    }
    let mut chars = base.chars();
    match chars.next() {
        None => String::new(),
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
    }
}

/// Converts an Ollama tag model into a Consilium `CustomAi` descriptor.
pub fn to_custom_ai(model: &OllamaTagModel, base_url: Option<&str>) -> Result<crate::customai::CustomAi, String> {
    let raw_url = normalize_url(base_url)?;
    let open_ai_url = format!("{raw_url}/v1");
    let name = clean_name(&model.name);
    let id = crate::customai::slug(&name);

    Ok(crate::customai::CustomAi {
        id,
        name,
        base_url: open_ai_url,
        model: model.name.clone(),
        local: true,
        host: None,
        launcher: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normalize_default_url() {
        assert_eq!(normalize_url(None).unwrap(), "http://127.0.0.1:11434");
        assert_eq!(normalize_url(Some("")).unwrap(), "http://127.0.0.1:11434");
        assert_eq!(normalize_url(Some("http://localhost:11434/")).unwrap(), "http://localhost:11434");
    }

    #[test]
    fn test_normalize_invalid_url() {
        assert!(normalize_url(Some("not-a-url")).is_err());
        assert!(normalize_url(Some("ftp://127.0.0.1:11434")).is_err());
    }

    #[test]
    fn test_parse_tags_response() {
        let sample = serde_json::json!({
            "models": [
                {
                    "name": "llama3.2:latest",
                    "model": "llama3.2:latest",
                    "size": 2019393189,
                    "digest": "a80c4f17acd5",
                    "details": {
                        "parent_model": "",
                        "format": "gguf",
                        "family": "llama",
                        "families": ["llama"],
                        "parameter_size": "3.2B",
                        "quantization_level": "Q4_K_M"
                    }
                },
                {
                    "name": "qwen2.5-coder:7b",
                    "model": "qwen2.5-coder:7b",
                    "size": 4684128000u64,
                    "digest": "b52ef0209d",
                    "details": null
                }
            ]
        });

        let tags: TagsResponse = serde_json::from_str(&sample.to_string()).expect("valid tags");
        assert_eq!(tags.models.len(), 2);
        assert_eq!(tags.models[0].name, "llama3.2:latest");
        assert_eq!(tags.models[0].size, 2019393189);
        assert_eq!(tags.models[1].name, "qwen2.5-coder:7b");
    }

    #[test]
    fn test_clean_name() {
        assert_eq!(clean_name("llama3.2:latest"), "Llama3.2");
        assert_eq!(clean_name("deepseek-coder-v2:16b"), "Deepseek-coder-v2");
        assert_eq!(clean_name("mistral"), "Mistral");
    }

    #[test]
    fn test_to_custom_ai() {
        let model = OllamaTagModel {
            name: "llama3.2:latest".to_string(),
            model: "llama3.2:latest".to_string(),
            size: 2019393189,
            digest: "a80c4f17acd5".to_string(),
            details: None,
        };

        let custom = to_custom_ai(&model, None).expect("valid custom ai");
        assert_eq!(custom.id, "llama32");
        assert_eq!(custom.name, "Llama3.2");
        assert_eq!(custom.base_url, "http://127.0.0.1:11434/v1");
        assert_eq!(custom.model, "llama3.2:latest");
        assert!(custom.local);
    }
}
