//! How long the engine's own steps take: a few numbers for each kind of request the window makes.
//!
//! Every request already goes through `ui_request::blocking`. With the switch on, that one place
//! notes how long the request waited for a thread and how long it ran, under the name of the
//! command. Off, it costs one look at a flag. Nothing about what was asked or answered is kept,
//! only names from the program itself, counts and milliseconds.
//!
//! The night shift gives the slowest ones to an AI that looks for an improvement in a copy of
//! Consilium itself, so that such a job starts from a measurement and not from a guess.

use crate::engine::Engine;
use crate::store;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub const SWITCH: &str = "step_times";
const FILE: &str = "step-times.json";
/// Steps that ran up to 1, 2, 4, ... 4096 ms, and longer.
const BINS: usize = 14;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Times {
    pub count: u64,
    pub total_ms: f64,
    pub most_ms: f64,
    /// The longest it waited for a thread.
    pub waited_ms: f64,
    pub bins: [u64; BINS],
}

impl Times {
    fn add(&mut self, waited: f64, ran: f64) {
        self.count += 1;
        self.total_ms += ran;
        self.most_ms = self.most_ms.max(ran);
        self.waited_ms = self.waited_ms.max(waited);
        self.bins[(0..BINS - 1).find(|bin| ran <= f64::from(1u32 << bin)).unwrap_or(BINS - 1)] += 1;
    }

    /// The time that 95 of 100 stayed under, as exactly as the bins tell it.
    fn p95(&self) -> f64 {
        let wanted = (self.count as f64 * 0.95).ceil() as u64;
        let mut seen = 0;
        for (bin, count) in self.bins.iter().enumerate() {
            seen += count;
            if seen >= wanted && bin < BINS - 1 { return f64::from(1u32 << bin).min(self.most_ms); }
        }
        self.most_ms
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct Kept {
    since: u64,
    /// Another build is another program: its numbers begin anew.
    build: String,
    steps: BTreeMap<String, Times>,
}

impl Default for Kept {
    fn default() -> Self {
        Self { since: store::now_ms(), build: crate::build_id::Build::this().label(), steps: BTreeMap::new() }
    }
}

static ON: AtomicBool = AtomicBool::new(false);
static DATA: Mutex<Option<PathBuf>> = Mutex::new(None);
static KEPT: Mutex<Option<Kept>> = Mutex::new(None);

/// The command's name, from the name the compiler gives the closure it runs.
fn named(closure: &str) -> &str {
    closure.split("::{{closure}}").next().and_then(|path| path.rsplit("::").next()).unwrap_or(closure)
}

/// Times `work`, which was asked for at `asked`. What it is worth: two clock reads and a short lock.
pub fn timed<T, F: FnOnce() -> T>(asked: Instant, work: F) -> T {
    if !ON.load(Ordering::Relaxed) { return work(); }
    let began = Instant::now();
    let out = work();
    add(named(std::any::type_name::<F>()), (began - asked).as_secs_f64() * 1000.0, began.elapsed().as_secs_f64() * 1000.0);
    out
}

fn add(name: &str, waited: f64, ran: f64) {
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    let kept = kept.get_or_insert_with(Kept::default);
    // A name is read from the program, so there are only as many as it has commands.
    match kept.steps.get_mut(name) {
        Some(times) => times.add(waited, ran),
        None => { let mut times = Times::default(); times.add(waited, ran); kept.steps.insert(name.to_owned(), times); }
    }
}

/// Runs once a minute while the switch is on: begins, and keeps what was counted.
pub fn step(engine: &Arc<Engine>, first: bool) {
    if first {
        let known: Kept = crate::saved::read_to_show(&engine.data.join(FILE));
        let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
        if known.build == Kept::default().build && kept.is_none() { *kept = Some(known); }
        *DATA.lock().unwrap_or_else(|e| e.into_inner()) = Some(engine.data.clone());
        ON.store(true, Ordering::Relaxed);
        return;
    }
    save();
    engine.ui.signal("step-times/changed", &json!({}));
}

/// Ends the counting. The switch is gone, so nothing calls `step` any more.
pub async fn stop_when_off(engine: Arc<Engine>) {
    let mut turned = crate::features::changes();
    while turned.changed().await.is_ok() {
        if ON.load(Ordering::Relaxed) && !crate::features::is_on(&engine.data, SWITCH) {
            ON.store(false, Ordering::Relaxed);
            save();
        }
    }
}

fn save() {
    let Some(data) = DATA.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
    let Some(kept) = KEPT.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
    let saved = serde_json::to_vec(&kept).map_err(|e| e.to_string()).and_then(|bytes| store::write_atomic(&data.join(FILE), &bytes).map_err(|e| e.to_string()));
    if let Err(why) = saved { eprintln!("step times: {why}"); }
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Row { pub name: String, pub count: u64, pub mean_ms: f64, pub p95_ms: f64, pub most_ms: f64, pub waited_ms: f64, pub total_ms: f64 }

#[derive(Debug, Serialize)]
pub struct Report { pub since: u64, pub build: String, pub rows: Vec<Row> }

fn report(data: &Path) -> Report {
    let kept = KEPT.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_else(|| crate::saved::read_to_show(&data.join(FILE)));
    let mut rows: Vec<Row> = kept.steps.iter().filter(|(_, times)| times.count > 0).map(|(name, times)| Row {
        name: name.clone(), count: times.count, mean_ms: times.total_ms / times.count as f64, p95_ms: times.p95(), most_ms: times.most_ms, waited_ms: times.waited_ms, total_ms: times.total_ms,
    }).collect();
    rows.sort_by(|a, b| b.total_ms.total_cmp(&a.total_ms));
    Report { since: kept.since, build: kept.build, rows }
}

/// The steps worth looking at, for an AI that looks for one thing to improve in Consilium. Empty
/// for any other project, and while too little was measured to say anything.
pub fn evidence(data: &Path, project: &Path) -> String {
    if !project.join("src-tauri/src/step_times.rs").exists() || !crate::features::is_on(data, SWITCH) { return String::new(); }
    let slow: Vec<String> = report(data).rows.iter().filter(|row| row.count >= 20 && row.p95_ms >= 50.0).take(5)
        .map(|row| format!("\n- `{}`: {} times, {:.0} ms on average, 95 in 100 under {:.0} ms, longest {:.0} ms", row.name, row.count, row.mean_ms, row.p95_ms, row.most_ms)).collect();
    if slow.is_empty() { return String::new(); }
    format!("\n\nMeasured on this computer, the window's requests to the engine that took longest (each is a command in `src-tauri/src`):{}", slow.concat())
}

#[tauri::command]
pub async fn step_times_view(state: tauri::State<'_, crate::AppState>) -> Result<Report, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || Ok(report(&engine.data))).await
}

/// Begins anew, for a comparison before and after a change.
#[tauri::command]
pub async fn step_times_clear(state: tauri::State<'_, crate::AppState>) -> Result<(), String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        *KEPT.lock().unwrap_or_else(|e| e.into_inner()) = None;
        match std::fs::remove_file(engine.data.join(FILE)) {
            Err(why) if why.kind() != std::io::ErrorKind::NotFound => Err(why.to_string()),
            _ => Ok(()),
        }
    }).await
}

#[cfg(test)]
#[path = "step_times_tests.rs"]
mod tests;
