//! What each AI has left of its plan, and when its limits reset, shared with the AIs so they know
//! when they and the others will be able to answer.
//!
//! The latest reading is kept in `usage.json` in the data folder, so the app and the terminal
//! command share it. Each AI's numbers come from its own CLI (see `agents::usage_of`). With the
//! setting on, it also holds codex-reset.com's unofficial forecast of the next global Codex reset.

use crate::agents::{self, UsageStatus};
use crate::engine::Engine;
use crate::store::now_ms;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::future::Future;
use std::path::Path;

/// A reading older than this is refreshed before a turn (in the background).
pub const STALE_MS: u64 = 10 * 60_000;
/// codex-reset.com asks for at most one request a minute; this asks far less often.
const FORECAST_EVERY_MS: u64 = 15 * 60_000;
const FORECAST_URL: &str = "https://codex-reset.com/api/forecast?tz=UTC";
pub const FORECAST_SITE: &str = "https://codex-reset.com/";

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Snapshot {
    /// When the AIs' usage was read (ms since the epoch).
    pub at: u64,
    /// By AI id; AIs whose CLI doesn't report usage are absent.
    pub agents: HashMap<String, UsageStatus>,
    #[serde(default)]
    pub forecast: Option<Forecast>,
    /// claude-resets.com's history of Claude Code resets (no forecast), when the setting is on.
    #[serde(default)]
    pub claude_resets: Option<crate::claude_resets::ClaudeResets>,
}

/// Which council members to include in a usage report. An available member can
/// appear even when its provider does not report usage.
pub(crate) fn status_members<'a>(
    members: &'a [String],
    switched_off: &[String],
    snapshot: &Snapshot,
    available: impl Fn(&str) -> bool,
) -> Vec<&'a str> {
    members
        .iter()
        .filter(|id| !switched_off.contains(id))
        .map(String::as_str)
        .filter(|id| {
            snapshot.agents.get(*id).is_none_or(|usage| usage.remaining_percent > 0)
                && !crate::localpower::is_powered_off(id)
                && available(id)
        })
        .collect()
}

/// codex-reset.com's forecast of the next global Codex usage reset (a goodwill reset OpenAI grants
/// every account). Unofficial and, by the site's own account, low-confidence.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Forecast {
    /// Chance of a global reset within 24 and 48 hours, in percent.
    pub chance_24h: Option<u32>,
    pub chance_48h: Option<u32>,
    pub confidence: Option<String>,
    /// The last verified global reset (ms since the epoch).
    pub last_reset_at: Option<u64>,
    /// An official announcement of an upcoming reset, if the site has one.
    pub official: Option<String>,
    pub fetched_at: u64,
}

/// Public forecasts of an unscheduled, provider-wide usage reset, by AI id, where one is known to
/// exist. Each AI's own reset times already come from its CLI; these are the extra "an early reset
/// may come" estimates. Only Codex (ChatGPT) has one so far, from codex-reset.com.
pub fn forecast_source(agent: &str) -> Option<&'static str> {
    match agent {
        "gpt" => Some(FORECAST_SITE),
        _ => None,
    }
}

/// The note posted when an AI joins the council. For an AI with no known reset forecast it asks
/// the council to check once on the web, so a forecast is used if one exists.
pub fn join_note(agent: &str, name: &str) -> String {
    match forecast_source(agent) {
        Some(site) => format!(
            "{name} joined the council. Its plan usage and reset times come from its own CLI, and {site} \
forecasts the next early, provider-wide reset."
        ),
        None => format!(
            "{name} joined the council. Its plan usage and reset times come from its own CLI where it reports \
them. One AI that can search the web, please run one quick search for a public forecast or tracker of \
early, provider-wide usage resets for {name} (like codex-reset.com is for Codex), and say what you find in \
one or two sentences. If a reliable one exists, save it with a REMEMBER: line naming the site; if not, say \
so plainly. The others don't need to search."
        ),
    }
}

