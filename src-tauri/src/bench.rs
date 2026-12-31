//! AIs that have run out of usage (a plan's message allowance, a rate limit, or a quota).
//!
//! When an AI's CLI reports a usage limit, that AI is "benched" until its limit resets: the
//! council carries on without it, its turns go to the other members, and it isn't asked again
//! until the reset time (when the CLI says it) or a default cooldown has passed. A successful
//! answer, or Retry in the UI, takes it off the bench early.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;

/// How long an AI sits out when its CLI doesn't say when the limit resets.
pub const DEFAULT_COOLDOWN_MS: u64 = 30 * 60 * 1000;
const LOCAL_RETRY_MS: u64 = 60 * 1000;
/// Reset times further away than this are capped, so a misread number can't bench an AI for good.
const MAX_COOLDOWN_MS: u64 = 7 * 24 * 60 * 60 * 1000;

/// One bounded lowest-tier allowance attempt. The provider, not this marker, decides whether
/// the model accepts the request. Keep the reported quota unchanged.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct GeminiRetry {
    model: String,
    until: u64,
    denied: bool,
}

#[derive(Default)]
pub struct Bench {
    /// Agent id → time (ms since the epoch) its usage limit resets.
    until: Mutex<HashMap<String, u64>>,
    /// Endpoint failures are a short scheduling hold, independent of plan usage.
    local_unavailable: Mutex<HashMap<String, u64>>,
    /// Agents whose reset time came from the AI itself (its CLI's error or its usage reading),
    /// not Consilium's default retry guess. Only these show a "back at" time.
    known: Mutex<HashSet<String>>,
    /// Consilium's data folder, whose usage.json says when each AI's plan limits reset.
    data: Option<PathBuf>,
    /// Agents taken off the bench (a successful answer, or Retry in the UI) since the last usage
    /// reading. The saved reading may still show them used up, so it mustn't bench them again
    /// until a new reading arrives.
    cleared: Mutex<HashSet<String>>,
    gemini_retry: Mutex<Option<GeminiRetry>>,
}

impl Bench {
    #[cfg(test)]
    pub fn new() -> Self {
        Self::default()
    }

    /// A bench that also reads each AI's own usage reading, so an AI whose plan is used up until
    /// a later reset (a weekly limit) isn't shown as back after the short default cooldown.
    pub fn with_usage(data: PathBuf) -> Self {
        let gemini_retry = std::fs::read_to_string(data.join("gemini-lowest-retry.json")).ok()
            .and_then(|text| serde_json::from_str(&text).ok());
        Self { data: Some(data), gemini_retry: Mutex::new(gemini_retry), ..Self::default() }
    }

    fn save_gemini_retry(&self, retry: Option<&GeminiRetry>) {
        let Some(data) = &self.data else { return };
        let path = data.join("gemini-lowest-retry.json");
        let temp = data.join("gemini-lowest-retry.json.tmp");
        if let Ok(bytes) = serde_json::to_vec(&retry) {
            if std::fs::write(&temp, bytes).is_ok() {
                let _ = crate::store::replace_file(&temp, &path);
            }
        }
    }

    fn gemini_retry_state(&self, now: u64) -> Option<GeminiRetry> {
        let retry = self.gemini_retry.lock().unwrap().as_ref()
            .filter(|r| r.until > now).cloned()?;
        // A user changing the model in another process must not inherit the lowest tier's grace.
        self.data.as_ref().is_none_or(|data| {
            std::fs::read_to_string(data.join("council.json")).ok()
                .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                .is_some_and(|c| c["models"]["gemini"].as_str() == Some(retry.model.as_str()))
        }).then_some(retry)
    }

    pub(crate) fn gemini_retry_active(&self, now: u64) -> bool {
        self.gemini_retry_state(now).is_some_and(|r| !r.denied)
    }

    pub(crate) fn can_try_gemini(&self, model: &str, now: u64) -> bool {
        self.gemini_retry.lock().unwrap().as_ref().is_none_or(|r| r.model != model || r.until <= now)
    }

