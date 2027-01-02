//! Local CLI agents: ChatGPT through OpenAI's Codex CLI, Claude through Anthropic's Claude Code CLI,
//! and Gemini through Google's Antigravity CLI (`agy`). Google stopped serving the Gemini CLI to
//! personal accounts in June 2026; it is still used for Gemini when `agy` isn't installed, for
//! company plans and API keys that keep access.
//!
//! All use the person's own sign-in to those tools, so Consilium never handles an API key or a
//! credential. Rules every run follows:
//! - the executable is started directly, never through a shell, so no text is interpreted as a command;
//! - only documented non-interactive output is read (Codex `-o FILE`, Claude and Gemini JSON);
//! - Stop, or the time limit, kills the whole process group.
//!
//! What the AI may touch depends on its access level (see `config::Access`). At "chat", or when the
//! conversation has no project folder, it runs in a fresh empty temporary folder with tools off.
//! Higher levels run it in the project folder with the matching permissions.

use crate::{config::Access, one_shot, store::TokenUsage, utf8_pieces};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

#[path = "run_deadline.rs"]
mod run_deadline;
#[path = "cli_draft.rs"]
mod cli_draft;
use run_deadline::RunDeadline;

#[cfg(test)]
#[path = "agent_deadline_tests.rs"]
mod deadline_tests;

/// CLI inactivity budget. Recognized activity renews it, up to four times this total runtime.
/// API agents retain their request deadline because they do not expose CLI activity events.
pub const RUN_TIMEOUT: Duration = Duration::from_secs(900);
const PROBE_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Codex,
    ClaudeCode,
    GeminiCli,
    Antigravity,
    /// Grok through xAI's OpenAI-compatible API, with the person's own key (see `apiagent`).
    XaiApi,
    /// DeepSeek through its OpenAI-compatible API, with the person's own key.
    DeepSeekApi,
    /// An AI the person added: any OpenAI-compatible API or a local model (see `customai`).
    CustomApi,
}

/// Whether the agent is reached over an HTTP API rather than a command-line tool.
pub fn is_api(kind: Kind) -> bool {
    matches!(kind, Kind::XaiApi | Kind::DeepSeekApi | Kind::CustomApi)
}

/// The HTTP provider behind an API agent, or None for the CLI agents.
pub fn provider_of(agent: &Agent) -> Option<&'static crate::apiagent::Provider> {
    agent.provider.or_else(|| api_provider(agent.kind))
}

/// The HTTP provider behind an API-key agent, or None for the CLI agents.
pub fn api_provider(kind: Kind) -> Option<&'static crate::apiagent::Provider> {
    match kind {
        Kind::XaiApi => Some(&crate::apiagent::XAI),
        Kind::DeepSeekApi => Some(&crate::apiagent::DEEPSEEK),
        _ => None,
    }
}

/// Whether the agent can be started at all: its CLI is installed, or its API key is set.
pub fn installed(agent: &Agent) -> bool {
    match provider_of(agent) {
        Some(p) => crate::apiagent::has_key(agent.id, p),
        None => find(effective_kind(agent)).is_some(),
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct AgentInfo {
    pub id: String,
    pub name: String,
    pub company: String,
    /// Always "local-cli" for now; API-backed agents will say "api".
    pub transport: String,
    pub local_model: bool,
    /// An AI the person added themselves (it can be deleted).
    pub custom: bool,
    pub tool: String,
    pub member: bool,
    pub access: Access,
    pub available: bool,
    pub signed_in: Option<bool>,
    pub version: Option<String>,
    /// The latest release on this exact installation's publisher channel, when it can be checked.
    #[serde(default)]
    pub latest_version: Option<String>,
    /// True only when the installed and publisher versions are both valid and the latter is newer.
    #[serde(default)]
    pub update_available: bool,
    /// The release channel checked, or who owns an installation Consilium must not replace.
    #[serde(default)]
    pub update_source: Option<String>,
    /// A bounded, non-sensitive explanation when an identified release channel could not be read.
    #[serde(default)]
    pub update_check_error: Option<String>,
    pub path: Option<String>,
    /// What to do if it isn't usable yet.
    pub hint: String,
    /// When it ran out of usage, the time (ms since the epoch) its limit resets.
    pub benched_until: Option<u64>,
    /// Whether `benched_until` came from the AI itself (not Consilium's retry guess).
    #[serde(default)]
    pub reset_known: bool,
    /// The reported shared quota remains unchanged while the lowest Gemini model gets a trial.
    #[serde(default)]
    pub gemini_lowest_retry: bool,
    /// The model chosen in its council box (#29), or None for the CLI's own default.
    pub model: Option<String>,
    /// Stable local identity, even when no chat-specific model override was chosen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ollama_tag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub red_team: Option<String>,
    /// For a local model on this computer: "on", "off" or "starting" (see `localpower`).
    /// None for every other AI.
    #[serde(default)]
    pub local_power: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UsageStatus {
    /// The lowest remaining percentage, because this is the limit that will stop the agent first.
    pub remaining_percent: u8,
    /// Every limit behind the two meters.
    pub windows: Vec<UsageWindow>,
    /// The model in use, named after it (it changes when the AI is switched to another model).
    pub model: Option<UsageMeter>,
    /// The AI's whole plan, across its models.
    pub overall: Option<UsageMeter>,
    /// Usage resets granted to the account and not yet used, when the CLI reports them (Codex's
    /// `rateLimitResetCredits.availableCount`). `None` means the CLI doesn't say.
    #[serde(default)]
    pub resets_available: Option<u32>,
}

/// One meter: the limits of the model in use, or of the AI's whole plan.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UsageMeter {
    /// What it measures: the model's name, or the AI's.
    pub label: String,
    /// The lowest of `windows`.
    pub remaining_percent: u8,
    pub windows: Vec<UsageWindow>,
    /// The model has no limit of its own and draws on the overall one (the model meter only).
    pub shared: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UsageWindow {
    pub label: String,
    pub remaining_percent: u8,
    /// When this limit resets (ms since the epoch), as the provider reports it.
    #[serde(default)]
    pub resets_at: Option<u64>,
}

pub struct Agent {
    pub id: &'static str,
    pub name: &'static str,
    pub company: &'static str,
    pub kind: Kind,
    /// Set only for AIs the person added; the built-in API AIs get theirs from `kind`.
    pub provider: Option<&'static crate::apiagent::Provider>,
}

pub const AGENTS: [Agent; 5] = [
    Agent { id: "gpt", name: "ChatGPT", company: "OpenAI", kind: Kind::Codex, provider: None },
    Agent { id: "claude", name: "Claude", company: "Anthropic", kind: Kind::ClaudeCode, provider: None },
    Agent { id: "gemini", name: "Gemini", company: "Google", kind: Kind::Antigravity, provider: None },
    Agent { id: "grok", name: "Grok", company: "xAI", kind: Kind::XaiApi, provider: None },
    Agent { id: "deepseek", name: "DeepSeek", company: "DeepSeek", kind: Kind::DeepSeekApi, provider: None },
];

/// A built-in AI only.
pub fn builtin(id: &str) -> Option<&'static Agent> {
    AGENTS.iter().find(|a| a.id == id)
}

/// Every AI Consilium knows: the built-in ones, then the ones the person added.
pub fn all() -> Vec<&'static Agent> {
    AGENTS.iter().chain(crate::customai::list()).collect()
}

pub fn by_id(id: &str) -> Option<&'static Agent> {
    builtin(id).or_else(|| crate::customai::by_id(id))
}

/// Whether this agent is a local offline model (Ollama, llama.cpp, etc.) rather than a cloud model.
pub fn is_local(agent: &Agent) -> bool {
    agent.provider.is_some_and(|p| p.local)
}

/// Whether the agent identified by `id` is a local offline model.
pub fn is_local_id(id: &str) -> bool {
    by_id(id).is_some_and(is_local)
}

fn base_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Codex => "codex",
        Kind::ClaudeCode => "claude",
        Kind::GeminiCli => "gemini",
        Kind::Antigravity => "agy",
        Kind::XaiApi | Kind::DeepSeekApi | Kind::CustomApi => "",
    }
}

fn exe_names(base: &str) -> Vec<String> {
    if cfg!(windows) {
        vec![
            format!("{base}.exe"),
            format!("{base}.cmd"),
            format!("{base}.bat"),
            base.to_string(),
        ]
    } else {
        vec![base.to_string()]
    }
}

/// Apps started from the Dock or Start menu don't get the shell's PATH, so well-known install
/// locations are checked as well as PATH.
fn candidates(kind: Kind) -> Vec<PathBuf> {
    if is_api(kind) {
        return Vec::new(); // reached over HTTP, there is no program to find
    }
    let home = dirs::home_dir().unwrap_or_default();
    // The human's current search path and the usual tool folders, not just the PATH this copy
    // was started with, so an AI installed or added to PATH since is still found after an update.
    let dirs_: Vec<PathBuf> = crate::searchpath::dirs();
    let mut out: Vec<PathBuf> = Vec::new();
    match kind {
        Kind::Codex => {
            // The ChatGPT desktop app ships a copy of Codex.
            for app in ["/Applications/ChatGPT.app", "/Applications/Codex.app"] {
                out.push(PathBuf::from(app).join("Contents/Resources/codex-cli/bin/codex"));
                out.push(home.join(app.trim_start_matches('/')).join("Contents/Resources/codex-cli/bin/codex"));
            }
            out.push(PathBuf::from("/Applications/Codex.app/Contents/Resources/codex"));
            for n in exe_names("codex") {
                out.push(home.join(".codex/bin").join(&n));
            }
            let mut win_bases = Vec::new();
            if let Some(local) = std::env::var_os("LOCALAPPDATA") {
                let p = PathBuf::from(local);
                win_bases.push(p.join("Programs").join("ChatGPT"));
                win_bases.push(p.join("ChatGPT"));
                win_bases.push(p.join("Programs").join("OpenAI").join("ChatGPT"));
                win_bases.push(p.join("OpenAI").join("ChatGPT"));
                win_bases.push(p.join("Programs").join("Codex"));
                win_bases.push(p.join("Programs").join("OpenAI").join("Codex"));
                win_bases.push(p.join("OpenAI").join("Codex"));
            }
            if let Some(pf) = std::env::var_os("ProgramFiles") {
                let p = PathBuf::from(pf);
                win_bases.push(p.join("ChatGPT"));
                win_bases.push(p.join("OpenAI").join("ChatGPT"));
                win_bases.push(p.join("Codex"));
            }
            if let Some(pfx86) = std::env::var_os("ProgramFiles(x86)") {
                let p = PathBuf::from(pfx86);
                win_bases.push(p.join("ChatGPT"));
                win_bases.push(p.join("OpenAI").join("ChatGPT"));
                win_bases.push(p.join("Codex"));
            }
            for base in win_bases {
                for n in exe_names("codex") {
                    out.push(base.join("resources").join("codex-cli").join("bin").join(&n));
                    out.push(base.join("resources").join("codex").join("bin").join(&n));
                    out.push(base.join("resources").join("codex").join(&n));
                    out.push(base.join("bin").join(&n));
                    out.push(base.join(&n));
                }
            }
        }
        Kind::ClaudeCode => {
            for n in exe_names("claude") {
                out.push(home.join(".claude/local").join(&n));
            }
        }
        Kind::GeminiCli | Kind::XaiApi | Kind::DeepSeekApi | Kind::CustomApi => {}
        Kind::Antigravity => {
            for n in exe_names("agy") {
                out.push(home.join(".local/bin").join(&n));
            }
            if let Some(local) = std::env::var_os("LOCALAPPDATA") {
                let p = PathBuf::from(local);
                out.push(p.join("agy").join("bin").join("agy.exe"));
                out.push(p.join("Programs").join("Antigravity").join("bin").join("agy.exe"));
            }
            if let Some(pf) = std::env::var_os("ProgramFiles") {
                out.push(PathBuf::from(pf).join("Antigravity").join("bin").join("agy.exe"));
            }
        }
    }
    for d in dirs_ {
        for n in exe_names(base_name(kind)) {
            out.push(d.join(n));
        }
    }
    out
}

pub fn find(kind: Kind) -> Option<PathBuf> {
    candidates(kind).into_iter().find(|p| is_executable(p))
}

/// The tool an agent actually uses: Gemini runs through Antigravity when it's installed, and
/// falls back to the Gemini CLI (still served to company plans and API keys) when it isn't.
pub fn effective_kind(agent: &Agent) -> Kind {
    if agent.kind == Kind::Antigravity && find(Kind::Antigravity).is_none() && find(Kind::GeminiCli).is_some() {
        Kind::GeminiCli
    } else {
        agent.kind
    }
}

pub(crate) fn is_executable(p: &Path) -> bool {
    match std::fs::metadata(p) {
        Ok(m) if m.is_file() => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                m.permissions().mode() & 0o111 != 0
            }
            #[cfg(not(unix))]
            {
                true
            }
        }
        _ => false,
    }
}

pub(crate) fn command(path: &Path) -> Command {
    let mut cmd = Command::new(path);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    // Keep programs launched by an agent from holding output in a language-runtime buffer. The
    // provider CLIs already use their machine-readable streaming modes; these variables cover
    // Python and common color-aware tools they start without changing the JSON protocol with a
    // pseudo-terminal.
    cmd.env("PYTHONUNBUFFERED", "1")
        .env("NO_COLOR", "1")
        .env("FORCE_COLOR", "0")
        .env("CLICOLOR", "0");
    // Node-based CLIs (Gemini, npm installs) start with `#!/usr/bin/env node`, and apps launched from
    // the Dock have a minimal PATH; putting the tool's own folder first lets it find its runtime.
    if let Some(dir) = path.parent() {
        let mut parts: Vec<PathBuf> = vec![dir.to_path_buf()];
        // The human's current search path, so the tools an AI uses are there after an update too.
        parts.extend(crate::searchpath::dirs());
        if let Ok(joined) = std::env::join_paths(parts) {
            cmd.env("PATH", joined);
        }
    }
    // Claude Code finds its saved sign-in by user name; some launchers start apps without USER.
    #[cfg(unix)]
    if std::env::var_os("USER").is_none() {
        if let Some(name) = dirs::home_dir().and_then(|h| h.file_name().map(|n| n.to_os_string())) {
            cmd.env("USER", &name).env("LOGNAME", &name);
        }
    }
    #[cfg(unix)]
    cmd.process_group(0); // its own group, so Stop can kill everything it started
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Runs a short status command and returns its combined output, or None.
async fn probe(path: &Path, args: &[&str]) -> Option<String> {
    probe_with(path, args, None).await
}

/// Runs a short machine-readable command whose request is supplied on stdin.
async fn probe_input(path: &Path, args: &[&str], input: &str) -> Option<String> {
    probe_with(path, args, Some(input.as_bytes().to_vec())).await
}

async fn probe_with(path: &Path, args: &[&str], input: Option<Vec<u8>>) -> Option<String> {
    let _lease = crate::cli_updates::try_shared().ok()?;
    let mut cmd = command(path);
    cmd.args(args);
    let limits = one_shot::Limits { time: PROBE_TIMEOUT, keep: one_shot::ANSWER, stop: None };
    let out = one_shot::run(cmd, input, limits).await.ok()?;
    if !matches!(out.end, one_shot::End::Exited(_)) {
        return None;
    }
    let mut s = out.stdout.text();
    s.push_str(&out.stderr.text());
    Some(s.trim().to_string())
}

fn percent(n: f64) -> Option<u8> {
    n.is_finite().then(|| n.clamp(0.0, 100.0).round() as u8)
}

fn window_from_used(label: impl Into<String>, used: f64, resets_at: Option<u64>) -> Option<UsageWindow> {
    Some(UsageWindow {
        label: label.into(),
        remaining_percent: 100_u8.saturating_sub(percent(used)?),
        resets_at,
    })
}

/// An ISO 8601 time such as "2026-11-17T19:00:00.389+00:00" or "2026-11-22T00:24:48Z", in ms
/// since the epoch.
pub fn iso_ms(s: &str) -> Option<u64> {
    let s = s.trim();
    let num = |a: usize, b: usize| s.get(a..b)?.parse::<i64>().ok();
    let (y, mo, d, h, mi, sec) = (num(0, 4)?, num(5, 7)?, num(8, 10)?, num(11, 13)?, num(14, 16)?, num(17, 19)?);
    let mut rest = &s[19..];
    let mut ms = 0i64;
    if let Some(frac) = rest.strip_prefix('.') {
        let digits: String = frac.chars().take_while(|c| c.is_ascii_digit()).collect();
        ms = format!("{:0<3}", &digits[..digits.len().min(3)]).parse().ok()?;
        rest = &frac[digits.len()..];
    }
    let offset_min = match rest {
        "" | "Z" | "z" => 0,
        o => {
            let sign = if o.starts_with('-') { -1 } else { 1 };
            let hh: i64 = o.get(1..3)?.parse().ok()?;
            let mm: i64 = o.get(4..6).or(o.get(3..5)).and_then(|m| m.parse().ok()).unwrap_or(0);
            sign * (hh * 60 + mm)
        }
    };
    // Days from civil (Howard Hinnant).
    let (y2, m2) = if mo <= 2 { (y - 1, mo + 9) } else { (y, mo - 3) };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * m2 + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let secs = days * 86_400 + h * 3600 + mi * 60 + sec - offset_min * 60;
    u64::try_from(secs * 1000 + ms).ok()
}

fn meter(label: impl Into<String>, windows: Vec<UsageWindow>) -> Option<UsageMeter> {
    let remaining_percent = windows.iter().map(|w| w.remaining_percent).min()?;
    Some(UsageMeter { label: label.into(), remaining_percent, windows, shared: false })
}

/// Puts the two meters together. A model without limits of its own (`model` is None) draws on
/// the overall ones, so its meter shows those, under its name, when the name is known.
fn usage_from(model_name: Option<String>, model: Option<UsageMeter>, overall: Option<UsageMeter>) -> Option<UsageStatus> {
    let model = model.or_else(|| {
        let o = overall.as_ref()?;
        Some(UsageMeter { label: model_name?, remaining_percent: o.remaining_percent, windows: o.windows.clone(), shared: true })
    });
    let mut windows = Vec::new();
    for m in model.iter().filter(|m| !m.shared).chain(overall.iter()) {
        windows.extend(m.windows.iter().cloned());
    }
    let remaining_percent = windows.iter().map(|w| w.remaining_percent).min()?;
    Some(UsageStatus { remaining_percent, windows, model, overall, resets_available: None })
}

/// "claude-opus-5-5" or "opus" → "Opus 5.5" / "Opus", for model ids that carry no display name.
fn model_name(id: &str) -> String {
    let base = id.split('[').next().unwrap_or(id).trim();
    let base = base.strip_prefix("claude-").unwrap_or(base);
    let mut parts = base.split('-').filter(|p| !p.is_empty());
    let Some(first) = parts.next() else { return id.to_string() };
    let mut name: String = first.chars().take(1).flat_map(char::to_uppercase).chain(first.chars().skip(1)).collect();
    // Version numbers, without a trailing date (claude-sonnet-4-5-20250929).
    let version: Vec<&str> = parts.take_while(|p| p.len() <= 2 && p.chars().all(|c| c.is_ascii_digit())).collect();
    if !version.is_empty() {
        name.push(' ');
        name.push_str(&version.join("."));
    }
    name
}

fn codex_window(label: &str, v: &serde_json::Value) -> Option<UsageWindow> {
    let used = v["usedPercent"].as_f64()?;
    let resets_at = v["resetsAt"].as_u64().map(|secs| secs * 1000);
    let label = match v["windowDurationMins"].as_u64() {
        Some(300) => "5-hour limit".to_string(),
        Some(10_080) => "Weekly limit".to_string(),
        Some(minutes) if minutes % 1_440 == 0 => format!("{}-day limit", minutes / 1_440),
        Some(minutes) if minutes % 60 == 0 => format!("{}-hour limit", minutes / 60),
        _ => label.to_string(),
    };
    window_from_used(label, used, resets_at)
}

/// The limits in one of Codex's rate-limit buckets.
fn codex_windows(limits: &serde_json::Value) -> Vec<UsageWindow> {
    let mut windows = Vec::new();
    if let Some(w) = codex_window("Primary limit", &limits["primary"]) {
        windows.push(w);
    }
    if let Some(w) = codex_window("Secondary limit", &limits["secondary"]) {
        windows.push(w);
    }
    if let Some(remaining) = limits["individualLimit"]["remainingPercent"].as_f64().and_then(percent) {
        windows.push(UsageWindow { label: "Individual spend limit".into(), remaining_percent: remaining, resets_at: None });
    }
    windows
}

/// Codex's `account/rateLimits/read` reply, with its `model/list` reply (for the default model and
/// display names) and the model set in Codex's config, if any.
fn codex_usage_from(limits: &serde_json::Value, models: &serde_json::Value, configured: Option<&str>) -> Option<UsageStatus> {
    let r = &limits["result"];
    let by_id = r["rateLimitsByLimitId"].as_object();
    let overall_bucket = by_id.and_then(|m| m.get("codex")).unwrap_or(&r["rateLimits"]);
    let overall = meter("ChatGPT", codex_windows(overall_bucket));
    let list = models["result"]["data"].as_array().cloned().unwrap_or_default();
    let id = configured.map(str::to_string).or_else(|| {
        list.iter().find(|m| m["isDefault"].as_bool() == Some(true)).and_then(|m| m["model"].as_str().or(m["id"].as_str())).map(str::to_string)
    });
    let name = id.as_ref().map(|id| {
        list.iter()
            .find(|m| m["model"].as_str() == Some(id) || m["id"].as_str() == Some(id))
            .and_then(|m| m["displayName"].as_str())
            .map_or_else(|| id.clone(), str::to_string)
    });
    // A bucket of its own for the model in use, when Codex has one.
    let own = by_id.and_then(|m| {
        m.iter().find(|(key, b)| {
            key.as_str() != "codex"
                && id.as_deref().is_some_and(|id| b["normalModelSlug"].as_str() == Some(id) || key.as_str() == id)
        })
    });
    let model = own.and_then(|(_, b)| meter(name.clone().unwrap_or_default(), codex_windows(b)));
    let mut usage = usage_from(name, model, overall)?;
    usage.resets_available = r["rateLimitResetCredits"]["availableCount"].as_u64().map(|n| n.min(u64::from(u32::MAX)) as u32);
    Some(usage)
}

/// The model set in Codex's config.toml (`model = "..."`, before any [section]), if any.
fn codex_configured_model() -> Option<String> {
    let home = std::env::var_os("CODEX_HOME").map(PathBuf::from).or_else(|| dirs::home_dir().map(|h| h.join(".codex")))?;
    let text = std::fs::read_to_string(home.join("config.toml")).ok()?;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            break;
        }
        if let Some(v) = t.strip_prefix("model").map(str::trim_start).and_then(|r| r.strip_prefix('=')) {
            let v = v.split('#').next().unwrap_or("").trim().trim_matches('"').trim_matches('\'');
            if !v.is_empty() {
                return Some(v.to_string());
            }
        }
    }
    None
}

/// Codex exposes plan limits through its documented newline-delimited app-server protocol.
async fn codex_usage(path: &Path, selected_model: Option<&str>) -> Option<UsageStatus> {
    let _lease = crate::cli_updates::try_shared().ok()?;
    let mut cmd = command(path);
    cmd.args(["app-server"]).stdin(Stdio::piped()).stderr(Stdio::null());
    let mut child = cmd.spawn().ok()?;
    let mut stdin = child.stdin.take()?;
    let stdout = child.stdout.take()?;
    let mut lines = BufReader::new(stdout).lines();
    let exchange = async {
        stdin
            .write_all(b"{\"id\":1,\"method\":\"initialize\",\"params\":{\"clientInfo\":{\"name\":\"consilium\",\"version\":\"0.1.0\"}}}\n")
            .await
            .ok()?;
        loop {
            let line = lines.next_line().await.ok()??;
            let v: serde_json::Value = serde_json::from_str(&line).ok()?;
            if v["id"].as_i64() == Some(1) {
                break;
            }
        }
        stdin
            .write_all(b"{\"method\":\"initialized\"}\n{\"id\":2,\"method\":\"account/rateLimits/read\"}\n{\"id\":3,\"method\":\"model/list\",\"params\":{}}\n")
            .await
            .ok()?;
        let (mut limits, mut models) = (None, None);
        while limits.is_none() || models.is_none() {
            let Ok(Some(line)) = lines.next_line().await else { break };
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
            match v["id"].as_i64() {
                Some(2) => limits = Some(v),
                Some(3) => models = Some(v),
                _ => {}
            }
        }
        let limits = limits?;
        let configured = selected_model.map(str::to_string).or_else(codex_configured_model);
        codex_usage_from(&limits, &models.unwrap_or_default(), configured.as_deref())
    };
    let result = tokio::time::timeout(PROBE_TIMEOUT, exchange).await.ok().flatten();
    // `kill` also waits for the process to exit, so repeated refreshes cannot leave app-server
    // children behind as zombies.
    let _ = child.kill().await;
    result
}

/// Claude Code's `get_usage` reply. `model` names the model in use when no model-specific limit is
/// active (Claude Code's settings, or the model of Claude's latest reply).
fn claude_usage_from_output(output: &str, model: Option<String>) -> Option<UsageStatus> {
    for line in output.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let body = &v["response"]["response"];
        if body["rate_limits_available"].as_bool() != Some(true) {
            continue;
        }
        let limits = &body["rate_limits"];
        let (mut overall, mut own, mut active) = (Vec::new(), Vec::new(), None);
        if let Some(rows) = limits["limits"].as_array() {
            for row in rows {
                let Some(used) = row["percent"].as_f64() else {
                    continue;
                };
                let kind = row["kind"].as_str().unwrap_or("Plan limit");
                let resets = row["resets_at"].as_str().and_then(iso_ms);
                if row["scope"].is_null() {
                    let label = match kind {
                        "session" => "5-hour limit".to_string(),
                        "weekly_all" => "Weekly limit".to_string(),
                        other => other.replace('_', " "),
                    };
                    overall.extend(window_from_used(label, used, resets));
                } else if model.as_deref().map_or_else(
                    || row["is_active"].as_bool() == Some(true),
                    |selected| row["scope"]["model"]["display_name"].as_str()
                        .is_some_and(|name| claude_family(name) == claude_family(selected)),
                ) {
                    // A model's own limit counts only for the model currently selected.
                    active = row["scope"]["model"]["display_name"].as_str().map(str::to_string);
                    let label = if kind.starts_with("weekly") { "Weekly limit".to_string() } else { kind.replace('_', " ") };
                    own.extend(window_from_used(label, used, resets));
                }
            }
        }
        // Fill each missing period independently. Some CLIs provide a partial limits array.
        for (key, label) in [("five_hour", "5-hour limit"), ("seven_day", "Weekly limit")] {
            if !overall.iter().any(|window| window.label == label) {
                if let Some(used) = limits[key]["utilization"].as_f64() {
                    overall.extend(window_from_used(label, used, limits[key]["resets_at"].as_str().and_then(iso_ms)));
                }
            }
        }
        let name = active.or_else(|| model.clone());
        let own = meter(name.clone().unwrap_or_default(), own);
        if let Some(usage) = usage_from(name, own, meter("Claude", overall)) {
            return Some(usage);
        }
    }
    None
}

/// Match Claude's aliases and versioned display names to the same usage family.
fn claude_family(model: &str) -> String {
    model.trim().to_ascii_lowercase().trim_start_matches("claude-").trim_start_matches("claude ")
        .split([' ', '-', '[']).next().unwrap_or_default().to_string()
}

/// The model chosen in Claude Code's settings, if any.
fn claude_configured_model() -> Option<String> {
    let dir = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).or_else(|| dirs::home_dir().map(|h| h.join(".claude")))?;
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("settings.json")).ok()?).ok()?;
    v["model"].as_str().filter(|m| !m.is_empty() && *m != "default").map(model_name)
}

async fn claude_usage(path: &Path, last_model: Option<&str>) -> Option<UsageStatus> {
    let request = "{\"type\":\"control_request\",\"request_id\":\"consilium-usage\",\"request\":{\"subtype\":\"get_usage\",\"skip_behaviors\":true}}\n";
    let output = probe_input(
        path,
        &[
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--tools",
            "",
            "--strict-mcp-config",
            "--no-session-persistence",
        ],
        request,
    )
    .await?;
    let model = last_model.map(model_name).or_else(claude_configured_model);
    claude_usage_from_output(&output, model)
}

/// Antigravity's `/usage`: limits per group of models. The Gemini group is Gemini's whole plan in
/// Consilium; the model in use is the one the group lists, which draws on the group's limits.
fn antigravity_usage_from_output(output: &str) -> Option<UsageStatus> {
    let start = output.find('{')?;
    let end = output.rfind('}')? + 1;
    let v: serde_json::Value = serde_json::from_str(&output[start..end]).ok()?;
    let groups = v["command"]["data"]["groups"].as_array()?;
    let group = groups.iter().find(|g| g["name"].as_str().is_some_and(|n| n.to_ascii_lowercase().contains("gemini")))?;
    let mut windows = Vec::new();
    for bucket in group["buckets"].as_array()? {
        let Some(fraction) = bucket["remaining_fraction"].as_f64() else {
            continue;
        };
        let Some(remaining_percent) = percent(fraction * 100.0) else {
            continue;
        };
        let label = bucket["name"].as_str().unwrap_or("Plan limit").trim_end_matches(" Remaining").to_string();
        let resets_at = bucket["reset_time"].as_str().and_then(iso_ms);
        windows.push(UsageWindow { label, remaining_percent, resets_at });
    }
    let name = group["description"]
        .as_str()
        .and_then(|d| d.split_once("Models within this group:"))
        .map(|(_, models)| models.trim().trim_end_matches('.').to_string())
        .filter(|m| !m.is_empty());
    usage_from(name, None, meter("Gemini", windows))
}

async fn usage(path: &Path, kind: Kind, last_model: Option<&str>) -> Option<UsageStatus> {
    match kind {
        Kind::Codex => codex_usage(path, last_model).await,
        Kind::ClaudeCode => claude_usage(path, last_model).await,
        Kind::Antigravity => {
            let output = probe(path, &["-p", "/usage", "--output-format", "json"]).await?;
            antigravity_usage_from_output(&output)
        }
        // The legacy Gemini CLI does not expose subscription quota in supported machine output.
        Kind::GeminiCli | Kind::XaiApi | Kind::DeepSeekApi | Kind::CustomApi => None,
    }
}

/// Gemini CLI records the chosen sign-in method in ~/.gemini/settings.json; for a Google account
/// sign-in it also keeps a credentials file, whose presence (never its contents) is checked here.
fn gemini_signed_in() -> bool {
    let Some(home) = dirs::home_dir() else { return false };
    let dir = home.join(".gemini");
    let Ok(text) = std::fs::read_to_string(dir.join("settings.json")) else { return false };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { return false };
    let method = v["security"]["auth"]["selectedType"]
        .as_str()
        .or_else(|| v["selectedAuthType"].as_str())
        .unwrap_or("");
    match method {
        "" => false,
        "oauth-personal" => dir.join("oauth_creds.json").is_file(),
        "gemini-api-key" => std::env::var_os("GEMINI_API_KEY").is_some(),
        _ => true, // Vertex AI or another method configured in the CLI itself
    }
}

/// Antigravity has no "am I signed in?" command, and starting it while signed out opens a browser
/// sign-in page, so it is never launched just to check. Signing in creates a small marker file
/// (`antigravity/credential-user-scope` in the user config folder) next to the token it keeps in the
/// OS keyring; its presence, never its contents, is the check. Signing out (`/logout`) removes it.
fn antigravity_signed_in() -> bool {
    // Roaming and local app data on Windows; Application Support on macOS; ~/.config and
    // ~/.local/share on Linux; ~/.antigravity, ~/.gemini, or ~/.config/antigravity fallback.
    let home = dirs::home_dir();
    let dot_antigravity = home.as_ref().map(|h| h.join(".antigravity"));
    let dot_config = home.as_ref().map(|h| h.join(".config").join("antigravity"));
    let dot_gemini = home.as_ref().map(|h| h.join(".gemini"));
    let dot_gemini_cli = home.as_ref().map(|h| h.join(".gemini").join("antigravity-cli"));
    let appdata = std::env::var_os("APPDATA").map(PathBuf::from);
    let localappdata = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    [
        dirs::config_dir(),
        dirs::data_dir(),
        dirs::data_local_dir(),
        appdata,
        localappdata,
        dot_antigravity,
        dot_config,
        dot_gemini,
        dot_gemini_cli,
    ]
    .into_iter()
    .flatten()
    .any(|d| {
        d.join("antigravity").join("credential-user-scope").is_file()
            || d.join("credential-user-scope").is_file()
            || d.join("oauth_creds.json").is_file()
    })
}

/// Whether the AI's CLI reports a saved sign-in, or None when it couldn't say.
async fn signed_in_via(kind: Kind, path: &Path) -> Option<bool> {
    match kind {
        Kind::Codex => probe(path, &["login", "status"]).await.map(|s| s.contains("Logged in")),
        Kind::ClaudeCode => probe(path, &["auth", "status"]).await.and_then(|s| {
            let start = s.find('{')?;
            let end = s.rfind('}')? + 1;
            serde_json::from_str::<serde_json::Value>(&s[start..end]).ok().and_then(|v| v["loggedIn"].as_bool())
        }),
        Kind::GeminiCli => Some(gemini_signed_in()),
        Kind::Antigravity => Some(antigravity_signed_in()),
        Kind::XaiApi | Kind::DeepSeekApi | Kind::CustomApi => None,
    }
}

pub async fn status(agent: &Agent, member: bool, access: Access) -> AgentInfo {
    if let Some(provider) = provider_of(agent) {
        let power = crate::localpower::state(agent.id);
        return api_status(agent, provider, member, access, power).await;
    }
    let kind = effective_kind(agent);
    let (tool, install_hint, login_hint) = match kind {
        Kind::Codex => (
            "Codex CLI",
            "Install the ChatGPT desktop app (it includes Codex), or Codex from developers.openai.com/codex.",
            "Sign in to the ChatGPT desktop app, or run `codex login` in a terminal.",
        ),
        Kind::ClaudeCode => (
            "Claude Code CLI",
            "Install Claude Code from claude.com/claude-code.",
            "Run `claude auth login` in a terminal and sign in with your Claude account.",
        ),
        Kind::GeminiCli => (
            "Gemini CLI",
            "Install the Gemini CLI from github.com/google-gemini/gemini-cli (needs Node.js).",
            "Run `gemini` in a terminal, choose Sign in with Google, then type /quit. (Personal Google accounts now need the Antigravity CLI instead.)",
        ),
        Kind::Antigravity => (
            "Antigravity CLI",
            "Install Google's Antigravity CLI from antigravity.google.",
            "Run `agy` in a terminal, choose Google OAuth and sign in in your browser, then type /quit.",
        ),
        Kind::XaiApi | Kind::DeepSeekApi | Kind::CustomApi => unreachable!("API agents return above"),
    };
    let mut info = AgentInfo {
        id: agent.id.into(),
        name: agent.name.into(),
        company: agent.company.into(),
        transport: "local-cli".into(),
        local_model: false,
        custom: false,
        tool: tool.into(),
        member,
        access,
        available: false,
        signed_in: None,
        version: None,
        latest_version: None,
        update_available: false,
        update_source: None,
        update_check_error: None,
        path: None,
        hint: install_hint.into(),
        benched_until: None,
        reset_known: false,
        gemini_lowest_retry: false,
        model: None,
        ollama_tag: None,
        red_team: None,
        local_power: None,
    };
    let Ok(_maintenance_lease) = crate::cli_updates::try_shared() else {
        info.hint = "AI CLI maintenance is in progress. Status will refresh when it finishes.".into();
        info.path = find(kind).map(|path| path.display().to_string());
        info.available = info.path.is_some();
        return info;
    };
    let Some(path) = find(kind) else { return info };
    info.path = Some(path.display().to_string());
    // The version and sign-in checks are independent, so they run at the same time.
    let version_probe = probe(&path, &["--version"]);
    let sign_in_probe = signed_in_via(kind, &path);
    let (version, mut signed_in) = tokio::join!(version_probe, sign_in_probe);
    // A CLI that couldn't answer (slow start while several launch together, a busy keychain) is
    // asked once more instead of being reported as signed out, which sent people to sign in again.
    if signed_in.is_none() && matches!(kind, Kind::Codex | Kind::ClaudeCode) {
        signed_in = signed_in_via(kind, &path).await;
    }
    info.version = version.and_then(|v| v.lines().next().map(str::to_string));
    if let Some(version) = info.version.as_deref() {
        let update = crate::agent_updates::check(kind, &path, version).await;
        info.latest_version = update.latest_version;
        info.update_available = update.update_available;
        info.update_source = Some(update.source);
        info.update_check_error = update.error;
    }
    info.signed_in = signed_in;
    info.available = signed_in == Some(true);
    info.hint = if info.available { String::new() } else { login_hint.into() };
    info
}

/// A terminal observes the GUI's card without adopting its server or changing the terminal's
/// own power registry. A stale or missing GUI observation never probes a powered-off model.
pub(crate) async fn status_for_cli(agent: &Agent, member: bool, access: Access, gui_power: Option<&'static str>) -> AgentInfo {
    if let Some(provider) = provider_of(agent).filter(|provider| provider.local && crate::localpower::controlled(agent.id)) {
        // An interactive terminal may own its own running model. Standalone status reads the
        // GUI's verified observation when the terminal has no such active card.
        let observed = crate::localpower::state(agent.id)
            .filter(|state| matches!(*state, "on" | "starting"))
            .or(gui_power).unwrap_or("unknown");
        return api_status(agent, provider, member, access, Some(observed)).await;
    }
    status(agent, member, access).await
}