pub fn load(data: &Path) -> Snapshot {
    let mut s: Snapshot =
        std::fs::read_to_string(data.join("usage.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    if let Some(f) = &mut s.forecast {
        f.official = f.official.take().and_then(|o| official_text(&serde_json::Value::String(o)));
    }
    s
}

fn save(data: &Path, s: &Snapshot) {
    let tmp = data.join("usage.json.tmp");
    if let Ok(bytes) = serde_json::to_vec_pretty(s) {
        if std::fs::write(&tmp, bytes).is_ok() {
            let _ = crate::store::replace_file(&tmp, &data.join("usage.json"));
        }
    }
}

/// Reads every council member's usage from its CLI (at the same time), and the forecast when it's
/// turned on and due, then saves and returns the reading.
pub async fn refresh(engine: &Engine) -> Snapshot {
    share_refresh(&engine.usage_refresh, sample(engine, false)).await
}

/// Concurrent callers share the reading produced by the in-flight caller. A canceled caller
/// leaves the slot empty so a waiter can retry. A later explicit request starts a fresh read.
async fn share_refresh(
    gate: &tokio::sync::Mutex<Option<Snapshot>>,
    sample: impl Future<Output = Snapshot>,
) -> Snapshot {
    let mut result = match gate.try_lock() {
        Ok(result) => result,
        Err(_) => {
            let result = gate.lock().await;
            if let Some(snapshot) = &*result {
                return snapshot.clone();
            }
            result
        }
    };
    *result = None;
    let snapshot = sample.await;
    *result = Some(snapshot.clone());
    snapshot
}

/// Lower tiers only, so repeated exhaustion cannot cycle back to a depleted premium model.
fn model_rank(kind: agents::Kind, model: &str) -> Option<usize> {
    let model = model.to_ascii_lowercase();
    let families: &[&str] = match kind {
        agents::Kind::ClaudeCode => &["fable", "opus", "sonnet", "haiku"],
        agents::Kind::Codex => &["astra", "sol", "terra", "luna"],
        // Gemini currently reports shared group limits, so this ordering is only used if
        // its CLI ever supplies distinct model and plan allowances.
        agents::Kind::GeminiCli | agents::Kind::Antigravity => {
            if model.contains("flash-lite") || model.contains("flash lite") || model.contains("flash_lite") { return Some(3); }
            if model.contains("flash-low") || model.contains("flash (low)") || model.contains("flash-minimal") { return Some(2); }
            &["pro", "flash"]
        }
        _ => return None,
    };
    families.iter().position(|family| model.split(|c: char| !c.is_ascii_alphanumeric()).any(|part| part == *family))
}

/// Prefer the least expensive documented Gemini family actually returned by this installation.
fn lowest_gemini_model(offered: Vec<agents::ModelChoice>) -> Option<agents::ModelChoice> {
    offered.into_iter()
        .filter(|m| m.id.starts_with("gemini-"))
        .filter_map(|m| model_rank(agents::Kind::Antigravity, &m.id).map(|rank| (rank, m)))
        .max_by(|(ar, a), (br, b)| ar.cmp(br).then_with(|| b.id.cmp(&a.id)))
        .map(|(_, model)| model)
}

/// Gemini sometimes allows a cheaper model after the shared usage display reaches zero.
/// Try the lowest advertised tier, without inventing quota or attempting to bypass a refusal.
pub(crate) async fn gemini_lowest_fallback(
    config: &crate::config::Config,
    bench: &crate::bench::Bench,
    agent: &agents::Agent,
    expected: Option<&str>,
    after_error: bool,
    until: u64,
    cancel: &tokio_util::sync::CancellationToken,
) -> Option<(String, String)> {
    if agent.id != "gemini" || cancel.is_cancelled() { return None; }
    let offered = tokio::select! {
        offered = agents::list_models(agent) => offered,
        _ = cancel.cancelled() => return None,
    };
    let lowest = lowest_gemini_model(offered)?;
    let now = now_ms();
    if after_error && expected == Some(lowest.id.as_str()) {
        // The lowest model itself already refused a real request.
        bench.deny_gemini_retry(&lowest.id, now, until);
        return None;
    }
    if !bench.can_try_gemini(&lowest.id, now) || cancel.is_cancelled() { return None; }
    if !config.set_model_if_current(agent.id, expected, &lowest.id).ok()? { return None; }
    if !bench.arm_gemini_retry(&lowest.id, now, until) { return None; }
    let note = format!(
        "Model fallback: Gemini is trying {} (lowest available in the CLI) before sitting out. The reported quota may still be exhausted; if this model is refused, Gemini will be benched.",
        lowest.name
    );
    Some((lowest.id, note))
}

fn model_only_exhausted(usage: &UsageStatus) -> bool {
    usage.overall.as_ref().is_some_and(|m| m.remaining_percent > 0)
        && usage.model.as_ref().is_some_and(|m| !m.shared && m.remaining_percent == 0)
}

fn lower_models(kind: agents::Kind, current: &str, mut offered: Vec<agents::ModelChoice>) -> Vec<agents::ModelChoice> {
    let Some(from) = model_rank(kind, current) else { return Vec::new() };
    offered.retain(|m| model_rank(kind, &m.id).is_some_and(|rank| rank > from));
    offered.sort_by_key(|m| model_rank(kind, &m.id));
    offered
}

/// Verify allowance on each lower model before saving a switch. Do not treat an unknown
/// model/plan reading, a shared exhausted plan, or elapsed reset time as available quota.
pub(crate) async fn fallback_model(
    config: &crate::config::Config,
    agent: &agents::Agent,
    expected: Option<&str>,
    reading: &UsageStatus,
    cancel: &tokio_util::sync::CancellationToken,
) -> Option<(String, UsageStatus, String)> {
    if !model_only_exhausted(reading) || cancel.is_cancelled() { return None; }
    let previous = reading.model.as_ref()?.label.clone();
    let kind = agents::effective_kind(agent);
    let current = expected.unwrap_or(&previous);
    if model_rank(kind, current).is_none() || model_rank(kind, current) != model_rank(kind, &previous) {
        return None;
    }
    let offered = tokio::select! {
        choices = agents::list_models(agent) => choices,
        _ = cancel.cancelled() => return None,
    };
    for candidate in lower_models(kind, current, offered) {
        let usage = tokio::select! {
            usage = agents::usage_of(agent, Some(&candidate.id)) => usage,
            _ = cancel.cancelled() => return None,
        };
        let Some(usage) = usage else { continue };
        match usage.overall.as_ref().map(|m| m.remaining_percent) {
            Some(0) => return None,
            None => continue,
            Some(_) => {}
        }
        if !usage.model.as_ref().is_some_and(|m| m.remaining_percent > 0
            && model_rank(kind, &m.label) == model_rank(kind, &candidate.id)) { continue; }
        if cancel.is_cancelled() || !config.set_model_if_current(agent.id, expected, &candidate.id).ok()? {
            return None;
        }
        let note = format!("Model fallback: {} switched from {} to {} because its model-specific usage ran out. Your provider plan still has usage left.", agent.name, previous, candidate.name);
        return Some((candidate.id, usage, note));
    }
    None
}

async fn sample(engine: &Engine, skip_if_fresh: bool) -> Snapshot {
    let before = load(&engine.data);
    if skip_if_fresh && now_ms().saturating_sub(before.at) < STALE_MS {
        return before;
    }
    let last = engine.last_models();
    let mut tasks = tokio::task::JoinSet::new();
    for agent in agents::all().into_iter().filter(|a| engine.config.is_member(a.id)) {
        let expected = engine.config.model(agent.id);
        let model = expected.clone().or_else(|| last.get(agent.id).cloned());
        let config = engine.config.clone();
        let bench = engine.bench.clone();
        tasks.spawn(async move {
            let mut reading = agents::usage_of(agent, model.as_deref()).await;
            let mut note = None;
            if let Some(usage) = &reading {
                let cancel = tokio_util::sync::CancellationToken::new();
                if agent.id == "gemini" && usage.remaining_percent == 0 {
                    let now = now_ms();
                    let until = usage.windows.iter().filter(|w| w.remaining_percent == 0)
                        .filter_map(|w| w.resets_at).filter(|&t| t > now).max()
                        .unwrap_or(now + crate::bench::DEFAULT_COOLDOWN_MS);
                    if !bench.gemini_retry_active(now) {
                        if let Some((_, notification)) = gemini_lowest_fallback(
                            &config, &bench, agent, expected.as_deref(), false, until, &cancel,
                        ).await {
                            // Keep the actual 0% meter; the bench's bounded trial admits real work.
                            note = Some(notification);
                        }
                    }
                } else if let Some((_, replacement, notification)) = fallback_model(
                    &config, agent, expected.as_deref(), usage, &cancel,
                ).await {
                    reading = Some(replacement);
                    note = Some(notification);
                }
            }
            (agent.id.to_string(), reading, note)
        });
    }
    let mut snapshot = Snapshot { at: now_ms(), ..Snapshot::default() };
    while let Some(r) = tasks.join_next().await {
        if let Ok((id, Some(usage), note)) = r {
            if let Some(note) = note {
                engine.bench.clear(&id);
                if let Some(chat) = engine.store.list().into_iter().next() {
                    let _ = engine.note(&chat.id, &note);
                }
            }
            snapshot.agents.insert(id, usage);
        }
    }
    snapshot.forecast = if engine.config.get().reset_forecast {
        match before.forecast {
            Some(f) if now_ms().saturating_sub(f.fetched_at) < FORECAST_EVERY_MS => Some(f),
            old => fetch_forecast().await.or(old),
        }
    } else {
        None
    };
    snapshot.claude_resets = if engine.config.get().reset_forecast {
        match before.claude_resets {
            Some(r) if now_ms().saturating_sub(r.fetched_at) < crate::claude_resets::EVERY_MS => Some(r),
            old => crate::claude_resets::fetch().await.or(old),
        }
    } else {
        None
    };
    save(&engine.data, &snapshot);
    engine.bench.update_from(&snapshot, now_ms());
    snapshot
}

/// Refreshes in the background if the saved reading is old, so the next turn's AIs see fresh numbers.
pub fn refresh_if_stale(engine: &std::sync::Arc<Engine>) {
    // Tests use stand-in AIs. A real reading of this computer's plans (an AI at 0%) would bench them.
    if cfg!(test) || now_ms().saturating_sub(load(&engine.data).at) < STALE_MS {
        return;
    }
    let e = engine.clone();
    engine.spawn_task(Box::pin(async move {
        share_refresh(&e.usage_refresh, sample(&e, true)).await;
    }));
}

/// Asks codex-reset.com's documented forecast API, with the User-Agent its terms ask for (the
/// project and where to reach it). Uses the system's curl, so Consilium needs no HTTP library.
async fn fetch_forecast() -> Option<Forecast> {
    let ua = format!("Consilium/{} (+https://github.com/Ag3nt47/consilium-ai)", env!("CARGO_PKG_VERSION"));
    let mut cmd = tokio::process::Command::new("curl");
    cmd.args(["-fsS", "--max-time", "10", "-A", &ua, FORECAST_URL]).stdin(std::process::Stdio::null()).kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    let out = tokio::time::timeout(std::time::Duration::from_secs(15), cmd.output()).await.ok()?.ok()?;
    if !out.status.success() {
        return None;
    }
    parse_forecast(&String::from_utf8_lossy(&out.stdout), now_ms())
}

/// Only the fields the site documents as stable.
fn parse_forecast(json: &str, now: u64) -> Option<Forecast> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let p = &v["probabilities"];
    let chance = |k: &str| p[k].as_u64().map(|n| n.min(100) as u32);
    let official = official_text(&v["official_signal"]);
    Some(Forecast {
        chance_24h: chance("rounded_24h"),
        chance_48h: chance("rounded_48h"),
        confidence: v["confidence"].as_str().map(str::to_string),
        last_reset_at: v["last_reset_at"].as_str().and_then(agents::iso_ms),
        official,
        fetched_at: now,
    })
}