    /// The selected lowest model may receive real work even while a shared quota meter is 0%.
    pub(crate) fn arm_gemini_retry(&self, model: &str, now: u64, until: u64) -> bool {
        let mut state = self.gemini_retry.lock().unwrap();
        if state.as_ref().is_some_and(|r| r.model == model && r.until > now) { return false; }
        *state = Some(GeminiRetry { model: model.into(), until: until.clamp(now + 60_000, now + MAX_COOLDOWN_MS), denied: false });
        self.save_gemini_retry(state.as_ref());
        drop(state);
        self.clear("gemini");
        true
    }

    /// A real refusal is authoritative; subsequent quota refreshes must not reopen the same trial.
    pub(crate) fn deny_gemini_retry(&self, model: &str, now: u64, until: u64) {
        let mut state = self.gemini_retry.lock().unwrap();
        let until = state.as_ref().filter(|r| r.model == model).map_or(until, |r| r.until.max(until));
        *state = Some(GeminiRetry { model: model.into(), until: until.clamp(now + 60_000, now + MAX_COOLDOWN_MS), denied: true });
        self.save_gemini_retry(state.as_ref());
    }

    pub(crate) fn reset_gemini_retry(&self) {
        let mut state = self.gemini_retry.lock().unwrap();
        *state = None;
        self.save_gemini_retry(None);
    }

    /// Bench `agent` until `until_ms`. `reported` says the time came from the AI's own error
    /// message. Returns the reset time if it is verified, None if it is only Consilium's guess.
    pub fn bench(&self, agent: &str, until_ms: u64, reported: bool) -> Option<u64> {
        let now = crate::store::now_ms();
        let later = self.data.as_ref().and_then(|d| exhausted_until(&crate::usage::load(d), agent, now));
        let until = later.map_or(until_ms, |t| t.max(until_ms));
        if agent == "gemini" {
            let model = self.gemini_retry.lock().unwrap().as_ref().map(|r| r.model.clone());
            if let Some(model) = model { self.deny_gemini_retry(&model, now, until); }
        }
        self.until.lock().unwrap().insert(agent.to_string(), until);
        self.cleared.lock().unwrap().remove(agent);
        let known = reported || later.is_some();
        let mut set = self.known.lock().unwrap();
        if known {
            set.insert(agent.to_string());
        } else {
            set.remove(agent);
        }
        known.then_some(until)
    }

    /// Whether the agent's reset time is verified by the AI itself.
    pub fn reset_known(&self, agent: &str) -> bool {
        self.known.lock().unwrap().contains(agent)
    }

    /// After a new usage reading: an AI already sitting out whose plan is used up until later
    /// stays out until then; an AI whose quota has reached 0% is benched; one whose reading
    /// shows usage left again is let back in.
    pub fn update_from(&self, snapshot: &crate::usage::Snapshot, now: u64) {
        self.cleared.lock().unwrap().clear();
        let mut map = self.until.lock().unwrap();
        for (agent, u) in &snapshot.agents {
            if agent == "gemini" && self.gemini_retry_active(now) {
                map.remove(agent);
                continue;
            }
            match exhausted_until(snapshot, agent, now) {
                Some(t) => {
                    let entry = map.entry(agent.clone()).or_insert(t);
                    *entry = (*entry).max(t);
                    self.known.lock().unwrap().insert(agent.clone());
                }
                None if plan_meter(u).0 > 0 => {
                    if let Some(until) = map.get_mut(agent) {
                        if *until > now + DEFAULT_COOLDOWN_MS {
                            *until = now;
                        }
                    }
                }
                None => {}
            }
        }
    }

    /// When the agent's limit resets, if it is still benched at `now`.
    pub fn until(&self, agent: &str, now: u64) -> Option<u64> {
        if agent == "gemini" {
            if let Some(retry) = self.gemini_retry_state(now) {
                return retry.denied.then_some(retry.until);
            }
        }
        let mut map = self.until.lock().unwrap();
        match map.get(agent) {
            Some(&t) if t > now => Some(t),
            Some(_) => {
                map.remove(agent);
                None
            }
            None if self.cleared.lock().unwrap().contains(agent) => None,
            None => {
                if let Some(data) = &self.data {
                    if let Some(t) = exhausted_until(&crate::usage::load(data), agent, now) {
                        map.insert(agent.to_string(), t);
                        self.known.lock().unwrap().insert(agent.to_string());
                        return Some(t);
                    }
                }
                None
            }
        }
    }

