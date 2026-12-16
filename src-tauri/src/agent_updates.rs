//! Read-only update checks for the local AI command-line tools.
//!
//! Every channel here is maintained by the tool's publisher. Checking never starts an installer
//! or a CLI self-updater; `setup` owns the separate, human-started update action.

use crate::agents::Kind;
use semver::Version;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const SUCCESS_TTL: Duration = Duration::from_secs(30 * 60);
const FAILURE_TTL: Duration = Duration::from_secs(5 * 60);
const MAX_BODY: usize = 64 * 1024;

const CODEX_LATEST: &str = "https://registry.npmjs.org/%40openai%2Fcodex/latest";
const CLAUDE_LATEST: &str = "https://registry.npmjs.org/%40anthropic-ai%2Fclaude-code/latest";
const GEMINI_LATEST: &str = "https://registry.npmjs.org/%40google%2Fgemini-cli/latest";
// This is the platform manifest used by Google's official antigravity.google/cli/install scripts.
const ANTIGRAVITY_MANIFESTS: &str =
    "https://antigravity-cli-auto-updater-974169037036.us-central1.run.app/manifests";

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
enum ChannelId {
    Codex,
    Claude,
    Gemini,
    Antigravity,
}

#[derive(Clone)]
struct Channel {
    id: ChannelId,
    url: String,
    source: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub source: String,
}

#[derive(Clone)]
struct Cached {
    checked_at: Instant,
    result: Result<Release, String>,
}

static CACHE: OnceLock<Mutex<HashMap<ChannelId, Cached>>> = OnceLock::new();
static CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();

fn antigravity_platform() -> Option<&'static str> {
    match (
        std::env::consts::OS,
        std::env::consts::ARCH,
        cfg!(target_env = "musl"),
    ) {
        ("macos", "x86_64", _) => Some("darwin_amd64"),
        ("macos", "aarch64", _) => Some("darwin_arm64"),
        ("windows", "x86_64", _) => Some("windows_amd64"),
        ("windows", "aarch64", _) => Some("windows_arm64"),
        ("linux", "x86_64", true) => Some("linux_amd64_musl"),
        ("linux", "aarch64", true) => Some("linux_arm64_musl"),
        ("linux", "x86_64", false) => Some("linux_amd64"),
        ("linux", "aarch64", false) => Some("linux_arm64"),
        _ => None,
    }
}

fn channel(kind: Kind) -> Option<Channel> {
    Some(match kind {
        Kind::Codex => Channel {
            id: ChannelId::Codex,
            url: CODEX_LATEST.into(),
            source: "OpenAI's stable npm release",
        },
        Kind::ClaudeCode => Channel {
            id: ChannelId::Claude,
            url: CLAUDE_LATEST.into(),
            source: "Anthropic's stable npm release",
        },
        Kind::GeminiCli => Channel {
            id: ChannelId::Gemini,
            url: GEMINI_LATEST.into(),
            source: "Google's stable npm release",
        },
        Kind::Antigravity => {
            let platform = antigravity_platform()?;
            Channel {
                id: ChannelId::Antigravity,
                url: format!("{ANTIGRAVITY_MANIFESTS}/{platform}.json"),
                source: "Google's Antigravity release manifest",
            }
        }
        Kind::XaiApi | Kind::DeepSeekApi | Kind::CustomApi => return None,
    })
}

fn client() -> Result<&'static reqwest::Client, String> {
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(4))
                .timeout(Duration::from_secs(10))
                .user_agent(format!(
                    "Consilium/{} (+https://github.com/Ag3nt47/consilium-ai)",
                    env!("CARGO_PKG_VERSION")
                ))
                .build()
                .map_err(|_| "couldn't prepare the release checker".to_string())
        })
        .as_ref()
        .map_err(Clone::clone)
}

fn parse_release(body: &[u8], source: &str) -> Result<Release, String> {
    if body.len() > MAX_BODY {
        return Err(format!("{source} returned too much data"));
    }
    let value: Value = serde_json::from_slice(body)
        .map_err(|_| format!("{source} returned unreadable release data"))?;
    let version = value["version"]
        .as_str()
        .and_then(|value| Version::parse(value.trim_start_matches(['v', 'V'])).ok())
        .ok_or_else(|| format!("{source} returned an unreadable version"))?;
    Ok(Release {
        version: version.to_string(),
        source: source.to_string(),
    })
}