/// A short, readable line for the site's official signal. The site now sends an object (tier, a
/// window with a label, a summary); showing it raw filled the whole ChatGPT box with JSON.
fn official_text(v: &serde_json::Value) -> Option<String> {
    let clip = |s: &str| -> Option<String> {
        let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
        match s.chars().count() {
            0 => None,
            n if n > 100 => Some(format!("{}…", s.chars().take(99).collect::<String>())),
            _ => Some(s),
        }
    };
    match v {
        serde_json::Value::String(s) => match serde_json::from_str::<serde_json::Value>(s) {
            // A reading saved by an older build holds the object as a JSON string.
            Ok(inner @ serde_json::Value::Object(_)) => official_text(&inner),
            _ => clip(s),
        },
        serde_json::Value::Object(_) => {
            let when = v["window"]["label"].as_str().or_else(|| v["summary"].as_str())?;
            let text = match v["signal_tier"].as_str().filter(|t| !t.is_empty()) {
                Some(tier) => format!("{when} ({tier})"),
                None => when.to_string(),
            };
            clip(&text)
        }
        _ => None,
    }
}

/// "Tue 2026-11-17 19:00 UTC (in 2 d 3 h)".
pub fn when(ms: u64, now: u64) -> String {
    let secs = ms / 1000;
    let days = (secs / 86_400) as i64;
    let (h, m) = ((secs % 86_400) / 3600, (secs % 3600) / 60);
    // Civil-from-days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(mo <= 2);
    let weekday = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][days.rem_euclid(7) as usize];
    let rel = if ms > now {
        let mins = (ms - now).div_ceil(60_000);
        match (mins / 1440, (mins % 1440) / 60, mins % 60) {
            (0, 0, m) => format!("in {m} min"),
            (0, h, m) => format!("in {h} h {m} min"),
            (d, h, _) => format!("in {d} d {h} h"),
        }
    } else {
        "already passed".into()
    };
    format!("{weekday} {y:04}-{mo:02}-{d:02} {h:02}:{m:02} UTC ({rel})")
}