    pub(crate) fn defer_local(&self, agent: &str, now: u64) {
        self.local_unavailable.lock().unwrap().insert(agent.into(), now.saturating_add(LOCAL_RETRY_MS));
    }

    pub(crate) fn local_unavailable_until(&self, agent: &str, now: u64) -> Option<u64> {
        let mut local = self.local_unavailable.lock().unwrap();
        if local.get(agent).is_some_and(|&until| until <= now) {
            local.remove(agent);
        }
        local.get(agent).copied()
    }

    pub(crate) fn measured_exhausted(&self, agent: &str, now: u64) -> bool {
        self.measured_below(agent, 0, now)
    }

    pub(crate) fn measured_below(&self, agent: &str, threshold: u8, now: u64) -> bool {
        if agent == "gemini" && self.gemini_retry_active(now) { return false; }
        self.data.as_ref().is_some_and(|data| {
            crate::usage::capacity(&crate::usage::load(data), agent, now)
                .is_some_and(|remaining| remaining <= threshold)
        })
    }

    pub fn clear(&self, agent: &str) {
        self.local_unavailable.lock().unwrap().remove(agent);
        self.until.lock().unwrap().remove(agent);
        self.known.lock().unwrap().remove(agent);
        self.cleared.lock().unwrap().insert(agent.to_string());
    }
}

/// The meter that decides whether an AI can answer at all: its whole plan when the CLI reports
/// one (a single model being used up doesn't stop it), otherwise the lowest limit.
fn plan_meter(u: &crate::agents::UsageStatus) -> (u8, &[crate::agents::UsageWindow]) {
    match &u.overall {
        Some(o) => (o.remaining_percent, &o.windows),
        None => (u.remaining_percent, &u.windows),
    }
}

/// When an AI whose usage reading shows its plan used up (0% left) gets usage back: the latest
/// reset among its used-up limits, capped at a week. None if it has usage left or no reset is known.
pub fn exhausted_until(s: &crate::usage::Snapshot, agent: &str, now: u64) -> Option<u64> {
    let (left, windows) = plan_meter(s.agents.get(agent)?);
    if left > 0 {
        return None;
    }
    windows
        .iter()
        .filter(|w| w.remaining_percent == 0)
        .filter_map(|w| w.resets_at)
        .filter(|&t| t > now)
        .max()
        .map(|t| t.min(now + MAX_COOLDOWN_MS))
}

/// If `error` says the AI is out of usage, when it resets (ms since the epoch); otherwise None.
pub fn usage_limit(error: &str, now: u64) -> Option<u64> {
    let lower = error.to_lowercase();
    const SIGNS: [&str; 18] = [
        "usage limit",
        "usage_limit_reached",
        "rate limit",
        "rate_limit",
        "ratelimit",
        "rate-limit",
        "quota",
        "resource_exhausted",
        "resource exhausted",
        "too many requests",
        "hit your limit",
        "hit your 5-hour limit",
        "limit reached",
        "limit exceeded",
        "out of credits",
        "credit balance is too low",
        "insufficient_quota",
        "weekly limit",
    ];
    if !SIGNS.iter().any(|s| lower.contains(s)) && !has_status_429(&lower) {
        return None;
    }
    let wait = reset_in_ms(&lower, now).unwrap_or(DEFAULT_COOLDOWN_MS).clamp(60_000, MAX_COOLDOWN_MS);
    Some(now + wait)
}

/// Whether `error` itself says when the limit resets (rather than Consilium guessing).
pub fn reset_reported(error: &str, now: u64) -> bool {
    reset_in_ms(&error.to_lowercase(), now).is_some()
}

/// "429" on its own (not inside a longer number), as in "HTTP 429" or "status: 429".
fn has_status_429(s: &str) -> bool {
    let b = s.as_bytes();
    s.match_indices("429").any(|(i, _)| {
        let before = i == 0 || !b[i - 1].is_ascii_digit();
        let after = i + 3 >= b.len() || !b[i + 3].is_ascii_digit();
        before && after
    })
}

