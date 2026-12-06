//! Local Strata inference provider integration.
//!
//! Strata exposes an OpenAI-compatible API. Consilium only discovers model ids here; chat
//! continues through the existing custom-AI provider path.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::time::Duration;

pub const DEFAULT_STRATA_URL: &str = "http://127.0.0.1:8080/v1";
const PROBE_TIMEOUT: Duration = Duration::from_millis(1500);
const MAX_MODELS: usize = 64;
const MAX_MODELS_BODY: usize = 256 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StrataModel {
    pub id: String,
}

#[derive(Debug, Clone, Deserialize)]
struct ModelsResponse {
    #[serde(default)]
    data: Vec<StrataModel>,
}

/// Normalizes and validates a Strata OpenAI-compatible endpoint.
pub fn normalize_url(raw: Option<&str>) -> Result<String, String> {
    let url = raw
        .unwrap_or(DEFAULT_STRATA_URL)
        .trim()
        .trim_end_matches('/');
    if url.is_empty() {
        return Ok(DEFAULT_STRATA_URL.to_string());
    }
    crate::customai::check_url(url)
}

fn valid_model_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 120 && !id.chars().any(|ch| ch.is_whitespace() || ch.is_control())
}

fn parse_models(body: &str) -> Result<Vec<StrataModel>, String> {
    let parsed: ModelsResponse =
        serde_json::from_str(body).map_err(|_| "Strata returned an unreadable model list")?;
    let mut seen = HashSet::new();
    Ok(parsed
        .data
        .into_iter()
        .filter(|model| valid_model_id(&model.id) && seen.insert(model.id.clone()))
        .take(MAX_MODELS)
        .collect())
}

/// Probes Strata's documented OpenAI-compatible `/models` endpoint.
pub async fn list_models(base_url: Option<&str>) -> Result<Vec<StrataModel>, String> {
    let url = normalize_url(base_url)?;
    let client = reqwest::Client::builder()
        .user_agent("Consilium")
        .timeout(PROBE_TIMEOUT)
        // The person approved this exact endpoint. Do not let an untrusted server redirect the
        // discovery request to a different host or a more privileged local service.
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;
    let mut response = client
        .get(format!("{url}/models"))
        .send()
        .await
        .map_err(|e| format!("could not reach Strata at {url}: {e}"))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("Strata at {url} returned HTTP {status}"));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| format!("could not read Strata at {url}: {e}"))?
    {
        if body.len().saturating_add(chunk.len()) > MAX_MODELS_BODY {
            return Err(format!("Strata at {url} returned an oversized model list"));
        }
        body.extend_from_slice(&chunk);
    }
    let body = std::str::from_utf8(&body)
        .map_err(|_| format!("Strata returned an unreadable model list at {url}"))?;
    parse_models(body).map_err(|e| format!("{e} at {url}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn normalizes_only_safe_local_or_https_endpoints() {
        assert_eq!(normalize_url(None).unwrap(), DEFAULT_STRATA_URL);
        assert_eq!(normalize_url(Some("")).unwrap(), DEFAULT_STRATA_URL);
        assert_eq!(
            normalize_url(Some("http://localhost:8080/v1/")).unwrap(),
            "http://localhost:8080/v1"
        );
        assert!(normalize_url(Some("http://example.com/v1")).is_err());
        assert!(normalize_url(Some("file:///tmp/model")).is_err());
    }

    #[test]
    fn model_list_is_bounded_deduplicated_and_safe_for_custom_ai() {
        let mut data = vec![serde_json::json!({"id": "qwen4-compact"})];
        data.push(serde_json::json!({"id": "qwen4-compact"}));
        data.push(serde_json::json!({"id": "two words"}));
        for index in 0..80 {
            data.push(serde_json::json!({"id": format!("model-{index}")}));
        }
        let models =
            parse_models(&serde_json::json!({"object": "list", "data": data}).to_string()).unwrap();
        assert_eq!(models.len(), MAX_MODELS);
        assert_eq!(models[0].id, "qwen4-compact");
        assert!(!models.iter().any(|model| model.id == "two words"));
    }

    #[test]
    fn malformed_model_lists_are_rejected() {
        assert!(parse_models("not-json").is_err());
        assert!(parse_models(r#"{"data":"wrong"}"#).is_err());
    }

    #[tokio::test]
    async fn model_probe_does_not_follow_redirects() {
        let redirect = TcpListener::bind("127.0.0.1:0").unwrap();
        let redirect_addr = redirect.local_addr().unwrap();
        let target = TcpListener::bind("127.0.0.1:0").unwrap();
        let target_addr = target.local_addr().unwrap();

        let server = thread::spawn(move || {
            let (mut stream, _) = redirect.accept().unwrap();
            let mut request = [0_u8; 1024];
            let _ = stream.read(&mut request);
            write!(
                stream,
                "HTTP/1.1 302 Found\r\nLocation: http://{target_addr}/v1/models\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            )
            .unwrap();
        });

        let base_url = format!("http://{redirect_addr}/v1");
        let error = list_models(Some(&base_url)).await.unwrap_err();
        server.join().unwrap();

        target.set_nonblocking(true).unwrap();
        assert!(
            target.accept().is_err(),
            "the redirect target must not receive a request"
        );
        assert!(error.contains("HTTP 302"));
    }
}