fn describe(m: &agents::UsageMeter, now: u64) -> String {
    let resets: Vec<String> = m
        .windows
        .iter()
        .map(|w| match w.resets_at {
            Some(t) => format!("{} {}% left, resets {}", w.label.to_lowercase(), w.remaining_percent, when(t, now)),
            None => format!("{} {}% left", w.label.to_lowercase(), w.remaining_percent),
        })
        .collect();
    format!("{}% left ({})", m.remaining_percent, resets.join("; "))
}

/// The usage section of an AI's instructions: every council member's model and overall usage with
/// reset times, `me` marked as "you", and the forecast if there is one.
pub fn for_prompt(s: &Snapshot, members: &[String], me: &str, now: u64) -> Option<String> {
    let mut lines = Vec::new();
    for id in members {
        let Some(u) = s.agents.get(id) else { continue };
        let name = agents::by_id(id).map_or(id.as_str(), |a| a.name);
        let who = if id == me { format!("{name} (you)") } else { name.to_string() };
        let mut parts = Vec::new();
        if let Some(m) = &u.model {
            if m.shared {
                parts.push(format!("current model {} has no separate limit and draws on the overall one", m.label));
            } else {
                parts.push(format!("current model {}: {}", m.label, describe(m, now)));
            }
        }
        if let Some(o) = &u.overall {
            parts.push(format!("overall: {}", describe(o, now)));
        }
        match u.resets_available {
            Some(1) => parts.push("1 usage reset available to redeem".into()),
            Some(n) if n > 1 => parts.push(format!("{n} usage resets available to redeem")),
            _ => {}
        }
        if !parts.is_empty() {
            lines.push(format!("- {who}: {}", parts.join("; ")));
        }
    }
    if lines.is_empty() && s.forecast.is_none() && s.claude_resets.is_none() {
        return None;
    }
    let age = now.saturating_sub(s.at) / 60_000;
    let mut out = format!(
        "\n\nPlan usage, from each AI's own CLI ({}):\n{}",
        if age == 0 { "just now".to_string() } else { format!("{age} min ago") },
        lines.join("\n")
    );
    out.push_str(
        "\nAn AI at 0% can't answer until its limit resets; the others carry on. Keep this in mind when \
splitting work, and tell the human when someone will be back if it matters.",
    );
    if let Some(f) = &s.forecast {
        let mut line = String::from("\nGlobal Codex reset forecast (unofficial, codex-reset.com): ");
        if let Some(o) = &f.official {
            line.push_str(&format!("official signal: {o}; "));
        }
        match (f.chance_24h, f.chance_48h) {
            (Some(a), Some(b)) => line.push_str(&format!("{a}% chance within 24 h, {b}% within 48 h")),
            (Some(a), None) => line.push_str(&format!("{a}% chance within 24 h")),
            _ => line.push_str("no estimate"),
        }
        if let Some(c) = &f.confidence {
            line.push_str(&format!(" ({c} confidence)"));
        }
        if let Some(t) = f.last_reset_at {
            line.push_str(&format!("; last global reset {}", when(t, now)));
        }
        line.push_str(". It's an estimate, not a promise.");
        out.push_str(&line);
    }
    if let Some(r) = &s.claude_resets {
        out.push_str(&crate::claude_resets::prompt_line(r, now));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::{UsageMeter, UsageWindow};

    #[tokio::test]
    async fn concurrent_usage_reads_share_one_sample_and_later_refresh_is_fresh() {
        let gate = tokio::sync::Mutex::new(None);
        let (started, waiting) = tokio::sync::oneshot::channel();
        let (release, finish) = tokio::sync::oneshot::channel();
        let first = share_refresh(&gate, async {
            started.send(()).unwrap();
            finish.await.unwrap();
            Snapshot { at: 11, ..Snapshot::default() }
        });
        let second = async {
            waiting.await.unwrap();
            let follower = share_refresh(&gate, async { panic!("duplicate provider usage read") });
            tokio::pin!(follower);
            tokio::select! {
                biased;
                _ = &mut follower => panic!("returned before the current sample finished"),
                _ = std::future::ready(()) => release.send(()).unwrap(),
            }
            follower.await
        };
        let (first, second) = tokio::join!(first, second);
        assert_eq!(first, second);
        let later = share_refresh(&gate, async { Snapshot { at: 12, ..Snapshot::default() } }).await;
        assert_eq!(later.at, 12);
    }

    #[tokio::test]
    async fn waiting_usage_read_retries_if_the_first_is_canceled() {
        let gate = tokio::sync::Mutex::new(Some(Snapshot { at: 10, ..Snapshot::default() }));
        let (started, waiting) = tokio::sync::oneshot::channel();
        let (cancel, canceled) = tokio::sync::oneshot::channel();
        let owner = async {
            tokio::select! {
                _ = share_refresh(&gate, async {
                    started.send(()).unwrap();
                    std::future::pending::<Snapshot>().await
                }) => panic!("usage read ended unexpectedly"),
                _ = canceled => {}
            }
        };
        let waiter = async {
            waiting.await.unwrap();
            let follower = share_refresh(&gate, async { Snapshot { at: 11, ..Snapshot::default() } });
            tokio::pin!(follower);
            tokio::select! {
                biased;
                _ = &mut follower => panic!("returned before cancellation"),
                _ = std::future::ready(()) => cancel.send(()).unwrap(),
            }
            follower.await
        };
        let (_, result) = tokio::join!(owner, waiter);
        assert_eq!(result.at, 11);
    }

    fn meter(label: &str, pct: u8, resets: Option<u64>, shared: bool) -> UsageMeter {
        UsageMeter {
            label: label.into(),
            remaining_percent: pct,
            windows: vec![UsageWindow { label: "Weekly limit".into(), remaining_percent: pct, resets_at: resets }],
            shared,
        }
    }

    #[test]
    fn times_are_given_in_utc_with_how_long_until() {
        let t = 1_794_942_000_000; // Tue 2026-11-17 19:00 UTC
        assert_eq!(when(t, t - 2 * 86_400_000 - 3 * 3_600_000), "Tue 2026-11-17 19:00 UTC (in 2 d 3 h)");
        assert_eq!(when(t, t - 90 * 60_000), "Tue 2026-11-17 19:00 UTC (in 1 h 30 min)");
        assert!(when(t, t + 1).ends_with("(already passed)"));
    }

    #[test]
    fn every_ai_sees_everyones_model_and_overall_usage_with_resets() {
        let now = 1_794_942_000_000 - 3_600_000;
        let mut s = Snapshot { at: now - 120_000, ..Snapshot::default() };
        s.agents.insert(
            "claude".into(),
            UsageStatus {
                remaining_percent: 0,
                windows: vec![],
                model: Some(meter("Fable", 0, Some(1_794_942_000_000), false)),
                overall: Some(meter("Claude", 41, None, false)),
                resets_available: None,
            },
        );
        s.agents.insert(
            "gpt".into(),
            UsageStatus {
                remaining_percent: 14,
                windows: vec![],
                model: Some(meter("GPT-6.1-Sol", 14, None, true)),
                overall: Some(meter("ChatGPT", 14, None, false)),
                resets_available: Some(2),
            },
        );
        let members = vec!["gpt".to_string(), "claude".to_string()];
        let text = for_prompt(&s, &members, "claude", now).unwrap();
        assert!(text.contains("(2 min ago)"), "{text}");
        assert!(text.contains("2 usage resets available to redeem"), "{text}");
        assert_eq!(text.matches("available to redeem").count(), 1, "only ChatGPT has resets: {text}");
        assert!(text.contains("- ChatGPT: current model GPT-6.1-Sol has no separate limit"), "{text}");
        assert!(text.contains("- Claude (you): current model Fable: 0% left (weekly limit 0% left, resets Tue 2026-11-17 19:00 UTC (in 1 h 0 min))"), "{text}");
        assert!(text.contains("overall: 41% left"), "{text}");
        assert!(!text.contains("codex-reset"), "no forecast unless it's on");
        assert_eq!(for_prompt(&Snapshot::default(), &members, "gpt", now), None);
    }

    #[test]
    fn a_new_ai_without_a_known_forecast_asks_for_one_search() {
        assert!(join_note("gpt", "ChatGPT").contains("codex-reset.com"));
        let n = join_note("gemini", "Gemini");
        assert!(n.contains("quick search") && n.contains("REMEMBER:"));
    }

    #[test]
    fn the_forecast_uses_only_documented_fields() {
        let json = r#"{"probabilities":{"rounded_24h":17,"rounded_48h":31,"raw_24h":0.167},"confidence":"low","last_reset_at":"2026-10-28T06:35:38.000Z","official_signal":null,"updated_at":"2026-11-15T15:47:48.948Z"}"#;
        let f = parse_forecast(json, 5).unwrap();
        assert_eq!((f.chance_24h, f.chance_48h, f.confidence.as_deref(), f.official.as_deref(), f.fetched_at), (Some(17), Some(31), Some("low"), None, 5));
        assert!(f.last_reset_at.is_some());
        let s = Snapshot { at: 0, agents: HashMap::new(), forecast: Some(f), claude_resets: None };
        let text = for_prompt(&s, &[], "gpt", 1_795_000_000_000).unwrap();
        assert!(text.contains("17% chance within 24 h, 31% within 48 h (low confidence)"), "{text}");
        assert!(parse_forecast("not json", 0).is_none());
    }

    #[test]
    fn an_official_signal_object_becomes_one_short_line() {
        let json = r#"{"probabilities":{"rounded_24h":13},"official_signal":{"alert_event_id":"signal:1:likely","kind":"signal","score":{"band":"dated_commitment","value":93},"signal_tier":"likely","summary":"Global reset tomorrow around 4pm PST.","window":{"label":"around 4 PM PT on Dec 1","target_at":"2026-12-02T00:00:00.000Z"}}}"#;
        let f = parse_forecast(json, 0).unwrap();
        assert_eq!(f.official.as_deref(), Some("around 4 PM PT on Dec 1 (likely)"));
        // A reading saved by an older build, holding the object as raw JSON text, is tidied too.
        let saved = serde_json::Value::String(serde_json::from_str::<serde_json::Value>(json).unwrap()["official_signal"].to_string());
        assert_eq!(official_text(&saved).as_deref(), Some("around 4 PM PT on Dec 1 (likely)"));
        assert_eq!(official_text(&serde_json::json!({"summary": "Reset soon"})).as_deref(), Some("Reset soon"));
        assert_eq!(official_text(&serde_json::json!({"kind": "signal"})), None);
        assert_eq!(official_text(&serde_json::json!("x".repeat(300))).unwrap().chars().count(), 100);
    }
}


/// Measured allowance for the configured model and its plan. Unknown readings never become 100%.
pub fn capacity(snapshot: &Snapshot, agent: &str, now: u64) -> Option<u8> {
    if snapshot.at == 0 || snapshot.at > now || now - snapshot.at >= STALE_MS
        || agents::is_local_id(agent) {
        return None;
    }
    let usage = snapshot.agents.get(agent)?;
    let mut meters = Vec::new();
    if let Some(overall) = &usage.overall { meters.push(overall); }
    if let Some(model) = &usage.model {
        if !model.shared || meters.is_empty() { meters.push(model); }
    }
    let (mut remaining, mut crossed_reset) = (100, false);
    if meters.is_empty() {
        remaining = usage.remaining_percent.min(100);
        for window in &usage.windows {
            remaining = remaining.min(window.remaining_percent);
            crossed_reset |= window.resets_at.is_some_and(|at| snapshot.at < at && at <= now);
        }
    } else {
        for meter in meters {
            remaining = remaining.min(meter.remaining_percent);
            for window in &meter.windows {
                remaining = remaining.min(window.remaining_percent);
                crossed_reset |= window.resets_at.is_some_and(|at| snapshot.at < at && at <= now);
            }
        }
    }
    // Credits, forecasts and a clock crossing a reset do not prove quota was replenished.
    if remaining > 0 && crossed_reset { None } else { Some(remaining) }
}

#[cfg(test)]
mod capacity_tests {
    use super::*;
    use crate::agents::{UsageMeter, UsageStatus, UsageWindow};
    const NOW: u64 = 2_000_000;

    fn meter(remaining: u8, shared: bool) -> UsageMeter {
        UsageMeter { label: "test".into(), remaining_percent: remaining, windows: vec![], shared }
    }
    fn sample() -> Snapshot {
        Snapshot { at: NOW - 1, agents: HashMap::from([("gpt".into(), UsageStatus {
            remaining_percent: 20, windows: vec![], overall: Some(meter(80, false)),
            model: Some(meter(20, false)), resets_available: None,
        })]), ..Snapshot::default() }
    }
    #[test]
    fn gemini_uses_lowest_advertised_model_not_a_guessed_model() {
        let choices = |ids: &[&str]| ids.iter().map(|id| agents::ModelChoice { id: (*id).into(), name: (*id).into() }).collect();
        assert_eq!(lowest_gemini_model(choices(&["gemini-3.8-pro", "gemini-3.8-flash-high", "gemini-3.8-flash-low", "gemini-3.1-flash-lite"])).unwrap().id, "gemini-3.1-flash-lite");
        assert_eq!(lowest_gemini_model(choices(&["gemini-3.8-pro", "gemini-3.8-flash-low", "gemini-3.8-flash-high"])).unwrap().id, "gemini-3.8-flash-low");
        assert_eq!(lowest_gemini_model(choices(&["gemini-3.8-pro", "gemini-3.8-flash"])).unwrap().id, "gemini-3.8-flash");
        assert!(lowest_gemini_model(choices(&["claude-haiku", "unknown"])).is_none());
    }

    #[test]
    fn fallback_uses_lower_tiers_only_and_never_shared_plan_exhaustion() {
        let options = |ids: &[&str]| ids.iter().map(|id| agents::ModelChoice { id: (*id).into(), name: (*id).into() }).collect();
        let ids = |choices: Vec<agents::ModelChoice>| choices.into_iter().map(|m| m.id).collect::<Vec<_>>();
        assert_eq!(ids(lower_models(agents::Kind::ClaudeCode, "Claude Fable 5.2", options(&["haiku", "sonnet", "fable", "opus"]))), ["opus", "sonnet", "haiku"]);
        assert_eq!(ids(lower_models(agents::Kind::ClaudeCode, "opus", options(&["fable", "sonnet", "haiku"]))), ["sonnet", "haiku"]);
        assert_eq!(ids(lower_models(agents::Kind::Codex, "gpt-6.3-astra", options(&["gpt-6.1-terra", "gpt-6.3-astra", "gpt-6.2-sol"]))), ["gpt-6.2-sol", "gpt-6.1-terra"]);
        assert!(lower_models(agents::Kind::ClaudeCode, "haiku", options(&["fable", "opus"])).is_empty());
        assert_eq!(ids(lower_models(agents::Kind::Antigravity, "gemini-3.8-pro", options(&["gemini-3.8-flash-low", "gemini-3.8-flash-high", "gemini-3.8-pro"]))), ["gemini-3.8-flash-high", "gemini-3.8-flash-low"]);
        let mut reading = sample().agents.remove("gpt").unwrap();
        reading.model.as_mut().unwrap().remaining_percent = 0;
        assert!(model_only_exhausted(&reading));
        reading.overall.as_mut().unwrap().remaining_percent = 0;
        assert!(!model_only_exhausted(&reading));
        reading.overall = None;
        assert!(!model_only_exhausted(&reading));
    }

    #[test]
    fn fresh_selected_model_and_plan_limits_both_apply() {
        let mut snapshot = sample();
        assert_eq!(capacity(&snapshot, "gpt", NOW), Some(20));
        snapshot.agents.get_mut("gpt").unwrap().model.as_mut().unwrap().remaining_percent = 0;
        assert_eq!(capacity(&snapshot, "gpt", NOW), Some(0));
        let usage = snapshot.agents.get_mut("gpt").unwrap();
        usage.model = Some(meter(100, true));
        usage.overall.as_mut().unwrap().windows.push(UsageWindow {
            label: "short".into(), remaining_percent: 0, resets_at: Some(NOW + 1),
        });
        assert_eq!(capacity(&snapshot, "gpt", NOW), Some(0));
    }
    #[test]
    fn missing_future_and_stale_samples_are_unknown() {
        let mut snapshot = sample();
        assert_eq!(capacity(&snapshot, "claude", NOW), None);
        for at in [0, NOW + 1, NOW - STALE_MS] {
            snapshot.at = at;
            assert_eq!(capacity(&snapshot, "gpt", NOW), None);
        }
        snapshot.at = NOW - STALE_MS + 1;
        assert_eq!(capacity(&snapshot, "gpt", NOW), Some(20));
    }
    #[test]
    fn credits_forecasts_and_elapsed_reset_dates_do_not_replenish_zero() {
        let mut snapshot = sample();
        let usage = snapshot.agents.get_mut("gpt").unwrap();
        usage.model = None;
        usage.overall = Some(meter(0, false));
        usage.resets_available = Some(5);
        usage.overall.as_mut().unwrap().windows.push(UsageWindow {
            label: "weekly".into(), remaining_percent: 0, resets_at: Some(NOW),
        });
        snapshot.forecast = Some(Forecast { chance_24h: Some(100), ..Forecast::default() });
        assert_eq!(capacity(&snapshot, "gpt", NOW), Some(0));
        snapshot.at = NOW;
        let usage = snapshot.agents.get_mut("gpt").unwrap();
        usage.overall.as_mut().unwrap().remaining_percent = 70;
        usage.overall.as_mut().unwrap().windows[0].remaining_percent = 70;
        assert_eq!(capacity(&snapshot, "gpt", NOW), Some(70));
    }
    #[test]
    fn legacy_limits_and_positive_readings_crossing_reset_are_handled() {
        let mut snapshot = sample();
        let usage = snapshot.agents.get_mut("gpt").unwrap();
        usage.model = None;
        usage.overall = None;
        usage.windows = vec![UsageWindow { label: "legacy".into(), remaining_percent: 10, resets_at: None }];
        assert_eq!(capacity(&snapshot, "gpt", NOW), Some(10));
        snapshot.agents.get_mut("gpt").unwrap().windows[0].resets_at = Some(NOW);
        assert_eq!(capacity(&snapshot, "gpt", NOW), None);
    }
}