/// How long until the limit resets, from the forms the CLIs use: Claude Code's
/// "…usage limit reached|<unix seconds>", or "in 2 hours", "in 45 minutes", "retry after 30 seconds".
fn reset_in_ms(s: &str, now: u64) -> Option<u64> {
    if let Some((_, rest)) = s.rsplit_once('|') {
        let digits: String = rest.trim().chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(secs) = digits.parse::<u64>() {
            let at = if digits.len() >= 13 { secs } else { secs * 1000 };
            if at > now {
                return Some(at - now);
            }
        }
    }
    let words: Vec<&str> = s.split(|c: char| c.is_whitespace() || c == ',' || c == '.' || c == '(' || c == ')').filter(|w| !w.is_empty()).collect();
    let mut total = 0u64;
    for (i, w) in words.iter().enumerate() {
        let (num, unit) = match w.find(|c: char| !c.is_ascii_digit()) {
            Some(0) => continue,
            Some(p) => (&w[..p], &w[p..]),
            None => (*w, words.get(i + 1).copied().unwrap_or("")),
        };
        let Ok(n) = num.parse::<u64>() else { continue };
        let unit_ms = if unit.starts_with("h") {
            3_600_000
        } else if unit.starts_with("min") || unit == "m" {
            60_000
        } else if unit.starts_with("s") {
            1_000
        } else if unit.starts_with("d") {
            86_400_000
        } else {
            continue;
        };
        total += n * unit_ms;
    }
    (total > 0).then_some(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000_000;

    #[test]
    fn recognises_each_clis_usage_limit_messages() {
        for e in [
            "Claude AI usage limit reached|1800003600",
            "You've hit your usage limit. Upgrade to Pro or try again in 2 hours.",
            "exit 1: ERROR: rate_limit_exceeded",
            "usage_limit_reached: try later",
            "Quota exceeded for quota metric 'Generate Content API requests per minute'",
            "RESOURCE_EXHAUSTED (ERROR)",
            "HTTP 429 Too Many Requests",
            "status: 429",
            "You've hit your 5-hour limit; resets 10:40pm",
            "5-hour limit reached ∙ resets 3pm",
        ] {
            assert!(usage_limit(e, NOW).is_some(), "{e}");
        }
    }

    #[test]
    fn ordinary_failures_are_not_usage_limits() {
        for e in ["Not logged in", "no answer within 900 seconds", "exit 1: error at line 1429 of file", "stopped"] {
            assert!(usage_limit(e, NOW).is_none(), "{e}");
        }
    }

    #[test]
    fn reset_time_is_read_when_the_cli_gives_one() {
        assert_eq!(usage_limit("Claude AI usage limit reached|1800003600", NOW), Some(1_800_003_600_000));
        assert_eq!(usage_limit("usage limit: try again in 2 hours", NOW), Some(NOW + 7_200_000));
        assert_eq!(usage_limit("rate limit, retry after 90 seconds", NOW), Some(NOW + 90_000));
        assert_eq!(usage_limit("rate limited; resets in 1h 30m", NOW), Some(NOW + 5_400_000));
        assert_eq!(usage_limit("quota exceeded", NOW), Some(NOW + DEFAULT_COOLDOWN_MS));
        // At least a minute, at most a week.
        assert_eq!(usage_limit("rate limit, retry after 2 seconds", NOW), Some(NOW + 60_000));
    }

    #[test]
    fn gemini_lowest_trial_survives_zero_reading_and_refusal_stops_it() {
        let now = crate::store::now_ms();
        let reset = now + 3_600_000;
        let dir = std::env::temp_dir().join(format!("consilium-gemini-trial-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let model = "gemini-3.8-flash-low";
        std::fs::write(dir.join("council.json"), serde_json::json!({"models":{"gemini":model}}).to_string()).unwrap();
        let mut snap = usage(0, 0, reset);
        let mut gemini = snap.agents.remove("gpt").unwrap();
        gemini.overall.as_mut().unwrap().windows.last_mut().unwrap().resets_at = Some(reset);
        snap.agents.insert("gemini".into(), gemini);
        snap.at = now;
        std::fs::write(dir.join("usage.json"), serde_json::to_vec(&snap).unwrap()).unwrap();

        let b = Bench::with_usage(dir.clone());
        b.update_from(&snap, now);
        assert_eq!(b.until("gemini", now), Some(reset));
        assert!(b.arm_gemini_retry(model, now, reset));
        b.update_from(&snap, now);
        assert!(b.gemini_retry_active(now));
        assert_eq!(b.until("gemini", now), None);
        assert!(!b.measured_exhausted("gemini", now));
        assert!(!b.arm_gemini_retry(model, now, reset), "no repeated trial in the same window");

        let b = Bench::with_usage(dir.clone());
        assert!(b.gemini_retry_active(now), "eligibility survives restart");
        b.bench("gemini", reset, true);
        assert!(!b.gemini_retry_active(now));
        assert_eq!(b.until("gemini", now), Some(reset));
        let b = Bench::with_usage(dir.clone());
        assert_eq!(b.until("gemini", now), Some(reset), "refusal survives restart");
        assert!(!b.can_try_gemini(model, now));
        assert!(b.can_try_gemini(model, reset));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bench_expires_and_clears() {
        let b = Bench::new();
        b.bench("claude", NOW + 1000, true);
        assert_eq!(b.until("claude", NOW), Some(NOW + 1000));
        assert_eq!(b.until("claude", NOW + 1000), None, "expired");
        b.bench("gpt", NOW + 1000, true);
        b.clear("gpt");
        assert_eq!(b.until("gpt", NOW), None);
    }

    fn usage(overall_left: u8, weekly_left: u8, weekly_reset: u64) -> crate::usage::Snapshot {
        use crate::agents::{UsageMeter, UsageStatus, UsageWindow};
        let windows = vec![
            UsageWindow { label: "5-hour limit".into(), remaining_percent: 100, resets_at: Some(NOW + 1_800_000) },
            UsageWindow { label: "Weekly limit".into(), remaining_percent: weekly_left, resets_at: Some(weekly_reset) },
        ];
        let status = UsageStatus {
            remaining_percent: 0,
            windows: windows.clone(),
            model: None,
            overall: Some(UsageMeter { label: "ChatGPT".into(), remaining_percent: overall_left, windows, shared: false }),
            resets_available: None,
        };
        let mut s = crate::usage::Snapshot::default();
        s.agents.insert("gpt".into(), status);
        s
    }

    #[test]
    fn a_used_up_weekly_limit_keeps_an_ai_out_until_it_resets_not_the_short_cooldown() {
        let friday = NOW + 3 * 86_400_000;
        assert_eq!(exhausted_until(&usage(0, 0, friday), "gpt", NOW), Some(friday));
        assert_eq!(exhausted_until(&usage(24, 24, friday), "gpt", NOW), None, "plan has usage left");
        assert_eq!(exhausted_until(&usage(0, 0, friday), "claude", NOW), None, "no reading");

        let b = Bench::new();
        assert_eq!(b.bench("gpt", NOW + DEFAULT_COOLDOWN_MS, false), None, "a guessed cooldown isn't a verified time");
        assert!(!b.reset_known("gpt"));
        b.update_from(&usage(0, 0, friday), NOW);
        assert_eq!(b.until("gpt", NOW), Some(friday));
        assert!(b.reset_known("gpt"), "the weekly reset comes from the AI's own reading");
        // Usage back early (an early reset): it's let back in.
        b.update_from(&usage(100, 100, friday), NOW);
        assert_eq!(b.until("gpt", NOW + 1), None);
    }

    #[test]
    fn retry_or_an_answer_isnt_undone_by_the_saved_reading_until_a_new_one_arrives() {
        let now = crate::store::now_ms();
        let reset = now + 3 * 86_400_000;
        let dir = std::env::temp_dir().join(format!("consilium-bench-{}-{now}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut snap = usage(0, 0, reset);
        for w in snap.agents.get_mut("gpt").unwrap().overall.as_mut().unwrap().windows.iter_mut() {
            w.resets_at = w.resets_at.map(|_| reset);
        }
        std::fs::write(dir.join("usage.json"), serde_json::to_vec(&snap).unwrap()).unwrap();
        let b = Bench::with_usage(dir.clone());
        assert_eq!(b.until("gpt", now), Some(reset), "the saved reading benches a used-up AI");
        b.clear("gpt");
        assert_eq!(b.until("gpt", now), None, "Retry lets it be asked now, despite the saved reading");
        b.update_from(&snap, now);
        assert_eq!(b.until("gpt", now), Some(reset), "a new reading that still shows it used up benches it again");
        let _ = std::fs::remove_dir_all(dir);
    }
}