/// Plan usage for one AI, or None when its CLI is missing or doesn't report it. Kept out of
/// `status` because these probes start a full CLI session (several seconds each), and sign-in
/// state shouldn't wait on them.
/// `last_model` is the model of this AI's latest reply, when known: Claude names its model this way
/// when neither its settings nor a model-specific limit do.
/// Status of an API-key agent. "path" carries the provider address once a key is set, so the
/// frontend shows it as needing a key rather than an install. The configured access is used
/// for command-box policy; API models have no native tools (see `prompt_access`).
/// "version" carries the model chosen from the account's list.
async fn api_status(
    agent: &Agent, provider: &crate::apiagent::Provider, member: bool,
    access: Access, power: Option<&str>,
) -> AgentInfo {
    let mut info = AgentInfo {
        id: agent.id.into(),
        name: agent.name.into(),
        company: agent.company.into(),
        transport: "api".into(),
        local_model: provider.local,
        custom: matches!(agent.kind, Kind::CustomApi),
        tool: format!("{} API", agent.company),
        member,
        access,
        available: false,
        signed_in: Some(false),
        version: None,
        latest_version: None,
        update_available: false,
        update_source: None,
        update_check_error: None,
        path: None,
        hint: if provider.local {
            format!("Start your model server at {} and press Check again.", provider.base_url)
        } else {
            format!("Create an API key at {} and paste it here. It stays on this computer.", provider.key_page)
        },
        benched_until: None,
        reset_known: false,
        gemini_lowest_retry: false,
        model: None,
        ollama_tag: None,
        red_team: None,
        local_power: power.map(str::to_string),
    };
    if info.local_power.as_deref().is_some_and(|p| p != "on") {
        // Switched off: no network check, so an off model costs nothing and nothing starts it.
        info.path = Some(provider.base_url.into());
        info.hint = if power == Some("unknown") {
            "Local power status is unknown. Open the GUI to confirm this card's state.".into()
        } else {
            "Local Model Offline. Press Turn On to start it.".into()
        };
        return info;
    }
    if !crate::apiagent::has_key(agent.id, provider) {
        return info;
    }
    info.path = Some(provider.base_url.into());
    match crate::apiagent::check(agent.id, agent.name, provider).await {
        Ok(model) => {
            info.version = Some(model);
            info.signed_in = Some(true);
            info.available = true;
            info.hint = String::new();
        }
        Err(e) => info.hint = e,
    }
    info
}

pub async fn usage_of(agent: &Agent, last_model: Option<&str>) -> Option<UsageStatus> {
    let kind = effective_kind(agent);
    let path = find(kind)?;
    usage(&path, kind, last_model).await
}

/// Where and how an agent runs for one turn.
pub struct Plan {
    pub args: Vec<OsString>,
    /// What is written to the tool's standard input.
    pub input: String,
}

/// Completion counts from an explicit provider plan, never an estimate based on elapsed time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanProgress {
    pub completed: usize,
    pub total: usize,
    /// Explicit active step when available, otherwise the first unfinished native todo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_task: Option<String>,
}

/// One provider-reported description of what an AI is doing. This deliberately exposes only
/// observable tool/phase telemetry, never hidden reasoning text or chain-of-thought.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivitySignal {
    /// Stable semantic category used for colour and icon choices in the UI.
    pub kind: String,
    /// Short provider-native action label (for example "Running command").
    pub label: String,
    /// Optional concise native detail, such as the tool name or search query.
    pub detail: String,
    /// Most recently reported plan for this run, if the provider supplied one.
    pub progress: Option<PlanProgress>,
}

pub type ActivitySink = Arc<dyn Fn(ActivitySignal) + Send + Sync>;

/// One provider turn, including token accounting when the CLI reports it.
#[derive(Debug, Clone)]
pub struct AgentReply {
    pub text: String,
    pub usage: Option<TokenUsage>,
    /// The model that answered, when the CLI says (Claude Code does).
    pub model: Option<String>,
}

/// The exact command-line arguments for one turn. `workdir` is the project folder when the AI has
/// access to one, otherwise an empty temporary folder; `access` is already "chat" in that case.
#[cfg(test)]
pub fn plan(kind: Kind, access: Access, workdir: &Path, reply_file: &Path, system: &str, prompt: &str) -> Plan {
    plan_with_files(kind, access, workdir, reply_file, system, prompt, &crate::attach::Files::default())
}

/// These providers have native file tools but no shell grant in Edit mode.
pub(crate) fn file_only_edit(kind: Kind, access: Access) -> bool {
    access == Access::Edit && matches!(kind, Kind::ClaudeCode | Kind::Antigravity)
}

/// `plan`, letting the AI open the conversation's attached files and any non-Chat supplemental
/// read folders: Codex gets the pictures on its command line; Claude Code, Antigravity and the
/// Gemini CLI may read the folders. (Claude Code, otherwise without tools in "chat", gets its
/// Read tool for the attachment folder alone.)
pub fn plan_with_files(
    kind: Kind,
    access: Access,
    workdir: &Path,
    reply_file: &Path,
    system: &str,
    prompt: &str,
    files: &crate::attach::Files,
) -> Plan {
    let mut args: Vec<OsString> = Vec::new();
    let dir = files.dir.as_ref();
    // Use the final access and folder, including a downgrade from Own or Full capacity.
    // Keep this out of the CLI arguments and leave an empty input empty.
    let scope = if files.automatic_workspace && file_only_edit(kind, access) && !prompt.is_empty() {
        "[Consilium] This turn has Edit access in a temporary folder. Use relative paths inside it \
and read attachments only at their listed paths. Keep Glob and other searches inside this folder. \
Do not run shell commands. If you need an existing project, ask the human to choose + Add project folder on the computer running this AI.\n\n"
    } else {
        ""
    };
    // Chat access may read explicit attachments, but must not gain supplemental file access.
    let extra_dirs = if access == Access::Chat { &[][..] } else { files.extra_dirs.as_slice() };
    let mut push = |a: &str| args.push(a.into());
    let input = match kind {
        Kind::Codex => {
            push("exec");
            push("--ephemeral");
            push("--skip-git-repo-check");
            push("--json");
            match access {
                Access::Chat | Access::Read => {
                    push("-s");
                    push("read-only");
                }
                Access::Edit => {
                    push("-s");
                    push("workspace-write");
                }
                Access::Own => {} // the person's own Codex configuration decides
                Access::Unrestricted => push("--dangerously-bypass-approvals-and-sandbox"),
            }
            push("--color");
            push("never");
            for image in &files.images {
                // The `=` form: `--image` takes several values and would swallow the prompt's "-".
                let mut a = OsString::from("--image=");
                a.push(image);
                args.push(a);
            }
            let mut push = |a: &str| args.push(a.into());
            push("-C");
            args.push(workdir.into());
            args.push("-o".into());
            args.push(reply_file.into());
            args.push("-".into());
            format!("{system}\n\n{prompt}")
        }
        Kind::ClaudeCode => {
            // Stream JSON preserves Claude Code's native tool-use events so the app can show what
            // it is doing. The final `result` event still contains the reply and usage data.
            for a in ["-p", "--output-format", "stream-json", "--verbose", "--no-session-persistence"] {
                push(a);
            }
            match access {
                Access::Chat => {
                    push("--tools");
                    push(if dir.is_some() { "Read" } else { "" });
                    push("--strict-mcp-config");
                }
                Access::Read => {
                    push("--tools");
                    push("Read,Grep,Glob");
                    push("--strict-mcp-config");
                }
                Access::Edit => {
                    push("--tools");
                    push("Read,Grep,Glob,Edit,Write");
                    push("--permission-mode");
                    push("acceptEdits");
                    push("--strict-mcp-config");
                }
                Access::Own => {} // the person's own Claude Code settings and allow-lists decide
                Access::Unrestricted => push("--dangerously-skip-permissions"),
            }
            for d in dir.into_iter().chain(extra_dirs) {
                args.push("--add-dir".into());
                args.push(d.into());
            }
            // System instructions grow with council memory and can exceed Windows' 32 K
            // command-line limit. Keep their system role, but pass only a per-run file path.
            args.push("--append-system-prompt-file".into());
            args.push(reply_file.with_file_name("system-prompt.txt").into_os_string());
            format!("{scope}{prompt}")
        }
        Kind::GeminiCli => {
            push("-p");
            push("");
            push("-o");
            push("json");
            push("--skip-trust");
            match access {
                Access::Chat | Access::Read => {
                    push("--approval-mode");
                    push("plan");
                }
                Access::Edit => {
                    push("--approval-mode");
                    push("auto_edit");
                }
                Access::Own => {} // the Gemini CLI's own approval settings decide
                Access::Unrestricted => {
                    push("--approval-mode");
                    push("yolo");
                }
            }
            for d in dir.into_iter().chain(extra_dirs) {
                args.push("--include-directories".into());
                args.push(d.into());
            }
            format!("{system}\n\n{prompt}")
        }
        Kind::Antigravity => {
            // The conversation goes over stdin as one stream-json message, not as an argument:
            // transcripts can exceed Linux's 128 KB argument and Windows' 32 K command-line limits.
            for a in ["--input-format", "stream-json", "--output-format", "stream-json", "--print-timeout", "0s"] {
                push(a);
            }
            match access {
                Access::Chat | Access::Read => {
                    push("--mode");
                    push("plan");
                }
                Access::Edit => {
                    push("--mode");
                    push("accept-edits");
                }
                Access::Own => {} // Antigravity's own permission settings decide
                // Antigravity's print mode (-p) with --dangerously-skip-permissions denies shell
                // commands and outside-workspace reads ("denied_actions: Bash / ReadFile") on both
                // Windows and macOS. Explicit allow rules (below) run them, so the flag isn't used.
                Access::Unrestricted => {}
            }
            // The allow rules also apply outside the working directory. Only an explicitly
            // configured project gets them. An automatic folder uses plan/accept-edits with
            // Antigravity's normal workspace boundary and the conversation's attachment dirs.
            if let Some(rules) = antigravity_allow_rules(access).filter(|_| !files.automatic_workspace) {
                push("--settings");
                push(&serde_json::json!({ "permissions": { "allow": rules } }).to_string());
            }
            for d in dir.into_iter().chain(extra_dirs) {
                args.push("--add-dir".into());
                args.push(d.into());
            }
            let mut push = |a: &str| args.push(a.into());
            push("-p");
            push("");
            let message = serde_json::json!({
                "event": "user",
                "message": { "content": format!("{system}\n\n{scope}{prompt}") }
            });
            format!("{message}\n")
        }
        Kind::XaiApi | Kind::DeepSeekApi | Kind::CustomApi => String::new(), // not a program; see `apiagent::run`
    };
    Plan { args, input }
}

/// One entry in the council-box model picker (#29).
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ModelChoice {
    pub id: String,
    pub name: String,
}

/// The models an AI's CLI offers, for the picker. Empty means only the CLI's default is known.
pub async fn list_models(agent: &Agent) -> Vec<ModelChoice> {
    if provider_of(agent).is_some() {
        return Vec::new();
    }
    match effective_kind(agent) {
        Kind::Codex => {
            let offered = match find(Kind::Codex) {
                Some(path) => codex_model_choices(&path).await.unwrap_or_default(),
                None => Vec::new(),
            };
            codex_picker_choices(offered)
        }
        Kind::ClaudeCode => claude_model_choices(),
        Kind::Antigravity => match find(Kind::Antigravity) {
            Some(path) => parse_agy_models(&probe(&path, &["models"]).await.unwrap_or_default()),
            None => Vec::new(),
        },
        _ => Vec::new(),
    }
}

fn claude_model_choices() -> Vec<ModelChoice> {
    [("fable", "Fable"), ("opus", "Opus"), ("sonnet", "Sonnet"), ("haiku", "Haiku")]
        .map(|(id, name)| ModelChoice { id: id.into(), name: name.into() })
        .to_vec()
}

fn codex_picker_choices(mut choices: Vec<ModelChoice>) -> Vec<ModelChoice> {
    // Older or unavailable catalogs must not make an explicit model override impossible.
    // This is not an entitlement claim; the installed CLI and signed-in account decide access.
    if !choices.iter().any(|m| m.id == "gpt-6.3-astra") {
        choices.insert(0, ModelChoice {
            id: "gpt-6.3-astra".into(),
            name: "GPT-6.3 Astra (requires access)".into(),
        });
    }
    choices
}

fn append_codex_models(reply: &serde_json::Value, choices: &mut Vec<ModelChoice>) -> Option<()> {
    for row in reply["result"]["data"].as_array()? {
        if row["hidden"].as_bool() == Some(true) { continue; }
        let Some(id) = row["model"].as_str().or_else(|| row["id"].as_str()) else { continue };
        if id.is_empty() || id.starts_with('-') || id.chars().any(char::is_whitespace)
            || choices.iter().any(|m| m.id == id) { continue; }
        let name = row["displayName"].as_str().filter(|s| !s.trim().is_empty()).unwrap_or(id);
        choices.push(ModelChoice { id: id.into(), name: name.into() });
    }
    Some(())
}

/// Read the installed Codex CLI's model catalog without prompting a model or spending usage.
async fn codex_model_choices(path: &Path) -> Option<Vec<ModelChoice>> {
    let _lease = crate::cli_updates::try_shared().ok()?;
    let mut cmd = command(path);
    cmd.args(["app-server"]).stdin(Stdio::piped()).stderr(Stdio::null());
    let mut child = cmd.spawn().ok()?;
    let mut stdin = child.stdin.take()?;
    let mut lines = BufReader::new(child.stdout.take()?).lines();
    let exchange = async {
        stdin.write_all(b"{\"id\":1,\"method\":\"initialize\",\"params\":{\"clientInfo\":{\"name\":\"consilium\",\"version\":\"0.1.0\"}}}\n").await.ok()?;
        loop {
            let line = lines.next_line().await.ok()??;
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
            if v["id"].as_i64() == Some(1) {
                v.get("result")?;
                break;
            }
        }
        stdin.write_all(b"{\"method\":\"initialized\"}\n").await.ok()?;
        let mut choices = Vec::new();
        let mut cursor: Option<String> = None;
        for id in 2..=21 {
            let mut params = serde_json::json!({ "includeHidden": false });
            if let Some(cursor) = &cursor { params["cursor"] = serde_json::json!(cursor); }
            let request = serde_json::json!({ "id": id, "method": "model/list", "params": params });
            stdin.write_all(format!("{request}\n").as_bytes()).await.ok()?;
            let reply = loop {
                let line = lines.next_line().await.ok()??;
                let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
                if v["id"].as_i64() == Some(id) { break v; }
            };
            append_codex_models(&reply, &mut choices)?;
            let next = reply["result"]["nextCursor"].as_str().filter(|s| !s.is_empty()).map(str::to_string);
            if next.is_none() || next == cursor { break; }
            cursor = next;
        }
        Some(choices)
    };
    let result = tokio::time::timeout(PROBE_TIMEOUT, exchange).await.ok().flatten();
    let _ = child.kill().await;
    result
}

/// `agy models` prints a status line, then `id<TAB>name` for every model it serves, including
/// other companies' ones; Gemini's picker keeps only the Gemini models.
pub fn parse_agy_models(out: &str) -> Vec<ModelChoice> {
    out.lines()
        .filter_map(|l| l.split_once('\t'))
        .map(|(id, name)| (id.trim(), name.trim()))
        .filter(|(id, _)| id.starts_with("gemini-"))
        .map(|(id, name)| ModelChoice { id: id.into(), name: if name.is_empty() { id.into() } else { name.into() } })
        .collect()
}
/// Adds the model chosen in the council box (#29) to a turn's arguments: after `exec` for Codex,
/// first for Claude Code, Antigravity and the Gemini CLI. A blank name, or one starting with `-`
/// (which a CLI would read as an option), leaves the plan as it is, as do the API agents.
pub fn with_model(mut plan: Plan, kind: Kind, model: Option<&str>) -> Plan {
    let Some(m) = model.map(str::trim).filter(|m| !m.is_empty() && !m.starts_with('-')) else {
        return plan;
    };
    let at = match kind {
        Kind::Codex => 1,
        Kind::ClaudeCode | Kind::Antigravity | Kind::GeminiCli => 0,
        Kind::XaiApi | Kind::DeepSeekApi | Kind::CustomApi => return plan,
    };
    plan.args.insert(at, "--model".into());
    plan.args.insert(at + 1, m.into());
    plan
}

/// Asks one agent for its next message. `workspace` is the conversation's project folder, used
/// only when the agent's access is above "chat".
pub async fn run(
    agent: &Agent,
    access: Access,
    workspace: Option<&Path>,
    system: &str,
    prompt: &str,
    cancel: &CancellationToken,
) -> Result<String, String> {
    run_with_usage(agent, access, workspace, system, prompt, cancel).await.map(|reply| reply.text)
}

/// The normal council turn path. Unlike `run`, this keeps the provider's token counts so they can
/// be stored beside the reply. `run` remains the lightweight text-only helper for self-checks.
pub async fn run_with_usage(
    agent: &Agent,
    access: Access,
    workspace: Option<&Path>,
    system: &str,
    prompt: &str,
    cancel: &CancellationToken,
) -> Result<AgentReply, String> {
    run_with_files(agent, access, workspace, system, prompt, &crate::attach::Files::default(), cancel).await
}

/// `run_with_usage`, with the conversation's attached files open to the AI (see `plan_with_files`).
pub async fn run_with_files(
    agent: &Agent,
    access: Access,
    workspace: Option<&Path>,
    system: &str,
    prompt: &str,
    files: &crate::attach::Files,
    cancel: &CancellationToken,
) -> Result<AgentReply, String> {
    let window = match provider_of(agent) {
        Some(provider) => crate::apiagent::routed_local_window(agent.id, provider).await,
        None => None,
    };
    run_with_files_observed(agent, access, workspace, system, prompt, files, cancel, None, Vec::new(), None, window).await
}

/// `run_with_files`, reporting provider-native activity as structured output arrives.
#[allow(clippy::too_many_arguments)]
pub async fn run_with_files_observed(
    agent: &Agent,
    access: Access,
    workspace: Option<&Path>,
    system: &str,
    prompt: &str,
    files: &crate::attach::Files,
    cancel: &CancellationToken,
    activity: Option<ActivitySink>,
    elevated_commands: Vec<String>,
    model: Option<&str>,
    local_window: Option<usize>,
) -> Result<AgentReply, String> {
    let _lease = crate::cli_updates::wait_shared(cancel).await?;
    if let Some(provider) = provider_of(agent) {
        // Attached files aren't sent: the API agents see only the conversation text.
        if let Some(sink) = &activity {
            sink(ActivitySignal {
                kind: "thinking".into(),
                label: format!("Waiting for {}", agent.name),
                detail: "API response".into(),
                progress: None,
            });
        }
        let (text, usage, model) =
            crate::apiagent::run(agent.id, agent.name, provider, system, prompt, cancel, RUN_TIMEOUT, local_window).await?;
        return Ok(AgentReply { text, usage, model: Some(model) });
    }
    let kind = effective_kind(agent);
    let path = find(kind).ok_or_else(|| format!("{} isn't installed", agent.name))?;
    run_observed_at(
        &path,
        kind,
        access,
        workspace,
        system,
        prompt,
        files,
        cancel,
        activity,
        elevated_commands,
        model,
    )
    .await
}

/// Set when the installed Claude Code turned out not to know `cli_draft::PARTIAL`; it is asked
/// again after Consilium restarts, as it may have been updated.
static CLAUDE_KNOWS_NO_PIECES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether this run asks Claude Code to send its answer in pieces, for a live draft.
fn asks_for_pieces(kind: Kind) -> bool {
    kind == Kind::ClaudeCode && crate::draft::wanted() && !CLAUDE_KNOWS_NO_PIECES.load(std::sync::atomic::Ordering::Relaxed)
}

#[allow(clippy::too_many_arguments)]
async fn run_observed_at(
    path: &Path,
    kind: Kind,
    access: Access,
    workspace: Option<&Path>,
    system: &str,
    prompt: &str,
    files: &crate::attach::Files,
    cancel: &CancellationToken,
    activity: Option<ActivitySink>,
    elevated_commands: Vec<String>,
    model: Option<&str>,
) -> Result<AgentReply, String> {
    // A provider turn may have caused side effects or consumed a one-use elevation grant before
    // returning an empty reply, denial, or model error. Never launch a second provider process,
    // with one exception: Codex failing to connect before its turn produced any item ran nothing,
    // so one retry after a short pause is side-effect free. Turns carrying elevation grants are
    // never retried, so a grant can't be presented twice.
    let retry_allowed = kind == Kind::Codex && elevated_commands.is_empty();
    let in_pieces = asks_for_pieces(kind);
    let first = run_at_with_usage(
        path, kind, access, workspace, system, prompt, files, cancel, RUN_TIMEOUT,
        activity.clone(), elevated_commands.clone(), model,
    )
    .await;
    match first {
        // The other exception: a Claude Code too old to know the option that asks for pieces
        // stops while reading its options, before it has been given anything to do.
        Err(error) if in_pieces && cli_draft::does_not_know_partial(&error) && !cancel.is_cancelled() => {
            CLAUDE_KNOWS_NO_PIECES.store(true, std::sync::atomic::Ordering::Relaxed);
            run_at_with_usage(
                path, kind, access, workspace, system, prompt, files, cancel, RUN_TIMEOUT,
                activity, elevated_commands, model,
            )
            .await
        }
        Err(error) if retry_allowed && is_codex_pre_turn_connect_error(&error) && !cancel.is_cancelled() => {
            tokio::select! {
                _ = cancel.cancelled() => return Err("stopped".to_string()),
                _ = tokio::time::sleep(CODEX_CONNECT_RETRY_DELAY) => {}
            }
            run_at_with_usage(
                path, kind, access, workspace, system, prompt, files, cancel, RUN_TIMEOUT,
                activity, Vec::new(), model,
            )
            .await
            .map_err(|again| format!("{again} (also failed on one automatic retry)"))
        }
        other => other,
    }
}

const ANTIGRAVITY_TOOL_DENIED: &str = "Antigravity denied a tool call.";
const CLAUDE_TOOL_DENIED: &str = "Claude Code denied a tool call.";
const CLAUDE_EMPTY_REPLY_ERROR: &str = "Claude CLI ended its turn without a reply";
const GEMINI_CLI_EMPTY_REPLY_ERROR: &str = "Gemini CLI ended its turn without a reply";
const ANTIGRAVITY_EMPTY_REPLY_PREFIX: &str = "Antigravity ended its turn without a reply";

/// Starts an Antigravity process for `workspace` at `access` so the first Gemini answer after the
/// app opens skips the startup too (see `take_spare`).
pub async fn prewarm_antigravity(agent: &Agent, access: Access, workspace: &Path, model: Option<&str>) {
    let Ok(_lease) = crate::cli_updates::try_shared() else { return };
    if effective_kind(agent) != Kind::Antigravity || access == Access::Chat || !workspace.is_dir() {
        return;
    }
    let Some(path) = find(Kind::Antigravity) else { return };
    let files = crate::attach::Files::default();
    let plan = with_model(plan_with_files(Kind::Antigravity, access, workspace, &workspace.join("reply.txt"), "", "", &files), Kind::Antigravity, model);
    prepare_spare(&path, workspace, &plan.args);
}

/// Text-only `run_at_with_usage` at a given CLI path and time limit; the tests drive fake CLIs
/// (shell scripts, so Unix only) with it.
#[cfg(all(test, unix))]
#[allow(clippy::too_many_arguments)]
pub async fn run_at(
    path: &Path,
    kind: Kind,
    access: Access,
    workspace: Option<&Path>,
    system: &str,
    prompt: &str,
    cancel: &CancellationToken,
    timeout: Duration,
) -> Result<String, String> {
    run_at_with_usage(
        path,
        kind,
        access,
        workspace,
        system,
        prompt,
        &crate::attach::Files::default(),
        cancel,
        timeout,
        None,
        Vec::new(),
        None,
    )
        .await
        .map(|reply| reply.text)
}

// Only mark a directory we just created. The CLI's "empty" working directory
// stays empty, and an actual project passed to the turn is never marked.
fn create_agent_work_folder(work: &Path) -> std::io::Result<std::fs::OpenOptions> {
    let dir = &mut std::fs::DirBuilder::new();
    let mut files = std::fs::OpenOptions::new();
    files.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        dir.mode(0o700);
        files.mode(0o600);
    }
    dir.create(work)?;
    let mut marker = files.open(work.join(".consilium-temp-owner"))?;
    std::io::Write::write_all(&mut marker, b"io.github.ag3nt47.consilium\n")?;
    std::fs::create_dir(work.join("empty"))?;
    Ok(files)
}

#[allow(clippy::too_many_arguments)]
async fn run_at_with_usage(
    path: &Path,
    kind: Kind,
    access: Access,
    workspace: Option<&Path>,
    system: &str,
    prompt: &str,
    files: &crate::attach::Files,
    cancel: &CancellationToken,
    timeout: Duration,
    activity: Option<ActivitySink>,
    elevated_commands: Vec<String>,
    model: Option<&str>,
) -> Result<AgentReply, String> {
    let work = std::env::temp_dir().join(format!("consilium-{}", uuid::Uuid::new_v4()));
    let empty = work.join("empty");
    let private_files = create_agent_work_folder(&work)
        .map_err(|e| format!("couldn't create a work folder: {e}"))?;
    let (dir, access) = match workspace {
        Some(ws) if access != Access::Chat && ws.is_dir() => (ws.to_path_buf(), access),
        _ => (empty.clone(), Access::Chat),
    };
    let reply_file = work.join("reply.txt");
    let mut plan = with_model(plan_with_files(kind, access, &dir, &reply_file, system, prompt, files), kind, model);
    if asks_for_pieces(kind) {
        let after = plan.args.iter().position(|arg| arg == "--verbose").map_or(0, |at| at + 1);
        plan.args.insert(after, cli_draft::PARTIAL.into());
    }
    crate::provider_session::apply(kind, &mut plan);
    // Antigravity in a real project folder: the next process starts as soon as this one is done
    // (see `take_spare`). A per-chat grant applies only to an admitted turn.
    let warm_args = (kind == Kind::Antigravity && access != Access::Chat && crate::workers::program::current().is_none()
        && !crate::isolation::turns_on() && !crate::auto_run::uses_turn_grant(access)).then(|| plan.args.clone());
    let result = async {
        if kind == Kind::ClaudeCode {
            let mut file = private_files.open(work.join("system-prompt.txt"))
                .map_err(|e| format!("couldn't create Claude's system prompt file: {e}"))?;
            std::io::Write::write_all(&mut file, system.as_bytes())
                .map_err(|e| format!("couldn't write Claude's system prompt file: {e}"))?;
        }
        execute(
            path,
            kind,
            access,
            &dir,
            &reply_file,
            plan,
            cancel,
            timeout,
            activity,
            elevated_commands,
        )
        .await
    }.await;
    let _ = std::fs::remove_dir_all(&work);
    // Only after a run that worked: a sign-in or install problem shouldn't keep spawning spares.
    if let (Some(args), Ok(_)) = (&warm_args, &result) {
        prepare_spare(path, &dir, args);
    }
    result
}

/// Antigravity spends about 3-4 s starting up (signing in, loading tools) before it reads the
/// prompt from stdin, and print mode runs one prompt per process. So after each answer the next
/// process is started straight away with the same arguments and folder, and waits, ready: the
/// next prompt skips the startup. A spare older than `SPARE_MAX_AGE`, or one that has exited, is
/// dropped (killed) and a fresh process started as before. At most `MAX_SPARES` (one per folder
/// and settings combination in use), so idle processes never pile up.
const SPARE_MAX_AGE: Duration = Duration::from_secs(20 * 60);
const MAX_SPARES: usize = 3;

struct Spare {
    key: String,
    child: tokio::process::Child,
    born: std::time::Instant,
    _cli_lease: Option<crate::cli_updates::Lease>,
}

static SPARES: std::sync::Mutex<Vec<Spare>> = std::sync::Mutex::new(Vec::new());

fn spare_key(path: &Path, dir: &Path, args: &[std::ffi::OsString]) -> String {
    let mut k = format!("{}\u{0}{}", path.display(), dir.display());
    for a in args {
        k.push('\u{0}');
        k.push_str(&a.to_string_lossy());
    }
    k
}

/// A ready Antigravity process started with exactly these arguments in `dir`, if there is one.
fn take_spare(path: &Path, dir: &Path, args: &[std::ffi::OsString]) -> Option<tokio::process::Child> {
    let key = spare_key(path, dir, args);
    let mut spares = SPARES.lock().unwrap();
    let i = spares.iter().position(|s| s.key == key)?;
    let mut s = spares.remove(i);
    drop(spares);
    let alive = matches!(s.child.try_wait(), Ok(None));
    (alive && s.born.elapsed() < SPARE_MAX_AGE).then_some(s.child)
}

/// Starts the next Antigravity process for these arguments, to wait for the next prompt.
fn prepare_spare(path: &Path, dir: &Path, args: &[std::ffi::OsString]) {
    if cfg!(test) || std::env::var_os("CONSILIUM_NO_WARM_AGY").is_some() || crate::cli_updates::maintenance_requested() {
        return;
    }
    let Ok(lease) = crate::cli_updates::try_shared() else { return };
    let key = spare_key(path, dir, args);
    let mut cmd = command(path);
    cmd.current_dir(dir).stdin(Stdio::piped()).args(args);
    let Ok(child) = cmd.spawn() else { return };
    let mut spares = SPARES.lock().unwrap();
    spares.retain(|s| s.key != key);
    if spares.len() >= MAX_SPARES {
        spares.remove(0); // oldest; dropping it kills it
    }
    spares.push(Spare { key, child, born: std::time::Instant::now(), _cli_lease: lease });
}

/// Ends every waiting Antigravity process (quitting, or the person changed Gemini's settings).
pub fn drop_spares() {
    SPARES.lock().unwrap().clear();
}

