//! How long a new version takes from the commit to the running app, step by step.
//!
//! Two halves are measured apart. On this computer the updater notes when an update began to load,
//! was loaded, stood ready, was started, and first ran. At GitHub the runs of the release workflow
//! hold when every job was asked for, began and ended; they are read when the person asks, with
//! their own GitHub login, and nothing is written there. `timing.mjs` puts the halves together.
//!
//! Only versions, step names and times are kept.

use crate::store::{self, now_ms};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Mutex;

pub const SWITCH: &str = "release_times";
const FILE: &str = "release-times.json";
const KEPT: usize = 40;
/// Release runs that built something, read at once.
const RUNS: usize = 6;

/// One update of this computer. Times are milliseconds since 1970.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Update {
    pub version: String,
    /// The version it replaces.
    pub from: String,
    pub os: String,
    pub began: Option<u64>,
    pub loaded: Option<u64>,
    pub staged: Option<u64>,
    pub installing: Option<u64>,
    pub running: Option<u64>,
    pub bytes: Option<u64>,
    /// It ended before it stood ready.
    pub failed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step { Began, Loaded(u64), Staged, Failed, Installing, Running }

static FILES: Mutex<()> = Mutex::new(());

/// Notes one step of an update. It never disturbs the update: what cannot be kept is left out.
pub fn note(data: &Path, version: &str, step: Step) {
    if !crate::features::is_on(data, SWITCH) { return; }
    let _guard = FILES.lock().unwrap_or_else(|e| e.into_inner());
    let path = data.join(FILE);
    let Ok(mut all) = crate::saved::read_to_change::<Vec<Update>>(&path) else { return };
    if !apply(&mut all, version.trim_start_matches(['v', 'V']), step, now_ms()) { return; }
    let excess = all.len().saturating_sub(KEPT);
    all.drain(..excess);
    let saved = serde_json::to_vec_pretty(&all).map_err(|e| e.to_string()).and_then(|bytes| store::write_atomic(&path, &bytes).map_err(|e| e.to_string()));
    if let Err(why) = saved { eprintln!("release times: {why}"); }
}

/// Whether anything changed. A step without the ones before it belongs to an update that began
/// before the switch was on, and a guess would spoil the comparison.
fn apply(all: &mut Vec<Update>, version: &str, step: Step, now: u64) -> bool {
    if step == Step::Began {
        all.push(Update { version: version.into(), from: env!("CARGO_PKG_VERSION").into(), os: std::env::consts::OS.into(), began: Some(now), ..Update::default() });
        return true;
    }
    let Some(one) = all.iter_mut().rev().find(|one| one.version == version) else { return false };
    let (place, before) = match step {
        Step::Began => return false,
        Step::Failed => { if one.staged.is_some() || one.failed { return false; } one.failed = true; return true; }
        Step::Loaded(bytes) => { one.bytes = Some(bytes); (&mut one.loaded, one.began) }
        Step::Staged => (&mut one.staged, one.loaded),
        Step::Installing => (&mut one.installing, one.staged),
        // The page says it is there on every load; only the first one after the install counts.
        Step::Running => (&mut one.running, one.installing),
    };
    // An install that failed is started again: the last start is the one that led to the new version.
    if before.is_none() || (place.is_some() && step != Step::Installing) { return false; }
    *place = Some(now);
    true
}

#[tauri::command]
pub async fn release_times_view(state: tauri::State<'_, crate::AppState>) -> Result<Vec<Update>, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || Ok(crate::saved::read_to_show(&engine.data.join(FILE)))).await
}

/// Reads the last releases from GitHub. Called by the person's own click only.
#[tauri::command]
pub async fn release_times_github(state: tauri::State<'_, crate::AppState>) -> Result<Value, String> {
    let engine = state.engine.clone();
    let data = engine.data.as_path();
    if !crate::features::is_on(data, SWITCH) { return Err("Turn this on first.".into()); }
    let repository = crate::update_source::verified(data).await?.ok_or("Choose where updates come from first, in Settings under Application.")?;
    let get = async |path: String, pick: &str| -> Result<Value, String> {
        let text = crate::ci::github_output(data, &["api", &format!("repos/{repository}/{path}"), "--jq", pick]).await?;
        serde_json::from_str(&text).map_err(|_| "GitHub returned an invalid response.".to_owned())
    };
    let found = get("actions/workflows/release.yml/runs?per_page=30&status=success".into(),
        "[.workflow_runs[] | {id, sha: .head_sha, attempt: .run_attempt, created: .created_at, ended: .updated_at}]").await?;
    let mut runs = Vec::new();
    for run in found.as_array().into_iter().flatten() {
        if runs.len() == RUNS { break; }
        // A run that found nothing new ends within a minute and builds nothing.
        if !took_minutes(run) { continue; }
        let id = run["id"].as_u64().ok_or("GitHub returned an invalid response.")?;
        let jobs = get(format!("actions/runs/{id}/jobs?per_page=50"),
            "[.jobs[] | {name, result: .conclusion, runner: (.labels | join(\", \")), asked: .created_at, began: .started_at, ended: .completed_at, steps: [.steps[]? | {name, began: .started_at, ended: .completed_at}]}]").await?;
        runs.push(json!({ "id": id, "sha": run["sha"], "attempt": run["attempt"], "created": run["created"], "ended": run["ended"], "jobs": jobs }));
    }
    let releases = get("releases?per_page=30".into(), "[.[] | select(.draft | not) | {version: (.tag_name | ltrimstr(\"v\")), published: .published_at, sha: .target_commitish}]").await?;
    Ok(json!({ "runs": runs, "releases": releases }))
}

fn took_minutes(run: &Value) -> bool {
    let at = |name: &str| run[name].as_str().and_then(seconds);
    at("created").zip(at("ended")).is_some_and(|(from, to)| to - from > 300)
}

/// Seconds since 1970 of a time as GitHub writes it, "2026-12-30T05:43:25Z".
fn seconds(text: &str) -> Option<i64> {
    let number = |from: usize, to: usize| text.get(from..to)?.parse::<i64>().ok();
    if text.len() != 20 || !text.ends_with('Z') { return None; }
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    // Days since 1970 in the Gregorian calendar, with the year counted from March.
    let (y, m) = if month <= 2 { (year - 1, month + 9) } else { (year, month - 3) };
    let days = 365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + day - 1 - 719_468;
    Some(days * 86_400 + number(11, 13)? * 3600 + number(14, 16)? * 60 + number(17, 19)?)
}

#[cfg(test)]
#[path = "release_times_tests.rs"]
mod tests;