async fn fetch(channel: &Channel) -> Result<Release, String> {
    let mut response = client()?
        .get(&channel.url)
        .send()
        .await
        .map_err(|_| format!("{} didn't answer", channel.source))?;
    if !response.status().is_success() {
        return Err(format!(
            "{} returned HTTP {}",
            channel.source,
            response.status().as_u16()
        ));
    }
    if response
        .content_length()
        .is_some_and(|length| length > MAX_BODY as u64)
    {
        return Err(format!("{} returned too much data", channel.source));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| format!("{} returned an incomplete response", channel.source))?
    {
        if body.len().saturating_add(chunk.len()) > MAX_BODY {
            return Err(format!("{} returned too much data", channel.source));
        }
        body.extend_from_slice(&chunk);
    }
    parse_release(&body, channel.source)
}

/// The publisher's latest stable version. Results are cached so focus and startup refreshes don't
/// repeatedly contact the release channels. Failures have a shorter cache and are retried later.
pub async fn latest(kind: Kind) -> Result<Release, String> {
    let Some(channel) = channel(kind) else {
        return Err("this AI does not use a local CLI release channel".into());
    };
    if let Some(cached) = CACHE
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .ok()
        .and_then(|cache| cache.get(&channel.id).cloned())
    {
        let ttl = if cached.result.is_ok() {
            SUCCESS_TTL
        } else {
            FAILURE_TTL
        };
        if cached.checked_at.elapsed() < ttl {
            return cached.result;
        }
    }
    let result = fetch(&channel).await;
    if let Ok(mut cache) = CACHE.get_or_init(|| Mutex::new(HashMap::new())).lock() {
        cache.insert(
            channel.id,
            Cached {
                checked_at: Instant::now(),
                result: result.clone(),
            },
        );
    }
    result
}

fn semantic_version(text: &str) -> Option<Version> {
    text.split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '[' | ']' | ',' | ':' | '='))
        .map(|part| {
            part.trim_matches(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '.' | '-' | '+'))
        })
        .filter_map(|part| Version::parse(part.trim_start_matches(['v', 'V'])).ok())
        .next()
}

/// Unknown or non-semantic installed versions never produce an update offer. That avoids telling a
/// person to replace a custom/newer build merely because its output format was unfamiliar.
pub fn newer_than_installed(latest: &str, installed_output: &str) -> bool {
    semantic_version(latest)
        .zip(semantic_version(installed_output))
        .is_some_and(|(latest, installed)| latest > installed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_publishers_release_documents() {
        let npm =
            parse_release(br#"{"name":"@openai/codex","version":"0.178.0"}"#, "OpenAI").unwrap();
        assert_eq!(npm.version, "0.178.0");
        assert_eq!(npm.source, "OpenAI");
        let manifest = parse_release(
            br#"{"version":"v1.5.32","url":"https://storage.googleapis.com/tool"}"#,
            "Google",
        )
        .unwrap();
        assert_eq!(manifest.version, "1.5.32");
        assert!(parse_release(br#"{"version":"latest"}"#, "publisher").is_err());
        assert!(parse_release(b"not json", "publisher").is_err());
    }

    #[test]
    fn compares_the_version_output_each_cli_uses() {
        assert!(newer_than_installed(
            "0.178.0",
            "codex-cli 0.169.0-alpha.11.1"
        ));
        assert!(newer_than_installed("2.1.350", "2.1.326 (Claude Code)"));
        assert!(!newer_than_installed("1.5.32", "1.5.32"));
        assert!(!newer_than_installed("1.5.31", "agy version 1.5.32"));
        assert!(!newer_than_installed("1.5.33", "custom development build"));
    }

    #[test]
    fn every_local_cli_has_an_authoritative_channel() {
        for kind in [
            Kind::Codex,
            Kind::ClaudeCode,
            Kind::GeminiCli,
            Kind::Antigravity,
        ] {
            let channel = channel(kind).expect("local CLI release channel");
            assert!(channel.url.starts_with("https://"));
            assert!(!channel.source.is_empty());
        }
        assert!(channel(Kind::XaiApi).is_none());
    }
}
