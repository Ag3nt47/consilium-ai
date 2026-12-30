//! What is running right now: each AI's turn and each command box, with the process behind it and,
//! when the person watches, the commands and their output as they come.
//!
//! The code that starts programs finds its run by `current` (a turn or a box sets it around its
//! work), so nothing has to be handed down through the layers between. Everything here is in
//! memory: no line of a terminal is written to a file, sent to an AI or to a linked computer.
//! Lines are kept only while "Watch the terminal" is on, and only after secrets are masked.

use crate::agents::Kind;
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// The switch in `features::FLAGS`: whether lines are kept at all.
pub const WATCH: &str = "terminal_watch";
/// Lines kept of one run, and finished runs kept beside the running ones.
const LINES: usize = 500;
const FINISHED: usize = 12;
const LONGEST: usize = 4000;
const EVERY: Duration = Duration::from_millis(300);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum What {
    /// An AI is answering.
    Turn,
    /// A command box runs.
    Box,
    /// An AI works beside the conversation: a worker's step, or a specialist's task.
    Beside,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum From {
    Command,
    Out,
    Err,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Shown {
    pub n: u64,
    pub from: From,
    pub text: String,
}

#[derive(Debug, Default)]
struct Kept {
    pid: Option<u32>,
    /// The command it runs now, masked.
    command: Option<String>,
    lines: VecDeque<Shown>,
    next: u64,
    /// The unfinished end of each output, and whether it is inside a private key.
    rest: [Vec<u8>; 2],
    in_key: [bool; 2],
    /// Inside a line that was too long to be kept. Its rest is not shown either.
    in_long: [bool; 2],
    ended: Option<u64>,
}

pub struct Run {
    pub id: u64,
    /// Consilium's data folder.
    pub data: PathBuf,
    pub conversation: String,
    pub agent: String,
    pub what: What,
    pub started: u64,
    /// Ends a command box or work beside the conversation. A turn is ended through its council.
    pub stop: CancellationToken,
    kept: Mutex<Kept>,
}

tokio::task_local! {
    static NOW: Arc<Run>;
}
static RUNS: LazyLock<Mutex<Vec<Arc<Run>>>> = LazyLock::new(Default::default);
static NEXT: AtomicU64 = AtomicU64::new(1);
/// Counts the changes of each data folder, so that the window is told of many at once.
static CHANGED: LazyLock<tokio::sync::watch::Sender<HashMap<PathBuf, u64>>> = LazyLock::new(|| tokio::sync::watch::channel(HashMap::new()).0);

fn runs() -> MutexGuard<'static, Vec<Arc<Run>>> {
    RUNS.lock().unwrap_or_else(|error| error.into_inner())
}

fn changed(data: &Path) {
    CHANGED.send_modify(|counts| *counts.entry(data.to_path_buf()).or_default() += 1);
}

struct Ending(Arc<Run>);

impl Drop for Ending {
    fn drop(&mut self) {
        self.0.end();
        let mut runs = runs();
        if self.0.kept().lines.is_empty() { runs.retain(|run| run.id != self.0.id); }
        let over = runs.iter().filter(|run| run.ended()).count().saturating_sub(FINISHED);
        let old: Vec<u64> = runs.iter().filter(|run| run.ended()).take(over).map(|run| run.id).collect();
        runs.retain(|run| !old.contains(&run.id));
        drop(runs);
        changed(&self.0.data);
    }
}

async fn within<T>(data: PathBuf, conversation: &str, agent: &str, what: What, stop: CancellationToken, work: impl Future<Output = T>) -> T {
    let run = Arc::new(Run {
        id: NEXT.fetch_add(1, Ordering::Relaxed), data, conversation: conversation.into(), agent: agent.into(), what,
        started: crate::store::now_ms(), stop, kept: Mutex::default(),
    });
    runs().push(run.clone());
    changed(&run.data);
    let _ending = Ending(run.clone());
    NOW.scope(run, work).await
}

/// Runs one AI's turn, so that `current` finds it in everything the turn waits for itself.
/// `conversations` is the store's folder, which is in the data folder.
pub async fn turn<T>(conversations: &Path, conversation: &str, agent: &str, work: impl Future<Output = T>) -> T {
    let data = conversations.parent().filter(|_| conversations.ends_with("conversations")).unwrap_or(conversations);
    within(data.into(), conversation, agent, What::Turn, CancellationToken::new(), work).await
}

/// Runs one command box.
pub async fn command_box<T>(data: &Path, conversation: &str, agent: &str, work: impl Future<Output = T>) -> T {
    within(data.into(), conversation, agent, What::Box, CancellationToken::new(), work).await
}

/// Runs an AI's work beside the conversation, which `stop` ends. `conversation` is empty for work
/// that belongs to none, such as a measurement.
pub async fn beside<T>(data: &Path, conversation: &str, agent: &str, stop: &CancellationToken, work: impl Future<Output = T>) -> T {
    within(data.into(), conversation, agent, What::Beside, stop.clone(), work).await
}

/// The run this code works for. None in the tests that start a program directly.
pub fn current() -> Option<Arc<Run>> {
    NOW.try_with(Arc::clone).ok()
}

/// The command box this code runs. Its program is stopped by `stop`.
pub fn current_box() -> Option<Arc<Run>> {
    current().filter(|run| run.what == What::Box)
}

pub fn all() -> Vec<Arc<Run>> {
    runs().clone()
}

impl Run {
    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(|error| error.into_inner())
    }

    pub fn ended(&self) -> bool {
        self.kept().ended.is_some()
    }

    pub fn pid(&self) -> Option<u32> {
        self.kept().pid
    }

    /// The process behind the run. It leads a process group of its own.
    pub fn started(&self, pid: Option<u32>) {
        self.kept().pid = pid;
        changed(&self.data);
    }

    fn end(&self) {
        for pipe in [From::Out, From::Err] { self.flush(pipe); }
        let mut kept = self.kept();
        kept.ended = Some(crate::store::now_ms());
        kept.command = None;
        kept.pid = None;
    }

    fn watched(&self) -> bool {
        crate::features::is_on(&self.data, WATCH)
    }

    /// A command that starts now.
    pub fn command(&self, command: &str) {
        let text = cut(crate::redact::scrub(command.trim()));
        self.kept().command = Some(text.clone());
        if self.watched() { self.push(From::Command, text); }
        changed(&self.data);
    }

    fn push(&self, from: From, text: String) {
        let mut kept = self.kept();
        kept.next += 1;
        let n = kept.next;
        kept.lines.push_back(Shown { n, from, text });
        while kept.lines.len() > LINES { kept.lines.pop_front(); }
    }

    fn line(&self, from: From, line: &str) {
        let at = usize::from(from == From::Err);
        // A private key goes over many lines, and only its first says what it is.
        let begins = line.contains("-----BEGIN ") && line.contains("PRIVATE KEY");
        let hidden = { let mut kept = self.kept(); let hidden = begins || kept.in_key[at]; kept.in_key[at] = hidden && !line.contains("-----END "); hidden };
        if hidden {
            if begins { self.push(from, "[a private key is not shown]".into()); }
            return;
        }
        // A line written over again and again (a progress bar) is shown as it ended.
        let last = line.trim_end_matches('\r').rsplit('\r').next().unwrap_or_default();
        self.push(from, cut(crate::redact::scrub(&plain(last))));
    }

    /// Output as it arrives. Only whole lines are shown: half a key does not look like one yet.
    pub fn output(&self, from: From, bytes: &[u8]) {
        if !self.watched() { return; }
        let at = usize::from(from == From::Err);
        let whole = {
            let mut kept = self.kept();
            let mut bytes = bytes;
            if kept.in_long[at] {
                let Some(end) = bytes.iter().position(|byte| *byte == b'\n') else { return };
                kept.in_long[at] = false;
                bytes = &bytes[end + 1..];
            }
            kept.rest[at].extend_from_slice(bytes);
            let end = kept.rest[at].iter().rposition(|byte| *byte == b'\n').map(|end| end + 1);
            match end {
                Some(end) => kept.rest[at].drain(..end).collect::<Vec<u8>>(),
                // One endless line is cut rather than kept growing. Its pieces are not shown.
                None if kept.rest[at].len() > 256 * 1024 => { kept.rest[at].clear(); kept.in_long[at] = true; b"[a very long line is not shown]\n".to_vec() }
                None => return,
            }
        };
        let text = String::from_utf8_lossy(&whole);
        let lines: Vec<&str> = text.trim_end_matches('\n').split('\n').collect();
        for line in lines.iter().skip(lines.len().saturating_sub(LINES)) { self.line(from, line); }
        changed(&self.data);
    }

    fn flush(&self, from: From) {
        let rest = std::mem::take(&mut self.kept().rest[usize::from(from == From::Err)]);
        if !rest.is_empty() { self.line(from, &String::from_utf8_lossy(&rest)); }
    }

    /// One line of an AI program's own event stream: the commands it runs and what they print.
    pub fn provider_line(&self, kind: Kind, line: &str, command: Option<&str>) {
        if let Some(command) = command { self.command(command); }
        if !self.watched() || !line.contains(match kind { Kind::ClaudeCode => "tool_result", Kind::Codex => "aggregated_output", _ => return }) { return; }
        let Ok(event) = serde_json::from_str::<serde_json::Value>(line) else { return };
        for text in printed(kind, &event) { self.output(From::Out, (text + "\n").as_bytes()); }
    }
}

