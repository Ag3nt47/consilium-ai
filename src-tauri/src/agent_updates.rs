//! Publisher version checks for the command-line tools behind council AIs.
//!
//! An update is offered only when Consilium can identify the selected executable's release
//! channel. In particular, a Codex binary bundled inside ChatGPT/Codex is owned by that desktop
//! app: comparing it with npm or running `codex update` would target a different installation.
//! `setup` selects the fixed publisher command; `cli_updates` coordinates automatic maintenance.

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
const CLAUDE_STABLE: &str = "https://downloads.claude.ai/claude-code-releases/stable";
const GEMINI_LATEST: &str = "https://registry.npmjs.org/%40google%2Fgemini-cli/latest";
const ANTIGRAVITY_MANIFESTS: &str =
    "https://antigravity-cli-auto-updater-974169037036.us-central1.run.app/manifests";

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
enum ChannelId {
    CodexStable,
    ClaudeStable,
    ClaudeLatest,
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

pub(crate) fn node_package(path: &Path, package: &str) -> bool {
    let marker = format!("/node_modules/{}/", package.to_ascii_lowercase());
    normalized(path).contains(&marker)
        || canonical_normalized(path).is_some_and(|p| p.contains(&marker))
        || launcher_mentions(path, &marker)
}

fn bundled_codex(path: &Path) -> bool {
    fn bundled(p: &str) -> bool {
        if p.contains("/.codex/packages/standalone/releases/") {
            return false;
        }
        p.contains("/chatgpt.app/contents/resources/codex")
            || p.contains("/codex.app/contents/resources/codex")
            || p.contains("/chatgpt/") && p.contains("/resources/codex")
            || p.contains("/windowsapps/openai.codex_")
            || p.contains("/.codex/packages/app-server-daemon/")
            || p.contains("/programs/openai/codex/")
            || p.contains("/programs/codex/")
            || p.contains("/openai/codex/") && p.ends_with("/bin/codex.exe")
    }
    bundled(&normalized(path)) || canonical_normalized(path).is_some_and(|p| bundled(&p))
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

fn read_settings(path: &Path) -> Option<Value> {
    match std::fs::read(path) {
        // Windows PowerShell and Notepad can save the file with a byte-order mark.
        Ok(bytes) if bytes.len() <= 1024 * 1024 => {
            serde_json::from_slice(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes)).ok()
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(Value::Null),
        _ => None,
    }
}

fn setting_opt_out(value: &Value) -> bool {
    value.as_bool() == Some(true)
        || value
            .as_str()
            .is_some_and(|s| s == "1" || s.eq_ignore_ascii_case("true"))
}

fn claude_channel_from(settings: &Value) -> Option<Channel> {
    if !(settings.is_null() || settings.is_object()) {
        return None;
    }
    if ["DISABLE_AUTOUPDATER", "DISABLE_UPDATES"]
        .iter()
        .any(|key| setting_opt_out(&settings["env"][key]))
    {
        return None;
    }
    let (id, url, source) = match settings["autoUpdatesChannel"].as_str() {
        Some("stable") => (
            ChannelId::ClaudeStable,
            CLAUDE_STABLE,
            "Anthropic Claude Code stable channel",
        ),
        None if !settings["autoUpdatesChannel"].is_null() => return None,
        None | Some("latest") => (
            ChannelId::ClaudeLatest,
            CLAUDE_LATEST,
            "Anthropic Claude Code latest channel",
        ),
        _ => return None,
    };
    Some(Channel {
        id,
        url: url.into(),
        source,
        document: Document::PlainVersion,
    })
}

// An enterprise policy may select a different channel or pin the executable. Do not guess when a
// managed policy is present; leave the publisher's managed updater responsible for it.
#[cfg(windows)]
fn claude_registry_policy() -> bool {
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ,
    };
    let key: Vec<u16> = "SOFTWARE\\Policies\\ClaudeCode"
        .encode_utf16()
        .chain(Some(0))
        .collect();
    [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE]
        .into_iter()
        .any(|root| {
            let mut opened = std::ptr::null_mut();
            // The key is NUL terminated and opened only for querying policy existence.
            let status = unsafe { RegOpenKeyExW(root, key.as_ptr(), 0, KEY_READ, &mut opened) };
            if status == 0 {
                unsafe {
                    RegCloseKey(opened);
                }
                return true;
            }
            status != 2 && status != 3
        })
}

#[cfg(not(windows))]
fn claude_registry_policy() -> bool {
    false
}

fn may_exist(path: &Path) -> bool {
    match std::fs::symlink_metadata(path) {
        Ok(_) => true,
        Err(error) => error.kind() != std::io::ErrorKind::NotFound,
    }
}

/// Claude Code's release channel, or why Consilium leaves its updates alone.
fn claude_channel() -> Result<Channel, &'static str> {
    const MANAGED: &str = "an organization policy manages Claude Code";
    const NO_FOLDER: &str = "Claude Code's settings folder could not be found";
    let managed = match std::env::consts::OS {
        "windows" => {
            let base = std::env::var_os("ProgramFiles").ok_or(NO_FOLDER)?;
            Path::new(&base).join("ClaudeCode")
        }
        "macos" => {
            if may_exist(Path::new(
                "/Library/Managed Preferences/com.anthropic.claudecode.plist",
            )) {
                return Err(MANAGED);
            }
            Path::new("/Library/Application Support/ClaudeCode").to_path_buf()
        }
        _ => Path::new("/etc/claude-code").to_path_buf(),
    };
    if may_exist(&managed.join("managed-settings.json"))
        || may_exist(&managed.join("managed-settings.d"))
        || claude_registry_policy()
    {
        return Err(MANAGED);
    }
    let config = std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(std::path::PathBuf::from)
        .or_else(|| dirs::home_dir().map(|home| home.join(".claude")))
        .ok_or(NO_FOLDER)?;
    if !config.is_absolute() {
        return Err(NO_FOLDER);
    }
    let settings = read_settings(&config.join("settings.json"))
        .ok_or("Claude Code's settings file could not be read")?;
    claude_channel_from(&settings)
        .ok_or("Claude Code's settings turn automatic updates off or name another channel")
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
        Kind::ClaudeCode if stable_installed(installed) => {
            claude_channel()?
        }
        Kind::ClaudeCode => {
            return Err("this Claude Code build is not on a supported release channel".into())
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
        Kind::ClaudeCode => "Claude Code update channel is managed or unavailable".into(),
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

pub(crate) fn semantic_version(text: &str) -> Option<Version> {
    text.split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '[' | ']' | ',' | ':' | '='))
        .map(|part| {
            part.trim_matches(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '.' | '-' | '+'))
        })
        .find_map(parse_exact_version)
}

