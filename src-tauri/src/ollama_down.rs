//! Notices that Ollama has stopped on this computer while a local AI needs it, and lets the person
//! decide what happens: start it again, keep its AIs off, or find out why. Consilium starts
//! nothing by itself. The window draws the question as a card (src/OllamaCard.tsx).
//!
//! Down means that nothing accepts a connection, or that the server Consilium started has ended.
//! An Ollama that is slow to answer is at work, not down, and is never reported.

use serde::Serialize;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

const PORT: u16 = 11434;
/// How often it is looked at, only while a local AI that needs it is on.
const EVERY: Duration = Duration::from_secs(10);
/// An update restarts Ollama within a moment, so one refused connection is looked at again.
const LOOK_AGAIN: Duration = Duration::from_secs(3);
const PROBE_LIMIT: Duration = Duration::from_secs(3);
const LOG_TAIL: u64 = 64 * 1024;
const LOG_LINES: usize = 3;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Ai {
    pub id: String,
    pub name: String,
}

/// What the card says and which answers it can offer.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Down {
    pub since: u64,
    pub ais: Vec<Ai>,
    /// Its program is on this computer, so it can be started from here.
    pub installed: bool,
    /// It answers again, but these AIs were switched off when it ended.
    pub running: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reach {
    Up,
    Refused,
    Unsure,
}

#[derive(Default)]
struct Watch {
    misses: u8,
    /// AIs switched off because the server Consilium started for them ended by itself.
    lost: Vec<Ai>,
    down: Option<Down>,
    /// The person closed the card; it stays closed until Ollama has been up again.
    closed: bool,
    /// The person's answer is being carried out: its AIs go off and on, which is not news.
    busy: bool,
}

impl Watch {
    /// Takes in one look: the AIs that are on and use Ollama, those that lost it since, and
    /// whether it accepts connections.
    fn look(&mut self, on: &[Ai], lost: Vec<Ai>, reach: Reach, installed: bool, now: u64) {
        if self.busy {
            return;
        }
        for ai in lost {
            if !self.lost.contains(&ai) { self.lost.push(ai); }
        }
        // Switched on again by hand: no longer lost.
        self.lost.retain(|ai| !on.contains(ai));
        let ais: Vec<Ai> = on.iter().chain(&self.lost).cloned().collect();
        if ais.is_empty() {
            *self = Watch::default();
            return;
        }
        match reach {
            Reach::Unsure => {}
            Reach::Up if self.lost.is_empty() => *self = Watch::default(),
            Reach::Up => {
                self.misses = 0;
                let since = self.down.as_ref().map_or(now, |down| down.since);
                self.down = Some(Down { since, ais: self.lost.clone(), installed: true, running: true });
            }
            Reach::Refused => {
                self.misses = self.misses.saturating_add(1);
                if self.misses >= 2 || !self.lost.is_empty() {
                    let since = self.down.as_ref().map_or(now, |down| down.since);
                    self.down = Some(Down { since, ais, installed, running: false });
                }
            }
        }
    }

    fn settle(&mut self, still_off: Vec<Ai>) {
        let down = self.down.take().filter(|_| !still_off.is_empty()).map(|down| Down { ais: still_off.clone(), ..down });
        *self = Watch { lost: still_off, down, ..Watch::default() };
    }

    fn shown(&self) -> Option<Down> {
        self.down.clone().filter(|_| !self.closed)
    }

    fn unsettled(&self) -> bool {
        self.misses == 1 && self.down.is_none()
    }
}

static WATCH: LazyLock<Mutex<Watch>> = LazyLock::new(Default::default);
static LOOK_NOW: tokio::sync::Notify = tokio::sync::Notify::const_new();

fn watch() -> std::sync::MutexGuard<'static, Watch> {
    WATCH.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Whether `base_url` is Ollama's usual address on this computer.
pub(crate) fn is_ollama_here(base_url: &str) -> bool {
    reqwest::Url::parse(base_url).is_ok_and(|url| {
        url.port_or_known_default() == Some(PORT)
            && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
    })
}

