//! Read-only version checks for the command-line tools behind council AIs.
//!
//! An update is offered only when Consilium can identify the selected executable's release
//! channel. In particular, a Codex binary bundled inside ChatGPT/Codex is owned by that desktop
//! app: comparing it with npm or running `codex update` would target a different installation.
//! `setup` owns execution and keeps the existing terminal confirmation in front of every update.

use crate::agents::Kind;
use semver::Version;
use serde_json::Value;
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const SUCCESS_TTL: Duration = Duration::from_secs(30 * 60);
const FAILURE_TTL: Duration = Duration::from_secs(5 * 60);
const MAX_BODY: usize = 64 * 1024;

const CODEX_LATEST: &str = "https://api.github.com/repos/openai/codex/releases/latest";
const CLAUDE_LATEST: &str = "https://downloads.claude.ai/claude-code-releases/latest";
const GEMINI_LATEST: &str = "https://registry.npmjs.org/%40google%2Fgemini-cli/latest";
const ANTIGRAVITY_MANIFESTS: &str =
    "https://antigravity-cli-auto-updater-974169037036.us-central1.run.app/manifests";

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
enum ChannelId {
    CodexStable,
    ClaudeStable,
    GeminiStable,
    Antigravity(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Document {
    JsonVersion,
    JsonTag,
    PlainVersion,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateMethod {
    /// The selected executable has a publisher-supported, install-aware updater.
    SelfUpdate,
    /// The selected Gemini CLI is the stable npm installation Consilium installs.
    GeminiNpm,
}

#[derive(Clone)]
struct Channel {
    id: ChannelId,
    url: String,
    source: &'static str,
    document: Document,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub latest_version: Option<String>,
    pub update_available: bool,
    pub source: String,
    pub error: Option<String>,
}

impl Check {
    fn managed(source: impl Into<String>) -> Self {
        Self {
            latest_version: None,
            update_available: false,
            source: source.into(),
            error: None,
        }
    }
}

#[derive(Clone)]
struct Cached {
    checked_at: Instant,
    result: Result<String, String>,
}

static CACHE: OnceLock<Mutex<HashMap<ChannelId, Cached>>> = OnceLock::new();
static CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();

fn normalized(path: &Path) -> String {
    path.display()
        .to_string()
        .replace('\\', "/")
        .to_ascii_lowercase()
}

fn canonical_normalized(path: &Path) -> Option<String> {
    std::fs::canonicalize(path).ok().map(|p| normalized(&p))
}

fn launcher_mentions(path: &Path, marker: &str) -> bool {
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    let mut sample = Vec::with_capacity(16 * 1024);
    if file.take(16 * 1024).read_to_end(&mut sample).is_err() {
        return false;
    }
    String::from_utf8_lossy(&sample)
        .replace('\\', "/")
        .to_ascii_lowercase()
        .contains(marker)
}

fn node_package(path: &Path, package: &str) -> bool {
    let marker = format!("/node_modules/{}/", package.to_ascii_lowercase());
    normalized(path).contains(&marker)
        || canonical_normalized(path).is_some_and(|p| p.contains(&marker))
        || launcher_mentions(path, &marker)
}

fn bundled_codex(path: &Path) -> bool {
    let p = normalized(path);
    (p.contains("/chatgpt.app/contents/resources/codex")
        || p.contains("/codex.app/contents/resources/codex")
        || p.contains("/chatgpt/") && p.contains("/resources/codex")
        || p.contains("/openai/chatgpt/") && p.contains("/resources/codex"))
        && !p.contains("/.codex/packages/standalone/releases/")
}

fn supported_codex(path: &Path) -> bool {
    let p = normalized(path);
    let canonical = canonical_normalized(path).unwrap_or_default();
    node_package(path, "@openai/codex")
        || p.contains("/.codex/packages/standalone/releases/")
        || canonical.contains("/.codex/packages/standalone/releases/")
        || p.contains("/cellar/codex/")
        || p.contains("/caskroom/codex/")
        || canonical.contains("/cellar/codex/")
        || canonical.contains("/caskroom/codex/")
}

fn stable_installed(version_output: &str) -> bool {
    semantic_version(version_output).is_some_and(|version| version.pre.is_empty())
}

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

fn channel(kind: Kind, path: &Path, installed: &str) -> Result<Option<Channel>, String> {
    Ok(Some(match kind {
        Kind::Codex if bundled_codex(path) => return Ok(None),
        Kind::Codex if supported_codex(path) && stable_installed(installed) => Channel {
            id: ChannelId::CodexStable,
            url: CODEX_LATEST.into(),
            source: "OpenAI Codex stable release",
            document: Document::JsonTag,
        },
        Kind::Codex => {
            return Err("this Codex build is app-bundled, custom, or pre-release; its owner must update it".into())
        }
        Kind::ClaudeCode if stable_installed(installed) => Channel {
            id: ChannelId::ClaudeStable,
            url: CLAUDE_LATEST.into(),
            source: "Anthropic Claude Code stable channel",
            document: Document::PlainVersion,
        },
        Kind::ClaudeCode => {
            return Err("this Claude Code build is not on the stable channel; Consilium will not switch channels".into())
        }
        Kind::GeminiCli if node_package(path, "@google/gemini-cli") && stable_installed(installed) => Channel {
            id: ChannelId::GeminiStable,
            url: GEMINI_LATEST.into(),
            source: "Google Gemini CLI stable npm channel",
            document: Document::JsonVersion,
        },
        Kind::GeminiCli => {
            return Err("this Gemini CLI is not the stable npm installation; Consilium will not switch its channel".into())
        }
        Kind::Antigravity => {
            let platform = antigravity_platform()
                .ok_or("Google does not publish Antigravity CLI updates for this platform")?;
            Channel {
                id: ChannelId::Antigravity(platform),
                url: format!("{ANTIGRAVITY_MANIFESTS}/{platform}.json"),
                source: "Google Antigravity platform manifest",
                document: Document::JsonVersion,
            }
        }
        Kind::XaiApi | Kind::DeepSeekApi | Kind::CustomApi => return Ok(None),
    }))
}

fn managed_source(kind: Kind, path: &Path) -> String {
    match kind {
        Kind::Codex if bundled_codex(path) => {
            "bundled with the ChatGPT/Codex desktop app; updated with that app".into()
        }
        Kind::Codex => "custom or pre-release Codex installation; update channel unchanged".into(),
        Kind::ClaudeCode => "non-stable Claude Code installation; update channel unchanged".into(),
        Kind::GeminiCli => {
            "non-npm or non-stable Gemini CLI installation; update channel unchanged".into()
        }
        Kind::Antigravity => "Antigravity CLI platform is not supported by its updater".into(),
        Kind::XaiApi | Kind::DeepSeekApi | Kind::CustomApi => "API-managed model".into(),
    }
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

fn parse_exact_version(value: &str) -> Option<Version> {
    let value = value.trim();
    let value = value
        .strip_prefix("rust-v")
        .or_else(|| value.strip_prefix('v'))
        .or_else(|| value.strip_prefix('V'))
        .unwrap_or(value);
    Version::parse(value).ok()
}

fn parse_release(body: &[u8], channel: &Channel) -> Result<String, String> {
    if body.len() > MAX_BODY {
        return Err(format!("{} returned too much data", channel.source));
    }
    let raw = match channel.document {
        Document::PlainVersion => std::str::from_utf8(body)
            .map(str::trim)
            .map(str::to_owned)
            .map_err(|_| format!("{} returned unreadable release data", channel.source))?,
        Document::JsonVersion | Document::JsonTag => {
            let value: Value = serde_json::from_slice(body)
                .map_err(|_| format!("{} returned unreadable release data", channel.source))?;
            let key = if channel.document == Document::JsonTag {
                "tag_name"
            } else {
                "version"
            };
            value[key]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("{} returned an unreadable version", channel.source))?
        }
    };
    parse_exact_version(&raw)
        .map(|version| version.to_string())
        .ok_or_else(|| format!("{} returned an unreadable version", channel.source))
}

async fn fetch(channel: &Channel) -> Result<String, String> {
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
    parse_release(&body, channel)
}

async fn latest(channel: &Channel) -> Result<String, String> {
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
    let result = fetch(channel).await;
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
        .find_map(parse_exact_version)
}

pub async fn check(kind: Kind, path: &Path, installed_output: &str) -> Check {
    let channel = match channel(kind, path, installed_output) {
        Ok(Some(channel)) => channel,
        Ok(None) | Err(_) => return Check::managed(managed_source(kind, path)),
    };
    match latest(&channel).await {
        Ok(latest_version) => Check {
            update_available: semantic_version(installed_output)
                .zip(parse_exact_version(&latest_version))
                .is_some_and(|(installed, latest)| latest > installed),
            latest_version: Some(latest_version),
            source: channel.source.into(),
            error: None,
        },
        Err(error) => Check {
            latest_version: None,
            update_available: false,
            source: channel.source.into(),
            error: Some(error),
        },
    }
}

/// The fixed publisher update method for this exact installed executable. The setup terminal turns
/// it into a visible command and waits for Enter before running it.
pub fn update_method(kind: Kind, path: &Path) -> Result<UpdateMethod, String> {
    match kind {
        Kind::Codex if bundled_codex(path) => Err(
            "This Codex CLI is bundled with the ChatGPT/Codex desktop app. Update that app instead; Consilium will not replace its bundled CLI with npm.".into(),
        ),
        Kind::Codex if supported_codex(path) => Ok(UpdateMethod::SelfUpdate),
        Kind::ClaudeCode | Kind::Antigravity => Ok(UpdateMethod::SelfUpdate),
        Kind::GeminiCli if node_package(path, "@google/gemini-cli") => {
            Ok(UpdateMethod::GeminiNpm)
        }
        Kind::Codex | Kind::GeminiCli => {
            Err("Consilium couldn't match this CLI to a publisher-supported update channel".into())
        }
        Kind::XaiApi | Kind::DeepSeekApi | Kind::CustomApi => {
            Err("This AI uses an API, not an installed CLI".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_channel(kind: Kind, path: &str, version: &str) -> Option<Channel> {
        channel(kind, Path::new(path), version).ok().flatten()
    }

    #[test]
    fn bundled_codex_never_uses_the_npm_or_self_update_channel() {
        let chatgpt = Path::new("/Applications/ChatGPT.app/Contents/Resources/codex-cli/bin/codex");
        let codex = Path::new("/Applications/Codex.app/Contents/Resources/codex");
        for path in [chatgpt, codex] {
            assert!(bundled_codex(path));
            assert!(test_channel(
                Kind::Codex,
                path.to_str().unwrap(),
                "codex-cli 0.169.0-alpha.11.1"
            )
            .is_none());
            assert!(update_method(Kind::Codex, path)
                .unwrap_err()
                .contains("bundled"));
        }
    }

    #[test]
    fn stable_codex_package_uses_its_install_aware_self_updater() {
        let channel = test_channel(
            Kind::Codex,
            "/opt/npm/node_modules/@openai/codex/bin/codex.js",
            "codex-cli 0.178.0",
        )
        .unwrap();
        assert_eq!(channel.id, ChannelId::CodexStable);
        assert_eq!(
            update_method(
                Kind::Codex,
                Path::new("/opt/npm/node_modules/@openai/codex/bin/codex.js")
            )
            .unwrap(),
            UpdateMethod::SelfUpdate
        );
        assert!(update_method(Kind::Codex, Path::new("/usr/local/bin/custom-codex")).is_err());
    }

    #[test]
    fn antigravity_uses_its_platform_manifest_and_self_updater() {
        let channel = test_channel(Kind::Antigravity, "/opt/agy", "1.5.32").unwrap();
        assert!(channel
            .url
            .ends_with(&format!("/{}.json", antigravity_platform().unwrap())));
        assert_eq!(
            update_method(Kind::Antigravity, Path::new("/opt/agy")).unwrap(),
            UpdateMethod::SelfUpdate
        );
    }

    #[test]
    fn non_stable_channels_are_not_silently_switched() {
        assert!(test_channel(
            Kind::GeminiCli,
            "/opt/npm/node_modules/@google/gemini-cli/dist/index.js",
            "0.75.0-preview.0",
        )
        .is_none());
        assert!(test_channel(
            Kind::ClaudeCode,
            "/opt/claude",
            "2.2.0-beta.1"
        )
        .is_none());
    }

    #[test]
    fn parses_each_publishers_release_document() {
        let codex = Channel {
            id: ChannelId::CodexStable,
            url: String::new(),
            source: "OpenAI",
            document: Document::JsonTag,
        };
        assert_eq!(
            parse_release(br#"{"tag_name":"rust-v0.178.0"}"#, &codex).unwrap(),
            "0.178.0"
        );
        let antigravity = Channel {
            document: Document::JsonVersion,
            ..codex.clone()
        };
        assert_eq!(
            parse_release(br#"{"version":"1.5.32"}"#, &antigravity).unwrap(),
            "1.5.32"
        );
        let claude = Channel {
            document: Document::PlainVersion,
            ..codex
        };
        assert_eq!(parse_release(b"2.1.350\n", &claude).unwrap(), "2.1.350");
        assert!(parse_release(br#"{"version":"latest"}"#, &antigravity).is_err());
    }

    #[test]
    fn compares_the_version_output_each_cli_uses() {
        assert_eq!(
            semantic_version("codex-cli 0.178.0").unwrap(),
            Version::parse("0.178.0").unwrap()
        );
        assert_eq!(
            semantic_version("2.1.350 (Claude Code)").unwrap(),
            Version::parse("2.1.350").unwrap()
        );
        assert_eq!(
            semantic_version("agy version 1.5.32").unwrap(),
            Version::parse("1.5.32").unwrap()
        );
        assert!(semantic_version("custom development build").is_none());
    }
}