pub(crate) fn automatic_source(kind: Kind, path: &Path, installed: &str) -> Option<String> {
    if !automatic_supported(kind, path) {
        return None;
    }
    channel(kind, path, installed)
        .ok()
        .flatten()
        .map(|channel| channel.source.to_owned())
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

// `codex update` can also replace and restart its managed app-server daemon. Only use the
// standalone updater when no such installation exists. npm's package update is separate.
fn codex_daemon_at(home: &Path) -> bool {
    !home.is_absolute()
        || may_exist(&home.join("packages/app-server-daemon/current"))
        || match std::fs::read_dir(home.join("packages/app-server-daemon/releases")) {
            Ok(mut releases) => releases.next().is_some(),
            Err(error) => error.kind() != std::io::ErrorKind::NotFound,
        }
}

fn codex_managed_daemon() -> bool {
    let default = dirs::home_dir().map(|home| home.join(".codex"));
    let selected = std::env::var_os("CODEX_HOME").map(std::path::PathBuf::from);
    if default.is_none() && selected.is_none() {
        return true;
    }
    [default, selected]
        .into_iter()
        .flatten()
        .any(|home| codex_daemon_at(&home))
}

/// Automatic maintenance is limited to recognized installations. Manual Setup remains available
/// for installations whose ownership cannot be verified.
pub(crate) fn automatic_supported(kind: Kind, path: &Path) -> bool {
    let canonical = canonical_normalized(path).unwrap_or_else(|| normalized(path));
    let local = dirs::data_local_dir();
    let home = dirs::home_dir();
    let same_install = |base: Option<&Path>, relative: &str| {
        base.is_some_and(|base| {
            let expected = base.join(relative);
            normalized(&expected) == normalized(path)
                || canonical_normalized(&expected).is_some_and(|p| p == canonical)
        })
    };
    match kind {
        Kind::Codex => {
            !bundled_codex(path)
                && (node_package(path, "@openai/codex")
                    || canonical.contains("/.codex/packages/standalone/releases/")
                        && !codex_managed_daemon())
        }
        Kind::ClaudeCode => {
            !disabled_by_env("DISABLE_AUTOUPDATER")
                && !disabled_by_env("DISABLE_UPDATES")
                && claude_channel().is_ok()
                && (node_package(path, "@anthropic-ai/claude-code")
                    || home.as_ref().is_some_and(|home| {
                        let versions = home.join(".local/share/claude/versions");
                        let versions = canonical_normalized(&versions)
                            .unwrap_or_else(|| normalized(&versions));
                        canonical.starts_with(&format!("{versions}/"))
                            || std::env::consts::OS == "windows"
                                && same_install(Some(home), ".local/bin/claude.exe")
                                && std::fs::symlink_metadata(path)
                                    .is_ok_and(|metadata| !metadata.file_type().is_symlink())
                    }))
        }
        Kind::Antigravity => {
            !disabled_by_env("AGY_CLI_DISABLE_AUTO_UPDATE")
                && ([".local/bin/agy", ".local/bin/agy.exe"]
                    .iter()
                    .any(|p| same_install(home.as_deref(), p))
                    || same_install(local.as_deref(), "agy/bin/agy.exe"))
        }
        Kind::GeminiCli => {
            node_package(path, "@google/gemini-cli")
                && home.as_ref().is_some_and(|home| {
                    read_settings(&home.join(".gemini/settings.json")).is_some_and(|settings| {
                        settings["general"]["enableAutoUpdate"].as_bool() != Some(false)
                    })
                })
        }
        Kind::XaiApi | Kind::DeepSeekApi | Kind::CustomApi => false,
    }
}

/// Why automatic maintenance leaves this installation alone, or `None` when it may update it.
pub(crate) fn automatic_hold(kind: Kind, path: &Path) -> Option<&'static str> {
    if automatic_supported(kind, path) {
        return None;
    }
    Some(match kind {
        Kind::ClaudeCode
            if disabled_by_env("DISABLE_AUTOUPDATER") || disabled_by_env("DISABLE_UPDATES") =>
        {
            "an environment variable turns Claude Code's updates off"
        }
        Kind::ClaudeCode => claude_channel()
            .err()
            .unwrap_or("Consilium doesn't recognize how this program was installed"),
        Kind::Codex if bundled_codex(path) => "the desktop app it came with updates it",
        _ => "its own settings or the way it was installed rule out automatic updates",
    })
}