fn native(base_url: &str) -> &str {
    base_url.trim_end_matches('/').trim_end_matches("/v1").trim_end_matches('/')
}

async fn reach(base_url: &str, limit: Duration) -> Reach {
    let Ok(client) = reqwest::Client::builder().user_agent("Consilium").no_proxy().timeout(limit).build() else { return Reach::Unsure };
    match client.get(format!("{}/api/version", native(base_url))).send().await {
        Ok(_) => Reach::Up,
        Err(error) if error.is_connect() => Reach::Refused,
        Err(_) => Reach::Unsure,
    }
}

/// The local AIs on this computer that are on and use Ollama, with the address they use.
fn needing_it() -> (Vec<Ai>, Option<String>) {
    let entries: Vec<_> = crate::localpower::snapshot_cards().into_iter()
        .filter(|(entry, state)| *state == "on" && is_ollama_here(&entry.base_url))
        .map(|(entry, _)| entry).collect();
    let address = entries.first().map(|entry| entry.base_url.clone());
    (entries.into_iter().map(|entry| Ai { id: entry.id, name: entry.name }).collect(), address)
}

fn known(ids: Vec<String>) -> Vec<Ai> {
    ids.into_iter().filter_map(|id| {
        let entry = crate::customai::entry(&id)?;
        is_ollama_here(&entry.base_url).then_some(Ai { id, name: entry.name })
    }).collect()
}

/// A local AI could not connect: look now rather than at the next turn of the clock.
pub(crate) fn look_now() {
    LOOK_NOW.notify_one();
}

/// Watches for as long as the app is open. `changed` is told what the card should show now.
pub(crate) async fn run(changed: impl Fn(Option<Down>)) {
    let mut told: Option<Down> = None;
    loop {
        let (on, address) = needing_it();
        let lost = known(crate::localpower::take_lost());
        let idle = on.is_empty() && lost.is_empty() && watch().lost.is_empty();
        let reached = if idle { Reach::Unsure } else {
            reach(address.as_deref().unwrap_or(crate::ollama::DEFAULT_OLLAMA_URL), PROBE_LIMIT).await
        };
        let installed = reached != Reach::Refused
            || tokio::task::spawn_blocking(|| crate::local_health::on_path("ollama")).await.unwrap_or(false);
        let (shown, unsettled) = {
            let mut watch = watch();
            watch.look(&on, lost, reached, installed, crate::store::now_ms());
            (watch.shown(), watch.unsettled())
        };
        if shown != told {
            changed(shown.clone());
            told = shown;
        }
        tokio::select! {
            _ = tokio::time::sleep(if unsettled { LOOK_AGAIN } else { EVERY }) => {}
            _ = LOOK_NOW.notified() => {}
        }
    }
}

/// What the card should show, for a window that has just opened.
pub fn current() -> Option<Down> {
    watch().shown()
}

fn waiting() -> Vec<Ai> {
    watch().down.as_ref().map(|down| down.ais.clone()).unwrap_or_default()
}

/// "Not now": closed until Ollama has been up again.
pub fn close() {
    watch().closed = true;
    look_now();
}

/// Starts carrying out the person's answer for the AIs it gives back.
pub fn begin() -> Vec<Ai> {
    let mut watch = watch();
    watch.busy = true;
    watch.down.as_ref().map(|down| down.ais.clone()).unwrap_or_default()
}

/// The answer was carried out, except for these AIs: their question stays.
pub fn finish(still_off: Vec<Ai>) {
    watch().settle(still_off);
    look_now();
}

/// What was looked at and what to do, for the person.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Diagnosis {
    pub facts: Vec<(String, String)>,
    pub steps: Vec<String>,
    /// The last errors in Ollama's own log, with secrets masked.
    pub log: Vec<String>,
}