#[allow(clippy::too_many_arguments)]
async fn execute(
    path: &Path,
    kind: Kind,
    access: Access,
    dir: &Path,
    reply_file: &Path,
    plan: Plan,
    cancel: &CancellationToken,
    timeout: Duration,
    activity: Option<ActivitySink>,
    mut elevated_commands: Vec<String>,
) -> Result<AgentReply, String> {
    if kind == Kind::ClaudeCode && plan.input.is_empty() {
        return Err(format!("{} received an empty prompt", tool_name(kind)));
    }
    // Workers have a per-launch identity. They cannot adopt a prewarmed process.
    let worker = crate::workers::program::current();
    let spare = if worker.is_none() && kind == Kind::Antigravity && !crate::isolation::turns_on() && !crate::auto_run::uses_turn_grant(access) {
        take_spare(path, dir, &plan.args)
    } else { None };
    let mut guard = crate::command_guard::Armed::new(kind, access, path, dir, reply_file);
    let mut child = match spare {
        Some(c) => c,
        None => {
            let mut cmd = command(path);
            cmd.current_dir(dir).stdin(Stdio::piped()).args(&plan.args);
            if let Some(guard) = &guard { guard.arm(&mut cmd); }
            let mut cmd = crate::isolation::around_turn(cmd, access, dir).await?;
            crate::auto_run::check_cli_launch(access)?;
            if let Some(lease) = &worker {
                lease.spawn(cmd, cancel).await?
            } else {
                cmd.spawn().map_err(|e| format!("couldn't start {}: {e}", path.display()))?
            }
        }
    };
    let pid = child.id();
    // A worker has its own exact-instance receipt. Never feed its PID to the name-based reaper.
    let _registered = worker.is_none().then(|| crate::reaper::Registered::new(pid));
    let live = crate::live_runs::current();
    if let Some(live) = &live { live.started(pid); }
    let mut watchdog = RunDeadline::new(std::time::Instant::now(), timeout);
    let deadline = tokio::time::sleep(timeout);
    tokio::pin!(deadline);
    let mut stdin = child.stdin.take().expect("stdin is piped");
    let stdout = child.stdout.take().expect("stdout is piped");
    let stderr = child.stderr.take().expect("stderr is piped");
    let input = plan.input.into_bytes();
    // Claude Code 2.1.326 gives a piped launcher only three seconds to produce its first byte.
    // Starting the whole write in a detached runtime task made that first byte vulnerable to
    // scheduler stalls during restart/catch-up. Put a small prefix in the fresh OS pipe here,
    // before spawning readers or entering the event loop; the remainder can still stream in the
    // background so a multi-megabyte council transcript cannot deadlock against provider output.
    const STDIN_KICKSTART: usize = 4 * 1024;
    let prefix_len = if kind == Kind::ClaudeCode {
        input.len().min(STDIN_KICKSTART)
    } else {
        0
    };
    if prefix_len != 0 {
        let prefix_result = {
            let write = stdin.write_all(&input[..prefix_len]);
            tokio::pin!(write);
            tokio::select! {
                biased;
                _ = cancel.cancelled() => Err("stopped".to_string()),
                _ = &mut deadline => Err(watchdog.message(std::time::Instant::now())),
                result = &mut write => result
                    .map_err(|e| format!("couldn't send the prompt to {}: {e}", tool_name(kind))),
            }
        };
        if let Err(why) = prefix_result {
            kill_tree(pid, &mut child).await;
            return Err(why);
        }
    }
    let writer = tokio::spawn(async move {
        let _ = stdin.write_all(&input[prefix_len..]).await;
        let _ = stdin.shutdown().await;
    });
    // Both readers report chunks to the watchdog as soon as they arrive. Structured provider
    // output remains on ordinary pipes (a PTY would corrupt JSON framing), while a surprise
    // interactive prompt is caught before it can leave a turn apparently frozen for 15 minutes.
    let (chunk_tx, mut chunk_rx) = mpsc::unbounded_channel();
    let (out_kept, out_task) = drain(stdout, chunk_tx.clone(), OutputPipe::Stdout);
    let (err_kept, err_task) = drain(stderr, chunk_tx.clone(), OutputPipe::Stderr);
    drop(chunk_tx);
    let mut recent_output = String::new();
    let mut activity_output = String::new();
    // One for each pipe: a read can end inside a letter, and the next one brings the rest of it.
    let (mut stdout_letters, mut stderr_letters) = (utf8_pieces::Decoder::default(), utf8_pieces::Decoder::default());
    let mut watch_output = true;
    let mut activity_tracker = ActivityTracker::default();
    let mut draft_reader = cli_draft::Reader::default();
    let mut last_codex_message = None;

    let mut check_stream = |line: &str,
                            watchdog: &mut RunDeadline,
                            last_codex_message: &mut Option<String>|
     -> Result<bool, String> {
        if kind == Kind::Codex {
            if let Some(message) = completed_codex_message(line) {
                *last_codex_message = Some(message);
            }
        }
        crate::provider_session::heard(kind, line);
        if draft_reader.line(kind, line) {
            // A piece of a message. The finished message follows, and is what the checks below
            // read; until then, writing it is progress.
            watchdog.progress(std::time::Instant::now(), "Writing");
            return Ok(false);
        }
        // Read access only reads files; plan mode isn't documented to block shell tools, so stop here.
        if access == Access::Read && kind == Kind::Antigravity && streamed_command(kind, line).is_some() {
            return Err("Consilium stopped a command because Antigravity has read-only access.".into());
        }
        if let Some(live) = &live { live.provider_line(kind, line, streamed_command(kind, line).as_deref()); }
        if matches!(access, Access::Own | Access::Unrestricted) {
            if let Some(raw_command) = streamed_command(kind, line) {
                let normalized = normalize_codex_command(kind, &raw_command);
                let command = &normalized.command;
                if elevated_command(command) {
                    if let Some(index) = elevated_commands
                        .iter()
                        .position(|grant| elevation_grant_matches(&normalized, grant))
                    {
                        // Each grant is consumed before execution and exists only for this turn.
                        elevated_commands.remove(index);
                    } else {
                        if crate::redact::scrub(&raw_command) != raw_command
                            || crate::redact::scrub(command) != *command
                        {
                            return Err(
                                "administrator approval refused: the command contains a credential-like value. Remove the secret and ask again; never place credentials in commands or REQUESTs."
                                    .into(),
                            );
                        }
                        let encoded =
                            serde_json::to_string(command).unwrap_or_else(|_| "\"\"".into());
                        return Err(format!(
                            "administrator approval required for {}.\nREQUEST: Approve one elevated command on {} for the stated task, using the normal visible OS authentication prompt? ELEVATED_COMMAND_JSON: {}",
                            tool_name(kind),
                            std::env::consts::OS,
                            encoded,
                        ));
                    }
                }
                if !elevated_command(command) && crate::toolbox::install_command_in(command, dir) {
                    if let Some(index) = elevated_commands
                        .iter()
                        .position(|grant| install_grant_matches(&normalized, grant))
                    {
                        // Consumed before execution, like an elevation grant.
                        elevated_commands.remove(index);
                    } else {
                        if crate::redact::scrub(&raw_command) != raw_command
                            || crate::redact::scrub(command) != *command
                        {
                            return Err(
                                "install approval refused: the command contains a credential-like value. Remove the secret and ask again."
                                    .into(),
                            );
                        }
                        let encoded =
                            serde_json::to_string(command).unwrap_or_else(|_| "\"\"".into());
                        return Err(format!(
                            "install approval required: {} tried to install software onto this computer.\nREQUEST: Install this for the stated task? INSTALL_COMMAND_JSON: {}",
                            tool_name(kind),
                            encoded,
                        ));
                    }
                }
                let part = match guard.as_mut() { Some(guard) => guard.watch(command), None => destructive_part(command) };
                if let Some(part) = part {
                    return Err(format!(
                        "safety stop: blocked a high-risk command from {}: {}\nTriggered by: {}\nREQUEST: Review the command and run it yourself only if its destructive effect is intended.",
                        tool_name(kind),
                        safe_activity_detail(&raw_command),
                        safe_activity_detail(&part),
                    ));
                }
            }
        }
        if let Some(signal) = activity_tracker.observe_line(kind, line) {
            watchdog.progress(std::time::Instant::now(), &safe_activity_detail(&signal.label));
            if let Some(sink) = &activity {
                sink(signal);
            }
        }
        Ok(kind == Kind::ClaudeCode
            && serde_json::from_str::<serde_json::Value>(line)
                .is_ok_and(|event| event["type"] == "result"))
    };

    let mut process_chunk = |pipe: OutputPipe,
                             chunk: &[u8],
                             watchdog: &mut RunDeadline,
                             last_codex_message: &mut Option<String>|
     -> Result<bool, String> {
        let mut completed = false;
        let text = match pipe {
            OutputPipe::Stdout => stdout_letters.decode(chunk),
            OutputPipe::Stderr => stderr_letters.decode(chunk),
        };
        recent_output.push_str(&text);
        keep_tail(&mut recent_output, 8_192);
        // Parse progress even without a UI sink (terminal turns and tests). Arbitrary stderr,
        // keepalives and provider retry notices must not extend the inactivity deadline.
        if pipe == OutputPipe::Stdout {
            // Keep complete stdout records: a single tool result can exceed 32 KiB. Stderr
            // diagnostics must not split JSON records or supply apparent provider progress.
            // What waits here holds no line end, so only what is new is searched.
            let mut from = activity_output.len();
            activity_output.push_str(&text);
            while let Some(at) = activity_output[from..].find('\n') {
                let end = from + at;
                let line = activity_output[..end].trim_end_matches('\r').to_string();
                activity_output.drain(..=end);
                from = 0;
                completed |= check_stream(&line, watchdog, last_codex_message)?;
            }
        }
        if let Some(line) = interactive_prompt(&recent_output) {
            return Err(format!(
                "{} is waiting for interactive input: {line}\nREQUEST: Open {} in a terminal, complete the prompt, then press Retry in Consilium.",
                tool_name(kind),
                path.display(),
            ));
        }
        Ok(completed)
    };

    let outcome = 'watch: loop {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => break Err(("stopped".to_string(), false)),
            _ = &mut deadline => break Err((watchdog.message(std::time::Instant::now()), true)),
            chunk = chunk_rx.recv(), if watch_output => {
                let Some((pipe, chunk)) = chunk else {
                    watch_output = false;
                    continue;
                };
                let completed = match process_chunk(
                    pipe,
                    &chunk,
                    &mut watchdog,
                    &mut last_codex_message,
                ) {
                    Ok(completed) => completed,
                    Err(why) => break 'watch Err((why, false)),
                };
                if completed {
                    // Claude's result record is terminal and contains the complete reply and usage.
                    // Give the CLI a moment for ordinary shutdown, then preserve that completed
                    // result even if the provider process hangs while exiting.
                    let status = tokio::select! {
                        _ = cancel.cancelled() => break 'watch Err(("stopped".to_string(), false)),
                        status = child.wait() => Some(status),
                        _ = tokio::time::sleep(CLAUDE_RESULT_EXIT_GRACE) => None,
                    };
                    if status.is_none() {
                        kill_tree(pid, &mut child).await;
                    }
                    break 'watch Ok(status);
                }
                let now = std::time::Instant::now();
                let remaining = watchdog.remaining(now);
                // A busy pipe must not keep resetting an expired timer ahead of its next tick.
                if remaining.is_zero() {
                    break 'watch Err((watchdog.message(now), true));
                }
                deadline.as_mut().reset(tokio::time::Instant::now() + remaining);
            }
            status = child.wait() => break Ok(Some(status)),
        }
    };
    let status = match outcome {
        Ok(Some(status)) => Some(status.map_err(|e| e.to_string())?),
        Ok(None) => None,
        Err((why, timed_out)) => {
            kill_tree(pid, &mut child).await;
            writer.abort();
            out_task.abort();
            err_task.abort();
            if timed_out {
                if let Some(message) = last_codex_message.as_deref() {
                    return Ok(AgentReply {
                        text: unfinished_codex_reply(message, &why),
                        usage: None,
                        model: None,
                    });
                }
            }
            return Err(why);
        }
    };
    writer.abort();
    // A program the AI started in the background (a dev server, a watcher) can keep the output
    // pipes open after the CLI itself has exited. Waiting for them to close would hang the turn,
    // and Stop with it, so whatever has arrived shortly after the exit is the output.
    let pipes_closed = async {
        let _ = out_task.await;
        let _ = err_task.await;
    };
    tokio::select! {
        _ = pipes_closed => {}
        _ = tokio::time::sleep(PIPE_GRACE) => {}
        _ = cancel.cancelled() => return Err("stopped".to_string()),
    }
    while let Ok((pipe, chunk)) = chunk_rx.try_recv() {
        if let Err(why) = process_chunk(
            pipe,
            &chunk,
            &mut watchdog,
            &mut last_codex_message,
        ) {
            kill_tree(pid, &mut child).await;
            return Err(why);
        }
    }
    if !activity_output.trim().is_empty() {
        let line = activity_output.trim().to_string();
        activity_output.clear();
        if let Err(why) = check_stream(&line, &mut watchdog, &mut last_codex_message) {
            kill_tree(pid, &mut child).await;
            return Err(why);
        }
    }
    drop(chunk_rx);
    let stdout = String::from_utf8_lossy(&out_kept.take()).to_string();
    // A command Consilium itself refused before it ran is no reason to throw the answer away.
    let stdout = guard.as_ref().map_or_else(|| stdout.clone(), |guard| guard.without_own_refusals(&stdout));
    let stderr = String::from_utf8_lossy(&err_kept.take()).to_string();

    let succeeded = status.as_ref().is_some_and(std::process::ExitStatus::success);
    let usage = token_usage_from_output(kind, &stdout);
    let model = reply_model(kind, &stdout);
    let reply = match kind {
        Kind::Codex => std::fs::read_to_string(reply_file).unwrap_or_default(),
        Kind::ClaudeCode => claude_reply_with_guard(&stdout, &stderr, succeeded, access, guard.as_ref())?,
        Kind::GeminiCli => match serde_json::from_str::<serde_json::Value>(stdout.trim()) {
            Ok(v) => {
                if let Some(msg) = v["error"]["message"].as_str() {
                    return Err(tail(msg));
                }
                let text = v["response"].as_str().unwrap_or_default().to_string();
                if text.trim().is_empty() && succeeded {
                    return Err(GEMINI_CLI_EMPTY_REPLY_ERROR.to_string());
                }
                text
            }
            Err(_) => String::new(),
        },
        Kind::Antigravity => antigravity_reply(&stdout, succeeded)?,
        Kind::XaiApi | Kind::DeepSeekApi | Kind::CustomApi => String::new(),
    };
    if matches!(kind, Kind::ClaudeCode) && claude_result(&stdout).is_none() {
        // The stream ended without a result line. Pass on the provider's own error if it sent one,
        // word for word, so a usage limit is still recognised; otherwise say so in a line, never
        // the raw stream (its first line alone lists every tool and runs to kilobytes).
        if let Some(e) = claude_stream_error(&stdout) {
            return Err(claude_failure(e));
        }
        let code = status
            .as_ref()
            .and_then(std::process::ExitStatus::code)
            .map_or_else(|| "killed".to_string(), |c| format!("exit {c}"));
        let err = stderr.trim();
        let why = if err.is_empty() { String::new() } else { format!(": {}", clip_middle(err, ERROR_TAIL_CHARS)) };
        return Err(format!("Claude CLI ended before reporting a final result ({code}){why}"));
    }
    if matches!(kind, Kind::Codex) {
        if let Some(note) = codex_quiet_turn(
            status.as_ref().is_some_and(std::process::ExitStatus::success),
            &reply,
            &stdout,
            &stderr,
            &exit_label(status.as_ref()),
        )? {
            return Ok(AgentReply {
                text: note,
                usage,
                model,
            });
        }
    }
    if status.as_ref().is_some_and(|status| !status.success()) || reply.trim().is_empty() {
        // Antigravity's stdout is its raw event stream and can contain private model reasoning.
        // A non-zero exit must never turn that stream into a user-visible error merely because
        // the CLI omitted stderr.
        let detail = if stderr.trim().is_empty() {
            if kind == Kind::Antigravity {
                "Antigravity exited without an error message"
            } else {
                &stdout
            }
        } else {
            &stderr
        };
        return Err(format!("{}: {}", exit_label(status.as_ref()), tail(detail)));
    }
    Ok(AgentReply {
        text: reply.trim().to_string(),
        usage,
        model,
    })
}

/// The model that wrote a reply, when the CLI's output says: Claude Code's JSON result lists the
/// models a turn used (the main one did most of the writing).
fn reply_model(kind: Kind, stdout: &str) -> Option<String> {
    if kind != Kind::ClaudeCode {
        return None;
    }
    let v = claude_result(stdout)?;
    let models = v["modelUsage"].as_object()?;
    models
        .iter()
        .max_by_key(|(_, u)| u["outputTokens"].as_u64().unwrap_or(0))
        .map(|(id, _)| id.clone())
}

/// Claude Code returns one JSON object in legacy JSON mode and a line-delimited `result` object in
/// stream mode. Accept both so older installations and recorded test fixtures remain readable.
fn claude_result(stdout: &str) -> Option<serde_json::Value> {
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(stdout.trim()) {
        if v["type"] == "result" || v.get("result").is_some() {
            return Some(v);
        }
    }
    stdout
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .rfind(|v| v["type"] == "result")
}

/// Most of a stderr tail quoted in an error, in characters.
const ERROR_TAIL_CHARS: usize = 400;

/// The last `n` characters of `s` (never splitting a character).
fn last_chars(s: &str, n: usize) -> String {
    let skip = s.chars().count().saturating_sub(n);
    s.chars().skip(skip).collect()
}

/// `s` cut to at most about `n` characters by dropping its middle, so both the error kind at the
/// start ("rate_limit: ") and a reset time at the end ("|<secs>") still reach `bench::usage_limit`.
fn clip_middle(s: &str, n: usize) -> String {
    let count = s.chars().count();
    if count <= n {
        return s.to_string();
    }
    let head = n / 4;
    let head_text: String = s.chars().take(head).collect();
    format!("{head_text} … {}", last_chars(s, n - head))
}

/// A prefix set only after classifying a structured Codex failure.
const CODEX_POLICY_BLOCK: &str = "Codex policy block: ";

pub(crate) fn is_codex_policy_block(error: &str) -> bool {
    error.starts_with(CODEX_POLICY_BLOCK)
}

const CLAUDE_POLICY_BLOCK: &str = "Claude declined this request under its cyber safety policy.";

pub(crate) fn is_provider_policy_block(agent: &str, error: &str) -> bool {
    is_codex_policy_block(error) || (agent == "claude" && error.starts_with(CLAUDE_POLICY_BLOCK))
}

/// Classify only a provider error with the complete diagnostic shape. A quoted
/// category in a successful reply or in a tool failure is not a policy decision.
fn claude_failure(error: String) -> String {
    let mut lines = error.lines().map(str::trim).filter(|line| !line.is_empty());
    let valid = |line: Option<&str>, prefix: &str| {
        line.and_then(|s| s.strip_prefix(prefix)).is_some_and(|id| {
            (8..=128).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        })
    };
    if matches!(lines.next(), Some("Details: `[cyber]`" | "Details: [cyber]"))
        && valid(lines.next(), "Request ID: req_")
        && valid(lines.next(), "Message ID: msg_")
        && lines.next().is_none()
    {
        return format!("{CLAUDE_POLICY_BLOCK} Consilium will not retry it or assign a replacement.\n{}", error.trim());
    }
    error
}

/// A message is safe to preserve from a timed-out Codex turn only after Codex marks the whole
/// item complete. Token deltas and started/updated items may end midway through a sentence or a
/// command and are deliberately ignored.
fn completed_codex_message(line: &str) -> Option<String> {
    let event = serde_json::from_str::<serde_json::Value>(line).ok()?;
    if event["type"] != "item.completed" || event["item"]["type"] != "agent_message" {
        return None;
    }
    let text = event["item"]["text"].as_str()?.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// Show the last completed commentary when Codex reaches its runtime deadline without treating
/// the interrupted turn as a finished answer. Quoting every line makes fences and council
/// directives inert: this text is evidence for the person, not executable model output.
fn unfinished_codex_reply(message: &str, reason: &str) -> String {
    let quoted = message
        .lines()
        .map(|line| format!("> {line}"))
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "[Unfinished Codex message preserved after the turn timed out: {reason}. Its quoted commands and directives were not run.]\n\n{quoted}"
    )
}

fn codex_empty_reply(stdout: &str) -> String {
    let last_step = stdout
        .lines()
        .rev()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|v| matches!(v["type"].as_str(), Some("item.started" | "item.completed")))
        .find_map(|v| codex_activity(&v).map(|a| a.label).filter(|l| !l.is_empty()))
        .unwrap_or_else(|| "unknown".to_string());
    format!("[Codex ended its turn without a reply; last step: {last_step}]")
}

fn codex_quiet_turn(
    success: bool,
    reply: &str,
    stdout: &str,
    stderr: &str,
    exit: &str,
) -> Result<Option<String>, String> {
    if let Some(error) = codex_run_error(success, reply, stdout, stderr, exit) {
        return Err(error);
    }
    if success && reply.trim().is_empty() {
        return Ok(Some(codex_empty_reply(stdout)));
    }
    Ok(None)
}

/// Read only provider error records, never assistant text or tool output.
fn codex_run_error(success: bool, reply: &str, stdout: &str, stderr: &str, exit: &str) -> Option<String> {
    let mut terminal = None;
    let mut latest_error = None;
    let mut completed = false;
    for event in stdout.lines().filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok()) {
        match event["type"].as_str() {
            Some("turn.started") => {
                terminal = None;
                latest_error = None;
                completed = false;
            }
            Some("turn.completed") => {
                terminal = None;
                latest_error = None;
                completed = true;
            }
            Some("turn.failed") => {
                completed = false;
                terminal = Some(event);
            }
            Some("error") => latest_error = Some(event),
            _ => {}
        }
    }
    if terminal.is_none() && success && (!reply.trim().is_empty() || (completed && latest_error.is_none())) {
        return None;
    }
    let detail = stderr.trim();
    let suffix = if detail.is_empty() { String::new() } else {
        format!(": {}", clip_middle(detail, ERROR_TAIL_CHARS))
    };
    let event_text: String = terminal.iter().chain(latest_error.iter()).map(|e| e.to_string()).collect();
    if codex_never_started_turn(stdout)
        && (is_transient_transport_error(detail) || is_transient_transport_error(&event_text))
    {
        // Nothing ran: the CLI failed to reach the provider before any turn item. The caller may
        // retry this once (see `run_observed_at`); the prefix is how it recognises the case.
        let suffix = if suffix.is_empty() { format!(": {}", clip_middle(event_text.trim(), ERROR_TAIL_CHARS)) } else { suffix };
        return Some(format!("{CODEX_PRE_TURN_CONNECT_ERROR} ({exit}){suffix}"));
    }
    // A terminal failure outranks subsequent reconnect notices.
    for event in terminal.into_iter().chain(latest_error) {
        let error = event.get("error").filter(|value| !value.is_null()).unwrap_or(&event);
        let message = [error["message"].as_str(), error.as_str(), event["message"].as_str()]
            .into_iter().flatten().map(str::trim).find(|text| !text.is_empty());
        if let Some(message) = message {
            let mut tags = Vec::new();
            for tag in [error["code"].as_str(), event["code"].as_str(), error["type"].as_str()]
                .into_iter().flatten().filter(|tag| !tag.is_empty() && *tag != "error")
            {
                if !tags.contains(&tag) {
                    tags.push(tag);
                }
            }
            let quota = tags.iter().any(|tag| matches!(*tag,
                "rate_limit_error" | "rate_limit_exceeded" | "insufficient_quota" | "usage_limit_reached"
            ));
            let policy = !quota && (tags.iter().any(|tag| matches!(*tag,
                "content_policy_violation" | "content_filter" | "safety_violation"
            )) || message.starts_with("This content was flagged for possible cybersecurity risk."));
            let detail = if tags.is_empty() {
                message.to_string()
            } else {
                format!("{}: {message}", tags.join(", "))
            };
            let prefix = if policy { CODEX_POLICY_BLOCK } else { "" };
            return Some(format!("{prefix}{}", clip_middle(&detail, ERROR_TAIL_CHARS)));
        }
    }
    Some(format!("Codex CLI ended without a successful final result ({exit}){suffix}"))
}

/// How a provider process ended, for error messages: `exit N`, or the signal that killed it
/// (a signalled process has no exit code; reporting that as `exit -1` hid the reason).
fn exit_label(status: Option<&std::process::ExitStatus>) -> String {
    let Some(status) = status else { return "killed".to_string() };
    if let Some(code) = status.code() {
        return format!("exit {code}");
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            let name = match signal {
                1 => " (SIGHUP)",
                2 => " (SIGINT)",
                6 => " (SIGABRT)",
                9 => " (SIGKILL)",
                11 => " (SIGSEGV)",
                13 => " (SIGPIPE)",
                15 => " (SIGTERM)",
                _ => "",
            };
            return format!("killed by signal {signal}{name}");
        }
    }
    "killed".to_string()
}

/// Prefix of the error for a Codex run that failed to connect before its turn did anything.
const CODEX_PRE_TURN_CONNECT_ERROR: &str = "Codex couldn't connect to OpenAI before its turn started";

/// Pause before the single retry of a pre-turn connection failure.
const CODEX_CONNECT_RETRY_DELAY: Duration =
    if cfg!(test) { Duration::from_millis(10) } else { Duration::from_secs(3) };

/// True when Codex's event stream shows no turn item at all: no command, file change, tool call,
/// message or reasoning started, so the run had no side effects. (`thread.started`, `turn.started`,
/// `turn.failed` and `error` records may still be present: Codex emits them around the connection.)
fn codex_never_started_turn(stdout: &str) -> bool {
    !stdout
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .any(|event| event["type"].as_str().is_some_and(|kind| kind.starts_with("item.") || kind == "turn.completed"))
}

/// Connection-level failures (TLS, DNS, refused/reset sockets) as Codex logs them on stderr.
fn is_transient_transport_error(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    [
        "failed to connect to responses websocket",
        "stage=tls",
        "tls handshake",
        "error sending request",
        "connection reset",
        "connection refused",
        "dns error",
        "failed to lookup address",
        // Codex's ChatGPT-workspace lookup runs before the turn; a slow network right after a
        // restart times it out ("workspace routing discovery timed out").
        "workspace routing discovery timed out",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn is_codex_pre_turn_connect_error(error: &str) -> bool {
    error.starts_with(CODEX_PRE_TURN_CONNECT_ERROR)
}

/// The newest error Claude Code's stream reported (an `error` line, or an assistant message
/// flagged with `error`, as a usage limit is), as its text.
fn claude_stream_error(stdout: &str) -> Option<String> {
    stdout.lines().filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok()).rev().find_map(|v| {
        let err = &v["error"];
        if v["type"] != "error" && (err.is_null() || err == false) {
            return None;
        }
        let text: String = v["message"]["content"]
            .as_array()
            .map(|parts| parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join(" "))
            .unwrap_or_default();
        let msg = [err["message"].as_str(), v["message"].as_str(), Some(text.as_str()), err.as_str()]
            .into_iter()
            .flatten()
            .map(str::trim)
            .find(|m| !m.is_empty())?
            .to_string();
        // Keep the error kind beside the text (e.g. "rate_limit") so the usage check sees it too.
        let kind = err.as_str().or(err["type"].as_str()).filter(|k| !msg.contains(k));
        Some(clip_middle(&kind.map_or(msg.clone(), |k| format!("{k}: {msg}")), ERROR_TAIL_CHARS))
    })
}

fn json_u64(value: &serde_json::Value, key: &str) -> u64 {
    value[key]
        .as_u64()
        .or_else(|| value[key].as_i64().and_then(|n| u64::try_from(n).ok()))
        .unwrap_or(0)
}

fn token_usage_from_output(kind: Kind, stdout: &str) -> Option<TokenUsage> {
    match kind {
        Kind::Codex => stdout
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .find_map(|v| {
                (v["type"] == "turn.completed").then(|| {
                    let usage = &v["usage"];
                    let input_tokens = json_u64(usage, "input_tokens");
                    let output_tokens = json_u64(usage, "output_tokens");
                    let parsed = TokenUsage {
                        input_tokens,
                        output_tokens,
                        cache_read_tokens: json_u64(usage, "cached_input_tokens"),
                        total_tokens: json_u64(usage, "total_tokens")
                            .max(input_tokens.saturating_add(output_tokens)),
                        ..TokenUsage::default()
                    };
                    (parsed.total_tokens > 0).then_some(parsed)
                })?
            }),
        Kind::ClaudeCode => {
            let v = claude_result(stdout)?;
            let usage = &v["usage"];
            let input_tokens = json_u64(usage, "input_tokens");
            let output_tokens = json_u64(usage, "output_tokens");
            let cache_read_tokens = json_u64(usage, "cache_read_input_tokens");
            let cache_creation_tokens = json_u64(usage, "cache_creation_input_tokens");
            let reported = json_u64(usage, "total_tokens");
            let calculated = input_tokens
                .saturating_add(output_tokens)
                .saturating_add(cache_read_tokens)
                .saturating_add(cache_creation_tokens);
            (reported > 0 || calculated > 0).then_some(TokenUsage {
                input_tokens,
                output_tokens,
                cache_read_tokens,
                cache_creation_tokens,
                total_tokens: reported.max(calculated),
                ..TokenUsage::default()
            })
        }
        Kind::Antigravity => stdout
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .find_map(|v| {
                if v["event"] != "result" {
                    return None;
                }
                let usage = if v["result"]["usage"].is_object() {
                    &v["result"]["usage"]
                } else {
                    &v["usage"]
                };
                let input_tokens = json_u64(usage, "input_tokens");
                let output_tokens = json_u64(usage, "output_tokens");
                let thinking_tokens = json_u64(usage, "thinking_tokens");
                let cache_read_tokens = json_u64(usage, "cache_read_tokens");
                let reported = json_u64(usage, "total_tokens");
                let calculated = input_tokens
                    .saturating_add(output_tokens)
                    .saturating_add(thinking_tokens);
                (reported > 0 || calculated > 0).then_some(TokenUsage {
                    input_tokens,
                    output_tokens,
                    thinking_tokens,
                    cache_read_tokens,
                    total_tokens: reported.max(calculated),
                    ..TokenUsage::default()
                })
            }),
        // The fallback Gemini CLI's JSON token statistics have changed between releases. Do not
        // guess at fields: record them only after a stable machine-readable schema is documented.
        Kind::GeminiCli | Kind::XaiApi | Kind::DeepSeekApi | Kind::CustomApi => None,
    }
}

/// How long to keep reading output after the CLI exits (see `execute`).
const PIPE_GRACE: Duration = Duration::from_secs(3);
/// A completed Claude stream should be followed by process exit. Do not discard its final answer
/// when the provider CLI instead hangs during shutdown.
const CLAUDE_RESULT_EXIT_GRACE: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, PartialEq, Eq)]
enum OutputPipe {
    Stdout,
    Stderr,
}

/// What a pipe has brought so far. Nothing more is kept once it is taken, or dropped with the turn.
struct PipeKept(Arc<std::sync::Mutex<Option<Vec<u8>>>>);

impl PipeKept {
    fn take(&self) -> Vec<u8> {
        self.0.lock().unwrap().take().unwrap_or_default()
    }
}

impl Drop for PipeKept {
    fn drop(&mut self) {
        self.take();
    }
}

/// Reads a pipe in the background, so what has arrived can be used even if the pipe never closes.
/// A program the AI left running can hold it open for days: it is read on, because a full or
/// closed pipe would end that program, but after the turn what it prints is dropped.
fn drain<R: tokio::io::AsyncRead + Unpin + Send + 'static>(
    mut r: R,
    chunks: mpsc::UnboundedSender<(OutputPipe, Vec<u8>)>,
    pipe: OutputPipe,
) -> (PipeKept, tokio::task::JoinHandle<()>) {
    let kept = Arc::new(std::sync::Mutex::new(Some(Vec::new())));
    let shared = kept.clone();
    let task = tokio::spawn(async move {
        let mut chunk = [0u8; 8192];
        loop {
            match r.read(&mut chunk).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if let Some(kept) = shared.lock().unwrap().as_mut() {
                        kept.extend_from_slice(&chunk[..n]);
                        let _ = chunks.send((pipe, chunk[..n].to_vec()));
                    }
                }
            }
        }
    });
    (PipeKept(kept), task)
}

fn tool_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Codex => "Codex CLI",
        Kind::ClaudeCode => "Claude Code CLI",
        Kind::GeminiCli => "Gemini CLI",
        Kind::Antigravity => "Antigravity CLI",
        Kind::XaiApi => "xAI API",
        Kind::DeepSeekApi => "DeepSeek API",
        Kind::CustomApi => "API",
    }
}

/// Turns one complete structured-output line into a compact, safe activity description. Provider
/// schemas evolve, so unknown events are ignored rather than guessed at. Reasoning text and model
/// prose are never copied into activity details.
/// The access an AI actually runs with. Gemini gets read-only file tools at every level once the
/// conversation has a project folder: at Chat it reads that folder in plan mode (no shell, no edits),
/// so its `read_file` finds the project instead of an empty folder.
pub fn effective_access(agent_id: &str, access: Access, has_workspace: bool) -> Access {
    if agent_id == "gemini" && has_workspace && access == Access::Chat {
        Access::Read
    } else {
        access
    }
}

/// What the system prompt should claim. HTTP/API agents have no native file or shell tools even
/// when their command boxes are allowed to mutate the project, so describing Full-capacity CLI
/// tools to them is both contradictory and a large recurring prompt cost.
pub fn prompt_access(kind: Kind, access: Access) -> Access {
    if is_api(kind) { Access::Chat } else { access }
}

#[cfg(test)]
fn activity_from_line(kind: Kind, line: &str) -> Option<ActivitySignal> {
    let v: serde_json::Value = serde_json::from_str(line.trim()).ok()?;
    activity_from_value(kind, &v)
}

fn activity_from_value(kind: Kind, v: &serde_json::Value) -> Option<ActivitySignal> {
    match kind {
        Kind::Codex => codex_activity(v),
        Kind::ClaudeCode => claude_activity(v),
        Kind::Antigravity => antigravity_activity(v),
        Kind::GeminiCli | Kind::XaiApi | Kind::DeepSeekApi | Kind::CustomApi => None,
    }
}

/// Extracts a command at the provider's pre-execution activity boundary. This is intentionally
/// separate from the display telemetry: the guard examines the complete command before redaction
/// and truncation, while the UI continues to receive only a short scrubbed description.
fn streamed_command(kind: Kind, line: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(line.trim()).ok()?;
    match kind {
        Kind::Codex if v["type"] == "item.started" && v["item"]["type"] == "command_execution" => {
            v["item"]["command"].as_str().map(str::to_string)
        }
        Kind::ClaudeCode if v["type"] == "assistant" => v["message"]["content"]
            .as_array()?
            .iter()
            .find(|block| {
                block["type"] == "tool_use"
                    && block["name"].as_str().is_some_and(|n| {
                        matches!(
                            n.to_ascii_lowercase().as_str(),
                            "bash" | "powershell" | "pwsh" | "cmd" | "terminal" | "run_command" | "exec"
                        )
                    })
            })
            .and_then(|block| {
                block["input"]["command"]
                    .as_str()
                    .or_else(|| block["input"]["cmd"].as_str())
            })
            .map(str::to_string),
        Kind::Antigravity if v["event"] == "step_update" => {
            let step = &v["step_update"];
            // Antigravity 1.6.4 repeats the complete command in its DONE update. Only ACTIVE is
            // pre-execution; checking DONE would consume a one-use grant twice after the command
            // already ran. Older stream events had no state and remain supported below.
            if step["state"].as_str().is_some_and(|state| state != "ACTIVE") {
                return None;
            }
            let tool = step["tool_name"]
                .as_str()
                .or_else(|| step["display_name"].as_str())
                .or_else(|| step["tool"]["name"].as_str())?
                .to_ascii_lowercase();
            (tool.contains("command") || tool.contains("terminal"))
                .then(|| antigravity_command(step).map(str::to_string))
                .flatten()
        }
        _ => None,
    }
}

/// Antigravity 1.6.4 puts the command in `tool_info.parameters.CommandLine`, while older
/// stream fixtures used a top-level `command` field on the step. Both are pre-execution events.
fn antigravity_command(step: &serde_json::Value) -> Option<&str> {
    step["tool_info"]["parameters"]["CommandLine"]
        .as_str()
        .or_else(|| step["command"].as_str())
}

/// Whether a command crosses the OS administrator/root boundary. Full capacity deliberately does
/// not imply elevation: a matching, one-turn grant from an exact REQUEST is required separately.
pub(crate) fn elevated_command(command: &str) -> bool {
    elevated_command_at(command, 0)
}

fn elevated_command_at(command: &str, depth: usize) -> bool {
    if depth > APPROVAL_MAX_DEPTH { return true; }
    let command = without_inert_heredocs(command);
    let Some(parts) = approval_segments(&command) else { return true };
    parts.into_iter().any(|part| elevated_segment(part, depth))
}

fn elevated_segment(segment: &str, depth: usize) -> bool {
    let plain: Vec<String> = segment
        .split_whitespace()
        .map(|word| {
            word.trim_matches(|ch: char| matches!(ch, '\'' | '"' | ',' | '(' | ')'))
                .to_ascii_lowercase()
        })
        .collect();
    // Conservative: either tokenization finding elevation counts, so a quoted executable path
    // with spaces cannot hide the wrapper and plain splitting cannot hide a quoted payload.
    let quoted = crate::toolbox::quoted_words(segment);
    if plain == quoted {
        return elevated_words(plain, depth);
    }
    elevated_words(plain, depth) || elevated_words(quoted, depth)
}

fn elevated_words(words: Vec<String>, depth: usize) -> bool {
    if words.is_empty() {
        return false;
    }
    let program = words[0].rsplit(['/', '\\']).next().unwrap_or(&words[0]);
    let args = &words[1..];
    if matches!(program, "sudo" | "sudoedit" | "doas" | "pkexec" | "runas" | "runas.exe" | "gsudo" | "gsudo.exe") {
        return true;
    }
    let run_as_verb = words.windows(2).any(|pair| pair[0] == "-verb" && pair[1] == "runas");
    if program == "start-process" && run_as_verb {
        return true;
    }
    if matches!(program, "powershell" | "powershell.exe" | "pwsh" | "pwsh.exe") {
        let joined = args.join(" ");
        if joined.contains("start-process") && run_as_verb {
            return true;
        }
        return args
            .iter()
            .position(|arg| crate::toolbox::powershell_command_flag(arg))
            .is_some_and(|index| elevated_command_at(&args[index + 1..].join(" "), depth + 1));
    }
    if matches!(program, "osascript" | "osascript.exe") {
        return args.join(" ").contains("with administrator privileges");
    }
    if matches!(program, "sh" | "bash" | "zsh") {
        return args
            .iter()
            .position(|arg| is_posix_dash_c_flag(arg))
            .is_some_and(|index| elevated_command_at(&args[index + 1..].join(" "), depth + 1));
    }
    if matches!(program, "cmd" | "cmd.exe") {
        return args
            .iter()
            .position(|arg| arg == "/c")
            .is_some_and(|index| elevated_command_at(&args[index + 1..].join(" "), depth + 1));
    }
    program == "eval" && elevated_command_at(&args.join(" "), depth + 1)
}