/// What a command printed, in the event that reports its end. Read files are not a terminal's
/// output; Claude Code marks a command's result by the fields for its two outputs.
fn printed(kind: Kind, event: &serde_json::Value) -> Vec<String> {
    match kind {
        Kind::Codex if event["type"] == "item.completed" && event["item"]["type"] == "command_execution" =>
            event["item"]["aggregated_output"].as_str().filter(|text| !text.is_empty()).map(|text| text.trim_end().to_string()).into_iter().collect(),
        Kind::ClaudeCode if event["type"] == "user" => {
            let result = &event["tool_use_result"];
            if result.get("stdout").is_some() {
                return ["stdout", "stderr"].iter().filter_map(|name| result[name].as_str()).filter(|text| !text.is_empty()).map(|text| text.trim_end().to_string()).collect();
            }
            // A failed or refused command comes as one text.
            result.as_str().filter(|text| text.starts_with("Error:")).map(|text| text.trim_end().to_string()).into_iter().collect()
        }
        _ => Vec::new(),
    }
}

fn cut(text: String) -> String {
    if text.len() <= LONGEST { return text; }
    format!("{} …", &text[..text.floor_char_boundary(LONGEST)])
}

/// A line without the terminal's colour and cursor codes.
fn plain(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            match chars.next() {
                Some('[') => { while chars.next().is_some_and(|c| !('@'..='~').contains(&c)) {} }
                Some(']') => { while chars.next().is_some_and(|c| c != '\u{7}' && c != '\u{1b}') {} }
                _ => {}
            }
        } else if c == '\t' || !c.is_control() { out.push(c); }
    }
    out
}