pub async fn diagnose(data: &std::path::Path) -> Result<Diagnosis, String> {
    let ai = waiting().into_iter().next().ok_or("Ollama is not reported as stopped any more.")?;
    let entry = crate::customai::entry(&ai.id).ok_or("That local AI was removed.")?;
    let found = crate::local_health::examine(&entry, data, false).await;
    let log = tokio::task::spawn_blocking(|| log_files().iter().find_map(|path| tail(path)).map(|text| errors_in(&text)).unwrap_or_default())
        .await.unwrap_or_default();
    Ok(explain(&found, log, std::env::consts::OS))
}

fn explain(found: &crate::local_health::Findings, log: Vec<String>, os: &str) -> Diagnosis {
    let gb = |mb: u64| format!("{:.1} GB", mb as f64 / 1024.0);
    let installed = found.program_found != Some(false);
    let mut facts = vec![
        ("Ollama's program".to_string(), if installed { "installed" } else { "not found" }.to_string()),
        ("Its server".to_string(), if found.server_answers { "answering" } else { "not running" }.to_string()),
        ("Memory free".to_string(), format!("{} of {}", gb(found.available_mb), gb(found.total_mb))),
        ("Disk free".to_string(), gb(found.free_disk_mb)),
    ];
    if let Some(there) = found.model_installed {
        facts.push(("Model".to_string(), format!("{} {}", found.model, if there { "installed" } else { "not installed" })));
    }
    let said = |words: &[&str]| log.iter().any(|line| words.iter().any(|word| line.to_lowercase().contains(word)));
    let mut steps = Vec::new();
    if !installed {
        steps.push(match os {
            "windows" => "Install Ollama from ollama.com/download, or run: winget install Ollama.Ollama",
            "macos" => "Install Ollama from ollama.com/download, or run: brew install ollama",
            _ => "Install Ollama: ollama.com/download/linux",
        }.to_string());
        steps.push("If it is installed, Consilium cannot see it on the search path. Open the Ollama app yourself.".to_string());
    }
    if said(&["address already in use", "only one usage of each socket"]) {
        steps.push(format!("Another program was using port {PORT}. Close it, or restart the computer, then choose Restart."));
    }
    if said(&["out of memory", "requires more system memory", "insufficient memory"]) || found.available_mb < 2 * 1024 {
        steps.push(format!("Memory is short ({} free). Close apps you do not need, or use a smaller model.", gb(found.available_mb)));
    }
    if found.free_disk_mb > 0 && found.free_disk_mb < 5 * 1024 {
        steps.push(format!("The disk is nearly full ({} free). Free some space first.", gb(found.free_disk_mb)));
    }
    if found.server_answers {
        steps.push("It answers again. Choose Turn back on.".to_string());
        if found.model_installed == Some(false) {
            steps.push(format!("Its model is missing. Run: ollama pull {}", found.model));
        }
    } else if installed {
        steps.push("Choose Restart. If it stops again, open a terminal and run: ollama serve. It prints why it stops.".to_string());
    }
    Diagnosis { facts, steps, log }
}

/// Where Ollama keeps its log. On Linux it goes to the system journal, which is not read here.
fn log_files() -> Vec<PathBuf> {
    let from = |variable: &str, rest: &[&str]| std::env::var_os(variable).map(|base| rest.iter().fold(PathBuf::from(base), |path, part| path.join(part)));
    if cfg!(windows) { from("LOCALAPPDATA", &["Ollama", "server.log"]) } else { from("HOME", &[".ollama", "logs", "server.log"]) }
        .into_iter().collect()
}

fn tail(path: &std::path::Path) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(path).ok()?;
    let from = file.metadata().ok()?.len().saturating_sub(LOG_TAIL);
    file.seek(SeekFrom::Start(from)).ok()?;
    let mut bytes = Vec::new();
    file.take(LOG_TAIL).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn errors_in(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = text.lines().rev()
        .filter(|line| { let low = line.to_lowercase(); ["error", "panic", "fatal"].iter().any(|word| low.contains(word)) })
        .take(LOG_LINES)
        .map(|line| crate::redact::scrub(line.trim()).chars().take(240).collect())
        .collect();
    lines.reverse();
    lines
}

#[cfg(test)]
#[path = "ollama_down_tests.rs"]
mod tests;