fn disabled_by_env(name: &str) -> bool {
    std::env::var(name)
        .is_ok_and(|value| matches!(value.to_ascii_lowercase().as_str(), "1" | "true"))
}

pub(crate) fn newer_stable(before: &str, after: &str) -> bool {
    semantic_version(before)
        .zip(semantic_version(after))
        .is_some_and(|(before, after)| {
            before.pre.is_empty() && after.pre.is_empty() && after.cmp_precedence(&before).is_gt()
        })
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
        let windows = Path::new("C:/fixture/AppData/Local/Programs/OpenAI/Codex/bin/codex.exe");
        let windows_store = Path::new(
            "C:/Program Files/WindowsApps/OpenAI.Codex_2p2nqsd0c76g0/resources/codex.exe",
        );
        let daemon = Path::new("/fixture/.codex/packages/app-server-daemon/releases/0.170.0/codex");
        for path in [chatgpt, codex, windows, windows_store, daemon] {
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
    fn standalone_codex_leaves_managed_daemon_installations_alone() {
        let home =
            std::env::temp_dir().join(format!("consilium-codex-daemon-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&home).unwrap();
        assert!(!codex_daemon_at(&home));
        let releases = home.join("packages/app-server-daemon/releases");
        std::fs::create_dir_all(&releases).unwrap();
        assert!(!codex_daemon_at(&home));
        std::fs::create_dir(releases.join("1.0.0")).unwrap();
        assert!(codex_daemon_at(&home));
        std::fs::remove_dir_all(&home).unwrap();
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
        assert!(test_channel(Kind::ClaudeCode, "/opt/claude", "2.2.0-beta.1").is_none());
    }

    #[test]
    fn claude_release_channel_follows_the_users_settings() {
        let stable = serde_json::json!({"autoUpdatesChannel": "stable"});
        assert_eq!(claude_channel_from(&stable).unwrap().url, CLAUDE_STABLE);
        assert_eq!(
            claude_channel_from(&Value::Null).unwrap().url,
            CLAUDE_LATEST
        );
        let opted_out = serde_json::json!({"env": {"DISABLE_AUTOUPDATER": "1"}});
        assert!(claude_channel_from(&opted_out).is_none());
        let unknown = serde_json::json!({"autoUpdatesChannel": "custom"});
        assert!(claude_channel_from(&unknown).is_none());
    }

    #[test]
    fn settings_saved_with_a_byte_order_mark_are_still_read() {
        let file =
            std::env::temp_dir().join(format!("consilium-settings-{}.json", uuid::Uuid::new_v4()));
        std::fs::write(&file, b"\xEF\xBB\xBF{\"autoUpdatesChannel\":\"stable\"}").unwrap();
        assert_eq!(
            read_settings(&file).unwrap()["autoUpdatesChannel"],
            "stable"
        );
        std::fs::write(&file, b"{broken").unwrap();
        assert!(read_settings(&file).is_none());
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn an_installation_left_alone_says_why() {
        for (kind, path) in [
            (Kind::ClaudeCode, "/opt/custom/claude"),
            (Kind::Codex, "/opt/custom/codex"),
            (Kind::Antigravity, "/opt/custom/agy"),
        ] {
            assert!(automatic_hold(kind, Path::new(path)).is_some_and(|why| !why.is_empty()));
        }
    }

    #[test]
    fn requires_a_real_stable_version_increase() {
        assert!(newer_stable("codex-cli 0.178.0", "codex-cli 0.179.0"));
        assert!(!newer_stable("0.178.0", "0.178.0+another-build"));
        assert!(!newer_stable("0.178.0", "0.177.0"));
        assert!(!newer_stable("0.178.0", "0.179.0-beta.0"));
        assert!(!newer_stable("0.178.0", "unreadable"));
        assert!(!automatic_supported(
            Kind::Codex,
            Path::new("/opt/custom/codex")
        ));
        assert!(!automatic_supported(
            Kind::ClaudeCode,
            Path::new("/opt/custom/claude")
        ));
        assert!(!automatic_supported(
            Kind::Antigravity,
            Path::new("/opt/custom/agy")
        ));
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