/// One run as the window shows it.
#[derive(Debug, Clone, Serialize)]
pub struct Row {
    pub id: u64,
    pub conversation: String,
    pub agent: String,
    pub what: What,
    pub started: u64,
    pub ended: Option<u64>,
    /// Whether a program runs on this computer for it. An AI behind an address has none.
    pub program: bool,
    pub command: Option<String>,
    pub lines: Vec<Shown>,
}

pub fn rows(conversation: Option<&str>, lines: bool) -> Vec<Row> {
    all().iter().filter(|run| conversation.is_none_or(|id| run.conversation == id)).map(|run| {
        let kept = run.kept();
        Row {
            id: run.id, conversation: run.conversation.clone(), agent: run.agent.clone(), what: run.what, started: run.started, ended: kept.ended,
            program: kept.pid.is_some(), command: kept.command.clone(), lines: if lines { kept.lines.iter().cloned().collect() } else { Vec::new() },
        }
    }).collect()
}

/// Tells the window that something changed, a few times a second at most. Turning the switch off
/// throws away what was kept.
pub async fn serve(engine: Arc<crate::engine::Engine>) {
    let (mut changes, mut switches) = (CHANGED.subscribe(), crate::features::changes());
    let (mut told, mut watched) = (0, crate::features::is_on(&engine.data, WATCH));
    loop {
        tokio::select! {
            changed = changes.changed() => if changed.is_err() { return },
            switched = switches.changed() => if switched.is_err() { return },
        }
        let count = changes.borrow_and_update().get(&engine.data).copied().unwrap_or(0);
        let on = crate::features::is_on(&engine.data, WATCH);
        if (count, on) == (told, watched) { continue; }
        if watched && !on { forget(&engine.data); }
        (told, watched) = (count, on);
        engine.ui.signal("terminal_watch/changed", &serde_json::json!({}));
        tokio::time::sleep(EVERY).await;
    }
}

/// The conversation was deleted: what its finished runs printed goes with it.
pub(crate) fn forget_conversation(data: &Path, conversation: &str) {
    runs().retain(|run| run.data != data || run.conversation != conversation || !run.ended());
    changed(data);
}

fn forget(data: &Path) {
    let mut runs = runs();
    runs.retain(|run| run.data != data || !run.ended());
    for run in runs.iter().filter(|run| run.data == data) {
        let mut kept = run.kept();
        kept.lines.clear();
        kept.rest = Default::default();
    }
}

#[tauri::command]
pub async fn live_runs_view(conversation: Option<String>, lines: bool) -> Result<Vec<Row>, String> {
    crate::ui_request::blocking(move || Ok(rows(conversation.as_deref(), lines))).await
}

#[cfg(test)]
#[path = "live_runs_tests.rs"]
mod tests;