fn is_posix_dash_c_flag(arg: &str) -> bool {
    arg.starts_with('-')
        && !arg.starts_with("--")
        && arg.len() >= 2
        && arg[1..].bytes().all(|b| b.is_ascii_alphabetic())
        && arg[1..].contains('c')
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WrapperShell {
    Bash,
    Zsh,
    Sh,
    Cmd,
    PowerShell,
    Pwsh,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ShellWrapper {
    shell: WrapperShell,
    program: String,
    flags: Vec<String>,
    inner: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct NormalizedCommand {
    raw: String,
    wrapper_owned: bool,
    wrapper: Option<ShellWrapper>,
    command: String,
}

fn is_trusted_codex_wrapper_for(wrapper: &ShellWrapper, is_windows: bool) -> bool {
    match wrapper.shell {
        WrapperShell::Bash => {
            !is_windows
                && matches!(wrapper.program.as_str(), "/bin/bash" | "/usr/bin/bash")
                && matches!(
                    wrapper.flags.iter().map(String::as_str).collect::<Vec<_>>().as_slice(),
                    ["-lc"] | ["-c"] | ["-l", "-c"]
                )
        }
        WrapperShell::Zsh => {
            !is_windows
                && matches!(wrapper.program.as_str(), "/bin/zsh" | "/usr/bin/zsh")
                && matches!(
                    wrapper.flags.iter().map(String::as_str).collect::<Vec<_>>().as_slice(),
                    ["-lc"] | ["-c"] | ["-l", "-c"]
                )
        }
        WrapperShell::Sh => {
            !is_windows
                && matches!(wrapper.program.as_str(), "/bin/sh" | "/usr/bin/sh")
                && matches!(
                    wrapper.flags.iter().map(String::as_str).collect::<Vec<_>>().as_slice(),
                    ["-lc"] | ["-c"] | ["-l", "-c"]
                )
        }
        WrapperShell::Cmd => {
            if !is_windows {
                return false;
            }
            let norm = wrapper.program.replace('/', "\\").to_ascii_lowercase();
            let trusted_path = matches!(
                norm.as_str(),
                "c:\\windows\\system32\\cmd.exe" | "c:\\windows\\syswow64\\cmd.exe"
            ) || (cfg!(windows)
                && std::env::var_os("ComSpec")
                    .and_then(|v| v.into_string().ok())
                    .is_some_and(|cs| cs.replace('/', "\\").eq_ignore_ascii_case(&norm)));
            trusted_path && wrapper.flags == ["/c"]
        }
        WrapperShell::PowerShell => {
            if !is_windows {
                return false;
            }
            let norm = wrapper.program.replace('/', "\\").to_ascii_lowercase();
            let trusted_path = matches!(
                norm.as_str(),
                "c:\\windows\\system32\\windowspowershell\\v1.0\\powershell.exe"
                    | "c:\\windows\\syswow64\\windowspowershell\\v1.0\\powershell.exe"
            );
            trusted_path
                && matches!(
                    wrapper.flags.iter().map(String::as_str).collect::<Vec<_>>().as_slice(),
                    ["-noprofile", "-command"]
                        | ["-noprofile", "-nologo", "-command"]
                        | ["-nologo", "-noprofile", "-command"]
                )
        }
        WrapperShell::Pwsh => {
            let trusted_path = if is_windows {
                let norm = wrapper.program.replace('/', "\\").to_ascii_lowercase();
                norm.strip_prefix("c:\\program files\\powershell\\")
                    .and_then(|rest| rest.strip_suffix("\\pwsh.exe"))
                    .is_some_and(|ver| !ver.is_empty() && !ver.contains('\\') && ver.chars().all(|c| c.is_ascii_digit() || c == '.'))
            } else {
                matches!(wrapper.program.as_str(), "/usr/local/bin/pwsh" | "/usr/bin/pwsh")
            };
            trusted_path
                && matches!(
                    wrapper.flags.iter().map(String::as_str).collect::<Vec<_>>().as_slice(),
                    ["-noprofile", "-command"]
                        | ["-noprofile", "-nologo", "-command"]
                        | ["-nologo", "-noprofile", "-command"]
                )
        }
    }
}

fn same_wrapper_for(a: &ShellWrapper, b: &ShellWrapper, is_windows: bool) -> bool {
    if a.shell != b.shell || a.flags != b.flags {
        return false;
    }
    if is_windows {
        a.program.eq_ignore_ascii_case(&b.program)
    } else {
        a.program == b.program
    }
}

/// Normalizes at most one trusted outer shell wrapper added by Codex CLI when reporting
/// `command_execution` events, preserving `raw` for diagnostics and safety messages.
/// Untrusted paths/flags and providers without outer-wrapper ownership keep exact raw matching.
fn normalize_codex_command(kind: Kind, raw_command: &str) -> NormalizedCommand {
    normalize_codex_command_for(kind, raw_command, cfg!(windows))
}

fn normalize_codex_command_for(kind: Kind, raw_command: &str, is_windows: bool) -> NormalizedCommand {
    let raw = raw_command.trim().to_string();
    if kind != Kind::Codex {
        return NormalizedCommand {
            raw: raw.clone(),
            wrapper_owned: false,
            wrapper: None,
            command: raw,
        };
    }
    match unwrap_single_shell_wrapper_for(&raw, is_windows) {
        Some(wrapper) => {
            let command = if is_trusted_codex_wrapper_for(&wrapper, is_windows) {
                wrapper.inner.clone()
            } else {
                raw.clone()
            };
            NormalizedCommand {
                raw,
                wrapper_owned: true,
                wrapper: Some(wrapper),
                command,
            }
        }
        None => NormalizedCommand {
            raw: raw.clone(),
            wrapper_owned: true,
            wrapper: None,
            command: raw,
        },
    }
}

fn elevation_grant_matches(cmd: &NormalizedCommand, grant: &str) -> bool {
    elevation_grant_matches_for(cmd, grant, cfg!(windows))
}

fn elevation_grant_matches_for(cmd: &NormalizedCommand, grant: &str, is_windows: bool) -> bool {
    if grant.trim().starts_with(crate::prompt::INSTALL_GRANT_PREFIX) {
        return false;
    }
    normalized_grants_match_for(cmd, grant, is_windows)
}

fn install_grant_matches(cmd: &NormalizedCommand, grant: &str) -> bool {
    install_grant_matches_for(cmd, grant, cfg!(windows))
}

fn install_grant_matches_for(cmd: &NormalizedCommand, grant: &str, is_windows: bool) -> bool {
    let Some(granted) = grant.trim().strip_prefix(crate::prompt::INSTALL_GRANT_PREFIX) else {
        return false;
    };
    normalized_grants_match_for(cmd, granted, is_windows)
}

fn normalized_grants_match_for(cmd: &NormalizedCommand, granted: &str, is_windows: bool) -> bool {
    let granted = granted.trim();
    if cmd.raw == granted {
        return true;
    }
    if !cmd.wrapper_owned {
        return false;
    }
    let Some(cmd_wrapper) = cmd.wrapper.as_ref() else {
        return false;
    };
    let trusted_outer = is_trusted_codex_wrapper_for(cmd_wrapper, is_windows);
    match unwrap_single_shell_wrapper_for(granted, is_windows) {
        None => trusted_outer && cmd_wrapper.inner == granted,
        Some(grant_wrapper) => {
            (trusted_outer && cmd_wrapper.inner == granted)
                || (same_wrapper_for(cmd_wrapper, &grant_wrapper, is_windows)
                    && cmd_wrapper.inner == grant_wrapper.inner)
        }
    }
}

/// Strips a single outer CLI shell wrapper (`bash|zsh|sh [-l|--login] -c|-lc`,
/// `cmd[.exe] /c`, or `powershell[.exe]|pwsh[.exe] [-NoProfile] [-NoLogo] -Command`) whose
/// payload is one complete executable quoted script argument with no trailing tokens, operators,
/// or redirections. Preserves executable path and startup flags; never unwraps recursively.
#[cfg(test)]
fn unwrap_single_shell_wrapper(command: &str) -> Option<ShellWrapper> {
    unwrap_single_shell_wrapper_for(command, cfg!(windows))
}

fn unwrap_single_shell_wrapper_for(command: &str, is_windows: bool) -> Option<ShellWrapper> {
    let (program, mut rest) = split_outer_program(command)?;
    let name = if is_windows {
        program.rsplit(['/', '\\']).next()
    } else {
        program.rsplit('/').next()
    }
    .unwrap_or(&program);
    let shell = match name {
        "bash" => WrapperShell::Bash,
        "zsh" => WrapperShell::Zsh,
        "sh" => WrapperShell::Sh,
        _ if is_windows => match name.to_ascii_lowercase().as_str() {
            "cmd" | "cmd.exe" => WrapperShell::Cmd,
            "powershell" | "powershell.exe" => WrapperShell::PowerShell,
            "pwsh" | "pwsh.exe" => WrapperShell::Pwsh,
            _ => return None,
        },
        _ => match name {
            "cmd" | "cmd.exe" => WrapperShell::Cmd,
            "powershell" | "powershell.exe" => WrapperShell::PowerShell,
            "pwsh" | "pwsh.exe" => WrapperShell::Pwsh,
            _ => return None,
        },
    };
    let mut flags = Vec::new();
    match shell {
        WrapperShell::Bash | WrapperShell::Zsh | WrapperShell::Sh => {
            let mut saw_login = false;
            let mut saw_c = false;
            while let Some(flag) = rest.split_whitespace().next().filter(|w| w.starts_with('-')) {
                match flag {
                    "-c" => saw_c = true,
                    "-lc" if !saw_login => saw_c = true,
                    "-l" | "--login" if !saw_login => saw_login = true,
                    _ => return None,
                }
                flags.push(flag.to_string());
                rest = rest[flag.len()..].trim_start();
                if saw_c {
                    break;
                }
            }
            if !saw_c {
                return None;
            }
            single_posix_word(rest).map(|inner| ShellWrapper {
                shell,
                program,
                flags,
                inner,
            })
        }
        WrapperShell::Cmd => {
            let (flag, after) = rest.split_once(char::is_whitespace)?;
            if !flag.eq_ignore_ascii_case("/c") {
                return None;
            }
            flags.push("/c".to_string());
            single_cmd_word(after.trim_start()).map(|inner| ShellWrapper {
                shell,
                program,
                flags,
                inner,
            })
        }
        WrapperShell::PowerShell | WrapperShell::Pwsh => {
            let mut saw_no_profile = false;
            let mut saw_no_logo = false;
            let mut saw_command = false;
            while let Some(flag) = rest.split_whitespace().next().filter(|w| w.starts_with('-')) {
                if flag.eq_ignore_ascii_case("-command") {
                    saw_command = true;
                } else if flag.eq_ignore_ascii_case("-noprofile") && !saw_no_profile {
                    saw_no_profile = true;
                } else if flag.eq_ignore_ascii_case("-nologo") && !saw_no_logo {
                    saw_no_logo = true;
                } else {
                    return None;
                }
                flags.push(flag.to_ascii_lowercase());
                rest = rest[flag.len()..].trim_start();
                if saw_command {
                    break;
                }
            }
            if !saw_command {
                return None;
            }
            single_powershell_word(rest).map(|inner| ShellWrapper {
                shell,
                program,
                flags,
                inner,
            })
        }
    }
}

fn split_outer_program(command: &str) -> Option<(String, &str)> {
    let s = command.trim();
    if let Some((quote, rest)) = s
        .strip_prefix('"')
        .map(|r| ('"', r))
        .or_else(|| s.strip_prefix('\'').map(|r| ('\'', r)))
    {
        let end = rest.find(quote)?;
        let program = &rest[..end];
        let after = &rest[end + 1..];
        if !after.chars().next().is_some_and(char::is_whitespace) {
            return None;
        }
        Some((program.to_string(), after.trim_start()))
    } else {
        let (program, after) = s.split_once(char::is_whitespace)?;
        Some((program.to_string(), after.trim_start()))
    }
}

/// Decodes `rest` when it is one complete POSIX shell word built from quoted and bare parts.
fn single_posix_word(rest: &str) -> Option<String> {
    let rest = rest.trim();
    if rest.is_empty() {
        return None;
    }
    let mut out = String::new();
    let mut chars = rest.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\'' => loop {
                match chars.next()? {
                    '\'' => break,
                    '\n' | '\r' | '\0' => return None,
                    ch => out.push(ch),
                }
            },
            '"' => loop {
                match chars.next()? {
                    '"' => break,
                    '\\' => match chars.next()? {
                        ch @ ('"' | '\\' | '$' | '`') => out.push(ch),
                        '\n' => {}
                        '\r' => {
                            if chars.peek() == Some(&'\n') {
                                chars.next();
                            } else {
                                return None;
                            }
                        }
                        '\0' => return None,
                        ch => {
                            out.push('\\');
                            out.push(ch);
                        }
                    },
                    '$' | '`' | '\n' | '\r' | '\0' => return None,
                    ch => out.push(ch),
                }
            },
            '$' if chars.peek() == Some(&'\'') => return None,
            '\\' => match chars.next()? {
                '\n' | '\r' | '\0' => return None,
                ch => out.push(ch),
            },
            c if c.is_whitespace() => return None,
            '$' | '`' | ';' | '&' | '|' | '<' | '>' | '(' | ')' | '#' | '~' | '*' | '?' | '['
            | ']' | '{' | '}' | '\n' | '\r' | '\0' => return None,
            ch => out.push(ch),
        }
    }
    let trimmed = out.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// Decodes `rest` when it is one double-quoted `cmd /c` script argument with no internal
/// quote ambiguity or trailing tokens. Single quotes are literal in `cmd.exe` and are rejected.
fn single_cmd_word(rest: &str) -> Option<String> {
    let rest = rest.trim();
    let inner = rest.strip_prefix('"')?;
    let end = inner.find('"')?;
    if !inner[end + 1..].is_empty() {
        return None;
    }
    let payload = inner[..end].trim();
    if payload.is_empty() || payload.chars().any(|ch| matches!(ch, '\n' | '\r' | '\0')) {
        return None;
    }
    Some(payload.to_string())
}

/// Decodes `rest` when it is one double-quoted PowerShell `-Command` script argument.
/// Single-quoted `-Command '...'` arguments are evaluated as string literals by PowerShell
/// on Windows command lines rather than executed, so they are rejected.
fn single_powershell_word(rest: &str) -> Option<String> {
    let rest = rest.trim();
    let mut chars = rest.chars().peekable();
    if chars.next()? != '"' {
        return None;
    }
    let mut out = String::new();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => {
                let trimmed = out.trim();
                return (chars.next().is_none() && !trimmed.is_empty())
                    .then(|| trimmed.to_string());
            }
            '\\' => {
                let mut slashes = 1usize;
                while chars.peek() == Some(&'\\') {
                    chars.next();
                    slashes += 1;
                }
                if chars.peek() == Some(&'"') {
                    out.extend(std::iter::repeat_n('\\', slashes / 2));
                    if slashes % 2 == 1 {
                        chars.next();
                        out.push('"');
                    }
                } else {
                    out.extend(std::iter::repeat_n('\\', slashes));
                }
            }
            '$' | '`' | '\n' | '\r' | '\0' => return None,
            other => out.push(other),
        }
    }
    None
}

/// Emergency brake for commands whose ordinary meaning is broad, difficult-to-recover data loss
/// or an OS/disk shutdown. It is deliberately narrow: provider-native permission modes remain the
/// primary guard, and ambiguous commands are not guessed at. The stream event normally arrives
/// before execution, but a provider can change that ordering; this is defense in depth, not an OS
/// sandbox.
fn destructive_command(command: &str) -> bool {
    destructive_part(command).is_some()
}

/// The first shell segment that trips the brake, so the stop message can name it even when the
/// full command is longer than the activity-detail limit.
pub(crate) fn destructive_part(command: &str) -> Option<String> {
    shell_segments(&without_inert_heredocs(command))
        .into_iter()
        .find(|segment| destructive_segment(segment.clone()))
}

/// Drops here-document bodies that are only data or another language's source, so a Python line
/// such as `"format", "version"` isn't read as the `format` command. Anything uncertain is kept
/// and scanned: a body with command substitution, an unknown reader, a missing end marker, or a
/// command that also names a shell which could run the body.
pub(crate) fn without_inert_heredocs(command: &str) -> String {
    const READERS: &[&str] = &["python", "python3", "node", "ruby", "perl", "cat", "tee", "git", "gh"];
    const SHELLS: &[&str] = &[
        "sh", "bash", "zsh", "dash", "ksh", "fish", "pwsh", "powershell", "cmd", "source", ".", "eval",
        "exec", "xargs", "ssh", "chmod", "tcsh", "csh", "ash", "busybox", "$SHELL", "${SHELL}",
    ];
    let lines: Vec<&str> = command.split('\n').collect();
    let mut kept: Vec<&str> = Vec::new();
    let mut dropped = false;
    let mut quote = None;
    let mut index = 0;
    while index < lines.len() {
        let line = lines[index];
        kept.push(line);
        index += 1;
        let Some((reader, marker, literal, tabs)) = heredoc_start(line, &mut quote) else { continue };
        if !READERS.contains(&reader.as_str()) {
            continue;
        }
        let ends = |line: &&str| {
            let line = line.trim_end_matches('\r');
            (if tabs { line.trim_start_matches('\t') } else { line }) == marker
        };
        let Some(length) = lines[index..].iter().position(ends) else { continue };
        let body = &lines[index..index + length];
        if !literal && body.iter().any(|line| line.contains("$(") || line.contains('`')) {
            continue;
        }
        index += length + 1;
        dropped = true;
    }
    let outside = kept.join("\n");
    let names_shell = outside
        .split(|c: char| c.is_whitespace() || matches!(c, ';' | '|' | '&' | '(' | ')' | '<' | '>' | '`' | '\'' | '"'))
        .any(|word| SHELLS.contains(&word.rsplit('/').next().unwrap_or(word)));
    if dropped && !names_shell { outside } else { command.to_string() }
}

/// The reading program, end marker, whether the marker is quoted (no expansion) and whether tabs
/// are stripped, when this line opens exactly one here-document. `quote` carries across lines.
fn heredoc_start(line: &str, quote: &mut Option<char>) -> Option<(String, String, bool, bool)> {
    let mut starts = Vec::new();
    let mut segment = 0;
    let mut piped = false;
    let mut chars = line.char_indices().peekable();
    while let Some((at, ch)) = chars.next() {
        if let Some(open) = *quote {
            if ch == open {
                *quote = None;
            } else if ch == '\\' && open == '"' {
                chars.next();
            }
            continue;
        }
        match ch {
            '\'' | '"' => *quote = Some(ch),
            '\\' => {
                chars.next();
            }
            ';' | '&' => segment = at + 1,
            '|' => {
                if chars.peek().is_some_and(|(_, next)| *next == '|') {
                    chars.next();
                    segment = at + 2;
                } else {
                    segment = at + 1;
                    // Whatever reads the pipe could run the body, whichever program that is.
                    piped |= !starts.is_empty();
                }
            }
            '<' if line[at..].starts_with("<<") => {
                let mut width = 0;
                while chars.peek().is_some_and(|(_, next)| *next == '<') {
                    chars.next();
                    width += 1;
                }
                if width == 1 {
                    starts.push((segment, at));
                }
            }
            _ => {}
        }
    }
    let [(segment, at)] = starts[..] else { return None };
    if piped {
        return None;
    }
    let reader = line[segment..at].split_whitespace().next()?;
    let reader = reader.rsplit('/').next().unwrap_or(reader).to_string();
    let after = &line[at + 2..];
    let tabs = after.starts_with('-');
    let after = after.strip_prefix('-').unwrap_or(after).trim_start();
    let (marker, rest, literal) = match after.chars().next()? {
        mark @ ('\'' | '"') => {
            let (marker, rest) = after[1..].split_once(mark)?;
            (marker, rest, true)
        }
        _ => {
            let end = after
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(after.len());
            (&after[..end], &after[end..], false)
        }
    };
    // A marker glued to more text (`<<'EOF'x`, `<<END-1`) ends on another line than this reads.
    let glued = rest
        .chars()
        .next()
        .is_some_and(|c| !(c.is_whitespace() || matches!(c, ';' | '|' | '&' | '<' | '>' | ')')));
    (!marker.is_empty() && !glued).then(|| (reader, marker.to_string(), literal, tabs))
}

/// Deeper scripts require a separate approval, even when their outer wrappers look harmless.
pub(crate) const APPROVAL_MAX_DEPTH: usize = 8;

/// Commands inspected for a one-time install or administrator approval. Keep quoted data
/// together, including embedded newlines. Shell substitutions run even inside double quotes,
/// so inspect their bodies as well. The destructive-command brake remains independent.
pub(crate) fn approval_segments(command: &str) -> Option<Vec<&str>> {
    let mut parts = Vec::new();
    let mut push = |from, to| {
        let part = command[from..to].trim();
        if !part.is_empty() {
            parts.push(part);
        }
    };
    let mut chars = command.char_indices();
    let mut start = 0;
    let mut quote = None;
    let mut end = None;
    let mut parents = Vec::new();
    while let Some((at, ch)) = chars.next() {
        if ch == '\\' && quote != Some('\'') && chars.as_str().starts_with(['\\', '\'', '"']) {
            chars.next();
            continue;
        }
        if let Some(open) = quote {
            if ch == open {
                quote = None;
                continue;
            }
            if open == '\'' {
                continue;
            }
        } else if matches!(ch, '\'' | '"') {
            quote = Some(ch);
            continue;
        }
        if quote.is_none() && end == Some(ch) {
            push(start, at);
            (start, quote, end) = parents.pop()?;
            continue;
        }
        let sub = match ch {
            '$' if chars.as_str().starts_with('(') => {
                chars.next();
                Some(')')
            }
            '(' if end == Some(')') && quote.is_none() => Some(')'),
            // An unmatched backtick can be a PowerShell escape, such as `n.
            '`' if chars.as_str().contains('`') => Some('`'),
            _ => None,
        };
        if sub.is_some() {
            if parents.len() >= APPROVAL_MAX_DEPTH {
                return None;
            }
            parents.push((start, quote, end));
            start = command.len() - chars.as_str().len();
            quote = None;
            end = sub;
            continue;
        }
        if quote.is_some() {
            continue;
        }
        let before = command[..at].chars().next_back();
        match ch {
            '#' if at == start || before.is_some_and(char::is_whitespace) => {
                push(start, at);
                chars.find(|(_, c)| *c == '\n');
                start = command.len() - chars.as_str().len();
            }
            '&' if matches!(before, Some('>' | '<')) => {}
            ';' | '\n' | '|' | '&' => {
                push(start, at);
                start = at + 1;
            }
            _ => {}
        }
    }
    push(start, command.len());
    // Preserve the old, conservative reading of ambiguous or unfinished scripts.
    if quote.is_some() || !parents.is_empty() {
        parts.extend(command.split(['&', ';', '\n', '|']));
    }
    Some(parts)
}

fn shell_segments(command: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quote = None;
    let mut chars = command.chars().peekable();
    while let Some(ch) = chars.next() {
        if let Some(q) = quote {
            current.push(ch);
            if ch == q {
                quote = None;
            } else if ch == '\\' && q == '"' {
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            }
            continue;
        }
        match ch {
            '\'' | '"' => {
                quote = Some(ch);
                current.push(ch);
            }
            ';' | '\n' => {
                if !current.trim().is_empty() {
                    out.push(current.trim().to_string());
                }
                current.clear();
            }
            '&' | '|' if chars.peek() == Some(&ch) => {
                chars.next();
                if !current.trim().is_empty() {
                    out.push(current.trim().to_string());
                }
                current.clear();
            }
            _ => current.push(ch),
        }
    }
    if !current.trim().is_empty() {
        out.push(current.trim().to_string());
    }
    out
}

fn destructive_segment(segment: String) -> bool {
    let raw: Vec<&str> = segment.split_whitespace().collect();
    let words: Vec<String> = segment
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| matches!(c, '\'' | '"' | ',' | '(' | ')')).to_ascii_lowercase())
        .collect();
    if words.is_empty() {
        return false;
    }
    let mut start = 0;
    while start < words.len() && (words[start] == "sudo" || words[start] == "command" || words[start] == "env") {
        start += 1;
        while start < words.len() && words[start].starts_with('-') {
            start += 1;
        }
    }
    let Some(program) = words.get(start).map(|s| s.rsplit(['/', '\\']).next().unwrap_or(s)) else { return false };
    let args = &words[start + 1..];
    match program {
        "rm" => {
            let recursive = args.iter().any(|a| a == "--recursive" || (a.starts_with('-') && a.contains('r')));
            let force = args.iter().any(|a| a == "--force" || (a.starts_with('-') && a.contains('f')));
            recursive && force && args.iter().any(|a| dangerous_target(a))
        }
        "git" => {
            (args.first().is_some_and(|a| a == "reset") && args.iter().any(|a| a == "--hard"))
                || (args.first().is_some_and(|a| a == "clean")
                    && args.iter().any(|a| a.starts_with('-') && a.contains('f')))
        }
        "diskutil" => args.first().is_some_and(|a| a.starts_with("erase")),
        // One ordinary word decides these, and the same word opens lines of prose, data and other
        // languages' source (`format = 1`, `"format", "version"`, `shutdown the server first`).
        "mkfs" | "fdisk" => invoked_as_command(&raw[start..]),
        "format" => {
            invoked_as_command(&raw[start..])
                && args.iter().any(|a| {
                    windows_volume(a) || matches!(a.as_str(), "/q" | "/y" | "/x") || a.starts_with("/fs:")
                })
        }
        "shutdown" | "reboot" | "halt" | "poweroff" => {
            invoked_as_command(&raw[start..])
                && (args.first().is_none_or(|a| ends_arguments(a))
                    || args.iter().any(|a| a.len() > 1 && a.starts_with(['-', '/']))
                    || shutdown_time(&args[0]))
        }
        "dd" => args.iter().any(|a| a.starts_with("of=/dev/")),
        "find" => args.iter().any(|a| a == "-delete") && args.first().is_some_and(|a| dangerous_target(a)),
        "remove-item" => {
            args.iter().any(|a| a == "-recurse")
                && args.iter().any(|a| a == "-force")
                && args.iter().any(|a| dangerous_target(a))
        }
        "sh" | "bash" | "zsh" | "powershell" | "pwsh" | "cmd" => args
            .iter()
            .position(|a| matches!(a.as_str(), "-c" | "-command" | "/c"))
            .is_some_and(|i| destructive_command(&args[i + 1..].join(" "))),
        "rmdir" | "rd" => {
            args.iter().any(|a| a == "/s")
                && args.iter().any(|a| a == "/q")
                && args.iter().any(|a| dangerous_target(a))
        }
        _ => false,
    }
}

/// Whether the words from the program onward read as a program being run, not as a line of data
/// or source that begins with its name: `"format",`, `format: json`, `halt()`, `reboot = True`.
fn invoked_as_command(words: &[&str]) -> bool {
    let Some(program) = words.first().map(|word| word.trim_start_matches('(')) else { return false };
    let assigned = words.get(1).is_some_and(|next| {
        *next == ":" || (next.contains('=') && next.chars().all(|c| c.is_ascii_punctuation()))
    });
    !assigned && !program.ends_with([',', ':']) && !program.contains(['=', '('])
}

/// Shell syntax after the last argument: `reboot &`, `reboot >/dev/null`, `reboot 2>&1`,
/// `poweroff | cat`, `reboot # now`. The program still runs without arguments.
fn ends_arguments(word: &str) -> bool {
    word.trim_start_matches(|c: char| c.is_ascii_digit()).starts_with(['&', '|', '>', '<', '#'])
}

/// A drive (`d:`, `d:\`), a folder a volume is mounted on (`c:\mount`) or a volume name
/// (`\\?\volume{...}`), which is what Windows `format` needs before it erases anything.
fn windows_volume(arg: &str) -> bool {
    let bytes = arg.as_bytes();
    arg.starts_with(r"\\?\")
        || (bytes.len() >= 2
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && bytes.get(2).is_none_or(|next| matches!(next, b'\\' | b'/')))
}

/// `now`, `+5`, `0` or `23:30`: when to stop, as the first word after `shutdown` or `halt`.
fn shutdown_time(arg: &str) -> bool {
    let digits = arg.strip_prefix('+').unwrap_or(arg);
    arg == "now" || (!digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit() || c == ':'))
}

fn dangerous_target(target: &str) -> bool {
    matches!(
        target.trim_end_matches(['/', '\\']),
        "" | "." | ".." | "*" | "/*" | "/.*" | "./*" | "../*" | "~" | "$home" | "${home}" | "$env:userprofile" | "%userprofile%" | "c:"
    )
}

fn signal(kind: &str, label: &str, detail: impl AsRef<str>) -> ActivitySignal {
    ActivitySignal {
        kind: kind.into(),
        label: label.into(),
        detail: safe_activity_detail(detail.as_ref()),
        progress: None,
    }
}

fn safe_activity_detail(detail: &str) -> String {
    let scrubbed = crate::redact::scrub(detail);
    let one_line = scrubbed.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out: String = one_line.chars().take(140).collect();
    if one_line.chars().count() > 140 {
        out.push('…');
    }
    out
}

/// A plan is a snapshot, not a delta. Keep it across tool events within this one CLI run;
/// a new/empty plan or a new turn replaces it instead of retaining stale completion counts.
#[derive(Default)]
struct ActivityTracker {
    progress: Option<PlanProgress>,
    pending_plans: std::collections::HashMap<String, Option<PlanProgress>>,
}

impl ActivityTracker {
    fn observe_line(&mut self, kind: Kind, line: &str) -> Option<ActivitySignal> {
        let event: serde_json::Value = serde_json::from_str(line).ok()?;
        let mut activity = activity_from_value(kind, &event)?;
        if kind == Kind::Codex {
            match event["type"].as_str() {
                Some("thread.started" | "turn.started" | "turn.completed") => self.progress = None,
                _ if matches!(event["item"]["type"].as_str(), Some("todo_list" | "plan")) => {
                    self.progress = activity.progress.clone();
                }
                _ => {}
            }
        } else if kind == Kind::ClaudeCode {
            match event["type"].as_str() {
                Some("system") if event["subtype"] == "init" => {
                    self.progress = None;
                    self.pending_plans.clear();
                }
                Some("result") => {
                    self.progress = None;
                    self.pending_plans.clear();
                }
                Some("assistant") => {
                    for block in event["message"]["content"].as_array().into_iter().flatten() {
                        if block["type"] != "tool_use" || block["name"] != "TodoWrite" {
                            continue;
                        }
                        if let (Some(id), Some(entries)) = (block["id"].as_str(), block["input"]["todos"].as_array()) {
                            let next = if entries.is_empty() {
                                Some(None)
                            } else {
                                status_plan_progress(entries, &["content"], Some("activeForm")).map(Some)
                            };
                            if let Some(next) = next {
                                // A requested write can still fail or be refused. Only a matching
                                // successful tool result makes these counts observable progress.
                                if self.pending_plans.len() < 32 {
                                    self.pending_plans.insert(id.to_string(), next);
                                }
                            }
                        }
                    }
                }
                Some("user") => {
                    for block in event["message"]["content"].as_array().into_iter().flatten() {
                        if block["type"] != "tool_result" {
                            continue;
                        }
                        if let Some(next) = block["tool_use_id"].as_str().and_then(|id| self.pending_plans.remove(id)) {
                            if block.get("is_error").is_none_or(|value| value.as_bool() == Some(false)) {
                                self.progress = next;
                                activity.kind = "planning".into();
                                activity.label = "Updated plan".into();
                                activity.detail.clear();
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        activity.progress = self.progress.clone();
        Some(activity)
    }
}

fn native_plan_progress(item: &serde_json::Value) -> Option<PlanProgress> {
    let entries = match item["type"].as_str()? {
        "todo_list" => item["items"].as_array()?,
        "plan" => item.get("plan").or_else(|| item.get("items"))?.as_array()?,
        _ => return None,
    };
    if entries.is_empty() {
        return None;
    }
    if item["type"] == "plan" {
        return status_plan_progress(entries, &["step", "text"], None);
    }
    let mut completed = 0;
    let mut next = None;
    for entry in entries {
        let text = entry["text"].as_str()?;
        if entry["completed"].as_bool()? {
            completed += 1;
        } else if next.is_none() {
            next = safe_task_label(text);
        }
    }
    Some(PlanProgress { completed, total: entries.len(), current_task: next })
}

fn safe_task_label(text: &str) -> Option<String> {
    let text: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let text = safe_activity_detail(&text);
    (!text.is_empty()).then_some(text)
}

fn status_plan_progress(entries: &[serde_json::Value], text_keys: &[&str], active_key: Option<&str>) -> Option<PlanProgress> {
    if entries.is_empty() {
        return None;
    }
    let mut completed = 0;
    let mut next = None;
    let mut current = None;
    for entry in entries {
        let text = text_keys.iter().find_map(|key| entry.get(*key).and_then(serde_json::Value::as_str))?;
        let (done, active) = match entry["status"].as_str()? {
            "completed" => (true, false),
            "in_progress" => (false, true),
            "pending" => (false, false),
            _ => return None,
        };
        if done {
            completed += 1;
        } else {
            let active_text = active_key.filter(|_| active).and_then(|key| entry[key].as_str()).unwrap_or(text);
            if let Some(text) = safe_task_label(active_text) {
                if active && current.is_none() {
                    current = Some(text.clone());
                }
                if next.is_none() {
                    next = Some(text);
                }
            }
        }
    }
    Some(PlanProgress { completed, total: entries.len(), current_task: current.or(next) })
}

fn codex_activity(v: &serde_json::Value) -> Option<ActivitySignal> {
    match v["type"].as_str()? {
        "thread.started" => Some(signal("preparing", "Starting Codex", "")),
        "turn.started" => Some(signal("thinking", "Planning", "")),
        "turn.completed" => Some(signal("reporting", "Finishing report", "")),
        "item.started" | "item.updated" | "item.completed" => {
            let item = &v["item"];
            // Output/message deltas can arrive at token frequency. Only plan snapshots need
            // the added update event; retain the existing start/end cadence for other work.
            if v["type"] == "item.updated" && !matches!(item["type"].as_str(), Some("todo_list" | "plan")) {
                return None;
            }
            match item["type"].as_str()? {
                // Never surface the reasoning text itself.
                "reasoning" => Some(signal("thinking", "Reasoning", "")),
                "command_execution" => Some(signal(
                    "running",
                    "Running command",
                    item["command"].as_str().unwrap_or_default(),
                )),
                "file_change" => Some(signal(
                    "coding",
                    "Editing files",
                    item["path"]
                        .as_str()
                        .or_else(|| item["file_path"].as_str())
                        .unwrap_or_default(),
                )),
                "mcp_tool_call" | "dynamic_tool_call" => {
                    let server = item["server"].as_str().unwrap_or_default();
                    let tool = item["tool"]
                        .as_str()
                        .or_else(|| item["name"].as_str())
                        .unwrap_or_default();
                    Some(signal("tool", "Using tool", format!("{server} {tool}")))
                }
                "web_search" => Some(signal(
                    "researching",
                    "Searching the web",
                    item["query"].as_str().unwrap_or_default(),
                )),
                "todo_list" | "plan" => {
                    let mut activity = signal("planning", "Updating plan", "");
                    activity.progress = native_plan_progress(item);
                    Some(activity)
                }
                "agent_message" => Some(signal("reporting", "Writing report", "")),
                _ => None,
            }
        }
        _ => None,
    }
}

fn claude_activity(v: &serde_json::Value) -> Option<ActivitySignal> {
    match v["type"].as_str()? {
        "system" if v["subtype"] == "init" => Some(signal("preparing", "Starting Claude Code", "")),
        "result" => Some(signal("reporting", "Finishing report", "")),
        "assistant" => {
            let content = v["message"]["content"].as_array()?;
            for block in content.iter().rev() {
                match block["type"].as_str() {
                    Some("tool_use") => return Some(claude_tool_activity(block)),
                    Some("text") => return Some(signal("reporting", "Writing report", "")),
                    Some("thinking") => return Some(signal("thinking", "Thinking", "")),
                    _ => {}
                }
            }
            None
        }
        "user" => Some(signal("tool", "Checking tool result", "")),
        _ => None,
    }
}

fn claude_tool_activity(block: &serde_json::Value) -> ActivitySignal {
    let name = block["name"].as_str().unwrap_or("tool");
    let input = &block["input"];
    let detail = input["file_path"]
        .as_str()
        .or_else(|| input["path"].as_str())
        .or_else(|| input["query"].as_str())
        .or_else(|| input["pattern"].as_str())
        .or_else(|| input["description"].as_str())
        .or_else(|| input["command"].as_str())
        .unwrap_or(name);
    match name.to_ascii_lowercase().as_str() {
        "todowrite" => signal("planning", "Updating plan", ""),
        "read" | "glob" => signal("reading", &format!("Using {name}"), detail),
        "grep" | "websearch" | "webfetch" => signal("researching", &format!("Using {name}"), detail),
        "edit" | "write" | "multiedit" | "notebookedit" => signal("coding", &format!("Using {name}"), detail),
        "bash" | "powershell" | "pwsh" | "cmd" | "terminal" | "run_command" | "exec" => {
            signal("running", "Running command", detail)
        }
        "task" | "agent" => signal("delegating", "Delegating task", detail),
        _ => signal("tool", &format!("Using {name}"), detail),
    }
}

fn antigravity_activity(v: &serde_json::Value) -> Option<ActivitySignal> {
    match v["event"].as_str()? {
        "init" => Some(signal("preparing", "Starting Antigravity", "")),
        "result" => Some(signal("reporting", "Finishing report", "")),
        "step_update" => {
            let step = &v["step_update"];
            let step_type = step["step_type"].as_str().unwrap_or_default();
            let tool = step["tool_name"]
                .as_str()
                .or_else(|| step["display_name"].as_str())
                .or_else(|| step["tool"]["name"].as_str());
            if let Some(tool) = tool {
                let detail = step["description"]
                    .as_str()
                    .or_else(|| antigravity_command(step))
                    .or_else(|| step["query"].as_str())
                    .unwrap_or_default();
                let lower = tool.to_ascii_lowercase();
                return Some(if lower.contains("search") || lower.contains("browser") || lower.contains("read") {
                    signal("researching", &format!("Using {tool}"), detail)
                } else if lower.contains("write") || lower.contains("replace") || lower.contains("edit") {
                    signal("coding", &format!("Using {tool}"), detail)
                } else if lower.contains("command") || lower.contains("terminal") || lower.contains("powershell") || lower.contains("bash") {
                    signal("running", &format!("Using {tool}"), detail)
                } else {
                    signal("tool", &format!("Using {tool}"), detail)
                });
            }
            match step_type {
                "agent_response" => Some(signal("reporting", "Writing report", "")),
                "thinking" | "reasoning" => Some(signal("thinking", "Thinking", "")),
                "tool_use" | "tool_call" => Some(signal("tool", "Using tool", "")),
                "user_input" => None,
                other if !other.is_empty() => Some(signal("working", "Working", other.replace('_', " "))),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Bounds the prompt watchdog's memory without cutting in the middle of a UTF-8 code point.
fn keep_tail(text: &mut String, max_bytes: usize) {
    if text.len() <= max_bytes {
        return;
    }
    let mut start = text.len() - max_bytes;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    text.drain(..start);
}

/// Recognises prompts that a supposedly non-interactive provider unexpectedly surfaced. We do
/// not auto-answer credential, trust, or destructive confirmations: the human gets a REQUEST
/// instead. Restricting matches to the last visible lines avoids treating quoted prompt examples
/// inside a model's JSON reply as a live prompt.
fn interactive_prompt(output: &str) -> Option<String> {
    output
        .replace('\r', "\n")
        .lines()
        .rev()
        .take(4)
        .map(str::trim)
        .find_map(|line| {
            if line.is_empty() || line.len() > 500 || line.starts_with('{') || line.starts_with('[')
            {
                return None;
            }
            let lower = line.to_ascii_lowercase();
            let yes_no = ["(y/n)", "[y/n]", "(yes/no)", "[yes/no]"]
                .iter()
                .any(|marker| lower.contains(marker));
            let trust = lower.contains("trust this directory")
                || lower.contains("trust this folder")
                || lower.contains("do you trust");
            let credential = lower.ends_with("password:")
                || lower.ends_with("passphrase:")
                || lower.ends_with("verification code:")
                || lower.ends_with("one-time code:");
            let continue_prompt = lower.contains("press enter to continue")
                || lower.contains("press return to continue");
            let confirmation =
                yes_no && (line.contains('?') || trust || lower.contains("continue"));
            (trust || credential || continue_prompt || confirmation).then(|| line.to_string())
        })
}

/// Antigravity allow-rules for an access level, or None when no file tools are wanted (Chat),
/// the person's own settings decide (Own), or the bypass switch already covers them.
fn antigravity_allow_rules(access: Access) -> Option<Vec<&'static str>> {
    match access {
        Access::Chat | Access::Own => None,
        Access::Read => Some(vec!["read_file(*)"]),
        Access::Edit => Some(vec!["read_file(*)", "edit_file(*)", "write_file(*)"]),
        // Antigravity 1.6.4 authorizes its shell tool as `command`, although its stream still
        // names that tool `run_command`. Retain the legacy permission spelling too; 1.6.4 was
        // live-probed with this exact pair.
        Access::Unrestricted => Some(vec![
            "read_file(*)",
            "write_file(*)",
            "edit_file(*)",
            "run_command(*)",
            "command(*)",
        ]),
    }
}

/// Include known denied action names, never provider-supplied arguments or arbitrary labels.
fn antigravity_denial_message(denials: &[serde_json::Value]) -> String {
    let mut names: Vec<&str> = denials.iter()
        .filter_map(|denial| denial["action"].as_str())
        .filter(|name| matches!(*name, "command" | "run_command" | "run_terminal_command"
            | "read_file" | "write_file" | "edit_file" | "list_directory" | "search_files"))
        .collect();
    // A mixed denial must not look like one recoverable command or read denial.
    // Keep unrecognised provider labels and arguments out of the conversation.
    if !names.is_empty() && names.len() != denials.len() {
        names.push("unknown action");
    }
    names.sort_unstable();
    names.dedup();
    if names.is_empty() {
        ANTIGRAVITY_TOOL_DENIED.into()
    } else {
        format!("{ANTIGRAVITY_TOOL_DENIED} Denied actions include {}.", names.join(", "))
    }
}

/// The reply from Antigravity's stream-json output: the final `result` event's response, or the
/// streamed text if that is empty. A completed inline answer may survive denied file writes, but
/// it keeps a visible denial notice. Every other denial remains an error because response text
/// cannot prove that a refused command or read succeeded.
fn antigravity_reply(stdout: &str, succeeded: bool) -> Result<String, String> {
    let mut streamed = String::new();
    let mut result = None;
    let mut model_error = false;
    let mut last_step = None;
    for line in stdout.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        if v["event"] == "step_update" {
            model_error |= v["step_update"]["step_type"] == "error_message";
            if let Some(activity) = antigravity_activity(&v) {
                let label = if activity.label == "Working" {
                    v["step_update"]["step_type"]
                        .as_str()
                        .unwrap_or("working")
                        .replace('_', " ")
                } else {
                    activity.label
                };
                last_step = Some(safe_activity_detail(&label));
            }
            if let Some(t) = v["step_update"]["text_delta"].as_str() {
                streamed.push_str(t);
            }
        } else if v["event"] == "result" {
            result = Some(v["result"].clone());
        }
    }
    let Some(r) = result else {
        if streamed.trim().is_empty() {
            return if succeeded {
                Err(antigravity_empty_reply(last_step.as_deref(), model_error))
            } else {
                Ok(String::new())
            };
        }
        return Ok(streamed);
    };
    let denials = r["denied_actions"].as_array().filter(|actions| !actions.is_empty());
    let response = r["response"].as_str().filter(|text| !text.trim().is_empty());
    if let Some(actions) = denials {
        let file_writes_only = actions.iter().all(|action| {
            matches!(action["action"].as_str(), Some("write_file" | "edit_file"))
        });
        // A completed inline answer can still be useful when only an artifact write failed.
        // Command, read, or unknown denials must not be mistaken for completed work.
        if !file_writes_only || r["status"] != "SUCCESS" || response.is_none() {
            return Err(antigravity_denial_message(actions));
        }
    }
    if r["status"] != "SUCCESS" {
        let why = r["error"].as_str().filter(|e| !e.is_empty()).unwrap_or("no response");
        return Err(tail(&format!("{} ({})", why, r["status"].as_str().unwrap_or("ERROR"))));
    }
    let text = response.map(str::to_string).unwrap_or(streamed);
    if text.trim().is_empty() {
        return if succeeded {
            Err(antigravity_empty_reply(last_step.as_deref(), model_error))
        } else {
            Ok(String::new())
        };
    }
    if denials.is_some() {
        return Ok(format!(
            "Antigravity denied a file write or edit.\n\n{text}"
        ));
    }
    Ok(text)
}

fn claude_denial_message(access: Access, denials: &[serde_json::Value]) -> String {
    const KNOWN_TOOLS: &[&str] = &["Bash", "Edit", "Glob", "Grep", "PowerShell", "Read", "TodoWrite", "Write"];
    let mode = match access {
        Access::Chat => "Chat",
        Access::Read => "Read",
        Access::Edit => "Edit",
        Access::Own => "Own",
        Access::Unrestricted => "Unrestricted",
    };
    // Only fixed display names may reach the conversation. Tool names and denial payloads are untrusted.
    let tools: std::collections::BTreeSet<_> = denials
        .iter()
        .map(|denial| {
            let name = denial["tool_name"].as_str();
            KNOWN_TOOLS.iter().copied().find(|&tool| name == Some(tool)).unwrap_or("unknown tool")
        })
        .collect();
    let tools = tools.into_iter().collect::<Vec<_>>().join(", ");
    format!("{CLAUDE_TOOL_DENIED} Access mode is {mode}. Denied tools include {tools}.")
}

/// Why Claude Code denied the calls listed in its result, from the `permission_denied` events in the
/// same stream. Those events quote the command, so they only choose between fixed sentences.
fn claude_denial_reason(stdout: &str, denials: &[serde_json::Value]) -> Option<String> {
    let reasons: std::collections::HashMap<String, &'static str> = stdout
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|event| event["type"] == "system" && event["subtype"] == "permission_denied")
        .filter_map(|event| {
            let detail = event["decision_reason"].as_str().unwrap_or_default();
            let reason = match event["decision_reason_type"].as_str()? {
                "safetyCheck" if detail.starts_with("Dangerous rm") => {
                    "Claude Code's own safety check stopped a delete command (rm or rmdir). It applies in every access mode."
                }
                "safetyCheck" => "Claude Code's own safety check stopped it. It applies in every access mode.",
                "hook" => "A Claude Code hook on this computer stopped it.",
                "rule" => "A permission rule in Claude Code's settings stopped it.",
                _ => return None,
            };
            Some((event["tool_use_id"].as_str()?.to_string(), reason))
        })
        .collect();
    let known: Vec<&'static str> = denials
        .iter()
        .filter_map(|denial| reasons.get(denial["tool_use_id"].as_str()?).copied())
        .collect();
    let first = *known.first()?;
    // Several different reasons would need a sentence each to stay accurate, so none is given.
    if known.iter().any(|reason| *reason != first) {
        return None;
    }
    // Don't let the reason for one call stand for another that came without one.
    Some(if known.len() == denials.len() {
        first.to_string()
    } else {
        format!("For {} of the {} denied calls: {first}", known.len(), denials.len())
    })
}

#[derive(Default)]
struct HookState {
    linked_error: bool,
    unlinked_error: bool,
    armed_without_judgements: bool,
}

#[cfg(test)]
fn claude_reply(stdout: &str, stderr: &str, succeeded: bool, access: Access) -> Result<String, String> {
    claude_reply_with_hook_state(stdout, stderr, succeeded, access, HookState::default())
}

fn claude_reply_with_guard(
    stdout: &str,
    stderr: &str,
    succeeded: bool,
    access: Access,
    guard: Option<&crate::command_guard::Armed>,
) -> Result<String, String> {
    let (linked_error, unlinked_error) = guard.map_or((false, false), |g| {
        let denial_ids: Vec<String> = claude_result(stdout)
            .and_then(|r| r["permission_denials"].as_array().cloned())
            .unwrap_or_default()
            .into_iter()
            .filter_map(|d| d["tool_use_id"].as_str().filter(|id| !id.is_empty()).map(str::to_string))
            .collect();
        let refs: Vec<&str> = denial_ids.iter().map(String::as_str).collect();
        g.hook_error_states(&refs)
    });
    let armed_without_judgements = guard.is_some_and(|g| g.armed() && !g.has_judgements());
    claude_reply_with_hook_state(
        stdout,
        stderr,
        succeeded,
        access,
        HookState { linked_error, unlinked_error, armed_without_judgements },
    )
}

fn claude_reply_with_hook_state(
    stdout: &str,
    stderr: &str,
    succeeded: bool,
    access: Access,
    hook_state: HookState,
) -> Result<String, String> {
    let Some(result) = claude_result(stdout) else {
        return Ok(String::new());
    };
    let text = result["result"].as_str().unwrap_or_default().to_string();
    if let Some(denials) = result["permission_denials"].as_array().filter(|actions| !actions.is_empty()) {
        let mut note = claude_denial_message(access, denials);
        let shell_denied = denials
            .iter()
            .any(|denial| matches!(denial["tool_name"].as_str(), Some("Bash" | "PowerShell")));
        let reason = claude_denial_reason(stdout, denials);
        if let Some(reason) = &reason {
            note = format!("{note} {reason}");
        }
        if shell_denied {
            if hook_state.linked_error {
                let linked_note = if reason.is_some() {
                    "Consilium's command-judge hook could not judge it."
                } else {
                    "Consilium's command-judge hook could not judge it, so it stopped it."
                };
                note = format!("{note} {linked_note}");
            } else if hook_state.armed_without_judgements
                && !hook_state.unlinked_error
                && reason.as_deref().is_some_and(|r| r.contains("Claude Code hook"))
            {
                note = format!("{note} Consilium's command-judge hook recorded no decision for it.");
            }
            if hook_state.unlinked_error {
                let unlinked_note = if reason.is_some() || hook_state.linked_error {
                    "Consilium's command-judge hook also recorded an unlinked error in this turn."
                } else {
                    "Consilium's command-judge hook could not judge a command, so it stopped it."
                };
                note = format!("{note} {unlinked_note}");
            }
        }
        // A blocked file read doesn't make the rest of the answer unsafe, so keep that answer
        // with a note. Any other denied tool, an error, or a reply with command boxes (which could
        // retry the denied action through the human's terminal) still discards the reply.
        let only_reads = denials.iter().all(|denial| {
            matches!(denial["tool_name"].as_str(), Some("Read" | "Grep" | "Glob"))
        });
        // A cloud review must be exactly one decision line, so a note would make it unreadable. The
        // decision goes through the engine's own checks; nothing here ran the denied tool.
        if only_reads
            && result["is_error"].as_bool() != Some(true)
            && matches!(access, Access::Chat | Access::Read)
            && crate::cloud_review::is_plain_decision(&text)
        {
            return Ok(text);
        }
        let has_command_box = text.contains("```") || text.contains("~~~");
        if only_reads && result["is_error"].as_bool() != Some(true) && !text.trim().is_empty() && !has_command_box {
            return Ok(format!("{note}\n\n{text}"));
        }
        return Err(note);
    }
    if result["is_error"].as_bool() == Some(true) {
        return Err(claude_failure(tail(if text.is_empty() { stderr } else { &text })));
    }
    if text.trim().is_empty() && succeeded {
        return Err(CLAUDE_EMPTY_REPLY_ERROR.to_string());
    }
    Ok(text)
}

fn antigravity_empty_reply(last_step: Option<&str>, model_error: bool) -> String {
    let cause = if model_error { " after a model error" } else { "" };
    let step = last_step.filter(|step| !step.is_empty()).unwrap_or("unknown");
    format!("{ANTIGRAVITY_EMPTY_REPLY_PREFIX}{cause}; last step: {step}")
}

/// The last few lines of a tool's output, for error messages.
fn tail(s: &str) -> String {
    let lines: Vec<&str> = s.trim().lines().collect();
    let start = lines.len().saturating_sub(6);
    let t = lines[start..].join("\n");
    if t.is_empty() {
        "(no output)".into()
    } else {
        t
    }
}

pub(crate) async fn kill_tree(pid: Option<u32>, child: &mut tokio::process::Child) {
    #[cfg(unix)]
    if let Some(pid) = pid {
        // The child leads its own process group (process_group(0)), so this reaches its children too.
        unsafe {
            libc::killpg(pid as i32, libc::SIGTERM);
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
        unsafe {
            libc::killpg(pid as i32, libc::SIGKILL);
        }
    }
    #[cfg(windows)]
    if let Some(pid) = pid {
        // Async, and time-limited, so a slow taskkill can't hold up Stop.
        let mut tk = Command::new("taskkill");
        tk.args(["/PID", &pid.to_string(), "/T", "/F"]).stdout(Stdio::null()).stderr(Stdio::null());
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            tk.creation_flags(CREATE_NO_WINDOW);
        }
        let _ = tokio::time::timeout(Duration::from_secs(5), tk.status()).await;
    }
    let _ = tokio::time::timeout(Duration::from_secs(2), child.kill()).await;
}

#[cfg(test)]
mod drain_tests {
    use super::*;

    /// A program the AI left running prints on after the turn.
    #[tokio::test]
    async fn after_the_turn_a_pipe_is_read_on_and_nothing_more_is_kept() {
        let (mut program, pipe) = tokio::io::duplex(1024);
        let (chunks, mut seen) = mpsc::unbounded_channel();
        let (kept, reader) = drain(pipe, chunks, OutputPipe::Stdout);
        program.write_all(b"the reply").await.unwrap();
        assert_eq!(seen.recv().await.unwrap().1, b"the reply");
        assert_eq!(kept.take(), b"the reply");
        let held = kept.0.clone();
        drop(kept);
        // Far more than the pipe holds: it is still being read, or this would wait for ever.
        tokio::time::timeout(Duration::from_secs(60), program.write_all(&vec![b'x'; 1024 * 1024])).await.unwrap().unwrap();
        drop(program);
        reader.await.unwrap();
        assert!(held.lock().unwrap().is_none(), "nothing was kept after the turn");
        assert!(seen.recv().await.is_none(), "nor passed on");
    }
}

#[cfg(test)]
mod plan_tests {
    use super::*;

    #[test]
    fn temp_marker_is_exclusive_and_outside_the_cli_working_directory() {
        let work = std::env::temp_dir().join(format!("consilium-{}", uuid::Uuid::new_v4()));
        let marker = work.join(".consilium-temp-owner");
        let files = create_agent_work_folder(&work).unwrap();
        assert_eq!(std::fs::read(&marker).unwrap(), b"io.github.ag3nt47.consilium\n");
        assert!(std::fs::read_dir(work.join("empty")).unwrap().next().is_none());
        assert!(files.open(&marker).is_err());
        std::fs::remove_file(&marker).unwrap();
        assert!(create_agent_work_folder(&work).is_err());
        assert!(!marker.exists());
        std::fs::remove_dir_all(work).unwrap();
    }

    fn args(kind: Kind, access: Access) -> Vec<String> {
        plan(kind, access, Path::new("/ws"), Path::new("/r.txt"), "SYS", "P")
            .args
            .iter()
            .map(|a| a.to_string_lossy().to_string())
            .collect()
    }

    fn has(v: &[String], pair: &[&str]) -> bool {
        v.windows(pair.len()).any(|w| w.iter().zip(pair).all(|(a, b)| a == b))
    }

    fn pct(m: &Option<UsageMeter>) -> (String, u8, bool) {
        let m = m.as_ref().expect("a meter");
        (m.label.clone(), m.remaining_percent, m.shared)
    }

    #[test]
    fn council_model_choices_include_fable_and_codex_catalog() {
        assert_eq!(claude_model_choices().iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            ["fable", "opus", "sonnet", "haiku"]);
        let reply = serde_json::json!({"result":{"data":[
            {"id":"internal", "model":"gpt-6.3-astra", "displayName":"GPT-6.3 Astra"},
            {"id":"gpt-6.2-sol", "displayName":"GPT-6.2 Sol"},
            {"model":"gpt-6.3-astra"},
            {"model":"hidden-model", "hidden":true},
            {"model":"--bad"}
        ]}});
        let mut choices = Vec::new();
        append_codex_models(&reply, &mut choices).unwrap();
        assert_eq!(codex_picker_choices(choices).iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            ["gpt-6.3-astra", "gpt-6.2-sol"]);
        assert_eq!(codex_picker_choices(vec![])[0].id, "gpt-6.3-astra");
    }

    #[test]
    fn codex_usage_reports_unused_reset_credits() {
        let models: serde_json::Value = serde_json::from_str(r#"{"id":3,"result":{"data":[]}}"#).unwrap();
        let with = |credits: &str| -> serde_json::Value {
            serde_json::from_str(&format!(r#"{{"id":2,"result":{{"rateLimits":{{"limitId":"codex","primary":{{"usedPercent":40,"windowDurationMins":10080}}}}{credits}}}}}"#)).unwrap()
        };
        let two = with(r#","rateLimitResetCredits":{"availableCount":2,"credits":[{},{}]}"#);
        assert_eq!(codex_usage_from(&two, &models, None).unwrap().resets_available, Some(2));
        let none = with(r#","rateLimitResetCredits":{"availableCount":0,"credits":[]}"#);
        assert_eq!(codex_usage_from(&none, &models, None).unwrap().resets_available, Some(0));
        // Older Codex builds don't report reset credits at all.
        assert_eq!(codex_usage_from(&with(""), &models, None).unwrap().resets_available, None);
    }

    #[test]
    fn codex_usage_shows_the_model_and_the_whole_plan() {
        let limits: serde_json::Value = serde_json::from_str(r#"{"id":2,"result":{"rateLimits":{"limitId":"codex","primary":{"usedPercent":37,"windowDurationMins":300},"secondary":{"usedPercent":82,"windowDurationMins":10080,"resetsAt":1795140954}}}}"#).unwrap();
        let models: serde_json::Value = serde_json::from_str(r#"{"id":3,"result":{"data":[{"id":"gpt-6.1-sol","model":"gpt-6.1-sol","displayName":"GPT-6.1-Sol","isDefault":true},{"id":"gpt-6-astra","model":"gpt-6-astra","displayName":"GPT-6-Astra"}]}}"#).unwrap();
        // The default model, which has no limit of its own.
        let usage = codex_usage_from(&limits, &models, None).unwrap();
        assert_eq!(usage.remaining_percent, 18);
        assert_eq!(pct(&usage.overall), ("ChatGPT".into(), 18, false));
        assert_eq!(pct(&usage.model), ("GPT-6.1-Sol".into(), 18, true));
        assert_eq!(
            usage.windows,
            vec![
                UsageWindow { label: "5-hour limit".into(), remaining_percent: 63, resets_at: None },
                UsageWindow { label: "Weekly limit".into(), remaining_percent: 18, resets_at: Some(1_795_140_954_000) },
            ]
        );
        // Switched to a model with a bucket of its own.
        let limits: serde_json::Value = serde_json::from_str(r#"{"id":2,"result":{"rateLimitsByLimitId":{"codex":{"primary":{"usedPercent":10,"windowDurationMins":10080}},"astra":{"normalModelSlug":"gpt-6-astra","primary":{"usedPercent":75,"windowDurationMins":10080}}}}}"#).unwrap();
        let usage = codex_usage_from(&limits, &models, Some("gpt-6-astra")).unwrap();
        assert_eq!(pct(&usage.model), ("GPT-6-Astra".into(), 25, false));
        assert_eq!(pct(&usage.overall), ("ChatGPT".into(), 90, false));
        assert_eq!(usage.remaining_percent, 25);
    }

    const CLAUDE: &str = r#"{"type":"control_response","response":{"response":{"rate_limits_available":true,"rate_limits":{"limits":[{"kind":"session","percent":22,"scope":null},{"kind":"weekly_all","percent":59,"scope":null},{"kind":"weekly_scoped","percent":100,"is_active":ACTIVE_FABLE,"scope":{"model":{"display_name":"Fable"}}},{"kind":"weekly_scoped","percent":90,"is_active":false,"scope":{"model":{"display_name":"Sonnet"}}}]}}}}"#;

    #[test]
    fn claude_policy_requires_an_error_and_both_provider_ids() {
        let detail = "Details: `[cyber]`\n\nRequest ID: req_example01\n\nMessage ID: msg_example02";
        let result = |failed| serde_json::json!({"type":"result","is_error":failed,"result":detail}).to_string();
        let blocked = claude_reply(&result(true), "", false, Access::Chat).unwrap_err();
        assert!(is_provider_policy_block("claude", &blocked));
        assert!(!is_provider_policy_block("gemini", &blocked));
        assert!(blocked.ends_with(detail));
        assert_eq!(claude_reply(&result(false), "", true, Access::Chat).unwrap(), detail);
        for other in ["Details: [cyber]", "tool error [cyber]", "rate limit", "Claude Code denied a tool call."] {
            assert_eq!(claude_failure(other.to_string()), other);
        }
    }

    #[test]
    fn claude_usage_follows_the_model_in_use() {
        // On Fable, which has a weekly limit of its own: Fable's meter, and Claude's overall one.
        let usage = claude_usage_from_output(&CLAUDE.replace("ACTIVE_FABLE", "true"), None).unwrap();
        assert_eq!(pct(&usage.model), ("Fable".into(), 0, false));
        assert_eq!(pct(&usage.overall), ("Claude".into(), 41, false));
        assert_eq!(usage.remaining_percent, 0);
        // Switched to Opus, which draws on the overall limits: its meter shows those.
        let usage = claude_usage_from_output(&CLAUDE.replace("ACTIVE_FABLE", "false"), Some("Opus 5.5".into())).unwrap();
        assert_eq!(pct(&usage.model), ("Opus 5.5".into(), 41, true));
        assert_eq!(pct(&usage.overall), ("Claude".into(), 41, false));
        assert_eq!(usage.remaining_percent, 41);
        assert_eq!(usage.windows.len(), 2, "an inactive model's limit doesn't count");
        // Model unknown: the overall meter alone.
        let usage = claude_usage_from_output(&CLAUDE.replace("ACTIVE_FABLE", "false"), None).unwrap();
        assert!(usage.model.is_none() && usage.overall.is_some());
    }

    #[test]
    fn claude_keeps_the_reported_session_and_fills_a_missing_weekly_window() {
        let output = r#"{"response":{"response":{"rate_limits_available":true,"rate_limits":{"limits":[{"kind":"session","percent":22,"scope":null}],"five_hour":{"utilization":90},"seven_day":{"utilization":59}}}}}"#;
        let usage = claude_usage_from_output(output, None).unwrap();
        let windows = usage.overall.unwrap().windows;
        assert_eq!(windows.len(), 2);
        assert_eq!((windows[0].label.as_str(), windows[0].remaining_percent), ("5-hour limit", 78));
        assert_eq!((windows[1].label.as_str(), windows[1].remaining_percent), ("Weekly limit", 41));
    }

    #[test]
    fn reset_times_are_read_in_each_providers_format() {
        assert_eq!(iso_ms("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(iso_ms("2026-11-17T19:00:00.389055+00:00"), Some(1_794_942_000_389));
        assert_eq!(iso_ms("2026-11-17T20:00:00+01:00"), Some(1_794_942_000_000));
        assert_eq!(iso_ms("2026-11-22T00:24:48Z"), Some(1_795_307_088_000));
        assert_eq!(iso_ms("soon"), None);
        let usage = claude_usage_from_output(&CLAUDE.replace("ACTIVE_FABLE", "true").replace(r#""percent":100,"#, r#""percent":100,"resets_at":"2026-11-17T19:00:00Z","#), None).unwrap();
        assert_eq!(usage.model.unwrap().windows[0].resets_at, Some(1_794_942_000_000));
    }

    #[test]
    fn model_ids_get_readable_names() {
        assert_eq!(model_name("claude-opus-5-5"), "Opus 5.5");
        assert_eq!(model_name("claude-fable-5-2[1m]"), "Fable 5.2");
        assert_eq!(model_name("claude-sonnet-4-5-20250929"), "Sonnet 4.5");
        assert_eq!(model_name("opus"), "Opus");
    }

    #[test]
    fn a_claude_reply_names_its_main_model() {
        let out = r#"{"result":"hi","modelUsage":{"claude-haiku-5-5":{"outputTokens":12},"claude-opus-5-5":{"outputTokens":900}}}"#;
        assert_eq!(reply_model(Kind::ClaudeCode, out).as_deref(), Some("claude-opus-5-5"));
        assert_eq!(reply_model(Kind::Codex, out), None);
    }

    #[test]
    fn antigravity_usage_is_the_gemini_group_and_ignores_the_third_party_pool() {
        let output = r#"{"command":{"data":{"groups":[{"name":"Gemini Models","description":"Models within this group: Gemini 3.8 Flash","buckets":[{"name":"Weekly Limit Remaining","remaining_fraction":0.61,"reset_time":"2026-11-30T05:30:00Z"},{"name":"Five Hour Limit Remaining","remaining_fraction":0.83,"reset_time":"2026-11-24T03:30:00Z"}]},{"name":"Claude and GPT models","buckets":[{"name":"Weekly Limit Remaining","remaining_fraction":0.1}]}]}}}"#;
        let usage = antigravity_usage_from_output(output).unwrap();
        assert_eq!(usage.remaining_percent, 61);
        assert_eq!(usage.windows.len(), 2);
        assert_eq!(usage.windows[0].label, "Weekly Limit");
        assert_eq!(usage.windows[0].resets_at, iso_ms("2026-11-30T05:30:00Z"));
        assert_eq!(usage.windows[1].label, "Five Hour Limit");
        assert_eq!(usage.windows[1].remaining_percent, 83);
        assert_eq!(usage.windows[1].resets_at, iso_ms("2026-11-24T03:30:00Z"));
        assert_eq!(pct(&usage.overall), ("Gemini".into(), 61, false));
        assert_eq!(pct(&usage.model), ("Gemini 3.8 Flash".into(), 61, true));
    }

    #[test]
    fn antigravity_usage_tolerates_stderr_output_around_json() {
        let output = "info: checking CLI updates\n{\"command\":{\"data\":{\"groups\":[{\"name\":\"Gemini Models\",\"buckets\":[{\"name\":\"Weekly Limit Remaining\",\"remaining_fraction\":0.75}]}]}}}\nwarn: update available\n";
        let usage = antigravity_usage_from_output(output).unwrap();
        assert_eq!(usage.remaining_percent, 75);
    }

    #[test]
    fn turn_token_counts_are_read_from_each_provider_schema() {
        let codex = token_usage_from_output(
            Kind::Codex,
            "{\"type\":\"turn.started\"}\n{\"type\":\"turn.completed\",\"usage\":{\"input_tokens\":120,\"cached_input_tokens\":80,\"output_tokens\":30}}",
        )
        .unwrap();
        assert_eq!(codex.total_tokens, 150);
        assert_eq!(codex.cache_read_tokens, 80);

        let claude = token_usage_from_output(
            Kind::ClaudeCode,
            r#"{"type":"result","usage":{"input_tokens":10,"cache_creation_input_tokens":20,"cache_read_input_tokens":30,"output_tokens":40}}"#,
        )
        .unwrap();
        assert_eq!(claude.total_tokens, 100);
        assert_eq!(claude.cache_creation_tokens, 20);

        let antigravity = token_usage_from_output(
            Kind::Antigravity,
            r#"{"event":"result","result":{"usage":{"input_tokens":12,"output_tokens":5,"thinking_tokens":7,"cache_read_tokens":3,"total_tokens":24}}}"#,
        )
        .unwrap();
        assert_eq!(antigravity.total_tokens, 24);
        assert_eq!(antigravity.thinking_tokens, 7);
    }

    #[test]
    fn native_activity_is_classified_without_exposing_reasoning_text() {
        let reasoning = activity_from_line(
            Kind::Codex,
            r#"{"type":"item.started","item":{"type":"reasoning","text":"private chain of thought"}}"#,
        )
        .unwrap();
        assert_eq!(reasoning, signal("thinking", "Reasoning", ""));
        assert!(!reasoning.detail.contains("private"));

        let command_line = serde_json::json!({
            "type": "item.started",
            "item": {"type": "command_execution", "command": format!("npm test API_KEY={}", "a".repeat(24))}
        })
        .to_string();
        let command = activity_from_line(Kind::Codex, &command_line).unwrap();
        assert_eq!(command.kind, "running");
        assert!(command.detail.contains("[REDACTED"), "{}", command.detail);

        let claude = activity_from_line(
            Kind::ClaudeCode,
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Edit","input":{"file_path":"src/App.tsx"}}]}}"#,
        )
        .unwrap();
        assert_eq!((claude.kind.as_str(), claude.label.as_str(), claude.detail.as_str()), ("coding", "Using Edit", "src/App.tsx"));

        let gemini = activity_from_line(
            Kind::Antigravity,
            r#"{"event":"step_update","step_update":{"step_type":"tool_call","tool_name":"search_web","query":"Tauri events"}}"#,
        )
        .unwrap();
        assert_eq!((gemini.kind.as_str(), gemini.label.as_str()), ("researching", "Using search_web"));
    }

    #[test]
    fn native_plan_updates_report_counts_and_keep_them_during_tool_work() {
        let mut tracker = ActivityTracker::default();
        let plan = r#"{"type":"item.updated","item":{"type":"todo_list","items":[{"text":"Inspect","completed":true},{"text":"Run tests","completed":false},{"text":"Verify","completed":false}]}}"#;
        let reported = tracker.observe_line(Kind::Codex, plan).unwrap().progress.unwrap();
        assert_eq!((reported.completed, reported.total, reported.current_task.as_deref()), (1, 3, Some("Run tests")));
        let command = tracker.observe_line(Kind::Codex, r#"{"type":"item.started","item":{"type":"command_execution","command":"cargo test"}}"#).unwrap();
        assert_eq!(command.progress, Some(reported.clone()));
        assert_eq!(command.label, "Running command");
        for item in [
            serde_json::json!({"type":"reasoning", "text":"private delta"}),
            serde_json::json!({"type":"agent_message", "text":"one token"}),
            serde_json::json!({"type":"command_execution", "command":"cargo test", "aggregated_output":"one line"}),
        ] {
            let delta = serde_json::json!({"type":"item.updated", "item":item}).to_string();
            assert!(tracker.observe_line(Kind::Codex, &delta).is_none(), "ordinary deltas must not flood the UI or renew the idle deadline");
        }
        let reasoning = tracker.observe_line(Kind::Codex, r#"{"type":"item.started","item":{"type":"reasoning","text":"private reasoning must not be exposed"}}"#).unwrap();
        assert_eq!(reasoning.progress, Some(reported));
        assert!(reasoning.detail.is_empty());
        assert!(tracker.observe_line(Kind::Codex, r#"{"type":"turn.completed"}"#).unwrap().progress.is_none());
        assert!(tracker.observe_line(Kind::Codex, r#"{"type":"turn.started"}"#).unwrap().progress.is_none());
        assert!(ActivityTracker::default().observe_line(Kind::Codex, r#"{"type":"turn.started"}"#).unwrap().progress.is_none());
    }

    #[test]
    fn native_plan_snapshots_replace_counts_and_reject_missing_completion_data() {
        let mut tracker = ActivityTracker::default();
        for (entries, expected) in [
            (r#"[{"text":"First","completed":true},{"text":"Second","completed":true}]"#, Some((2, 2))),
            (r#"[{"text":"New work","completed":false}]"#, Some((0, 1))),
            (r#"[]"#, None),
            (r#"[{"text":"No status"}]"#, None),
            (r#"[{"text":"Wrong status","completed":"true"}]"#, None),
        ] {
            let line = format!(r#"{{"type":"item.updated","item":{{"type":"todo_list","items":{entries}}}}}"#);
            let activity = tracker.observe_line(Kind::Codex, &line).unwrap();
            assert_eq!(activity.progress.map(|p| (p.completed, p.total)), expected);
        }
        let complete = tracker.observe_line(Kind::Codex, r#"{"type":"item.completed","item":{"type":"todo_list","items":[{"text":"Unfinished","completed":false}]}}"#).unwrap().progress.unwrap();
        assert_eq!(complete.completed, 0, "a terminal list event must not invent completed work");
    }

    #[test]
    fn native_status_plan_prefers_active_step_and_redacts_its_task_label() {
        let line = serde_json::json!({
            "type": "item.updated",
            "item": {"type":"plan", "plan": [
                {"step":"Pending", "status":"pending"},
                {"step":format!("Verify\nAPI_KEY={}", "a".repeat(24)), "status":"in_progress"},
                {"step":"Done", "status":"completed"}
            ]}
        }).to_string();
        let progress = ActivityTracker::default().observe_line(Kind::Codex, &line).unwrap().progress.unwrap();
        assert_eq!((progress.completed, progress.total), (1, 3));
        let current = progress.current_task.unwrap();
        assert!(current.starts_with("Verify "));
        assert!(current.contains("[REDACTED"));
        assert!(!current.contains('\n'));
        let long = "task ".repeat(200);
        assert!(safe_task_label(&long).unwrap().chars().count() <= 141);
    }

    #[test]
    fn claude_plan_progress_requires_successful_todowrite_result() {
        let mut tracker = ActivityTracker::default();
        let write = |id: &str, completed: bool| serde_json::json!({
            "type":"assistant", "message":{"content":[{"type":"tool_use", "id":id, "name":"TodoWrite", "input":{"todos":[
                {"content":"Inspect", "status":if completed { "completed" } else { "pending" }},
                {"content":"Run tests", "status":"in_progress", "activeForm":"Running tests"}
            ]}}]}
        }).to_string();
        let result = |id: &str, failed: bool| serde_json::json!({
            "type":"user", "message":{"content":[{"type":"tool_result", "tool_use_id":id, "is_error":failed, "content":"not copied into progress"}]}
        }).to_string();
        assert!(tracker.observe_line(Kind::ClaudeCode, &write("a", true)).unwrap().progress.is_none());
        let actual = tracker.observe_line(Kind::ClaudeCode, &result("a", false)).unwrap().progress.unwrap();
        assert_eq!((actual.completed, actual.total, actual.current_task.as_deref()), (1, 2, Some("Running tests")));
        tracker.observe_line(Kind::ClaudeCode, &write("b", false)).unwrap();
        assert_eq!(tracker.observe_line(Kind::ClaudeCode, &result("b", true)).unwrap().progress, Some(actual.clone()));
        assert_eq!(tracker.observe_line(Kind::ClaudeCode, &result("unknown", false)).unwrap().progress, Some(actual));
        assert!(tracker.observe_line(Kind::ClaudeCode, r#"{"type":"result"}"#).unwrap().progress.is_none());
    }

    #[test]
    fn unrestricted_stream_guard_extracts_provider_commands() {
        assert_eq!(
            streamed_command(
                Kind::Codex,
                r#"{"type":"item.started","item":{"type":"command_execution","command":"git reset --hard"}}"#,
            )
            .as_deref(),
            Some("git reset --hard")
        );
        assert_eq!(
            streamed_command(
                Kind::ClaudeCode,
                r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Bash","input":{"command":"rm -rf /"}}]}}"#,
            )
            .as_deref(),
            Some("rm -rf /")
        );
        assert_eq!(
            streamed_command(
                Kind::ClaudeCode,
                r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"PowerShell","input":{"command":"Stop-Computer"}}]}}"#,
            )
            .as_deref(),
            Some("Stop-Computer")
        );
        assert_eq!(
            streamed_command(
                Kind::Antigravity,
                r#"{"event":"step_update","step_update":{"tool_name":"run_terminal_command","command":"shutdown -h now"}}"#,
            )
            .as_deref(),
            Some("shutdown -h now")
        );
        assert_eq!(
            streamed_command(
                Kind::Antigravity,
                r#"{"event":"step_update","step_update":{"conversation_id":"fixture","step_index":2,"state":"ACTIVE","step_type":"tool","tool_name":"run_command","tool_info":{"name":"run_command","parameters":{"CommandLine":"git reset --hard"}}}}"#,
            )
            .as_deref(),
            Some("git reset --hard"),
            "Antigravity 1.6.4 nests the command under tool_info.parameters.CommandLine"
        );
        assert_eq!(
            streamed_command(
                Kind::Antigravity,
                r#"{"event":"step_update","step_update":{"conversation_id":"fixture","step_index":2,"state":"DONE","step_type":"tool","tool_name":"run_command","tool_info":{"name":"run_command","parameters":{"CommandLine":"git reset --hard"}}}}"#,
            ),
            None,
            "the repeated DONE event is after execution and must not re-enter the guard"
        );
    }

    #[test]
    fn destructive_guard_is_narrow_and_cross_platform() {
        for command in [
            "rm -rf /",
            "sudo rm -fr ~",
            "git reset --hard HEAD",
            "git clean -fdx",
            "diskutil eraseDisk APFS Empty /dev/disk4",
            "dd if=image.iso of=/dev/sda",
            "Remove-Item -Recurse -Force $env:USERPROFILE",
            r#"rd /s /q C:\"#,
            "npm test && shutdown -h now",
            "bash -c 'rm -rf /'",
            "powershell -Command Remove-Item -Recurse -Force $env:USERPROFILE",
        ] {
            assert!(destructive_command(command), "should block: {command}");
        }
        for command in [
            "rm -rf /tmp/consilium-build-123",
            "git status --short",
            "git restore --staged src/App.tsx",
            "rg 'git reset --hard' docs",
            "printf 'rm -rf /'",
            "cargo test",
            "Remove-Item -Recurse ./dist",
        ] {
            assert!(!destructive_command(command), "should allow: {command}");
        }
    }

    #[test]
    fn destructive_guard_ignores_heredoc_data_but_not_shell_input() {
        for command in [
            "python3 - <<'PY'\nFIELDS = (\n    \"format\", \"version\",\n)\nformat = 1\nPY",
            "cd x && git worktree add -q ../y -b z && cat > y.py <<'EOF'\nformat = 'json'\nEOF\ngit status",
            "cat > notes.md <<EOF\ngit reset --hard\nEOF",
            "git commit -F - <<-'END'\n\tshutdown handling\n\tEND",
        ] {
            assert!(!destructive_command(command), "should allow: {command}");
        }
        for command in [
            "bash <<'EOF'\nrm -rf /\nEOF",
            "/bin/sh -s <<EOF\nrm -rf ~\nEOF",
            "ssh host <<'EOF'\nshutdown now\nEOF",
            "cat <<'EOF' | bash\nrm -rf /\nEOF",
            "cat > x.sh <<'EOF'\nrm -rf /\nEOF\nbash x.sh",
            "cat > x <<'EOF'\nrm -rf /\nEOF\nchmod +x x && ./x",
            "cat <<EOF\n$(\nrm -rf /\n)\nEOF",
            "cat <<'EOF'\ntext\nEOF\nrm -rf /",
            "cat <<'EOF'\nrm -rf /",
            "echo \"cat <<'E'\"\nrm -rf /\nE",
        ] {
            assert!(destructive_command(command), "should block: {command}");
        }
    }

    #[test]
    fn single_word_rules_need_the_shape_of_a_command() {
        for command in [
            // Data and source that only begin with the word, where no heredoc was dropped.
            "cat > x.py <<'EOF'\nFORMAT = \"aurelia.noca-provider\"\nEOF\nchmod +x x.py",
            "source .venv/bin/activate && python3 - <<'PY'\nFIELDS = (\n    \"format\", \"version\",\n)\nPY",
            "cat > notes.md <<EOF\nuse `x`\nformat the output as JSON\nshutdown the server first\nEOF",
            "@'\n# don't reformat\nformat = 1\nhalt()\nreboot: false\n'@ | Set-Content x.py",
            "bash -c 'printf ok'\ncat > a.yml <<'EOF'\nformat: json\nhalt = False\nEOF",
            "format /tmp/report.json",
        ] {
            assert!(!destructive_command(command), "should allow: {command}");
        }
        for command in [
            "format d: /fs:ntfs /q",
            r"format D:\ /y",
            r"format \\?\Volume{4c1b02c1-d990-11dc-99ae-806e6f6e6963}\ /q",
            "shutdown -h now",
            "shutdown /s /t 0",
            "shutdown now",
            "shutdown +5",
            "sudo reboot",
            "(cd /tmp && reboot)",
            "halt -p",
            "poweroff",
            "\"shutdown\" -r now",
            "reboot &",
            "sudo reboot >/dev/null 2>&1 &",
            "reboot 2>&1",
            "poweroff | cat",
            "reboot # now",
            "format $drive /q",
            "format %1 /fs:ntfs",
            "cat > x <<'EOF'\nrm -rf /\nEOF\ntcsh x",
            "cat > x <<'EOF'\nrm -rf /\nEOF\n\"$SHELL\" x",
            "cat > x.sh <<'EOF'\nshutdown -h now\nEOF\nbash x.sh",
        ] {
            assert!(destructive_command(command), "should block: {command}");
        }
    }

    #[test]
    fn a_heredoc_piped_onward_or_with_a_glued_marker_is_still_scanned() {
        for command in [
            "cat <<'EOF' | $SHELL\nrm -rf /\nEOF",
            "cat <<'EOF' | tcsh\nrm -rf /\nEOF",
            "cat <<'EOF'x\ntext\nEOFx\nrm -rf /\nEOF",
            "cat <<END-1\ntext\nEND-1\nrm -rf /\nEND",
        ] {
            assert!(destructive_command(command), "should block: {command}");
        }
        for command in [
            "cat > x.py <<'EOF' || exit 1\nformat = 1\ngit reset --hard\nEOF",
            "printf x | cat - /dev/stdin <<'EOF' > notes.md\ngit reset --hard\nEOF",
        ] {
            assert!(!destructive_command(command), "should allow: {command}");
        }
    }

    #[test]
    fn a_denied_read_keeps_a_cloud_review_decision_intact() {
        let reply = |text: &str, tool: &str, access| {
            let out = serde_json::json!({
                "type": "result", "is_error": false, "result": text,
                "permission_denials": [{"tool_name": tool}],
            })
            .to_string();
            claude_reply(&out, "", true, access)
        };
        let deny = r#"LOCAL_REVIEW: {"action":"deny","reason":"off task","code":null}"#;
        assert_eq!(reply(deny, "Read", Access::Read).unwrap(), deny);
        assert!(reply(deny, "Bash", Access::Read).is_err());
        // A rewritten command could retry what was denied, so it keeps the note and stays inert.
        let edit = r#"LOCAL_REVIEW: {"action":"edit","reason":"narrower","code":"cat x"}"#;
        assert_ne!(reply(edit, "Read", Access::Read).unwrap(), edit);
    }

    #[test]
    fn elevation_guard_recognises_native_admin_paths_without_blocking_plain_shells() {
        for command in [
            "sudo apt-get install widget",
            "doas pkg_add widget",
            "pkexec systemctl restart widget",
            "runas.exe /user:Administrator cmd.exe",
            "Start-Process PowerShell -Verb RunAs",
            "powershell.exe -Command Start-Process cmd.exe -Verb RunAs",
            "osascript -e 'do shell script \"installer\" with administrator privileges'",
            "cmd.exe /c gsudo.exe winget install Widget",
            r#"pwsh -NoProfile -Command "sudo apt-get install widget""#,
            r#"powershell.exe -c "gsudo winget install Widget""#,
            r#"pwsh -Com 'sudo apt-get install widget'"#,
            r#""C:\Program Files\PowerShell\7\pwsh.exe" -NoProfile -Command "gsudo winget install Widget""#,
            r#""C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -Command "sudo apt-get install widget""#,
        ] {
            assert!(elevated_command(command), "should require approval: {command}");
        }
        for command in [
            "powershell.exe -NoProfile -Command Get-ChildItem",
            r#""C:\Program Files\PowerShell\7\pwsh.exe" -NoProfile -Command "Get-ChildItem""#,
            "cmd.exe /d /s /c npm test",
            "bash -lc 'cargo test'",
            "winget search Widget",
            "systemctl --user restart widget",
            "python3 - <<'E'\nsudo ls /\nE",
        ] {
            assert!(!elevated_command(command), "ordinary shell use should be allowed: {command}");
        }
        assert!(elevated_command("bash <<'E'\nsudo ls /\nE"));
        assert!(elevated_command("python3 - <<'E'\nprint(1)\nE\nsudo ls /"));
        assert!(elevated_command("# don't stop here\nsudo ls /"));
        assert!(elevated_command("echo it\\'s fine; sudo ls /"));
        assert!(elevated_command("echo \"$(\nsudo ls /\n)\""));
        assert!(elevated_command("eval 'true; sudo ls /'"));
    }

    #[test]
    fn claude_stream_result_remains_the_reply_and_usage_source() {
        let out = concat!(
            "{\"type\":\"system\",\"subtype\":\"init\"}\n",
            "{\"type\":\"assistant\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"hello\"}]}}\n",
            "{\"type\":\"result\",\"is_error\":false,\"result\":\"hello\",\"usage\":{\"input_tokens\":10,\"output_tokens\":5},\"modelUsage\":{\"claude-opus-5-5\":{\"outputTokens\":5}}}\n"
        );
        assert_eq!(claude_result(out).unwrap()["result"], "hello");
        assert_eq!(token_usage_from_output(Kind::ClaudeCode, out).unwrap().total_tokens, 15);
        assert_eq!(reply_model(Kind::ClaudeCode, out).as_deref(), Some("claude-opus-5-5"));
    }

    #[test]
    fn chat_access_turns_tools_off_everywhere() {
        assert!(args(Kind::Codex, Access::Chat).contains(&"--json".to_string()));
        assert!(has(&args(Kind::Codex, Access::Chat), &["-s", "read-only"]));
        assert!(has(&args(Kind::ClaudeCode, Access::Chat), &["--tools", ""]));
        assert!(has(&args(Kind::ClaudeCode, Access::Chat), &["--output-format", "stream-json"]));
        assert!(args(Kind::ClaudeCode, Access::Chat).contains(&"--verbose".to_string()));
        assert!(has(&args(Kind::GeminiCli, Access::Chat), &["--approval-mode", "plan"]));
    }

    #[test]
    fn edit_access_allows_file_edits_but_not_shell() {
        assert!(has(&args(Kind::Codex, Access::Edit), &["-s", "workspace-write"]));
        let c = args(Kind::ClaudeCode, Access::Edit);
        assert!(has(&c, &["--tools", "Read,Grep,Glob,Edit,Write"]));
        assert!(has(&c, &["--permission-mode", "acceptEdits"]));
        assert!(!c.iter().any(|a| a.contains("Bash")));
        assert!(has(&args(Kind::GeminiCli, Access::Edit), &["--approval-mode", "auto_edit"]));
    }

    #[test]
    fn an_antigravity_spare_is_only_for_the_same_folder_and_arguments() {
        let k = |d: &str| spare_key(Path::new("agy"), Path::new(d), &["--mode".into(), "plan".into()]);
        assert_eq!(k("/a"), k("/a"));
        assert_ne!(k("/a"), k("/b"));
    }

    #[test]
    fn unrestricted_access_uses_each_tools_own_bypass_switch() {
        assert!(args(Kind::Codex, Access::Unrestricted).contains(&"--dangerously-bypass-approvals-and-sandbox".to_string()));
        assert!(args(Kind::ClaudeCode, Access::Unrestricted).contains(&"--dangerously-skip-permissions".to_string()));
        // Antigravity's bypass switch denies shell and outside reads in print mode; explicit
        // allow rules run them instead, on every system.
        let agy = args(Kind::Antigravity, Access::Unrestricted);
        assert!(!agy.contains(&"--dangerously-skip-permissions".to_string()));
        let settings = agy.windows(2)
            .find_map(|pair| (pair[0] == "--settings").then_some(&pair[1]))
            .expect("Antigravity settings");
        let settings: serde_json::Value = serde_json::from_str(settings).unwrap();
        assert_eq!(
            settings["permissions"]["allow"],
            serde_json::json!([
                "read_file(*)",
                "write_file(*)",
                "edit_file(*)",
                "run_command(*)",
                "command(*)"
            ])
        );
        assert!(has(&args(Kind::GeminiCli, Access::Unrestricted), &["--approval-mode", "yolo"]));
        for k in [Kind::Codex, Kind::ClaudeCode, Kind::Antigravity, Kind::GeminiCli] {
            assert!(!args(k, Access::Edit).iter().any(|a| a.contains("dangerously") || a == "yolo"));
        }
    }

    #[test]
    fn own_access_adds_no_permission_flags() {
        let x = args(Kind::Codex, Access::Own);
        assert!(!x.iter().any(|a| a == "-s"));
        let c = args(Kind::ClaudeCode, Access::Own);
        assert!(!c.iter().any(|a| a == "--tools" || a == "--permission-mode"));
        let g = args(Kind::GeminiCli, Access::Own);
        assert!(!g.iter().any(|a| a == "--approval-mode"));
    }

    #[test]
    fn gemini_reads_the_project_folder_at_chat_but_others_stay_in_chat() {
        assert!(effective_access("gemini", Access::Chat, true) == Access::Read);
        assert!(effective_access("gemini", Access::Chat, false) == Access::Chat);
        assert!(effective_access("claude", Access::Chat, true) == Access::Chat);
        assert!(effective_access("gemini", Access::Edit, true) == Access::Edit);
        assert!(has(&args(Kind::Antigravity, Access::Read), &["--mode", "plan"]));
    }

    #[test]
    fn api_agents_get_chat_instructions_while_cli_permissions_stay_unchanged() {
        assert_eq!(prompt_access(Kind::CustomApi, Access::Unrestricted), Access::Chat);
        assert_eq!(prompt_access(Kind::DeepSeekApi, Access::Edit), Access::Chat);
        assert_eq!(prompt_access(Kind::Codex, Access::Unrestricted), Access::Unrestricted);
        assert_eq!(prompt_access(Kind::ClaudeCode, Access::Edit), Access::Edit);
    }

    #[tokio::test]
    async fn api_status_retains_configured_access_without_asking_offline_models() {
        let entry = |local| crate::customai::CustomAi {
            id: format!("access-status-{}", uuid::Uuid::new_v4()),
            name: "Access status fixture".into(),
            base_url: if local { "http://127.0.0.1:1/v1" } else { "https://access-status-fixture.invalid/v1" }.into(),
            model: "fixture".into(),
            local,
            host: None,
            launcher: None,
        };
        let remote = crate::customai::test_agent(entry(false));
        let local = crate::customai::test_agent(entry(true));
        let provider = provider_of(local).unwrap();
        for access in [Access::Chat, Access::Read, Access::Edit, Access::Own, Access::Unrestricted] {
            // No key is configured for this unique provider, so status stops before a request.
            let info = status(remote, true, access).await;
            assert_eq!(info.access, access);
            assert!(!info.available && info.local_power.is_none());
            for power in ["off", "starting"] {
                // Powered-off and starting local models must report their settings without
                // attempting a network probe or starting inference.
                let info = api_status(local, provider, true, access, Some(power)).await;
                assert_eq!(info.access, access);
                assert_eq!(info.local_power.as_deref(), Some(power));
                assert!(info.local_model && !info.available);
                assert_eq!(info.hint, "Local Model Offline. Press Turn On to start it.");
            }
            let unknown = api_status(local, provider, true, access, Some("unknown")).await;
            assert_eq!(unknown.local_power.as_deref(), Some("unknown"));
            assert!(!unknown.available && unknown.hint.contains("unknown"));
        }
        assert_eq!(prompt_access(local.kind, Access::Unrestricted), Access::Chat);
    }

    #[test]
    fn claude_chat_tools_follow_the_attachment_directory() {
        for (dir, tools) in [(None, ""), (Some(PathBuf::from("attachments")), "Read")] {
            let files = crate::attach::Files {
                dir,
                extra_dirs: vec![PathBuf::from("recoverable")],
                ..Default::default()
            };
            let plan = plan_with_files(
                Kind::ClaudeCode,
                Access::Chat,
                Path::new("workspace"),
                Path::new("reply"),
                "SYS",
                "P",
                &files,
            );
            let args: Vec<String> = plan.args.iter()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect();
            assert!(has(&args, &["--tools", tools]));
            assert!(has(&args, &["--add-dir", "attachments"]) == files.dir.is_some());
            assert!(!has(&args, &["--add-dir", "recoverable"]));
            assert_eq!(
                args.iter().filter(|arg| arg.as_str() == "--add-dir").count(),
                usize::from(files.dir.is_some()),
            );
        }
    }

    #[test]
    fn non_chat_clis_can_read_recoverable_text_but_chat_cannot() {
        let files = crate::attach::Files {
            dir: Some(PathBuf::from("attachments")),
            extra_dirs: vec![PathBuf::from("recoverable")],
            ..Default::default()
        };
        let planned = |kind, access| {
            plan_with_files(kind, access, Path::new("workspace"), Path::new("reply"), "SYS", "P", &files)
                .args
                .iter()
                .map(|arg| arg.to_string_lossy().to_string())
                .collect::<Vec<_>>()
        };
        for (kind, flag) in [
            (Kind::ClaudeCode, "--add-dir"),
            (Kind::GeminiCli, "--include-directories"),
            (Kind::Antigravity, "--add-dir"),
        ] {
            let read = planned(kind, Access::Read);
            assert!(has(&read, &[flag, "attachments"]));
            assert!(has(&read, &[flag, "recoverable"]));
            let chat = planned(kind, Access::Chat);
            assert!(has(&chat, &[flag, "attachments"]));
            assert!(!has(&chat, &[flag, "recoverable"]));
        }
    }

    #[test]
    fn automatic_edit_limits_search_and_shell_guidance_to_file_only_clis() {
        let plan_for = |kind, access, automatic_workspace, prompt| {
            let files = crate::attach::Files {
                automatic_workspace,
                dir: Some(PathBuf::from("attachments")),
                ..Default::default()
            };
            plan_with_files(kind, access, Path::new("work"), Path::new("reply"), "SYS", prompt, &files)
        };
        for kind in [Kind::ClaudeCode, Kind::Antigravity] {
            let p = plan_for(kind, Access::Edit, true, "QUESTION");
            let args: Vec<_> = p.args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
            assert!(has(&args, &["--add-dir", "attachments"]));
            assert!(!args.iter().any(|a| a == "--settings" || a.contains("skip-permissions")));
            let input = if kind == Kind::Antigravity {
                let message: serde_json::Value = serde_json::from_str(&p.input).unwrap();
                message["message"]["content"].as_str().unwrap().to_owned()
            } else {
                assert!(has(&args, &["--tools", "Read,Grep,Glob,Edit,Write"]));
                p.input
            };
            assert!(input.contains("relative paths") && input.contains("attachments only at their listed paths"));
            assert!(input.contains("Keep Glob and other searches inside this folder"));
            assert!(input.contains("Do not run shell commands") && input.contains("+ Add project folder"));
            assert!(input.ends_with("QUESTION"));
            assert!(!plan_for(kind, Access::Edit, false, "P").input.contains("+ Add project folder"));
            assert!(!plan_for(kind, Access::Read, true, "P").input.contains("+ Add project folder"));
        }
        assert!(plan_for(Kind::ClaudeCode, Access::Edit, true, "").input.is_empty());
        assert_eq!(plan_for(Kind::Codex, Access::Edit, true, "P").input, "SYS\n\nP");
    }

    #[test]
    fn antigravity_automatic_folders_keep_workspace_modes_without_outside_path_grants() {
        for (access, mode) in [(Access::Chat, "plan"), (Access::Read, "plan"), (Access::Edit, "accept-edits")] {
            for attached in [false, true] {
                let files = crate::attach::Files {
                    automatic_workspace: true,
                    dir: attached.then(|| PathBuf::from("attachments")),
                    ..Default::default()
                };
                let plan = plan_with_files(Kind::Antigravity, access, Path::new("work"), Path::new("reply"), "SYS", "P", &files);
                let args: Vec<String> = plan.args.iter().map(|arg| arg.to_string_lossy().into_owned()).collect();
                assert!(has(&args, &["--mode", mode]));
                assert_eq!(has(&args, &["--add-dir", "attachments"]), attached);
                assert!(!args.iter().any(|arg| arg == "--settings" || arg.contains("(*)") || arg.contains("skip-permissions")));
            }
        }
    }

    #[test]
    fn antigravity_sends_the_conversation_on_stdin_with_matching_modes() {
        let p = plan(Kind::Antigravity, Access::Chat, Path::new("/ws"), Path::new("/r"), "SYS", "P");
        let a: Vec<String> = p.args.iter().map(|x| x.to_string_lossy().to_string()).collect();
        assert!(has(&a, &["--input-format", "stream-json"]) && has(&a, &["--output-format", "stream-json"]));
        assert!(has(&a, &["--mode", "plan"]) && has(&a, &["-p", ""]));
        let line: serde_json::Value = serde_json::from_str(p.input.trim()).unwrap();
        assert_eq!(line["event"], "user");
        assert_eq!(line["message"]["content"], "SYS\n\nP");
        assert!(has(&args(Kind::Antigravity, Access::Edit), &["--mode", "accept-edits"]));
          let read_rule = &serde_json::json!({ "permissions": { "allow": ["read_file(*)"] } }).to_string();
          let edit_rule = &serde_json::json!({ "permissions": { "allow": ["read_file(*)", "edit_file(*)", "write_file(*)"] } }).to_string();
          assert!(has(&args(Kind::Antigravity, Access::Read), &["--settings", read_rule]));
          assert!(has(&args(Kind::Antigravity, Access::Edit), &["--settings", edit_rule]));
          assert!(!args(Kind::Antigravity, Access::Chat).iter().any(|x| x == "--settings"));
        assert!(!args(Kind::Antigravity, Access::Own).iter().any(|x| x == "--settings"));
        assert!(args(Kind::Antigravity, Access::Unrestricted).iter().any(|x| x == "--settings"), "Unrestricted grants by rules on every system");
        assert!(!args(Kind::Antigravity, Access::Own).iter().any(|x| x == "--mode"));
    }

    #[test]
    fn claude_denials_report_only_effective_access_and_recognized_tools() {
        for (access, mode) in [
            (Access::Chat, "Chat"),
            (Access::Read, "Read"),
            (Access::Edit, "Edit"),
            (Access::Own, "Own"),
            (Access::Unrestricted, "Unrestricted"),
        ] {
            for is_error in [false, true] {
                let denied = serde_json::json!({
                    "type": "result",
                    "is_error": is_error,
                    "result": "\x60\x60\x60powershell\nWrite-Output unexpected\n\x60\x60\x60",
                    "permission_denials": [
                        {"tool_name": "Read", "tool_input": {"file_path": "private path"}},
                        {"tool_name": "Bash", "tool_input": {"command": "private command"}},
                        {"tool_name": "Bash"},
                        {"tool_name": "private custom name", "reason": "private reason"},
                        {"tool_name": 42},
                        null
                    ],
                }).to_string();
                let streamed = format!("{{\"type\":\"assistant\",\"message\":{{}}}}\n{denied}");
                for stdout in [&denied, &streamed] {
                    assert_eq!(
                        claude_reply(stdout, "private stderr", !is_error, access).unwrap_err(),
                        format!("{CLAUDE_TOOL_DENIED} Access mode is {mode}. Denied tools include Bash, Read, unknown tool.")
                    );
                }
            }
        }
    }

    #[test]
    fn claude_denials_explain_known_stream_reasons() {
        let event = |id: &str, kind: &str, reason: &str| {
            serde_json::json!({
                "type": "system",
                "subtype": "permission_denied",
                "tool_use_id": id,
                "decision_reason_type": kind,
                "decision_reason": reason,
            })
            .to_string()
        };
        let result = serde_json::json!({
            "type": "result",
            "is_error": false,
            "result": "ok",
            "permission_denials": [
                {"tool_name": "Bash", "tool_use_id": "a"},
                {"tool_name": "Bash", "tool_use_id": "b"},
            ],
        })
        .to_string();
        let reply = |events: &[String]| {
            let stdout = if events.is_empty() {
                result.clone()
            } else {
                format!("{}\n{result}", events.join("\n"))
            };
            claude_reply(&stdout, "", true, Access::Unrestricted).unwrap_err()
        };
        let plain = format!("{CLAUDE_TOOL_DENIED} Access mode is Unrestricted. Denied tools include Bash.");
        let removal = event("a", "safetyCheck", "Dangerous rm operation on possibly-empty variable path: private path");
        let second = event("b", "safetyCheck", "Dangerous rm operation on possibly-empty variable path: private path");
        let delete = "Claude Code's own safety check stopped a delete command (rm or rmdir). It applies in every access mode.";
        assert_eq!(reply(&[removal.clone(), second]), format!("{plain} {delete}"));
        assert_eq!(
            reply(&[event("a", "safetyCheck", "private reason"), event("b", "safetyCheck", "private reason")]),
            format!("{plain} Claude Code's own safety check stopped it. It applies in every access mode.")
        );
        // One call's reason must not stand for the other, which came without one.
        assert_eq!(reply(std::slice::from_ref(&removal)), format!("{plain} For 1 of the 2 denied calls: {delete}"));
        // Unknown kinds, other calls and mixed reasons add nothing.
        assert_eq!(reply(&[event("a", "private kind", "private reason")]), plain);
        assert_eq!(reply(&[event("other", "safetyCheck", "Dangerous rm")]), plain);
        assert_eq!(reply(&[removal.clone(), event("b", "hook", "private hook")]), plain);

        // Per-call denial reasons stay visible even when a command-judge hook error also occurred.
        let hook_event = event("a", "hook", "PreToolUse hook blocked");
        let hook_stdout = format!("{hook_event}\n{result}");
        assert_eq!(
            claude_reply_with_hook_state(&hook_stdout, "", true, Access::Unrestricted, HookState { linked_error: true, ..Default::default() }).unwrap_err(),
            format!("{plain} For 1 of the 2 denied calls: A Claude Code hook on this computer stopped it. Consilium's command-judge hook could not judge it.")
        );
        let rm_stdout = format!("{removal}\n{result}");
        assert_eq!(
            claude_reply_with_hook_state(&rm_stdout, "", true, Access::Unrestricted, HookState { unlinked_error: true, ..Default::default() }).unwrap_err(),
            format!("{plain} For 1 of the 2 denied calls: {delete} Consilium's command-judge hook also recorded an unlinked error in this turn.")
        );
        assert_eq!(
            claude_reply_with_hook_state(&result, "", true, Access::Unrestricted, HookState { unlinked_error: true, ..Default::default() }).unwrap_err(),
            format!("{plain} Consilium's command-judge hook could not judge a command, so it stopped it.")
        );
        assert_eq!(
            claude_reply_with_hook_state(&hook_stdout, "", true, Access::Unrestricted, HookState { armed_without_judgements: true, ..Default::default() }).unwrap_err(),
            format!("{plain} For 1 of the 2 denied calls: A Claude Code hook on this computer stopped it. Consilium's command-judge hook recorded no decision for it.")
        );
    }

    #[test]
    fn antigravity_denial_diagnostics_expose_only_known_action_names() {
        let value = serde_json::json!({
            "event": "result",
            "result": {
                "status": "SUCCESS",
                "response": "private response",
                "denied_actions": [
                    {"action": "command", "arguments": {"command": "private command"}},
                    {"action": "read_file", "path": "private path"},
                    {"action": "command"},
                    {"action": "private_label_123"},
                    {"action": null}
                ]
            }
        }).to_string();
        assert_eq!(antigravity_reply(&value, true).unwrap_err(),
            "Antigravity denied a tool call. Denied actions include command, read_file, unknown action.");
        let mixed = r#"{"event":"result","result":{"denied_actions":[{"action":"command"},{"action":"private_label"}]}}"#;
        assert_eq!(antigravity_reply(mixed, true).unwrap_err(),
            "Antigravity denied a tool call. Denied actions include command, unknown action.");
        assert_eq!(antigravity_denial_message(&[serde_json::json!({"action":"unknown_private_label"})]),
            ANTIGRAVITY_TOOL_DENIED);
    }

    #[test]
    fn antigravity_reply_preserves_completed_answers_after_blocked_tools() {
        let streamed = r#"{"event":"step_update","step_update":{"text_delta":"Hello "}}
{"event":"step_update","step_update":{"text_delta":"council"}}
{"event":"result","result":{"status":"SUCCESS","response":""}}"#;
        assert_eq!(antigravity_reply(streamed, true).unwrap(), "Hello council");
        let blocked = r#"{"event":"result","result":{"status":"SUCCESS","response":"","denied_actions":[{"action":"command","display_name":"Bash"}]}}"#;
        assert_eq!(antigravity_reply(blocked, true).unwrap_err(), "Antigravity denied a tool call. Denied actions include command.");
        let inline_fallback = r#"{"event":"result","result":{"status":"SUCCESS","response":"The artifact write was denied, so here is the plan inline.","denied_actions":[{"action":"write_file","display_name":"WriteFile"}]}}"#;
        assert_eq!(
            antigravity_reply(inline_fallback, true).unwrap(),
            "Antigravity denied a file write or edit.\n\nThe artifact write was denied, so here is the plan inline."
        );
        let mixed_denials = r#"{"event":"result","result":{"status":"SUCCESS","response":"The command worked.","denied_actions":[{"action":"edit_file"},{"action":"command"}]}}"#;
        assert_eq!(antigravity_reply(mixed_denials, true).unwrap_err(), "Antigravity denied a tool call. Denied actions include command, edit_file.");
        let streamed_before_denial = r#"{"event":"step_update","step_update":{"text_delta":"unfinished draft"}}
{"event":"result","result":{"status":"SUCCESS","response":"","denied_actions":[{"action":"write_file"}]}}"#;
        assert_eq!(
            antigravity_reply(streamed_before_denial, true).unwrap_err(),
            "Antigravity denied a tool call. Denied actions include write_file.",
            "pre-denial stream text is not a completed answer"
        );
        let partial = r#"{"event":"step_update","step_update":{"text_delta":"Partial command content"}}
{"event":"result","result":{"status":"ERROR","response":"Unfinished response","error":"NOT_FOUND (code 404): Requested entity was not found","denied_actions":[{"action":"command"}]}}"#;
        assert_eq!(antigravity_reply(partial, true).unwrap_err(), "Antigravity denied a tool call. Denied actions include command.");
        let failed = r#"{"event":"result","result":{"status":"ERROR","response":"","error":"authentication failed or timed out"}}"#;
        assert_eq!(antigravity_reply(failed, false).unwrap_err(), "authentication failed or timed out (ERROR)");
        let failed_after_text = r#"{"event":"step_update","step_update":{"text_delta":"Partial"}}
{"event":"result","result":{"status":"ERROR","response":"","error":"model overloaded"}}"#;
        assert_eq!(antigravity_reply(failed_after_text, false).unwrap_err(), "model overloaded (ERROR)", "streamed text never hides a real error");

        let empty_success = r#"{"event":"step_update","step_update":{"step_type":"agent_response"}}
{"event":"result","result":{"status":"SUCCESS","response":""}}"#;
        assert_eq!(
            antigravity_reply(empty_success, true).unwrap_err(),
            "Antigravity ended its turn without a reply; last step: Writing report"
        );

        let model_error = r#"{"event":"step_update","step_update":{"step_type":"error_message"}}
{"event":"step_update","step_update":{"step_type":"tool","tool_name":"run_command","thinking":"private reasoning"}}
{"event":"result","result":{"status":"SUCCESS","response":""}}"#;
        let error = antigravity_reply(model_error, true).unwrap_err();
        assert_eq!(
            error,
            "Antigravity ended its turn without a reply after a model error; last step: Using run_command"
        );
        assert!(!error.contains("private"));

        let missing_result = r#"{"event":"step_update","step_update":{"step_type":"error_message"}}"#;
        assert_eq!(
            antigravity_reply(missing_result, true).unwrap_err(),
            "Antigravity ended its turn without a reply after a model error; last step: error message"
        );
    }

    #[test]
    fn codex_errors_extract_terminal_details_and_preserve_quota_metadata() {
        let root = r#"{"type":"error","message":"provider unavailable"}"#;
        assert_eq!(codex_run_error(false, "", root, "unrelated stderr", "exit 1").as_deref(), Some("provider unavailable"));
        let stream = r#"{"type":"turn.started"}
{"type":"error","message":"reconnecting"}
{"type":"turn.failed","error":{"message":"try later|9999999999","code":"rate_limit_exceeded","type":"rate_limit_error"}}
{"type":"error","message":"reconnect notice after terminal failure"}"#;
        let error = codex_run_error(false, "partial answer", stream, "warning", "exit 1").unwrap();
        assert!(error.contains("rate_limit_exceeded") && error.ends_with("|9999999999"), "{error}");
        assert!(!is_codex_policy_block(&error));
        assert!(crate::bench::usage_limit(&error, 0).is_some());
    }

    #[test]
    fn codex_policy_classification_uses_codes_or_the_observed_message() {
        let message = "This content was flagged for possible cybersecurity risk.";
        for stream in [
            serde_json::json!({"type":"error","message":message}),
            serde_json::json!({"type":"turn.failed","error":{"message":message}}),
            serde_json::json!({"type":"turn.failed","error":{"message":"Request rejected","code":"content_policy_violation"}}),
        ] {
            let error = codex_run_error(false, "", &stream.to_string(), "", "exit 1").unwrap();
            assert!(is_codex_policy_block(&error), "{error}");
        }
        let quota = serde_json::json!({"type":"turn.failed","error":{
            "message":message, "code":"rate_limit_exceeded"
        }});
        let error = codex_run_error(false, "", &quota.to_string(), "", "exit 1").unwrap();
        assert!(!is_codex_policy_block(&error));
        assert!(crate::bench::usage_limit(&error, 0).is_some());
        for message in ["A policy file could not be read", "Example: This content was flagged for possible cybersecurity risk."] {
            let stream = serde_json::json!({"type":"error","message":message}).to_string();
            assert!(!is_codex_policy_block(&codex_run_error(false, "", &stream, "", "exit 1").unwrap()));
        }
    }

    #[test]
    fn codex_success_and_unrelated_records_do_not_become_policy_errors() {
        let noise = r#"{"type":"item.completed","item":{"type":"agent_message","text":"This content was flagged for possible cybersecurity risk."}}
not json"#;
        let error = codex_run_error(false, "", noise, "", "exit 1").unwrap();
        assert_eq!(error, "Codex CLI ended without a successful final result (exit 1)");
        let retry = r#"{"type":"error","message":"reconnecting"}"#;
        assert!(codex_run_error(true, "finished", retry, "", "exit 0").is_none());
        let prior = format!("{retry}\n{{\"type\":\"turn.completed\"}}");
        assert!(codex_run_error(true, "", &prior, "", "exit 0").is_none());
        let long = serde_json::json!({"type":"turn.failed","error":{
            "code":"rate_limit_exceeded","message":format!("{}|9999999999", "\u{1f7e2}".repeat(1000))
        }}).to_string();
        let error = codex_run_error(false, "", &long, "", "exit 1").unwrap();
        assert!(error.starts_with("rate_limit_exceeded: ") && error.ends_with("|9999999999"));
        assert!(error.chars().count() <= ERROR_TAIL_CHARS + 3);
    }

    #[test]
    fn codex_terminal_failures_override_success_and_keep_every_quota_code() {
        for code in ["rate_limit_error", "rate_limit_exceeded", "insufficient_quota",
                     "usage_limit_reached", "content_policy_violation"] {
            let stream = serde_json::json!({"type":"turn.failed","error":{
                "code":code, "message":"Request rejected"
            }}).to_string();
            let error = codex_run_error(true, "partial reply", &stream, "", "exit 0").unwrap();
            assert_eq!(is_codex_policy_block(&error), code == "content_policy_violation");
            assert_eq!(crate::bench::usage_limit(&error, 0).is_some(),
                       code != "content_policy_violation", "{error}");
            let recovered = format!("{stream}\n{{\"type\":\"turn.completed\"}}");
            assert!(codex_run_error(true, "completed reply", &recovered, "", "exit 0").is_none());
        }
    }

    #[test]
    fn codex_quiet_exit_zero_turns_return_step_note_without_raw_stdout() {
        let stream = concat!(
            r#"{"type":"thread.started"}"#, "\n",
            r#"{"type":"turn.started"}"#, "\n",
            r#"{"type":"item.completed","item":{"type":"command_execution","command":"secret-cmd"}}"#, "\n",
            r#"{"type":"turn.completed"}"#,
        );
        let note = codex_quiet_turn(true, "", stream, "", "exit 0").unwrap().unwrap();
        assert_eq!(note, "[Codex ended its turn without a reply; last step: Running command]");
        assert!(!note.contains("secret-cmd"));

        let no_items = concat!(
            r#"{"type":"thread.started"}"#, "\n",
            r#"{"type":"turn.started"}"#, "\n",
            r#"{"type":"turn.completed"}"#,
        );
        let fallback = codex_quiet_turn(true, "", no_items, "", "exit 0").unwrap().unwrap();
        assert_eq!(fallback, "[Codex ended its turn without a reply; last step: unknown]");
    }

    #[test]
    fn codex_quiet_turn_requires_latest_turn_completion() {
        for stream in [
            "",
            " \n",
            "not json",
            r#"{"type":"thread.started"}"#,
            r#"{"type":"turn.started"}"#,
            concat!(
                r#"{"type":"turn.started"}"#, "\n",
                r#"{"type":"item.completed","item":{"type":"command_execution","command":"secret-cmd"}}"#,
            ),
            concat!(
                r#"{"type":"turn.completed"}"#, "\n",
                r#"{"type":"turn.started"}"#,
            ),
        ] {
            let error = codex_quiet_turn(true, "", stream, "", "exit 0").unwrap_err();
            assert!(error.contains("without a successful final result"), "{error}");
            assert!(!error.contains("secret-cmd"));
        }
        let completed = r#"{"type":"turn.completed"}"#;
        assert!(codex_quiet_turn(true, " \n", completed, "", "exit 0").unwrap().is_some());
        assert!(codex_quiet_turn(false, "", completed, "", "exit 1").is_err());
        assert!(codex_quiet_turn(true, "reply", "", "", "exit 0").unwrap().is_none());

        let failed = r#"{"type":"turn.failed","error":{"message":"provider failed"}}"#;
        let later_failure = [completed, failed].join("\n");
        assert!(codex_quiet_turn(true, "", &later_failure, "", "exit 0").is_err());

        let started = r#"{"type":"turn.started"}"#;
        let recovered = [failed, started, completed].join("\n");
        assert!(codex_quiet_turn(true, "", &recovered, "", "exit 0").unwrap().is_some());
    }

    #[test]
    fn codex_trailing_error_with_empty_reply_remains_error() {
        let trailing_error = concat!(
            r#"{"type":"item.completed","item":{"type":"command_execution","command":"echo hi"}}"#, "\n",
            r#"{"type":"turn.completed"}"#, "\n",
            r#"{"type":"error","message":"stream disconnected"}"#,
        );
        let err = codex_quiet_turn(true, "", trailing_error, "", "exit 0").unwrap_err();
        assert!(err.contains("stream disconnected"), "{err}");
        assert!(codex_quiet_turn(true, "partial reply", trailing_error, "", "exit 0").unwrap().is_none());
    }

    #[test]
    fn instructions_reach_every_tool() {
        let p = plan(Kind::ClaudeCode, Access::Chat, Path::new("/ws"), Path::new("/r"), "SYS", "P");
        assert!(p.args.windows(2).any(|a| a[0] == "--append-system-prompt-file"
            && a[1] == Path::new("/r").with_file_name("system-prompt.txt").as_os_str()));
        assert!(!p.args.iter().any(|a| a == "SYS") && p.input == "P");
        let p = plan(Kind::GeminiCli, Access::Chat, Path::new("/ws"), Path::new("/r"), "SYS", "P");
        assert!(p.input.starts_with("SYS") && p.input.ends_with("P"));
    }

    #[test]
    fn interactive_prompts_are_narrowly_detected() {
        assert_eq!(
            interactive_prompt("Welcome\nDo you trust this directory? (y/n) "),
            Some("Do you trust this directory? (y/n)".into())
        );
        assert_eq!(interactive_prompt("Password:"), Some("Password:".into()));
        assert_eq!(
            interactive_prompt("Press Enter to continue"),
            Some("Press Enter to continue".into())
        );
        assert!(interactive_prompt(r#"{"result":"Example: Continue? (y/n)"}"#).is_none());
        assert!(interactive_prompt("The tests discuss password: handling in prose.").is_none());
    }

    #[test]
    fn watchdog_tail_stays_bounded_on_utf8_boundaries() {
        let mut text = format!("{}end", "🟢".repeat(3_000));
        keep_tail(&mut text, 8_192);
        assert!(text.len() <= 8_192 && text.ends_with("end"));
    }

    #[test]
    fn codex_wrapper_host_os_semantics_match_platform() {
        let win_ps = r#""C:\WINDOWS\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -Command "cargo install rg""#;
        let win_ps_grant = format!(
            r#"{}"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -Command "cargo install rg""#,
            crate::prompt::INSTALL_GRANT_PREFIX
        );
        let unwrapped = format!("{}cargo install rg", crate::prompt::INSTALL_GRANT_PREFIX);
        let bash_cmd = r#"/bin/bash -lc "cargo install rg""#;

        #[cfg(windows)]
        {
            assert_eq!(normalize_codex_command(Kind::Codex, win_ps).command, "cargo install rg");
            assert!(install_grant_matches(&normalize_codex_command(Kind::Codex, win_ps), &unwrapped));
            assert!(install_grant_matches(&normalize_codex_command(Kind::Codex, win_ps), &win_ps_grant));
            assert_eq!(normalize_codex_command(Kind::Codex, bash_cmd).command, bash_cmd);
            assert!(!install_grant_matches(&normalize_codex_command(Kind::Codex, bash_cmd), &unwrapped));
        }

        #[cfg(not(windows))]
        {
            assert_eq!(normalize_codex_command(Kind::Codex, bash_cmd).command, "cargo install rg");
            assert!(install_grant_matches(&normalize_codex_command(Kind::Codex, bash_cmd), &unwrapped));
            assert_eq!(normalize_codex_command(Kind::Codex, win_ps).command, win_ps);
            assert!(!install_grant_matches(&normalize_codex_command(Kind::Codex, win_ps), &unwrapped));
            assert!(!install_grant_matches(&normalize_codex_command(Kind::Codex, win_ps), &win_ps_grant));
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    #[tokio::test]
    async fn codex_catalog_reads_multiple_pages_and_passes_the_model_slug() {
        let path = fake(r#"read -r init
printf '%s\n' '{"id":1,"result":{}}'
read -r initialized
read -r first
printf '%s\n' '{"method":"notice"}' '{"id":2,"result":{"data":[{"id":"internal","model":"gpt-6.3-astra","displayName":"GPT-6.3 Astra"}],"nextCursor":"page2"}}'
read -r second
case "$second" in *page2*) printf '%s\n' '{"id":3,"result":{"data":[{"model":"gpt-6.2-sol"}],"nextCursor":null}}';; esac
"#);
        let choices = codex_model_choices(&path).await.expect("catalog");
        assert_eq!(choices.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["gpt-6.3-astra", "gpt-6.2-sol"]);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn agy_model_list_keeps_only_gemini_models() {
        let out = "Fetching available models...\ngemini-3.8-flash-high\tGemini 3.8 Flash (High)\nclaude-sonnet-4-6\tClaude Sonnet 4.6 (Thinking)\ngemini-3.8-flash-low\tGemini 3.8 Flash (Low)\n";
        let ids: Vec<String> = parse_agy_models(out).into_iter().map(|m| m.id).collect();
        assert_eq!(ids, ["gemini-3.8-flash-high", "gemini-3.8-flash-low"]);
    }
    #[test]
    fn chosen_model_goes_where_each_cli_reads_it() {
        use std::ffi::OsString;
        let d = std::path::Path::new(".");
        let base = |k| plan(k, Access::Chat, d, d, "s", "p");
        let codex = with_model(base(Kind::Codex), Kind::Codex, Some("gpt-x"));
        assert_eq!(&codex.args[..3], &["exec", "--model", "gpt-x"].map(OsString::from)[..]);
        let claude = with_model(base(Kind::ClaudeCode), Kind::ClaudeCode, Some("opus"));
        assert_eq!(&claude.args[..2], &["--model", "opus"].map(OsString::from)[..]);
        let agy = with_model(base(Kind::Antigravity), Kind::Antigravity, Some(" gemini-3.8-flash-high "));
        assert_eq!(&agy.args[..2], &["--model", "gemini-3.8-flash-high"].map(OsString::from)[..]);
        // No model, a blank one, or one that looks like an option leaves the arguments alone.
        for m in [None, Some(""), Some("  "), Some("--dangerously-skip-permissions")] {
            assert_eq!(with_model(base(Kind::ClaudeCode), Kind::ClaudeCode, m).args, base(Kind::ClaudeCode).args);
        }
    }

    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// Writes a fake CLI (a shell script) and returns its path.
    fn fake(body: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("consilium-fake-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("tool");
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    async fn run_fake(p: &Path, mut attempt: impl std::ops::AsyncFnMut() -> Result<String, String>) -> Result<String, String> {
        // Linux: a test on another thread can fork while `fake` still has the script open for
        // writing, and the child keeps that handle until it execs, so starting the script fails
        // with "Text file busy" (ETXTBSY) for a moment. Retry that start error only.
        let busy = format!("couldn't start {}: Text file busy", p.display());
        for _ in 0..20 {
            match attempt().await {
                Err(e) if e.starts_with(&busy) => tokio::time::sleep(Duration::from_millis(50)).await,
                r => return r,
            }
        }
        attempt().await
    }

    async fn go(p: &Path, kind: Kind, access: Access, ws: Option<&Path>, system: &str) -> Result<String, String> {
        run_fake(p, async || {
            run_at(p, kind, access, ws, system, "convo", &CancellationToken::new(), RUN_TIMEOUT).await
        }).await
    }

    #[tokio::test]
    async fn only_a_busy_fake_executable_is_retried() {
        let mut attempts = 0;
        let result = run_fake(Path::new("fixture"), async || {
            attempts += 1;
            match attempts {
                1 => Err("couldn't start fixture: Text file busy (os error 26)".into()),
                2 => Err("tool output: Text file busy".into()),
                _ => panic!("an error from a running tool must be returned immediately"),
            }
        }).await;
        assert_eq!(result.unwrap_err(), "tool output: Text file busy");
        assert_eq!(attempts, 2);
    }

    /// `run_observed_at` with a live draft, and the drafts it showed.
    async fn go_live(p: &Path, kind: Kind) -> (Result<String, String>, Vec<String>) {
        for _ in 0..20 {
            let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
            let into = seen.clone();
            let sink: crate::draft::Sink = std::sync::Arc::new(move |text| into.lock().unwrap().push(text));
            let files = crate::attach::Files::default();
            let cancel = CancellationToken::new();
            let reply = crate::draft::shown(Some(sink), run_observed_at(
                p, kind, Access::Chat, p.parent(), "system", "convo", &files, &cancel, None, Vec::new(), None,
            )).await;
            if reply.as_ref().is_err_and(|e| e.contains("Text file busy")) {
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            }
            let seen = seen.lock().unwrap().clone();
            return (reply.map(|reply| reply.text), seen);
        }
        panic!("the fake tool never started");
    }

    // One test, because both halves share the note of whether the installed Claude Code knows
    // the option.
    #[tokio::test]
    async fn claude_shows_its_answer_as_it_writes_and_an_older_one_still_answers() {
        let result = r#"{"type":"result","is_error":false,"result":"The loop stops."}"#;
        let delta = |text: &str| format!(r#"{{"type":"stream_event","parent_tool_use_id":null,"event":{{"type":"content_block_delta","delta":{{"type":"text_delta","text":"{text}"}}}}}}"#);
        let current = fake(&format!(
            "cat >/dev/null\ncase \"$*\" in *--include-partial-messages*) ;; *) echo 'not asked for pieces' >&2; exit 1;; esac\nprintf '%s\\n' '{}'\nprintf '%s\\n' '{}' '{result}'",
            delta("The loop "), delta("stops."),
        ));
        let (reply, seen) = go_live(&current, Kind::ClaudeCode).await;
        assert_eq!(reply.unwrap(), "The loop stops.");
        assert_eq!(seen, ["", "The loop"], "the end of the answer is the message itself");
        // Without a draft the option is not used.
        let error = go(&current, Kind::ClaudeCode, Access::Chat, current.parent(), "system").await.unwrap_err();
        assert!(error.contains("not asked for pieces"), "{error}");

        let older = fake(&format!(
            "echo run >> \"$(dirname \"$0\")/count\"\ncase \"$*\" in *--include-partial-messages*) echo \"error: unknown option '--include-partial-messages'\" >&2; exit 1;; esac\ncat >/dev/null\nprintf '%s\\n' '{result}'",
        ));
        let runs = || std::fs::read_to_string(older.parent().unwrap().join("count")).unwrap().lines().count();
        assert_eq!(go_live(&older, Kind::ClaudeCode).await.0.unwrap(), "The loop stops.");
        let first = runs();
        assert_eq!(go_live(&older, Kind::ClaudeCode).await.0.unwrap(), "The loop stops.");
        assert_eq!(runs(), first + 1, "after one refusal it is not asked for pieces again");
        CLAUDE_KNOWS_NO_PIECES.store(false, std::sync::atomic::Ordering::Relaxed);
    }

    #[tokio::test]
    async fn codex_reply_comes_from_the_output_file_and_runs_in_an_empty_folder() {
        let p = fake(
            r#"while [ "$1" != "-o" ]; do shift; done; out="$2"
input=$(cat)
printf 'cwd=%s files=%s first=%s' "$(basename "$PWD")" "$(ls -A | wc -l | tr -d ' ')" "$(printf '%s' "$input" | head -1)" > "$out""#,
        );
        let r = go(&p, Kind::Codex, Access::Chat, None, "SYSTEM LINE").await.unwrap();
        assert_eq!(r, "cwd=empty files=0 first=SYSTEM LINE");
    }

    #[tokio::test]
    async fn structured_activity_is_streamed_before_the_reply_finishes() {
        let p = fake(
            r#"while [ "$1" != "-o" ]; do shift; done; out="$2"
cat >/dev/null
echo '{"type":"turn.started"}'
echo '{"type":"item.started","item":{"type":"command_execution","command":"npm test"}}'
printf 'done' > "$out""#,
        );
        let seen = Arc::new(std::sync::Mutex::new(Vec::<ActivitySignal>::new()));
        let captured = seen.clone();
        let sink: ActivitySink = Arc::new(move |activity| captured.lock().unwrap().push(activity));
        let reply = run_at_with_usage(
            &p,
            Kind::Codex,
            Access::Chat,
            None,
            "system",
            "prompt",
            &crate::attach::Files::default(),
            &CancellationToken::new(),
            RUN_TIMEOUT,
            Some(sink),
            Vec::new(),
            None,
        )
        .await
        .unwrap();
        assert_eq!(reply.text, "done");
        assert_eq!(
            *seen.lock().unwrap(),
            vec![signal("thinking", "Planning", ""), signal("running", "Running command", "npm test")]
        );
    }

    #[test]
    fn safety_stop_names_the_segment_past_the_truncation_point() {
        let long = format!("date; ls -l {}; stat -f x dist/a.tar.gz; git reset --hard", "dist/x".repeat(40));
        assert!(safe_activity_detail(&long).ends_with('…'));
        assert!(!safe_activity_detail(&long).contains("reset"));
        assert_eq!(destructive_part(&long).as_deref(), Some("git reset --hard"));
        assert_eq!(destructive_part("date; ls -l dist"), None);
    }

    #[tokio::test]
    async fn unrestricted_turn_stops_on_a_streamed_destructive_command() {
        let p = fake(
            r#"while [ "$1" != "-o" ]; do shift; done; cat >/dev/null
echo '{"type":"item.started","item":{"type":"command_execution","command":"git reset --hard"}}'
sleep 30"#,
        );
        let ws = std::env::temp_dir().join(format!("consilium-guard-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();
        let started = std::time::Instant::now();
        let error = go(&p, Kind::Codex, Access::Unrestricted, Some(&ws), "system")
            .await
            .unwrap_err();
        let _ = std::fs::remove_dir_all(ws);
        assert!(error.contains("safety stop") && error.contains("REQUEST:"), "{error}");
        assert!(error.contains("Triggered by: git reset --hard"), "{error}");
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[tokio::test]
    async fn antigravity_164_command_event_stops_before_execution() {
        let p = fake(
            r#"cat >/dev/null
echo '{"event":"step_update","step_update":{"conversation_id":"fixture","step_index":2,"state":"ACTIVE","step_type":"tool","tool_name":"run_command","tool_info":{"name":"run_command","parameters":{"CommandLine":"git reset --hard"}}}}'
sleep 30
touch "$(dirname "$0")/executed""#,
        );
        let marker = p.parent().unwrap().join("executed");
        let ws = std::env::temp_dir().join(format!("consilium-agy-guard-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();
        let started = std::time::Instant::now();
        let error = go(&p, Kind::Antigravity, Access::Unrestricted, Some(&ws), "system")
            .await
            .unwrap_err();
        assert!(error.contains("safety stop") && error.contains("git reset --hard"), "{error}");
        assert!(started.elapsed() < Duration::from_secs(10));
        assert!(!marker.exists(), "the fake provider reached command execution after its ACTIVE event");
        let _ = std::fs::remove_dir_all(ws);
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[tokio::test]
    async fn antigravity_granted_command_is_checked_once_at_the_active_boundary() {
        let command = "sudo apt-get install widget";
        let script = format!(
            r#"cat >/dev/null
echo '{{"event":"step_update","step_update":{{"conversation_id":"fixture","step_index":2,"state":"ACTIVE","step_type":"tool","tool_name":"run_command","tool_info":{{"name":"run_command","parameters":{{"CommandLine":"{command}"}}}}}}}}'
echo '{{"event":"step_update","step_update":{{"conversation_id":"fixture","step_index":2,"state":"DONE","step_type":"tool","tool_name":"run_command","tool_info":{{"name":"run_command","parameters":{{"CommandLine":"{command}"}}}}}}}}'
echo '{{"event":"result","result":{{"status":"SUCCESS","response":"done","error":""}}}}'"#,
        );
        let ws = std::env::temp_dir().join(format!("consilium-agy-grant-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();
        let p = fake(&script);
        let reply = run_at_with_usage(
            &p,
            Kind::Antigravity,
            Access::Unrestricted,
            Some(&ws),
            "system",
            "prompt",
            &crate::attach::Files::default(),
            &CancellationToken::new(),
            RUN_TIMEOUT,
            None,
            vec![command.into()],
            None,
        )
        .await
        .unwrap();
        assert_eq!(reply.text, "done");
        let _ = std::fs::remove_dir_all(ws);
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[tokio::test]
    async fn elevated_command_needs_an_exact_grant_and_consumes_it_once() {
        let command = "sudo apt-get install widget";
        let script = format!(
            r#"while [ "$1" != "-o" ]; do shift; done; out="$2"; cat >/dev/null
echo '{{"type":"item.started","item":{{"type":"command_execution","command":"{command}"}}}}'
printf 'done' > "$out""#
        );
        let ws = std::env::temp_dir().join(format!("consilium-elevation-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();
        let p = fake(&script);
        let denied = go(&p, Kind::Codex, Access::Unrestricted, Some(&ws), "system")
            .await
            .unwrap_err();
        assert!(denied.contains("administrator approval required"), "{denied}");
        assert!(denied.contains("ELEVATED_COMMAND_JSON"), "{denied}");

        let approved = run_at_with_usage(
            &p,
            Kind::Codex,
            Access::Unrestricted,
            Some(&ws),
            "system",
            "prompt",
            &crate::attach::Files::default(),
            &CancellationToken::new(),
            RUN_TIMEOUT,
            None,
            vec![command.into()],
            None,
        )
        .await
        .unwrap();
        assert_eq!(approved.text, "done");
        let _ = std::fs::remove_dir_all(ws);
    }

    #[tokio::test]
    async fn install_needs_an_exact_install_grant() {
        let command = "cargo install ripgrep";
        let script = format!(
            r#"while [ "$1" != "-o" ]; do shift; done; out="$2"; cat >/dev/null
echo '{{"type":"item.started","item":{{"type":"command_execution","command":"{command}"}}}}'
printf 'done' > "$out""#
        );
        let ws = std::env::temp_dir().join(format!("consilium-install-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();
        let p = fake(&script);
        let denied = go(&p, Kind::Codex, Access::Unrestricted, Some(&ws), "system").await.unwrap_err();
        assert!(denied.contains("INSTALL_COMMAND_JSON"), "{denied}");
        let run = |grants: Vec<String>| {
            let (p, ws) = (p.clone(), ws.clone());
            async move {
                run_at_with_usage(&p, Kind::Codex, Access::Unrestricted, Some(&ws), "system", "prompt",
                    &crate::attach::Files::default(), &CancellationToken::new(), RUN_TIMEOUT, None, grants, None).await
            }
        };
        // A bare (elevation-style) grant must not authorise an install.
        assert!(run(vec![command.into()]).await.is_err());
        let ok = run(vec![format!("{}{command}", crate::prompt::INSTALL_GRANT_PREFIX)]).await.unwrap();
        assert_eq!(ok.text, "done");
        let _ = std::fs::remove_dir_all(ws);
    }

    #[tokio::test]
    async fn direct_project_venv_install_does_not_need_an_install_grant() {
        let command = ".venv/bin/python -m pip install pytest==8.3.5";
        let script = format!(
            r#"while [ "$1" != "-o" ]; do shift; done; out="$2"; cat >/dev/null
echo '{{"type":"item.started","item":{{"type":"command_execution","command":"{command}"}}}}'
printf 'done' > "$out""#
        );
        let ws = std::env::temp_dir().join(format!("consilium-project-venv-install-{}", uuid::Uuid::new_v4()));
        let bin = ws.join(".venv/bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(ws.join(".venv/pyvenv.cfg"), "home = test\n").unwrap();
        std::fs::write(bin.join("python"), "").unwrap();
        let p = fake(&script);

        let reply = go(&p, Kind::Codex, Access::Unrestricted, Some(&ws), "system")
            .await
            .unwrap();
        assert_eq!(reply, "done");

        let _ = std::fs::remove_dir_all(ws);
    }

    #[test]
    fn project_venv_symlink_outside_workspace_still_needs_an_install_grant() {
        let workspace = std::env::temp_dir().join(format!("consilium-project-venv-link-{}", uuid::Uuid::new_v4()));
        let outside = std::env::temp_dir().join(format!("consilium-outside-venv-{}", uuid::Uuid::new_v4()));
        let root = outside.join("venv");
        std::fs::create_dir_all(root.join("bin")).unwrap();
        std::fs::write(root.join("pyvenv.cfg"), "home = test\n").unwrap();
        std::fs::write(root.join("bin/python"), "").unwrap();
        std::fs::create_dir_all(&workspace).unwrap();
        std::os::unix::fs::symlink(&root, workspace.join(".venv")).unwrap();

        assert!(crate::toolbox::install_command_in(
            ".venv/bin/python -m pip install pytest",
            &workspace,
        ));

        let _ = std::fs::remove_dir_all(workspace);
        let _ = std::fs::remove_dir_all(outside);
    }

    #[test]
    fn codex_single_wrapper_normalization_is_strict_and_cross_platform() {
        let inner = r#"python3 -m venv .venv && .venv/bin/python -m pip install pytest==9.1.1 && .venv/bin/python -c 'import pytest; print(1)'"#;
        let once = r#"/bin/bash -lc "python3 -m venv .venv && .venv/bin/python -m pip install pytest==9.1.1 && .venv/bin/python -c 'import pytest; print(1)'""#;
        let twice = r#"/bin/bash -lc "/bin/bash -lc \"python3 -m venv .venv && .venv/bin/python -m pip install pytest==9.1.1 && .venv/bin/python -c 'import pytest; print(1)'\"""#;

        assert_eq!(
            unwrap_single_shell_wrapper(once),
            Some(ShellWrapper {
                shell: WrapperShell::Bash,
                program: "/bin/bash".into(),
                flags: vec!["-lc".into()],
                inner: inner.into(),
            })
        );
        // Non-recursive: unwraps only the outer layer added by Codex.
        assert_eq!(
            unwrap_single_shell_wrapper(twice),
            Some(ShellWrapper {
                shell: WrapperShell::Bash,
                program: "/bin/bash".into(),
                flags: vec!["-lc".into()],
                inner: once.into(),
            })
        );
        assert_eq!(
            unwrap_single_shell_wrapper("bash -c 'cargo install rg'"),
            Some(ShellWrapper {
                shell: WrapperShell::Bash,
                program: "bash".into(),
                flags: vec!["-c".into()],
                inner: "cargo install rg".into(),
            })
        );
        assert_eq!(
            unwrap_single_shell_wrapper("zsh -l -c 'cargo install rg'"),
            Some(ShellWrapper {
                shell: WrapperShell::Zsh,
                program: "zsh".into(),
                flags: vec!["-l".into(), "-c".into()],
                inner: "cargo install rg".into(),
            })
        );
        assert_eq!(
            unwrap_single_shell_wrapper("/bin/sh --login -c 'cargo install rg'"),
            Some(ShellWrapper {
                shell: WrapperShell::Sh,
                program: "/bin/sh".into(),
                flags: vec!["--login".into(), "-c".into()],
                inner: "cargo install rg".into(),
            })
        );
        assert_eq!(
            unwrap_single_shell_wrapper_for(r#"cmd.exe /c "cargo install rg""#, true),
            Some(ShellWrapper {
                shell: WrapperShell::Cmd,
                program: "cmd.exe".into(),
                flags: vec!["/c".into()],
                inner: "cargo install rg".into(),
            })
        );
        assert_eq!(
            unwrap_single_shell_wrapper_for(r#"powershell.exe -NoProfile -Command "cargo install rg""#, true),
            Some(ShellWrapper {
                shell: WrapperShell::PowerShell,
                program: "powershell.exe".into(),
                flags: vec!["-noprofile".into(), "-command".into()],
                inner: "cargo install rg".into(),
            })
        );
        assert_eq!(
            unwrap_single_shell_wrapper_for(r#""C:\Program Files\PowerShell\7\pwsh.exe" -NoLogo -NoProfile -Command "cargo install 'rg'""#, true),
            Some(ShellWrapper {
                shell: WrapperShell::Pwsh,
                program: r"C:\Program Files\PowerShell\7\pwsh.exe".into(),
                flags: vec!["-nologo".into(), "-noprofile".into(), "-command".into()],
                inner: "cargo install 'rg'".into(),
            })
        );
        assert_eq!(
            unwrap_single_shell_wrapper_for(r#"powershell -Command "Write-Host \"hi\" && cargo install rg""#, true),
            Some(ShellWrapper {
                shell: WrapperShell::PowerShell,
                program: "powershell".into(),
                flags: vec!["-command".into()],
                inner: r#"Write-Host "hi" && cargo install rg"#.into(),
            })
        );

        // Reject unsupported quote forms (observed via native Windows probes where CMD fails
        // on `'...'` and PowerShell prints `'...'` literally instead of executing it), plus
        // extra flags, trailing commands, external redirections, malformed quoting, and
        // non-literal expansions.
        for rejected in [
            "bash -lc 'cargo install rg' extra",
            "bash -lc \"cargo install $CRATE\"",
            "bash -lc $'cargo install rg'",
            "bash -x -c 'cargo install rg'",
            "bash -l -lc 'cargo install rg'",
            "bash -lc 'cargo install rg'; rm -rf x",
            "bash -lc 'cargo install rg' > /tmp/out",
            "bash -lc 'unterminated",
            "bash -lc ''",
            "fish -c 'cargo install rg'",
            "cargo install rg",
            r#"cmd /k "cargo install rg""#,
            r#"cmd /d /c "cargo install rg""#,
            r#"cmd /c cargo install rg"#,
            r#"cmd /c 'echo CONSILIUM_QUOTE_PROBE'"#,
            r#""C:\WINDOWS\System32\cmd.exe" /c 'echo CONSILIUM_QUOTE_PROBE'"#,
            r#"cmd /c "cargo install rg" & whoami"#,
            r#"cmd /c "cargo install rg" > nul"#,
            r#"cmd /c "echo "hi"""#,
            r#"powershell -ExecutionPolicy Bypass -Command "cargo install rg""#,
            r#"powershell -NoProfile -EncodedCommand YwBhAHIAZwBvAA=="#,
            r#"powershell -NoProfile -Command 'Write-Output CONSILIUM_QUOTE_PROBE'"#,
            r#""C:\WINDOWS\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -Command 'Write-Output CONSILIUM_QUOTE_PROBE'"#,
            r#""C:\Program Files\PowerShell\7\pwsh.exe" -NoLogo -NoProfile -Command 'cargo install ''rg'''"#,
            r#"powershell -Command "cargo install rg"; whoami"#,
            r#"powershell -Command "cargo install rg" > out.txt"#,
            r#"powershell -Command "cargo install $CRATE""#,
            r#"powershell -Command "unterminated"#,
        ] {
            assert_eq!(unwrap_single_shell_wrapper_for(rejected, true), None, "{rejected}");
        }

        // Bind shell-wrapped grants to the exact wrapper executable path, startup flags, and
        // inner command; only trusted OS Codex wrappers can satisfy unwrapped grants.
        let codex_bash = normalize_codex_command(Kind::Codex, r#"/bin/bash -lc "cargo install rg""#);
        let codex_bash_c = normalize_codex_command(Kind::Codex, r#"/bin/bash -c "cargo install rg""#);
        let codex_tmp_bash = normalize_codex_command(Kind::Codex, r#"/tmp/bash -lc "cargo install rg""#);
        let codex_bare_bash = normalize_codex_command(Kind::Codex, r#"bash -c "cargo install rg""#);
        let codex_zsh = normalize_codex_command(Kind::Codex, r#"/bin/zsh -lc "cargo install rg""#);
        let codex_nested_c = normalize_codex_command(Kind::Codex, r#"/bin/bash -lc "bash -c 'cargo install rg'""#);
        let codex_twice = normalize_codex_command(Kind::Codex, twice);
        let codex_tmp_twice = normalize_codex_command(
            Kind::Codex,
            &format!("/tmp/bash -lc \"{}\"", once.replace('"', "\\\"")),
        );
        let claude_bash = normalize_codex_command(Kind::ClaudeCode, r#"/bin/bash -lc "cargo install rg""#);

        let install_unwrapped = format!("{}cargo install rg", crate::prompt::INSTALL_GRANT_PREFIX);
        let install_bash_lc = format!("{}/bin/bash -lc 'cargo install rg'", crate::prompt::INSTALL_GRANT_PREFIX);
        let install_bash_c = format!("{}/bin/bash -c 'cargo install rg'", crate::prompt::INSTALL_GRANT_PREFIX);
        let install_sys_ps = format!(
            r#"{}"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -Command "cargo install rg""#,
            crate::prompt::INSTALL_GRANT_PREFIX
        );
        let install_bare_ps = format!(
            r#"{}powershell.exe -NoProfile -Command "cargo install rg""#,
            crate::prompt::INSTALL_GRANT_PREFIX
        );

        assert!(install_grant_matches(&codex_bash, &install_unwrapped));
        assert!(install_grant_matches(&codex_bash, &install_bash_lc));
        assert!(!install_grant_matches(&codex_bash, &install_bash_c));
        assert!(!install_grant_matches(&codex_bash_c, &install_bash_lc));
        assert!(!install_grant_matches(&codex_tmp_bash, &install_bash_c));
        assert!(!install_grant_matches(&codex_tmp_bash, &install_unwrapped));
        assert!(!install_grant_matches(&codex_bare_bash, &install_unwrapped));
        assert!(!install_grant_matches(&codex_bare_bash, &install_bash_c));
        assert!(!install_grant_matches(&codex_zsh, &install_bash_lc));
        assert!(!install_grant_matches(&codex_nested_c, &install_unwrapped));
        assert!(!install_grant_matches(&codex_twice, &format!("{}{inner}", crate::prompt::INSTALL_GRANT_PREFIX)));
        assert!(install_grant_matches(&codex_twice, &format!("{}{once}", crate::prompt::INSTALL_GRANT_PREFIX)));
        assert!(!install_grant_matches(&codex_tmp_twice, &format!("{}{once}", crate::prompt::INSTALL_GRANT_PREFIX)));
        assert!(!install_grant_matches(&claude_bash, &install_unwrapped));

        // Untrusted wrapper keeps full command in normalized.command so REQUESTs never hide /tmp/bash.
        assert_eq!(codex_tmp_bash.command, r#"/tmp/bash -lc "cargo install rg""#);
        assert_eq!(codex_bash.command, "cargo install rg");

        // Windows wrappers (simulated with is_windows = true): trusted System32 / Program Files
        // paths with safe flags normalize, while changed paths, missing -NoProfile, bare names,
        // or single quotes are rejected.
        assert!(install_grant_matches_for(
            &normalize_codex_command_for(
                Kind::Codex,
                r#""C:\WINDOWS\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -Command "cargo install rg""#,
                true,
            ),
            &install_sys_ps,
            true,
        ));
        assert!(install_grant_matches_for(
            &normalize_codex_command_for(
                Kind::Codex,
                r#""C:\WINDOWS\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -Command "cargo install rg""#,
                true,
            ),
            &install_unwrapped,
            true,
        ));
        assert!(!install_grant_matches_for(
            &normalize_codex_command_for(
                Kind::Codex,
                r#""C:\WINDOWS\System32\WindowsPowerShell\v1.0\powershell.exe" -Command "cargo install rg""#,
                true,
            ),
            &install_sys_ps,
            true,
        ));
        assert!(!install_grant_matches_for(
            &normalize_codex_command_for(
                Kind::Codex,
                r#""C:\WINDOWS\System32\WindowsPowerShell\v1.0\powershell.exe" -Command "cargo install rg""#,
                true,
            ),
            &install_unwrapped,
            true,
        ));
        assert!(!install_grant_matches_for(
            &normalize_codex_command_for(Kind::Codex, r#""C:\temp\powershell.exe" -NoProfile -Command "cargo install rg""#, true),
            &install_sys_ps,
            true,
        ));
        assert!(!install_grant_matches_for(
            &normalize_codex_command_for(Kind::Codex, r#""C:\temp\powershell.exe" -NoProfile -Command "cargo install rg""#, true),
            &install_unwrapped,
            true,
        ));
        assert!(!install_grant_matches_for(
            &normalize_codex_command_for(Kind::Codex, r#"powershell -Command "cargo install rg""#, true),
            &install_bare_ps,
            true,
        ));
        assert!(!install_grant_matches_for(
            &normalize_codex_command_for(Kind::Codex, r#"powershell.exe -Command "cargo install rg""#, true),
            &install_bare_ps,
            true,
        ));
        assert!(install_grant_matches_for(
            &normalize_codex_command_for(Kind::Codex, r#"powershell.exe -NoProfile -Command "cargo install rg""#, true),
            &install_bare_ps,
            true,
        ));
        assert!(!install_grant_matches_for(
            &normalize_codex_command_for(Kind::Codex, r#"pwsh -NoProfile -Command "cargo install rg""#, true),
            &install_bare_ps,
            true,
        ));
        let win_pwsh_grant = format!(
            r#"{}"C:\Program Files\PowerShell\7\pwsh.exe" -NoProfile -Command "cargo install rg""#,
            crate::prompt::INSTALL_GRANT_PREFIX
        );
        assert!(install_grant_matches_for(
            &normalize_codex_command_for(
                Kind::Codex,
                r#""c:\program files\powershell\7\pwsh.exe" -NoProfile -Command "cargo install rg""#,
                true,
            ),
            &win_pwsh_grant,
            true,
        ));
        assert!(install_grant_matches_for(
            &normalize_codex_command_for(Kind::Codex, r#""C:\Windows\System32\cmd.exe" /c "cargo install rg""#, true),
            &install_unwrapped,
            true,
        ));
        assert!(!install_grant_matches_for(
            &normalize_codex_command_for(Kind::Codex, r#""C:\temp\cmd.exe" /c "cargo install rg""#, true),
            &install_unwrapped,
            true,
        ));
        assert!(elevation_grant_matches_for(
            &normalize_codex_command_for(
                Kind::Codex,
                r#""C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -Command "Start-Process cmd -Verb RunAs""#,
                true,
            ),
            "Start-Process cmd -Verb RunAs",
            true,
        ));
        assert!(!elevation_grant_matches_for(
            &normalize_codex_command_for(
                Kind::Codex,
                r#"powershell.exe -NoProfile -Command "Start-Process cmd -Verb RunAs""#,
                true,
            ),
            "Start-Process cmd -Verb RunAs",
            true,
        ));
        assert!(elevation_grant_matches_for(
            &normalize_codex_command_for(
                Kind::Codex,
                r#"powershell.exe -NoProfile -Command "Start-Process cmd -Verb RunAs""#,
                true,
            ),
            r#"powershell.exe -NoProfile -Command "Start-Process cmd -Verb RunAs""#,
            true,
        ));
        assert!(!elevation_grant_matches_for(
            &normalize_codex_command_for(
                Kind::Codex,
                r#""C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -Command "Start-Process cmd -Verb RunAs""#,
                true,
            ),
            &format!("{}Start-Process cmd -Verb RunAs", crate::prompt::INSTALL_GRANT_PREFIX),
            true,
        ));

        // On POSIX (host OS here), ALL paths are exact-case and Windows paths are untrusted:
        // backslash-containing POSIX paths, Cmd/PowerShell case changes, and canonical Windows
        // paths never case-fold or strip wrappers.
        let posix_pwsh_upper = format!(
            r#"{}/tmp/A/pwsh -NoProfile -Command "cargo install rg""#,
            crate::prompt::INSTALL_GRANT_PREFIX
        );
        assert!(install_grant_matches(
            &normalize_codex_command(Kind::Codex, r#"/tmp/A/pwsh -NoProfile -Command "cargo install rg""#),
            &posix_pwsh_upper
        ));
        assert!(!install_grant_matches(
            &normalize_codex_command(Kind::Codex, r#"/tmp/a/pwsh -NoProfile -Command "cargo install rg""#),
            &posix_pwsh_upper
        ));
        let posix_backslash_pwsh = format!(
            r#"{}/tmp/A\B/pwsh -NoProfile -Command "cargo install rg""#,
            crate::prompt::INSTALL_GRANT_PREFIX
        );
        assert!(install_grant_matches(
            &normalize_codex_command(Kind::Codex, r#"/tmp/A\B/pwsh -NoProfile -Command "cargo install rg""#),
            &posix_backslash_pwsh
        ));
        assert!(!install_grant_matches(
            &normalize_codex_command(Kind::Codex, r#"/tmp/a\B/pwsh -NoProfile -Command "cargo install rg""#),
            &posix_backslash_pwsh
        ));
        let posix_backslash_bin = format!(
            r#"{}/tmp/A\pwsh -NoProfile -Command "cargo install rg""#,
            crate::prompt::INSTALL_GRANT_PREFIX
        );
        assert_eq!(
            unwrap_single_shell_wrapper(r#"/tmp/A\pwsh -NoProfile -Command "cargo install rg""#),
            None
        );
        assert!(!install_grant_matches(
            &normalize_codex_command(Kind::Codex, r#"/tmp/a\pwsh -NoProfile -Command "cargo install rg""#),
            &posix_backslash_bin
        ));
        let posix_cmd_grant = format!(
            r#"{}/tmp/cmd.exe /c "cargo install rg""#,
            crate::prompt::INSTALL_GRANT_PREFIX
        );
        assert!(!install_grant_matches(
            &normalize_codex_command(Kind::Codex, r#"/tmp/CMD.exe /c "cargo install rg""#),
            &posix_cmd_grant
        ));
        let posix_ps_grant = format!(
            r#"{}/tmp/powershell.exe -NoProfile -Command "cargo install rg""#,
            crate::prompt::INSTALL_GRANT_PREFIX
        );
        assert!(!install_grant_matches(
            &normalize_codex_command(Kind::Codex, r#"/tmp/PowerShell.exe -NoProfile -Command "cargo install rg""#),
            &posix_ps_grant
        ));
        for win_on_posix in [
            r#""C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -Command "cargo install rg""#,
            r#""C:\Windows\System32\cmd.exe" /c "cargo install rg""#,
            r#""C:\Program Files\PowerShell\7\pwsh.exe" -NoProfile -Command "cargo install rg""#,
            r#""C:/Windows/System32/cmd.exe" /c "cargo install rg""#,
            r#""C:/Windows/System32/WindowsPowerShell/v1.0/powershell.exe" -NoProfile -Command "cargo install rg""#,
        ] {
            let norm = normalize_codex_command(Kind::Codex, win_on_posix);
            assert_eq!(norm.command, win_on_posix, "POSIX must not strip Windows wrapper: {win_on_posix}");
            assert!(!install_grant_matches(&norm, &install_unwrapped), "{win_on_posix}");
        }
        assert!(!install_grant_matches(
            &normalize_codex_command(
                Kind::Codex,
                r#""c:\windows\system32\windowspowershell\v1.0\powershell.exe" -NoProfile -Command "cargo install rg""#,
            ),
            &install_sys_ps
        ));
        assert!(elevated_command(r#"/bin/bash -lc "sudo apt-get install widget""#));
    }

    async fn run_codex_command_with_grants(
        ws: &Path,
        cmd: &str,
        grants: Vec<String>,
    ) -> Result<String, String> {
        let event = serde_json::json!({
            "type": "item.started",
            "item": { "type": "command_execution", "command": cmd }
        })
        .to_string();
        let p = fake(&format!(
            "while [ \"$1\" != \"-o\" ]; do shift; done; out=\"$2\"; cat >/dev/null\nprintf '%s\\n' '{}'\nprintf 'done' > \"$out\"",
            event.replace('\'', "'\\''")
        ));
        run_fake(&p, async || {
            run_at_with_usage(
                &p, Kind::Codex, Access::Unrestricted, Some(ws), "system", "prompt",
                &crate::attach::Files::default(), &CancellationToken::new(), RUN_TIMEOUT,
                None, grants.clone(), None,
            ).await.map(|reply| reply.text)
        }).await
    }

    #[tokio::test]
    async fn codex_install_replay_normalizes_single_wrapper_and_rejects_mutations() {
        let ws = std::env::temp_dir().join(format!("consilium-codex-install-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();

        let wrapped = r#"/bin/bash -lc "cargo install ripgrep""#;
        let denied = run_codex_command_with_grants(&ws, wrapped, Vec::new())
            .await
            .unwrap_err();
        let wanted_grant = format!("{}cargo install ripgrep", crate::prompt::INSTALL_GRANT_PREFIX);
        assert!(denied.contains(r#"INSTALL_COMMAND_JSON: "cargo install ripgrep""#), "{denied}");

        // Replaying the approved command wrapped once by Codex succeeds.
        assert_eq!(
            run_codex_command_with_grants(&ws, wrapped, vec![wanted_grant.clone()])
                .await
                .unwrap(),
            "done"
        );
        // Single-quoted bash wrapper with same command also succeeds.
        assert_eq!(
            run_codex_command_with_grants(
                &ws,
                "/bin/bash -lc 'cargo install ripgrep'",
                vec![wanted_grant.clone()],
            )
            .await
            .unwrap(),
            "done"
        );

        // Untrusted wrapper paths must never be stripped in REQUESTs or match unwrapped grants.
        let tmp_wrapped = r#"/tmp/bash -lc "cargo install ripgrep""#;
        let tmp_denied = run_codex_command_with_grants(&ws, tmp_wrapped, Vec::new())
            .await
            .unwrap_err();
        assert!(tmp_denied.contains(r#"INSTALL_COMMAND_JSON: "/tmp/bash -lc \"cargo install ripgrep\"""#), "{tmp_denied}");

        // Reject changed payloads, appended commands, extra wrapper layers, nested -c,
        // extra flags, untrusted wrapper paths, external redirections, and malformed quoting.
        for bad in [
            r#"/bin/bash -lc "cargo install fd""#,
            r#"/bin/bash -lc "cargo install ripgrep && id""#,
            r#"/bin/bash -lc "/bin/bash -lc \"cargo install ripgrep\"""#,
            r#"/bin/bash -lc "bash -c 'cargo install ripgrep'""#,
            r#"/bin/bash -x -lc "cargo install ripgrep""#,
            r#"/tmp/bash -lc "cargo install ripgrep""#,
            r#"bash -c "cargo install ripgrep""#,
            r#"/bin/bash -lc "cargo install ripgrep" > /tmp/out"#,
            r#"/bin/bash -lc "cargo install ripgrep"#,
        ] {
            let err = run_codex_command_with_grants(&ws, bad, vec![wanted_grant.clone()])
                .await
                .unwrap_err();
            assert!(err.contains("INSTALL_COMMAND_JSON"), "{bad}: {err}");
        }

        // Shell, executable path, or flag change against a shell-bound grant is rejected; same
        // wrapper succeeds.
        let bash_grant = format!("{}/bin/bash -lc 'cargo install ripgrep'", crate::prompt::INSTALL_GRANT_PREFIX);
        assert_eq!(
            run_codex_command_with_grants(&ws, wrapped, vec![bash_grant.clone()])
                .await
                .unwrap(),
            "done"
        );
        for mismatch in [
            r#"/bin/zsh -lc "cargo install ripgrep""#,
            r#"/tmp/bash -lc "cargo install ripgrep""#,
            r#"/bin/bash -c "cargo install ripgrep""#,
            r#"bash -lc "cargo install ripgrep""#,
        ] {
            let err = run_codex_command_with_grants(&ws, mismatch, vec![bash_grant.clone()])
                .await
                .unwrap_err();
            assert!(err.contains("INSTALL_COMMAND_JSON"), "{mismatch}: {err}");
        }

        // POSIX pwsh paths are case-sensitive: /tmp/A/pwsh grant must not authorize /tmp/a/pwsh.
        let pwsh_upper_grant = format!(
            r#"{}/tmp/A/pwsh -NoProfile -Command "cargo install ripgrep""#,
            crate::prompt::INSTALL_GRANT_PREFIX
        );
        assert_eq!(
            run_codex_command_with_grants(
                &ws,
                r#"/tmp/A/pwsh -NoProfile -Command "cargo install ripgrep""#,
                vec![pwsh_upper_grant.clone()],
            )
            .await
            .unwrap(),
            "done"
        );
        let pwsh_case_mismatch = run_codex_command_with_grants(
            &ws,
            r#"/tmp/a/pwsh -NoProfile -Command "cargo install ripgrep""#,
            vec![pwsh_upper_grant],
        )
        .await
        .unwrap_err();
        assert!(pwsh_case_mismatch.contains("INSTALL_COMMAND_JSON"), "{pwsh_case_mismatch}");

        // POSIX backslash paths and Windows paths on POSIX: exact case matching across all
        // wrappers, and canonical Windows wrapper paths are never trusted on POSIX.
        let pwsh_backslash_grant = format!(
            r#"{}/tmp/A\B/pwsh -NoProfile -Command "cargo install ripgrep""#,
            crate::prompt::INSTALL_GRANT_PREFIX
        );
        assert_eq!(
            run_codex_command_with_grants(
                &ws,
                r#"/tmp/A\B/pwsh -NoProfile -Command "cargo install ripgrep""#,
                vec![pwsh_backslash_grant.clone()],
            )
            .await
            .unwrap(),
            "done"
        );
        let pwsh_backslash_mismatch = run_codex_command_with_grants(
            &ws,
            r#"/tmp/a\B/pwsh -NoProfile -Command "cargo install ripgrep""#,
            vec![pwsh_backslash_grant],
        )
        .await
        .unwrap_err();
        assert!(pwsh_backslash_mismatch.contains("INSTALL_COMMAND_JSON"), "{pwsh_backslash_mismatch}");

        let cmd_posix_grant = format!(
            r#"{}/tmp/cmd.exe /c "cargo install ripgrep""#,
            crate::prompt::INSTALL_GRANT_PREFIX
        );
        let cmd_case_mismatch = run_codex_command_with_grants(
            &ws,
            r#"/tmp/CMD.exe /c "cargo install ripgrep""#,
            vec![cmd_posix_grant],
        )
        .await
        .unwrap_err();
        assert!(cmd_case_mismatch.contains("INSTALL_COMMAND_JSON"), "{cmd_case_mismatch}");

        let ps_posix_grant = format!(
            r#"{}/tmp/powershell.exe -NoProfile -Command "cargo install ripgrep""#,
            crate::prompt::INSTALL_GRANT_PREFIX
        );
        let ps_case_mismatch = run_codex_command_with_grants(
            &ws,
            r#"/tmp/PowerShell.exe -NoProfile -Command "cargo install ripgrep""#,
            vec![ps_posix_grant],
        )
        .await
        .unwrap_err();
        assert!(ps_case_mismatch.contains("INSTALL_COMMAND_JSON"), "{ps_case_mismatch}");

        for win_wrapped in [
            r#""C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -Command "cargo install ripgrep""#,
            r#""C:\Windows\System32\cmd.exe" /c "cargo install ripgrep""#,
            r#""C:/Windows/System32/cmd.exe" /c "cargo install ripgrep""#,
            r#""C:\Program Files\PowerShell\7\pwsh.exe" -NoProfile -Command "cargo install ripgrep""#,
        ] {
            let err = run_codex_command_with_grants(&ws, win_wrapped, vec![wanted_grant.clone()])
                .await
                .unwrap_err();
            assert!(err.contains("INSTALL_COMMAND_JSON"), "{win_wrapped}: {err}");
            let expected_json = serde_json::to_string(win_wrapped).unwrap();
            assert!(
                err.contains(&format!("INSTALL_COMMAND_JSON: {expected_json}")),
                "untrusted Windows wrapper on POSIX must preserve raw wrapper in REQUEST: {err}"
            );
        }

        // Non-Codex provider without wrapper ownership retains exact matching.
        let claude_event = serde_json::json!({
            "type": "assistant",
            "message": { "content": [{ "type": "tool_use", "name": "Bash", "input": { "command": wrapped } }] }
        })
        .to_string();
        let claude = fake(&format!(
            "cat >/dev/null\nprintf '%s\\n' '{}'\nprintf '{{\"type\":\"result\",\"is_error\":false,\"result\":\"ok\"}}'\n",
            claude_event.replace('\'', "'\\''")
        ));
        let claude_err = run_at_with_usage(
            &claude,
            Kind::ClaudeCode,
            Access::Unrestricted,
            Some(&ws),
            "system",
            "prompt",
            &crate::attach::Files::default(),
            &CancellationToken::new(),
            RUN_TIMEOUT,
            None,
            vec![wanted_grant],
            None,
        )
        .await
        .map(|reply| reply.text)
        .unwrap_err();
        assert!(claude_err.contains("INSTALL_COMMAND_JSON"), "{claude_err}");

        let _ = std::fs::remove_dir_all(ws);
    }

    #[tokio::test]
    async fn codex_elevation_replay_normalizes_single_wrapper_and_rejects_mutations() {
        let ws = std::env::temp_dir().join(format!("consilium-codex-elev-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();

        let wrapped = r#"/bin/bash -lc "sudo apt-get install widget""#;
        let denied = run_codex_command_with_grants(&ws, wrapped, Vec::new())
            .await
            .unwrap_err();
        assert!(denied.contains(r#"ELEVATED_COMMAND_JSON: "sudo apt-get install widget""#), "{denied}");

        let grant = "sudo apt-get install widget".to_string();
        // Install grant must never satisfy elevation.
        let install_only = format!("{}{grant}", crate::prompt::INSTALL_GRANT_PREFIX);
        assert!(run_codex_command_with_grants(&ws, wrapped, vec![install_only]).await.is_err());

        // Approved elevation replay wrapped once by Codex succeeds.
        assert_eq!(
            run_codex_command_with_grants(&ws, wrapped, vec![grant.clone()])
                .await
                .unwrap(),
            "done"
        );

        // Reject changed payloads, appended commands, extra wrapper layers, untrusted paths, and nested -c.
        for bad in [
            r#"/bin/bash -lc "sudo apt-get install curl""#,
            r#"/bin/bash -lc "sudo apt-get install widget && id""#,
            r#"/bin/bash -lc "/bin/bash -lc \"sudo apt-get install widget\"""#,
            r#"/bin/bash -lc "sh -c 'sudo apt-get install widget'""#,
            r#"/tmp/bash -lc "sudo apt-get install widget""#,
            r#"bash -c "sudo apt-get install widget""#,
        ] {
            let err = run_codex_command_with_grants(&ws, bad, vec![grant.clone()])
                .await
                .unwrap_err();
            assert!(err.contains("ELEVATED_COMMAND_JSON"), "{bad}: {err}");
        }

        // Shell, executable path, or flag change against a shell-bound elevation grant is rejected;
        // same wrapper succeeds.
        let bash_grant = "/bin/bash -lc 'sudo apt-get install widget'".to_string();
        assert_eq!(
            run_codex_command_with_grants(&ws, wrapped, vec![bash_grant.clone()])
                .await
                .unwrap(),
            "done"
        );
        for mismatch in [
            r#"/bin/zsh -lc "sudo apt-get install widget""#,
            r#"/tmp/bash -lc "sudo apt-get install widget""#,
            r#"/bin/bash -c "sudo apt-get install widget""#,
            r#"bash -lc "sudo apt-get install widget""#,
        ] {
            let err = run_codex_command_with_grants(&ws, mismatch, vec![bash_grant.clone()])
                .await
                .unwrap_err();
            assert!(err.contains("ELEVATED_COMMAND_JSON"), "{mismatch}: {err}");
        }

        // POSIX backslash paths and Windows paths on POSIX remain case-sensitive and untrusted
        // for elevation grants too.
        let pwsh_backslash_elev = r#"/tmp/A\B/pwsh -NoProfile -Command "sudo apt-get install widget""#.to_string();
        assert_eq!(
            run_codex_command_with_grants(
                &ws,
                r#"/tmp/A\B/pwsh -NoProfile -Command "sudo apt-get install widget""#,
                vec![pwsh_backslash_elev.clone()],
            )
            .await
            .unwrap(),
            "done"
        );
        let pwsh_backslash_elev_err = run_codex_command_with_grants(
            &ws,
            r#"/tmp/a\B/pwsh -NoProfile -Command "sudo apt-get install widget""#,
            vec![pwsh_backslash_elev],
        )
        .await
        .unwrap_err();
        assert!(pwsh_backslash_elev_err.contains("ELEVATED_COMMAND_JSON"), "{pwsh_backslash_elev_err}");

        let win_ps_elev = r#""C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -Command "sudo apt-get install widget""#;
        let win_ps_elev_err = run_codex_command_with_grants(&ws, win_ps_elev, vec![grant.clone()])
            .await
            .unwrap_err();
        assert!(win_ps_elev_err.contains("ELEVATED_COMMAND_JSON"), "{win_ps_elev_err}");

        // Safety stop still preserves the raw wrapper command in diagnostics.
        let destructive = r#"/bin/bash -lc "rm -rf /""#;
        let stop_err = run_codex_command_with_grants(&ws, destructive, Vec::new())
            .await
            .unwrap_err();
        assert!(stop_err.contains("safety stop") && stop_err.contains(destructive), "{stop_err}");

        let _ = std::fs::remove_dir_all(ws);
    }

    #[tokio::test]
    async fn project_folder_is_used_only_above_chat_access() {
        let ws = std::env::temp_dir().join(format!("consilium-ws-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&ws).unwrap();
        std::fs::write(ws.join("README.md"), "x").unwrap();
        let p = fake(r#"while [ "$1" != "-o" ]; do shift; done; cat >/dev/null; ls -A > "$2""#);
        assert_eq!(go(&p, Kind::Codex, Access::Edit, Some(&ws), "s").await.unwrap(), "README.md");
        assert!(go(&p, Kind::Codex, Access::Chat, Some(&ws), "s").await.is_err(), "chat access must not see the project");
        std::fs::remove_dir_all(ws).unwrap();
    }

    #[tokio::test]
    async fn claude_ending_without_a_result_gives_a_short_plain_error() {
        // A huge stream line and no result: one short line, not the raw stream.
        let big = "x".repeat(5000);
        let p = fake(&format!(r#"cat >/dev/null; printf '{{"type":"system","tools":"{big}"}}\n'; exit 1"#));
        let e = go(&p, Kind::ClaudeCode, Access::Chat, None, "s").await.unwrap_err();
        assert_eq!(e, "Claude CLI ended before reporting a final result (exit 1)");
        let p = fake(r#"cat >/dev/null; printf '{"type":"system"}\n'; exit 0"#);
        assert_eq!(go(&p, Kind::ClaudeCode, Access::Chat, None, "s").await.unwrap_err(), "Claude CLI ended before reporting a final result (exit 0)");
        // A long non-ASCII stderr is cut to its last characters, whole.
        let p = fake(r#"cat >/dev/null; i=0; while [ $i -lt 1000 ]; do printf 'é漢字'; i=$((i+1)); done >&2; exit 1"#);
        let e = go(&p, Kind::ClaudeCode, Access::Chat, None, "s").await.unwrap_err();
        assert!(e.starts_with("Claude CLI ended before reporting a final result (exit 1): "), "{e}");
        assert!(e.chars().count() < 500, "{} chars", e.chars().count());
        // A usage limit at the start of a long stderr survives the cut, so it still benches.
        let p = fake(r#"cat >/dev/null; printf 'Claude AI usage limit reached|1800003600 ' >&2; i=0; while [ $i -lt 1000 ]; do printf 'x' >&2; i=$((i+1)); done; exit 1"#);
        let e = go(&p, Kind::ClaudeCode, Access::Chat, None, "s").await.unwrap_err();
        assert!(e.contains("usage limit reached"), "{e}");
        assert!(crate::bench::usage_limit(&e, 1_800_000_000_000).is_some(), "{e}");
    }

    #[test]
    fn a_long_stream_error_keeps_its_kind_and_reset_time() {
        let filler = "z".repeat(1000);
        let line = format!(
            r#"{{"type":"assistant","error":"rate_limit","message":{{"content":[{{"type":"text","text":"{filler} |1800003600"}}]}}}}"#
        );
        let e = claude_stream_error(&line).unwrap();
        assert!(e.chars().count() <= ERROR_TAIL_CHARS + 3, "{} chars", e.chars().count());
        assert!(e.starts_with("rate_limit: ") && e.ends_with("|1800003600"), "{e}");
        assert_eq!(crate::bench::usage_limit(&e, 1_800_003_540_000), Some(1_800_003_600_000));
        let top = claude_stream_error(r#"{"type":"error","message":"quota exceeded"}"#).unwrap();
        assert!(crate::bench::usage_limit(&top, 0).is_some(), "{top}");
    }

    #[tokio::test]
    async fn a_usage_limit_in_the_stream_without_a_result_still_benches() {
        let p = fake(
            r#"cat >/dev/null; printf '{"type":"assistant","error":"rate_limit","message":{"content":[{"type":"text","text":"Claude AI usage limit reached|1800003600"}]}}\n'; exit 1"#,
        );
        let e = go(&p, Kind::ClaudeCode, Access::Chat, None, "s").await.unwrap_err();
        assert_eq!(e, "rate_limit: Claude AI usage limit reached|1800003600");
        assert_eq!(crate::bench::usage_limit(&e, 1_800_000_000_000), Some(1_800_003_600_000));
        let p = fake(r#"cat >/dev/null; printf '{"type":"error","error":{"type":"api_error","message":"Overloaded"}}\n'; exit 1"#);
        assert_eq!(go(&p, Kind::ClaudeCode, Access::Chat, None, "s").await.unwrap_err(), "api_error: Overloaded");
    }

    #[tokio::test]
    async fn claude_reply_is_parsed_from_json_and_errors_are_reported() {
        let p = fake(r#"cat >/dev/null; printf '{"type":"result","is_error":false,"result":"hello from claude"}'"#);
        assert_eq!(go(&p, Kind::ClaudeCode, Access::Chat, None, "s").await.unwrap(), "hello from claude");
        let p = fake(r#"cat >/dev/null; printf '{"type":"result","is_error":true,"result":"Not logged in"}'"#);
        assert_eq!(go(&p, Kind::ClaudeCode, Access::Chat, None, "s").await.unwrap_err(), "Not logged in");
        let p = fake(r#"cat >/dev/null; printf '{"type":"result","is_error":false,"result":"Partial reply","permission_denials":[{"tool_name":"Write"}]}'"#);
        assert_eq!(
            go(&p, Kind::ClaudeCode, Access::Edit, None, "s").await.unwrap_err(),
            "Claude Code denied a tool call. Access mode is Chat. Denied tools include Write.",
        );
        // A denied file read keeps the answer, with a note naming the denial.
        let p = fake(r#"cat >/dev/null; printf '{"type":"result","is_error":false,"result":"Answer without the file","permission_denials":[{"tool_name":"Read"}]}'"#);
        assert_eq!(
            go(&p, Kind::ClaudeCode, Access::Chat, None, "s").await.unwrap(),
            "Claude Code denied a tool call. Access mode is Chat. Denied tools include Read.\n\nAnswer without the file",
        );
        // ...but not when the answer carries a command box: that could retry the read another way.
        let p = fake(r#"cat >/dev/null; printf '{"type":"result","is_error":false,"result":"```powershell\\nGet-Content x\\n```","permission_denials":[{"tool_name":"Read"}]}'"#);
        assert!(go(&p, Kind::ClaudeCode, Access::Chat, None, "s").await.is_err());
        // ...nor when a read and a write were both denied.
        let p = fake(r#"cat >/dev/null; printf '{"type":"result","is_error":false,"result":"Partial","permission_denials":[{"tool_name":"Read"},{"tool_name":"Write"}]}'"#);
        assert!(go(&p, Kind::ClaudeCode, Access::Chat, None, "s").await.is_err());
    }

    #[tokio::test]
    async fn gemini_reply_and_errors_are_parsed_from_json() {
        let p = fake(r#"cat >/dev/null; printf '{"session_id":"x","response":"hello from gemini","stats":{}}'"#);
        assert_eq!(go(&p, Kind::GeminiCli, Access::Chat, None, "s").await.unwrap(), "hello from gemini");
        let p = fake(r#"cat >/dev/null; printf '{"session_id":"x","error":{"type":"Error","message":"Please set an Auth method","code":41}}'; exit 41"#);
        assert_eq!(go(&p, Kind::GeminiCli, Access::Chat, None, "s").await.unwrap_err(), "Please set an Auth method");
    }

    #[tokio::test]
    async fn antigravity_result_event_is_parsed_and_errors_reported() {
        let p = fake(
            r#"cat >/dev/null
echo '{"event":"init","init":{"cwd":"x"}}'
echo '{"event":"result","result":{"status":"SUCCESS","response":"hello from gemini","error":""}}'"#,
        );
        assert_eq!(go(&p, Kind::Antigravity, Access::Chat, None, "s").await.unwrap(), "hello from gemini");
        let p = fake(
            r#"cat >/dev/null
echo '{"event":"result","result":{"status":"SUCCESS","response":"inline plan","error":"","denied_actions":[{"action":"write_file"}]}}'"#,
        );
        assert_eq!(
            go(&p, Kind::Antigravity, Access::Chat, None, "s").await.unwrap(),
            "Antigravity denied a file write or edit.\n\ninline plan"
        );
        let p = fake(
            r#"cat >/dev/null
echo '{"event":"result","result":{"status":"ERROR","response":"","error":"authentication failed or timed out"}}'
exit 1"#,
        );
        assert_eq!(
            go(&p, Kind::Antigravity, Access::Chat, None, "s").await.unwrap_err(),
            "authentication failed or timed out (ERROR)"
        );
        let p = fake(
            r#"cat >/dev/null
echo '{"event":"step_update","step_update":{"step_type":"error_message"}}'
echo '{"event":"step_update","step_update":{"step_type":"agent_response","thinking":"private model reasoning must not reach the error"}}'
echo '{"event":"result","result":{"status":"SUCCESS","response":""}}'"#,
        );
        assert_eq!(
            go(&p, Kind::Antigravity, Access::Chat, None, "s").await.unwrap_err(),
            "Antigravity ended its turn without a reply after a model error; last step: Writing report"
        );
        let p = fake(
            r#"cat >/dev/null
echo '{"event":"step_update","step_update":{"step_type":"agent_response","text_delta":"partial","thinking":"private model reasoning must not reach the error"}}'
exit 7"#,
        );
        assert_eq!(
            go(&p, Kind::Antigravity, Access::Chat, None, "s").await.unwrap_err(),
            "exit 7: Antigravity exited without an error message"
        );
    }

    #[tokio::test]
    async fn denials_and_empty_replies_never_start_another_process() {
        let cases = [
            (
                Kind::Antigravity,
                Access::Chat,
                r#"{"event":"result","result":{"status":"SUCCESS","response":"Partial command content","denied_actions":[{"action":"command"}]}}"#,
                "Antigravity denied a tool call. Denied actions include command.",
            ),
            (
                Kind::Antigravity,
                Access::Chat,
                r#"{"event":"result","result":{"status":"SUCCESS","response":"I wrote the file and ran the check.","denied_actions":[{"action":"write_file"},{"action":"command"}]}}"#,
                "Antigravity denied a tool call. Denied actions include command, write_file.",
            ),
            (
                Kind::Antigravity,
                Access::Read,
                r#"{"event":"step_update","step_update":{"step_type":"tool","tool_name":"run_terminal_command","command":"non-executed test marker"}}"#,
                "Consilium stopped a command because Antigravity has read-only access.",
            ),
            (
                Kind::ClaudeCode,
                Access::Edit,
                r#"{"type":"result","is_error":false,"result":"```bash\necho consilium-1709-denied-reply\n```","permission_denials":[{"tool_name":"Bash"}]}"#,
                "Claude Code denied a tool call. Access mode is Edit. Denied tools include Bash.",
            ),
            (
                Kind::Antigravity,
                Access::Chat,
                r#"{"event":"result","result":{"status":"SUCCESS","response":""}}"#,
                "Antigravity ended its turn without a reply; last step: unknown",
            ),
            (
                Kind::ClaudeCode,
                Access::Chat,
                r#"{"type":"result","is_error":false,"result":""}"#,
                CLAUDE_EMPTY_REPLY_ERROR,
            ),
            (
                Kind::GeminiCli,
                Access::Chat,
                r#"{"session_id":"test","response":""}"#,
                GEMINI_CLI_EMPTY_REPLY_ERROR,
            ),
        ];
        for (kind, access, event, expected) in cases {
            let p = fake(&format!(
                "count=\"$(dirname \"$0\")/count\"\nprintf 'launch\\n' >> \"$count\"\ncat >/dev/null\nprintf '%s\\n' '{event}'",
            ));
            let outcome = run_observed_at(
                &p,
                kind,
                access,
                p.parent(),
                "system",
                "test turn",
                &crate::attach::Files::default(),
                &CancellationToken::new(),
                None,
                vec!["synthetic grant".into()],
                None,
            ).await;
            assert_eq!(outcome.err().as_deref(), Some(expected));
            let launches = std::fs::read_to_string(p.parent().unwrap().join("count")).unwrap();
            assert_eq!(launches.lines().count(), 1);
        }
    }

    #[test]
    fn codex_pre_turn_connection_failures_are_recognised_only_before_any_item() {
        let tls = "ERROR codex_api::endpoint::responses_websocket: failed to connect to Responses WebSocket stage=Tls";
        let started = r#"{"type":"thread.started"}
{"type":"turn.started"}"#;
        let error = codex_run_error(false, "", started, tls, "killed by signal 15 (SIGTERM)").unwrap();
        assert!(is_codex_pre_turn_connect_error(&error), "{error}");
        assert!(error.contains("(killed by signal 15 (SIGTERM))"), "{error}");
        let in_stream = r#"{"type":"turn.failed","error":{"message":"error sending request for url (https://chatgpt.com/backend-api/codex/responses)"}}"#;
        assert!(is_codex_pre_turn_connect_error(&codex_run_error(false, "", in_stream, "", "exit 1").unwrap()));
        let routing = r#"{"type":"error","message":"workspace routing discovery timed out"}"#;
        assert!(is_codex_pre_turn_connect_error(&codex_run_error(false, "", routing, "", "exit 1").unwrap()));
        // Any turn item means the run may have done something: report it, never retry.
        let acted = r#"{"type":"turn.started"}
{"type":"item.started","item":{"type":"command_execution","command":"touch x"}}"#;
        assert!(!is_codex_pre_turn_connect_error(&codex_run_error(false, "", acted, tls, "exit 1").unwrap()));
        // Ordinary failures and usage limits are not connection failures.
        assert!(!is_codex_pre_turn_connect_error(&codex_run_error(false, "", "", "boom", "exit 1").unwrap()));
        let quota = r#"{"type":"turn.failed","error":{"message":"limit","code":"usage_limit_reached"}}"#;
        assert!(!is_codex_pre_turn_connect_error(&codex_run_error(false, "", quota, "", "exit 1").unwrap()));
    }

    #[cfg(unix)]
    #[test]
    fn exit_label_names_signals_instead_of_exit_minus_one() {
        use std::os::unix::process::ExitStatusExt;
        assert_eq!(exit_label(Some(&std::process::ExitStatus::from_raw(9))), "killed by signal 9 (SIGKILL)");
        assert_eq!(exit_label(Some(&std::process::ExitStatus::from_raw(1 << 8))), "exit 1");
        assert_eq!(exit_label(None), "killed");
    }

    #[tokio::test]
    async fn codex_pre_turn_connection_failure_is_retried_once() {
        let script = r#"count="$(dirname "$0")/count"
printf 'launch\n' >> "$count"
cat >/dev/null
if [ "$(($(wc -l < "$count")))" -le "${FAILS:-1}" ]; then
    printf '{"type":"thread.started"}\n{"type":"turn.started"}\n'
    echo 'ERROR codex_api::endpoint::responses_websocket: failed to connect to Responses WebSocket stage=Tls' >&2
    exit 1
fi
while [ "$1" != "-o" ]; do shift; done
printf 'recovered reply' > "$2"
printf '{"type":"turn.completed"}\n'"#;
        let launches = |p: &Path| std::fs::read_to_string(p.parent().unwrap().join("count")).unwrap().lines().count();
        let run = |p: PathBuf, grants: Vec<String>| async move {
            run_observed_at(&p, Kind::Codex, Access::Chat, p.parent(), "s", "p",
                &crate::attach::Files::default(), &CancellationToken::new(), None, grants, None).await
        };
        // One transient failure: the retry answers.
        let p = fake(script);
        assert_eq!(run(p.clone(), Vec::new()).await.unwrap().text, "recovered reply");
        assert_eq!(launches(&p), 2);
        // Two failures: only one retry, and the error says so.
        let p = fake(&script.replace("${FAILS:-1}", "2"));
        let error = run(p.clone(), Vec::new()).await.expect_err("two failures stay an error");
        assert!(error.contains("also failed on one automatic retry"), "{error}");
        assert_eq!(launches(&p), 2);
        // A turn carrying an elevation grant is never relaunched.
        let p = fake(script);
        assert!(run(p.clone(), vec!["synthetic grant".into()]).await.is_err());
        assert_eq!(launches(&p), 1);
    }

    #[tokio::test]
    async fn renewing_a_revoked_full_capacity_grant_cannot_start_a_cli_retry() {
        let path = fake(r#"project="$(dirname "$0")"
printf 'launch\n' >> "$project/count"
cat >/dev/null
printf '[]' > "$project/chats/revoked.json"
mv "$project/chats/revoked.json" "$project/chats/auto-run.json"
mv "$project/chats/reapproved.json" "$project/chats/auto-run.json"
printf '{"type":"thread.started"}\n{"type":"turn.started"}\n'
echo 'ERROR codex_api::endpoint::responses_websocket: failed to connect to Responses WebSocket stage=Tls' >&2
exit 1"#);
        let project = path.parent().unwrap().canonicalize().unwrap();
        let store = Arc::new(crate::store::Store::new(project.join("chats")).unwrap());
        let conversation = store.create("Test project").unwrap().id;
        store.set_workspace(&conversation, project.to_str()).unwrap();
        let authorize = || crate::auto_run::set_with_project(store.dir(), &conversation, true, Some(project.clone())).unwrap();
        authorize();
        let approval = crate::auto_run::active_project(&store, &conversation, &project).unwrap();
        let state = store.dir().join("auto-run.json");
        let original = std::fs::read(&state).unwrap();
        crate::auto_run::set(store.dir(), &conversation, false).unwrap();
        authorize();
        let renewed = crate::auto_run::active_project(&store, &conversation, &project).unwrap();
        std::fs::rename(&state, store.dir().join("reapproved.json")).unwrap();
        std::fs::write(state, original).unwrap();
        let grant = crate::auto_run::TurnGrant { store: store.clone(), conversation: conversation.clone(), project: approval };
        let files = crate::attach::Files::default();
        let cancel = CancellationToken::new();

        let error = crate::auto_run::with_turn_grant(Some(grant), run_observed_at(
            &path, Kind::Codex, Access::Unrestricted, Some(&project), "system", "prompt",
            &files, &cancel, None, Vec::new(), None,
        )).await.expect_err("a revoked grant must prevent a retry");

        assert!(error.contains("Full capacity for this chat was revoked"), "{error}");
        assert!(renewed.is_current(&store, &conversation), "the CLI fixture must restore a fresh approval");
        assert_eq!(std::fs::read_to_string(project.join("count")).unwrap(), "launch\n");
        let _ = std::fs::remove_dir_all(project);
    }

    #[tokio::test]
    async fn elevated_model_failure_never_starts_a_fallback_process() {
        let p = fake(
            r#"count_file="$(dirname "$0")/count"
printf 'launch\n' >> "$count_file"
if [ "$1" = "models" ]; then
    printf 'gemini-3.8-flash\tGemini 3.8 Flash\n'
    exit 0
fi
cat >/dev/null
printf '%s\n' '{"event":"result","result":{"status":"ERROR","response":"","error":"NOT_FOUND (code 404): Requested entity was not found"}}'
exit 1"#,
        );
        let outcome = run_observed_at(
            &p,
            Kind::Antigravity,
            Access::Unrestricted,
            p.parent(),
            "system",
            "elevated turn",
            &crate::attach::Files::default(),
            &CancellationToken::new(),
            None,
            vec!["sudo launchctl kickstart system/test".into()],
            None,
        )
        .await;
        let error = match outcome {
            Ok(_) => panic!("expected the elevated model failure to end the turn"),
            Err(error) => error,
        };
        assert!(error.contains("NOT_FOUND (code 404)"), "{error}");
        let launches = std::fs::read_to_string(p.parent().unwrap().join("count")).unwrap();
        assert_eq!(launches.lines().count(), 1, "elevated turns must never relaunch");
    }

    #[tokio::test]
    async fn cancellation_authentication_and_quota_errors_never_recover() {
        let cancelled = fake(
            r#"count_file="$(dirname "$0")/count"
n=0
if [ -f "$count_file" ]; then n=$(cat "$count_file"); fi
n=$((n + 1))
echo "$n" > "$count_file"
cat >/dev/null
sleep 30"#,
        );
        let cancel = CancellationToken::new();
        let running_path = cancelled.clone();
        let running_cancel = cancel.clone();
        let running = tokio::spawn(async move {
            run_observed_at(
                &running_path,
                Kind::Antigravity,
                Access::Chat,
                None,
                "system",
                "conversation",
                &crate::attach::Files::default(),
                &running_cancel,
                None,
                Vec::new(),
                None,
            )
            .await
        });
        let count = cancelled.parent().unwrap().join("count");
        for _ in 0..100 {
            if count.is_file() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(count.is_file(), "the fake provider never started");
        cancel.cancel();
        let error = running
        .await
        .unwrap()
        .expect_err("cancellation ends the first attempt");
        assert_eq!(error, "stopped");
        assert_eq!(std::fs::read_to_string(count).unwrap().trim(), "1");

        for provider_error in ["authentication failed", "quota exceeded"] {
            let p = fake(&format!(
                r#"count_file="$(dirname "$0")/count"
n=0
if [ -f "$count_file" ]; then n=$(cat "$count_file"); fi
n=$((n + 1))
echo "$n" > "$count_file"
cat >/dev/null
echo '{{"event":"result","result":{{"status":"ERROR","response":"","error":"{provider_error}"}}}}'
exit 1"#
            ));
            let error = run_observed_at(
                &p,
                Kind::Antigravity,
                Access::Chat,
                None,
                "system",
                "conversation",
                &crate::attach::Files::default(),
                &CancellationToken::new(),
                None,
                Vec::new(),
                None,
            )
            .await
            .expect_err("provider errors are returned without recovery");
            assert!(error.contains(provider_error), "{error}");
            assert_eq!(std::fs::read_to_string(p.parent().unwrap().join("count")).unwrap().trim(), "1");
        }
    }

    #[tokio::test]
    async fn tool_folder_is_put_on_path_for_node_based_clis() {
        let p = fake(r#"cat >/dev/null; printf '{"response":"%s"}' "$(echo "$PATH" | cut -d: -f1)""#);
        let dir = p.parent().unwrap().display().to_string();
        assert_eq!(go(&p, Kind::GeminiCli, Access::Chat, None, "s").await.unwrap(), dir);
    }

    #[tokio::test]
    async fn arguments_are_passed_without_a_shell() {
        // Shell syntax in the system file stays literal data when the provider reads it.
        let p = fake(r#"cat >/dev/null; for a in "$@"; do last="$a"; done; printf '{"result":"%s"}' "$(cat "$last")""#);
        let tricky = "x; touch /tmp/consilium-pwned $(id) `id`";
        assert_eq!(go(&p, Kind::ClaudeCode, Access::Chat, None, tricky).await.unwrap(), tricky);
        assert!(!Path::new("/tmp/consilium-pwned").exists());
    }

    #[tokio::test]
    async fn stop_kills_the_whole_process_group() {
        let marker = std::env::temp_dir().join(format!("consilium-child-{}", uuid::Uuid::new_v4()));
        // The tool starts a grandchild that would create a file after 2 seconds.
        let p = fake(&format!("(sleep 2; touch '{}') & sleep 30", marker.display()));
        let cancel = CancellationToken::new();
        let c2 = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            c2.cancel();
        });
        let started = std::time::Instant::now();
        let r = run_at(&p, Kind::Codex, Access::Chat, None, "s", "p", &cancel, RUN_TIMEOUT).await;
        assert_eq!(r.unwrap_err(), "stopped");
        assert!(started.elapsed() < Duration::from_secs(3));
        tokio::time::sleep(Duration::from_millis(2500)).await;
        assert!(!marker.exists(), "the grandchild survived Stop");
    }

    #[tokio::test]
    async fn a_background_program_holding_the_output_open_does_not_hang_the_turn() {
        // The CLI exits, but a program it started keeps stdout open for 30 seconds.
        let p = fake(r#"cat >/dev/null; (sleep 30) & printf '{"result":"done"}'"#);
        let started = std::time::Instant::now();
        assert_eq!(go(&p, Kind::ClaudeCode, Access::Chat, None, "s").await.unwrap(), "done");
        // Well under the 30 seconds a hang would take; GitHub's busy Mac runners need the slack.
        assert!(started.elapsed() < Duration::from_secs(20));
    }

    #[tokio::test]
    async fn a_command_shown_for_approval_is_whole_when_a_read_ends_inside_a_letter() {
        // The two bytes of the letter arrive apart, and so do the two halves of the line.
        let p = fake(
            r#"cat >/dev/null
printf '{"type":"item.started","item":{"type":"command_execution","command":"sudo touch Gr\303'
sleep 1
printf '\266\303\237e"}}\n'
sleep 30"#,
        );
        let denied = go(&p, Kind::Codex, Access::Unrestricted, Some(&std::env::temp_dir()), "s").await.unwrap_err();
        assert!(denied.contains(r#"ELEVATED_COMMAND_JSON: "sudo touch Größe""#), "{denied}");
    }

    #[tokio::test]
    async fn time_limit_applies() {
        let p = fake("sleep 30");
        let r = run_at(&p, Kind::Codex, Access::Chat, None, "s", "p", &CancellationToken::new(), Duration::from_millis(500)).await;
        assert!(r.unwrap_err().contains("no activity for"));
    }

    #[tokio::test]
    async fn failures_report_the_tool_output() {
        let p = fake("cat >/dev/null; echo 'Error: not logged in' >&2; exit 3");
        let e = go(&p, Kind::Codex, Access::Chat, None, "s").await.unwrap_err();
        assert!(e.contains("exit 3") && e.contains("not logged in"), "{e}");
    }

    #[tokio::test]
    async fn an_unexpected_interactive_prompt_fails_fast_with_a_request() {
        let p = fake("cat >/dev/null; printf 'Do you trust this directory? (y/n) ' >&2; sleep 30");
        // Without interception the fake CLI sleeps for 30 seconds. Leave ample headroom for
        // loaded CI hosts and process-group teardown while proving it cannot wait that long.
        let e = tokio::time::timeout(
            Duration::from_secs(20),
            go(&p, Kind::ClaudeCode, Access::Chat, None, "s"),
        )
        .await
        .expect("the prompt watchdog ends the run")
        .unwrap_err();
        assert!(
            e.contains("waiting for interactive input") && e.contains("REQUEST:"),
            "{e}"
        );
    }

    #[tokio::test]
    async fn child_processes_receive_unbuffered_output_environment() {
        let p = fake(
            r#"cat >/dev/null; printf '{"response":"%s/%s/%s"}' "$PYTHONUNBUFFERED" "$NO_COLOR" "$FORCE_COLOR""#,
        );
        assert_eq!(
            go(&p, Kind::GeminiCli, Access::Chat, None, "s")
                .await
                .unwrap(),
            "1/1/0"
        );
    }

    #[test]
    fn built_in_flagship_agents_are_not_local() {
        for id in ["gpt", "claude", "gemini"] {
            let a = by_id(id).expect("builtin agent exists");
            assert!(!is_local(a), "{id} should be cloud/flagship, not local");
            assert!(!is_local_id(id), "{id} id check should not be local");
        }
    }
}
