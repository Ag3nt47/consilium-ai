//! A log of what local AIs did, to see quickly why one did well or badly.
//!
//! Each time a local model is asked for an answer in a conversation, one line is appended to
//! `logs/local-work.jsonl` in Consilium's data folder: which model on which computer, what it
//! was asked, how big the request was, how long it took, any thinking the model gave beside its
//! answer, what Consilium sent back or held, and how the turn ended. Keys and tokens are masked
//! and the home folder is shortened before anything is written, and no prompt is written whole.
//!
//! The log is on unless the person turns it off (`local_work_log` in Settings). It stays on this
//! computer: nothing here is put into a prompt, sent to a linked computer or added to an export.
//! The Local AIs window reads it back (`read`) to show a summary and the newest turns.
//!
//! The provider code (`apiagent`) knows things the reply it returns leaves out: the reasoning it
//! strips, the size of the request after fitting it to the window, a request asked twice. It
//! notes those here while a turn is being recorded (`sent`, `thought`, `retried`), and the engine
//! collects them around each call (`Recorder::ask`). Outside a recorded turn those notes go
//! nowhere, so cloud AIs and a model served to a linked computer are untouched.

use crate::agents::AgentReply;
use crate::local_focus::{Drift, Mode};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::future::Future;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const FILE: &str = "local-work.jsonl";
/// Past `MAX_BYTES` the log is set aside under this name and a new one is started.
const SET_ASIDE: &str = "local-work.1.jsonl";
const MAX_BYTES: u64 = 10 * 1024 * 1024;
/// How much of the message that started the turn, and of the reply, is kept.
const ASKED_CHARS: usize = 200;
/// How much thinking is kept for one turn; longer thinking keeps its start, with a note.
pub const THINKING_CHARS: usize = 8_000;
const NOTE_CHARS: usize = 300;
/// The most steps kept for one turn, so a turn that loops cannot fill the log.
const MAX_STEPS: usize = 24;
/// The most turns the Local AIs window is given, newest first.
const SHOWN_TURNS: usize = 2_000;
/// Of those, how many of the newest keep their thinking; older ones are summarised without it.
const DETAILED_TURNS: usize = 100;

/// How a turn ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Answered,
    /// It said the request was beyond it (or Consilium did, at the retry cap).
    HandedOver,
    /// The person stopped it.
    Stopped,
    TimedOut,
    Error,
}

/// A request passed on because it was beyond the local model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandedTo {
    /// The cloud AI that was given it; None when the council had none to give it to.
    pub to: Option<String>,
    pub reason: String,
}

/// One turn of a local model, as one line of the log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    /// When the model was first asked, in milliseconds since 1970.
    pub ts: u64,
    pub conversation: String,
    /// The local AI's name in the council, and the model it runs.
    pub agent: String,
    pub model: String,
    /// The computer the model runs on: this one, a linked one, or a server on the network.
    pub computer: String,
    /// None when no request was worked out for it, so no mode applied.
    pub mode: Option<Mode>,
    /// The start of the message it was answering.
    pub asked: String,
    /// Characters in the request that was answered (the last one sent, when none was).
    pub request_chars: u64,
    /// The request was shortened to fit the model's window before it was sent.
    #[serde(default)]
    pub request_cut: bool,
    /// The model's context window in tokens, when its server says.
    #[serde(default)]
    pub window_tokens: Option<u64>,
    /// As the provider counted them; None when it reports no counts.
    #[serde(default)]
    pub prompt_tokens: Option<u64>,
    #[serde(default)]
    pub reply_tokens: Option<u64>,
    /// How many times the model was asked in this turn.
    pub requests: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub super_harness: Option<crate::super_harness::Run>,
    /// Time spent waiting for the model, over all those requests.
    pub duration_ms: u64,
    /// Always None today: replies are not streamed, so nothing marks the first token.
    #[serde(default)]
    pub first_token_ms: Option<u64>,
    #[serde(default)]
    pub tokens_per_second: Option<f64>,
    /// "provider" when the server measured the speed; "wall_clock" when it is the reply's tokens
    /// over the whole wait, which includes reading the prompt and so reads low.
    #[serde(default)]
    pub speed_from: Option<String>,
    /// What the model reasoned before answering, when its server gave that. None when it gave
    /// none, and for a model on a linked computer, which sends back only the answer.
    #[serde(default)]
    pub thinking: Option<String>,
    /// How long the thinking was before it was cut to `THINKING_CHARS`.
    #[serde(default)]
    pub thinking_chars: u64,
    /// Command boxes in the reply as the model wrote it, and how many were left to run.
    pub command_boxes: u32,
    pub boxes_posted: u32,
    /// What Consilium corrected, as short names (`repeat`, `looking`, `held`, `check_failed`, …).
    #[serde(default)]
    pub corrections: Vec<String>,
    /// The same request sent again because the server refused or dropped it.
    #[serde(default)]
    pub retries: u32,
    /// What happened, in order and in words.
    #[serde(default)]
    pub steps: Vec<String>,
    #[serde(default)]
    pub handover: Option<HandedTo>,
    /// The start of the reply that was posted.
    #[serde(default)]
    pub replied: String,
    pub outcome: Outcome,
    /// The first line of the error, when it ended in one.
    #[serde(default)]
    pub error: Option<String>,
}

pub fn path(data: &Path) -> PathBuf {
    folder(data).join(FILE)
}

/// The folder the log is in, which the Local AIs window can open.
pub fn folder(data: &Path) -> PathBuf {
    data.join("logs")
}

/// `text` as it may be written: secrets masked, the home folder shortened, and cut to `max`.
fn clipped(text: &str, max: usize) -> String {
    crate::handover_log::clean(text, max)
}

/// The first line of `text` that says anything, as it may be written.
fn first_line(text: &str) -> String {
    clipped(text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default(), NOTE_CHARS)
}

/// The thinking as it is kept, and how long it was: masked first, so a key that sits on the
/// cut is never left half-written.
fn kept_thinking(pieces: &[String]) -> (Option<String>, u64) {
    let whole = clipped(&pieces.join("\n\n"), usize::MAX);
    let length = whole.chars().count();
    if length == 0 {
        return (None, 0);
    }
    if length <= THINKING_CHARS {
        return (Some(whole), length as u64);
    }
    let start: String = whole.chars().take(THINKING_CHARS).collect();
    (Some(format!("{start}\n[… cut here: the first {THINKING_CHARS} of {length} characters are kept]")), length as u64)
}

/// One writer at a time in this process, so setting a full log aside and starting the next
/// never happens between another turn's check and its write.
static WRITING: Mutex<()> = Mutex::new(());

fn append(data: &Path, entry: &Entry) -> Result<(), String> {
    let _one = WRITING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let path = path(data);
    std::fs::create_dir_all(path.parent().unwrap_or(data)).map_err(|e| e.to_string())?;
    if std::fs::metadata(&path).is_ok_and(|meta| meta.len() > MAX_BYTES) {
        let _ = std::fs::rename(&path, path.with_file_name(SET_ASIDE));
    }
    // The line and its end go out in one write: the terminal and the app can both be appending.
    let line = serde_json::to_string(entry).map_err(|e| e.to_string())? + "\n";
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(&path).map_err(|e| e.to_string())?;
    file.write_all(line.as_bytes()).map_err(|e| e.to_string())
}

/// What the Local AIs window is given.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct View {
    /// Whether turns are being logged now.
    pub on: bool,
    /// Turns in the log, including the part set aside.
    pub kept: usize,
    /// The newest turns, newest first. Only the first `detailed` carry their thinking.
    pub entries: Vec<Entry>,
    pub detailed: usize,
}

/// The turns kept, newest first: the newest `SHOWN_TURNS` of them, and the thinking of only the
/// newest `DETAILED_TURNS`, so a long log does not become a reply too large for the window. A
/// line that cannot be read (cut off by a crash, or written by a newer build) is skipped.
pub fn read(data: &Path, on: bool) -> View {
    let mut entries: Vec<Entry> = [path(data).with_file_name(SET_ASIDE), path(data)]
        .iter()
        .flat_map(|file| {
            std::fs::read_to_string(file).unwrap_or_default().lines().filter_map(|line| serde_json::from_str(line).ok()).collect::<Vec<Entry>>()
        })
        .collect();
    let kept = entries.len();
    entries.reverse();
    entries.truncate(SHOWN_TURNS);
    for entry in entries.iter_mut().skip(DETAILED_TURNS) {
        entry.thinking = None;
    }
    View { on, kept, entries, detailed: DETAILED_TURNS }
}

/// What the scorecard reads of a turn: who took it, how it ended, how long and how fast it was
/// and what was corrected. The request, the reply and the thinking are never read into it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Brief {
    #[serde(default)]
    pub requests: Option<u32>,
    pub ts: u64,
    pub conversation: String,
    /// The local AI's name in the council.
    pub agent: String,
    pub model: String,
    pub duration_ms: u64,
    #[serde(default)]
    pub tokens_per_second: Option<f64>,
    #[serde(default)]
    pub corrections: Vec<String>,
    pub outcome: Outcome,
}

/// The turns asked at or after `from`, oldest first, from the log and the part set aside. A line
/// that cannot be read is skipped, as in `read`.
pub fn since(data: &Path, from: u64) -> Vec<Brief> {
    [path(data).with_file_name(SET_ASIDE), path(data)]
        .iter()
        .flat_map(|file| {
            std::fs::read_to_string(file)
                .unwrap_or_default()
                .lines()
                .filter_map(|line| serde_json::from_str::<Brief>(line).ok())
                .filter(|turn| turn.ts >= from && turn.requests != Some(0))
                .collect::<Vec<Brief>>()
        })
        .collect()
}

/// Deletes the log and the part set aside. A log that is not there is already clear.
pub fn clear(data: &Path) -> Result<(), String> {
    let _one = WRITING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    for file in [path(data), path(data).with_file_name(SET_ASIDE)] {
        match std::fs::remove_file(&file) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("couldn't delete the log: {error}")),
        }
    }
    Ok(())
}

/// The computer a local AI's model runs on: the linked computer chosen as its host, the address
/// of a server elsewhere on the network, or this computer's name.
pub fn computer(agent: &crate::agents::Agent) -> String {
    let Some(provider) = agent.provider else { return this_computer() };
    let model = provider.prefer.first().copied().unwrap_or_default();
    let linked = match crate::peer_model::selected_peer(agent.id, model) {
        Ok(linked) => linked,
        // The linked computer chosen for it cannot be reached: the turn will fail, and the line
        // should still name the computer it was meant for.
        Err(_) => crate::customai::model_host(agent.id),
    };
    if let Some(node) = linked {
        return crate::link_handle().map(|link| link.peer_name(&node)).filter(|name| !name.trim().is_empty()).unwrap_or(node);
    }
    match reqwest::Url::parse(provider.base_url).ok().and_then(|url| url.host_str().map(str::to_string)) {
        Some(host) if !is_this_computer(&host) => host,
        _ => this_computer(),
    }
}

fn is_this_computer(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost") || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback() || ip.is_unspecified())
}

fn this_computer() -> String {
    let name = sysinfo::System::host_name().unwrap_or_default();
    let name = name.trim().trim_end_matches(".local");
    if name.is_empty() { "this computer".to_string() } else { name.to_string() }
}

/// What the provider code saw while one request was out.
#[derive(Debug, Default)]
pub struct Trace {
    /// Characters of each request as it went to the model's server, after fitting to its window.
    sent: Vec<usize>,
    /// The reasoning each answer carried.
    thinking: Vec<String>,
    /// Why the request was sent again.
    retries: Vec<String>,
    timed_out: bool,
    /// The linked computer that wrote the answer in the place of this one.
    elsewhere: Option<String>,
}

tokio::task_local! {
    static TRACE: RefCell<Trace>;
}

/// Runs `work`, collecting what the provider code notes while it runs.
async fn traced<T>(work: impl Future<Output = T>) -> (T, Trace) {
    TRACE
        .scope(RefCell::new(Trace::default()), async move {
            let out = work.await;
            (out, TRACE.with(|trace| trace.take()))
        })
        .await
}

fn note(with: impl FnOnce(&mut Trace)) {
    // Outside a recorded turn there is nowhere to note it, and that is fine.
    let _ = TRACE.try_with(|trace| with(&mut trace.borrow_mut()));
}

/// Whether a turn is being recorded here, so the provider code can skip work nobody would read.
pub fn recording() -> bool {
    TRACE.try_with(|_| ()).is_ok()
}

/// A request of this many characters is going to the model's server.
pub fn sent(chars: usize) {
    note(|trace| trace.sent.push(chars));
}

/// The model gave this reasoning beside its answer.
pub fn thought(thinking: Option<String>) {
    if let Some(thinking) = thinking.filter(|text| !text.trim().is_empty()) {
        note(|trace| trace.thinking.push(thinking));
    }
}

/// The request is being sent again, for this reason.
pub fn retried(why: &str) {
    note(|trace| trace.retries.push(why.to_string()));
}

/// The server did not answer within the time allowed.
pub fn timed_out() {
    note(|trace| trace.timed_out = true);
}

/// This computer was strained or busy, and a linked one wrote the answer.
pub fn written_on(computer: String) {
    note(|trace| trace.elsewhere = Some(computer));
}

/// What is known about a turn before the model is asked.
pub struct Start<'a> {
    pub conversation: &'a str,
    pub agent: &'a crate::agents::Agent,
    /// The model set for this AI, when one is.
    pub model: Option<&'a str>,
    pub mode: Option<Mode>,
    /// The message it is answering.
    pub asked: &'a str,
}

struct Turn {
    data: PathBuf,
    entry: Entry,
    /// The model's newest reply as it wrote it, before Consilium held anything in it.
    raw: Option<String>,
    /// The reply as it was last chosen, so the same held reply is not counted a second time.
    chosen: Option<String>,
    thinking: Vec<String>,
    /// Characters of the request that was answered; until one is, of the last one sent.
    answered_chars: Option<u64>,
    last_chars: u64,
    /// Time spent on the requests that were answered, for the speed. Kept finer than the
    /// milliseconds that are written, so a very quick answer still has a speed.
    answered: Duration,
    reply_tokens: u64,
    counted: bool,
    rate_milli: Option<u64>,
    timed_out: bool,
}

/// Records one turn of a local model, or nothing at all when the log is off or the AI is not a
/// local model: every method is then a no-op, so the engine calls them without asking which.
pub struct Recorder(Option<Turn>);

/// The short name a correction is counted under.
fn drift_key(drift: &Drift) -> &'static str {
    match drift {
        Drift::Stuck(_) => "stuck",
        Drift::Repeat(_) => "repeat",
        Drift::Survey(_) => "survey",
        Drift::Looking(_) => "looking",
        Drift::Asking(_) => "asking",
        Drift::Rambling(_) => "rambling",
        Drift::Echo => "echo",
        Drift::Changing(_) => "plan_mode",
        Drift::Unreproduced(_) => "debug_mode",
        Drift::Misfit(_) => "misfit",
        Drift::TaskReport(_) => "task_report",
    }
}

fn boxes(text: &str) -> u32 {
    crate::runcmd::fenced_blocks(text).iter().filter(|block| crate::runcmd::closed_shell_box(block)).count() as u32
}

impl Recorder {
    /// A recorder that keeps nothing.
    pub fn off() -> Self {
        Recorder(None)
    }

    /// Starts recording a turn that will be written to `data`'s log.
    pub fn start(data: &Path, start: Start) -> Self {
        let configured = start.agent.provider.and_then(|provider| provider.prefer.first().copied());
        Recorder(Some(Turn {
            data: data.to_path_buf(),
            entry: Entry {
                id: uuid::Uuid::new_v4().to_string(),
                ts: crate::store::now_ms(),
                conversation: start.conversation.to_string(),
                agent: start.agent.name.to_string(),
                model: start.model.or(configured).unwrap_or(start.agent.name).to_string(),
                computer: computer(start.agent),
                mode: start.mode,
                asked: clipped(start.asked, ASKED_CHARS),
                request_chars: 0,
                request_cut: false,
                window_tokens: None,
                prompt_tokens: None,
                reply_tokens: None,
                requests: 0,
                super_harness: None,
                duration_ms: 0,
                first_token_ms: None,
                tokens_per_second: None,
                speed_from: None,
                thinking: None,
                thinking_chars: 0,
                command_boxes: 0,
                boxes_posted: 0,
                corrections: Vec::new(),
                retries: 0,
                steps: Vec::new(),
                handover: None,
                replied: String::new(),
                outcome: Outcome::Error,
                error: None,
            },
            raw: None,
            chosen: None,
            thinking: Vec::new(),
            answered_chars: None,
            last_chars: 0,
            answered: Duration::ZERO,
            reply_tokens: 0,
            counted: false,
            rate_milli: None,
            timed_out: false,
        }))
    }

    pub fn super_harness(&mut self, run: crate::super_harness::Run) {
        if let Some(turn) = &mut self.0 {
            turn.entry.super_harness = Some(run);
        }
    }

    fn step(&mut self, text: &str) {
        if let Some(turn) = self.0.as_mut().filter(|turn| turn.entry.steps.len() < MAX_STEPS) {
            turn.entry.steps.push(first_line(text));
        }
    }

    fn corrected(&mut self, key: &str) {
        if let Some(turn) = self.0.as_mut() {
            turn.entry.corrections.push(key.to_string());
        }
    }

    /// The model's window, once its server has been asked.
    pub fn window(&mut self, tokens: Option<usize>) {
        if let Some(turn) = self.0.as_mut() {
            turn.entry.window_tokens = tokens.map(|tokens| tokens as u64);
        }
    }

    /// Asks the model (`work`), with a request built to `built_chars` characters, and keeps how
    /// long it took, what it cost and what the provider code noted. The answer is returned as it
    /// came: recording never changes it.
    pub async fn ask(&mut self, built_chars: usize, work: impl Future<Output = Result<AgentReply, String>>) -> Result<AgentReply, String> {
        let Some(turn) = self.0.as_mut() else { return work.await };
        if turn.entry.requests == 0 {
            turn.entry.ts = crate::store::now_ms();
        }
        let started = Instant::now();
        let (reply, trace) = traced(work).await;
        let took = started.elapsed();
        turn.entry.duration_ms += took.as_millis() as u64;
        // A model on a linked computer is asked over the link, so nothing was noted here: the
        // request counts once, at the size it was handed over.
        turn.entry.requests += trace.sent.len().max(1) as u32;
        turn.last_chars = trace.sent.last().copied().unwrap_or(built_chars) as u64;
        turn.entry.request_cut |= trace.sent.iter().any(|sent| *sent < built_chars);
        turn.entry.retries += trace.retries.len() as u32;
        turn.timed_out = trace.timed_out;
        if let Some(computer) = trace.elsewhere { turn.entry.computer = computer; }
        turn.thinking.extend(trace.thinking);
        if let Ok(reply) = &reply {
            turn.answered += took;
            turn.answered_chars.get_or_insert(turn.last_chars);
            turn.raw = Some(reply.text.clone());
            if let Some(model) = reply.model.as_deref().filter(|model| !model.is_empty()) {
                turn.entry.model = model.to_string();
            }
            if let Some(usage) = &reply.usage {
                turn.counted = true;
                turn.reply_tokens += usage.output_tokens;
                turn.rate_milli = usage.output_rate_milli.or(turn.rate_milli);
                if turn.entry.prompt_tokens.is_none() && usage.input_tokens > 0 {
                    turn.entry.prompt_tokens = Some(usage.input_tokens);
                }
            }
        }
        for why in trace.retries {
            if why.ends_with("empty reply") {
                // The one retry that is the model's doing: it answered with nothing to post.
                self.corrected("empty_reply");
            }
            self.step(&format!("Asked again: {why}"));
        }
        reply
    }

    /// The reply left the request and goes back to the model once, with the reason.
    pub fn sent_back(&mut self, drift: &Drift) {
        self.corrected(drift_key(drift));
        self.step(&format!("Sent back: {}", drift.label()));
    }

    /// Consilium put the model's edit in a command box. Those are still its own words, so the
    /// reply counts as posted unchanged unless something is held after this.
    pub fn edit_boxed(&mut self, text: &str) {
        if let Some(turn) = self.0.as_mut() {
            turn.raw = Some(text.to_string());
        }
    }

    /// What was chosen after a second try. When Consilium changed the model's own words (held
    /// its commands, or wrote the hand-over line at the retry cap), its note says why.
    pub fn settled(&mut self, reply: &Result<AgentReply, String>) {
        let Some(turn) = self.0.as_mut() else { return };
        let Ok(reply) = reply else { return };
        let same = |known: &Option<String>| known.as_deref() == Some(reply.text.as_str());
        if same(&turn.raw) || same(&turn.chosen) {
            return;
        }
        turn.chosen = Some(reply.text.clone());
        let why = reply.text.lines().rev().find(|line| line.starts_with("[Consilium focus]")).unwrap_or("Consilium held part of the reply").to_string();
        self.corrected("held");
        self.step(&why);
    }

    /// Consilium ran the project's checks on work the model reported finished.
    pub fn checked(&mut self, failed: Option<(&str, usize)>) {
        match failed {
            None => self.step("Consilium's checks passed"),
            Some((check, times)) => {
                self.corrected("check_failed");
                self.step(&format!("Consilium's check failed, {times} so far for this request: {check}"));
            }
        }
    }

    /// The request went to a cloud AI (`to`), or was marked blocked when there was none.
    pub fn handed_over(&mut self, to: Option<&str>, reason: &str) {
        let reason = clipped(reason, NOTE_CHARS);
        self.step(&match to {
            Some(to) => format!("Handed over to {to}: {reason}"),
            None => format!("Beyond it, and no cloud AI to take it: {reason}"),
        });
        if let Some(turn) = self.0.as_mut() {
            turn.entry.handover = Some(HandedTo { to: to.map(str::to_string), reason });
        }
    }

    /// Consilium held something in the posted reply; `note` is what it told the conversation.
    pub fn held(&mut self, key: &str, note: &str) {
        self.corrected(key);
        self.step(note);
    }

    /// Writes the turn's line, given how it ended. Nothing is written for a turn that never
    /// reached the model or an exact local result. A line that cannot be written is dropped: the log is a
    /// convenience, and the turn's answer matters more than a record of it.
    pub fn finish(self, reply: &Result<AgentReply, String>) {
        let Some(mut turn) = self.0 else { return };
        if turn.entry.requests == 0 && !turn.entry.super_harness.as_ref().is_some_and(|run| run.direct) {
            return;
        }
        let entry = &mut turn.entry;
        entry.request_chars = turn.answered_chars.unwrap_or(turn.last_chars);
        entry.reply_tokens = turn.counted.then_some(turn.reply_tokens);
        let wall_clock = (turn.reply_tokens > 0 && !turn.answered.is_zero()).then_some(turn.reply_tokens as f64 / turn.answered.as_secs_f64());
        let (speed, from) = match (turn.rate_milli, wall_clock) {
            (Some(rate), _) => (Some(rate as f64 / 1000.0), Some("provider")),
            (None, Some(rate)) => (Some(rate), Some("wall_clock")),
            (None, None) => (None, None),
        };
        entry.tokens_per_second = speed.map(|rate| (rate * 10.0).round() / 10.0);
        entry.speed_from = from.map(str::to_string);
        (entry.thinking, entry.thinking_chars) = kept_thinking(&turn.thinking);
        entry.command_boxes = turn.raw.as_deref().map(boxes).unwrap_or(0);
        match reply {
            Ok(reply) => {
                entry.boxes_posted = boxes(&reply.text);
                entry.replied = clipped(&reply.text, ASKED_CHARS);
                entry.outcome = if entry.handover.is_some() { Outcome::HandedOver } else { Outcome::Answered };
            }
            Err(error) if error == "stopped" => entry.outcome = Outcome::Stopped,
            Err(error) => {
                entry.outcome = if turn.timed_out || error.contains("timed out") { Outcome::TimedOut } else { Outcome::Error };
                entry.error = Some(first_line(error));
            }
        }
        let _ = append(&turn.data, &turn.entry);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::TokenUsage;

    fn temp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("consilium-local-work-{name}-{}", uuid::Uuid::new_v4()))
    }

    fn local_agent(name: &str, base_url: &str) -> &'static crate::agents::Agent {
        crate::customai::test_agent(crate::customai::CustomAi {
            id: name.to_lowercase(), name: name.into(), base_url: base_url.into(), model: "qwen3:8b".into(),
            local: true, host: None, launcher: None,
        })
    }

    fn recorder(data: &Path, asked: &str) -> Recorder {
        let agent = local_agent("Qwen", "http://127.0.0.1:11434/v1");
        Recorder::start(data, Start { conversation: "conv-1", agent, model: None, mode: Some(Mode::Debug), asked })
    }

    fn answer(text: &str, input: u64, output: u64) -> Result<AgentReply, String> {
        let usage = TokenUsage { input_tokens: input, output_tokens: output, total_tokens: input + output, ..TokenUsage::default() };
        Ok(AgentReply { text: text.into(), usage: Some(usage), model: Some("qwen3:8b".into()) })
    }

    fn lines(data: &Path) -> Vec<Entry> {
        std::fs::read_to_string(path(data)).unwrap_or_default().lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    }

    #[tokio::test]
    async fn a_turn_is_one_line_with_what_was_asked_what_it_cost_and_what_was_corrected() {
        let data = temp("line");
        // Put together here, so no file in this repository holds anything shaped like a key.
        let key = format!("ghp_{}", "A1b2".repeat(10));
        let asked = format!("Why does the pager test fail with GITHUB_TOKEN={key}? {}", "Look at the last page. ".repeat(20));
        let mut turn = recorder(&data, &asked);
        turn.window(Some(8192));
        let thinking = format!("The test reads {key}, so first I should run it.");
        let first = turn.ask(21_000, async {
            sent(18_000);
            thought(Some(thinking.clone()));
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            answer("```bash\nls -R\n```", 5_200, 12)
        }).await;
        assert_eq!(first.as_ref().unwrap().text, "```bash\nls -R\n```", "recording returns the answer as it came");
        turn.sent_back(&Drift::Survey("ls -R".into()));
        let second = turn.ask(21_400, async {
            sent(18_000);
            thought(Some("Narrow it to the one test.".into()));
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            answer("```bash\ncargo test pager\n```\n```bash\nfind . -type f\n```", 5_300, 28)
        }).await.unwrap();
        // What `Focus::settle` posts when a command still sweeps the project.
        let posted = AgentReply {
            text: "```bash\ncargo test pager\n```\n```text\nfind . -type f\n```\n\n[Consilium focus] 1 command above was not run: it lists or reads far more of the project than this request is about. Send any message to let this AI keep looking.".into(),
            ..second
        };
        turn.settled(&Ok(posted.clone()));
        turn.finish(&Ok(posted));

        let text = std::fs::read_to_string(path(&data)).unwrap();
        assert_eq!(text.lines().count(), 1, "{text}");
        assert!(text.ends_with('\n') && !text.contains(&key), "{text}");
        let entry = &lines(&data)[0];
        assert_eq!((entry.conversation.as_str(), entry.agent.as_str(), entry.model.as_str(), entry.mode), ("conv-1", "Qwen", "qwen3:8b", Some(Mode::Debug)));
        assert_eq!(entry.computer, this_computer());
        assert!(entry.asked.starts_with("Why does the pager test fail with GITHUB_TOKEN=[REDACTED") && entry.asked.ends_with(" …"), "{}", entry.asked);
        assert!(entry.asked.chars().count() <= ASKED_CHARS + 2);
        // The size and the prompt's tokens are those of the request that was first answered;
        // the reply's tokens and the time are the whole turn's.
        assert_eq!((entry.request_chars, entry.request_cut, entry.window_tokens), (18_000, true, Some(8192)));
        assert_eq!((entry.prompt_tokens, entry.reply_tokens, entry.requests, entry.retries), (Some(5_200), Some(40), 2, 0));
        assert!(entry.duration_ms >= 40, "{}", entry.duration_ms);
        assert_eq!(entry.first_token_ms, None, "replies are not streamed");
        // No rate from the server, so it is the reply's tokens over the wait.
        let speed = entry.tokens_per_second.unwrap();
        assert!(speed > 0.0 && speed <= 1_000.0, "{speed}");
        assert_eq!(entry.speed_from.as_deref(), Some("wall_clock"));
        let kept = entry.thinking.as_deref().unwrap();
        assert!(kept.contains("so first I should run it.") && kept.ends_with("Narrow it to the one test.") && kept.contains("[REDACTED"), "{kept}");
        assert_eq!(entry.thinking_chars, kept.chars().count() as u64);
        assert_eq!((entry.command_boxes, entry.boxes_posted), (2, 1));
        assert_eq!(entry.corrections, ["survey", "held"]);
        assert_eq!(entry.steps, [
            "Sent back: It started reading the whole project; narrowing it",
            "[Consilium focus] 1 command above was not run: it lists or reads far more of the project than this request is about. Send any message to let this AI keep looking.",
        ]);
        assert_eq!((entry.outcome, entry.handover.clone(), entry.error.clone()), (Outcome::Answered, None, None));
        assert!(entry.replied.starts_with("```bash\ncargo test pager"));
        let _ = std::fs::remove_dir_all(data);
    }

    #[tokio::test]
    async fn the_ways_a_turn_ends_are_told_apart() {
        let data = temp("endings");
        // Handed over: the reason and who took it.
        let mut turn = recorder(&data, "Download the fonts");
        let reply = turn.ask(900, async { answer("BEYOND: needs the internet", 300, 9) }).await;
        turn.handed_over(Some("claude"), "needs the internet");
        turn.finish(&reply);
        // Stopped by the person.
        let mut turn = recorder(&data, "Fix the pager");
        let reply = turn.ask(900, async { sent(900); Err("stopped".to_string()) }).await;
        turn.finish(&reply);
        // The server did not answer in time: the provider code says so, whatever the words.
        let mut turn = recorder(&data, "Fix the pager");
        let reply = turn.ask(900, async { sent(900); timed_out(); Err("Qwen: error sending request\ncaused by: deadline".to_string()) }).await;
        turn.finish(&reply);
        // Any other failure, after the request was sent a second time; and a check that failed.
        let mut turn = recorder(&data, "Fix the pager");
        let reply = turn.ask(900, async {
            sent(900);
            retried("Qwen: empty reply");
            sent(950);
            Err("Qwen: request failed (HTTP 500 Internal Server Error): model crashed\nmore detail".to_string())
        }).await;
        turn.checked(Some(("cargo test", 2)));
        turn.held("command_batch", "Consilium held all 3 shell command boxes from Qwen.\nRetry with one.");
        turn.finish(&reply);
        // A turn that never reached the model (stopped while it waited its turn) leaves no line.
        recorder(&data, "Fix the pager").finish(&Err("stopped".into()));
        Recorder::off().finish(&answer("Done.", 1, 1));

        let logged = lines(&data);
        assert_eq!(logged.iter().map(|entry| entry.outcome).collect::<Vec<_>>(),
            [Outcome::HandedOver, Outcome::Stopped, Outcome::TimedOut, Outcome::Error]);
        assert_eq!(logged[0].handover, Some(HandedTo { to: Some("claude".into()), reason: "needs the internet".into() }));
        assert_eq!(logged[0].steps, ["Handed over to claude: needs the internet"]);
        assert_eq!((logged[0].thinking.clone(), logged[0].thinking_chars), (None, 0), "no thinking is said as none, not made up");
        assert_eq!((logged[1].error.clone(), logged[1].reply_tokens, logged[1].tokens_per_second), (None, None, None));
        assert_eq!(logged[2].error.as_deref(), Some("Qwen: error sending request"), "the first line only");
        assert_eq!(logged[3].error.as_deref(), Some("Qwen: request failed (HTTP 500 Internal Server Error): model crashed"));
        assert_eq!((logged[3].requests, logged[3].retries, logged[3].request_chars), (2, 1, 950));
        assert_eq!(logged[3].corrections, ["empty_reply", "check_failed", "command_batch"]);
        assert_eq!(logged[3].steps, [
            "Asked again: Qwen: empty reply",
            "Consilium's check failed, 2 so far for this request: cargo test",
            "Consilium held all 3 shell command boxes from Qwen.",
        ]);
        let _ = std::fs::remove_dir_all(data);
    }

    #[tokio::test]
    async fn the_servers_own_speed_is_used_when_it_gives_one_and_a_linked_model_counts_once() {
        let data = temp("speed");
        let mut turn = recorder(&data, "Explain the pager");
        // Nothing is noted for a model asked over the link: one request, at the size handed over.
        let reply = turn.ask(4_000, async {
            let usage = TokenUsage { input_tokens: 1_000, output_tokens: 200, total_tokens: 1_200, output_rate_milli: Some(52_945), ..TokenUsage::default() };
            Ok(AgentReply { text: "It pages by ten.".into(), usage: Some(usage), model: Some("served-model".into()) })
        }).await;
        turn.finish(&reply);
        let entry = &lines(&data)[0];
        assert_eq!((entry.tokens_per_second, entry.speed_from.as_deref()), (Some(52.9), Some("provider")));
        assert_eq!((entry.requests, entry.request_chars, entry.request_cut, entry.model.as_str()), (1, 4_000, false, "served-model"));
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn long_thinking_keeps_its_start_with_a_note_and_a_key_on_the_cut_is_masked_whole() {
        let key = format!("ghp_{}", "A1b2".repeat(10));
        // The key straddles the cut: masking comes first, so no part of it is kept.
        let long = format!("{} {key} {}", "t".repeat(THINKING_CHARS - 10), "u".repeat(4_000));
        let (kept, length) = kept_thinking(&[long]);
        let kept = kept.unwrap();
        assert!(length > THINKING_CHARS as u64);
        assert!(kept.ends_with(&format!("[… cut here: the first {THINKING_CHARS} of {length} characters are kept]")), "{}", &kept[kept.len() - 120..]);
        assert!(!kept.contains("ghp_") && kept.chars().count() < THINKING_CHARS + 100);
        assert_eq!(kept_thinking(&[]), (None, 0));
        assert_eq!(kept_thinking(&["short".into(), "and more".into()]), (Some("short\n\nand more".into()), 15));
    }

    #[test]
    fn a_full_log_is_set_aside_and_both_parts_are_read_newest_first() {
        let data = temp("cap");
        let entry = |asked: &str| Entry { asked: asked.into(), thinking: Some("thought".into()), ..blank() };
        append(&data, &entry("first")).unwrap();
        // Stands in for a log that has grown past the cap.
        let mut big = std::fs::OpenOptions::new().append(true).open(path(&data)).unwrap();
        big.write_all(&vec![b' '; MAX_BYTES as usize]).unwrap();
        big.write_all(b"\n{\"cut off by a crash\n").unwrap();
        drop(big);
        append(&data, &entry("second")).unwrap();
        append(&data, &entry("third")).unwrap();
        let aside = path(&data).with_file_name(SET_ASIDE);
        assert!(std::fs::metadata(&aside).unwrap().len() > MAX_BYTES);
        assert_eq!(lines(&data).iter().map(|entry| entry.asked.as_str()).collect::<Vec<_>>(), ["second", "third"]);
        // The unreadable lines are skipped, not an error.
        let view = read(&data, true);
        assert_eq!((view.on, view.kept), (true, 3));
        assert_eq!(view.entries.iter().map(|entry| entry.asked.as_str()).collect::<Vec<_>>(), ["third", "second", "first"]);
        // A second full log replaces the one set aside: two files at most.
        let mut big = std::fs::OpenOptions::new().append(true).open(path(&data)).unwrap();
        big.write_all(&vec![b' '; MAX_BYTES as usize]).unwrap();
        drop(big);
        append(&data, &entry("fourth")).unwrap();
        assert_eq!(read(&data, false).entries.iter().map(|entry| entry.asked.as_str()).collect::<Vec<_>>(), ["fourth", "third", "second"]);
        assert_eq!(std::fs::read_dir(folder(&data)).unwrap().count(), 2);

        clear(&data).unwrap();
        assert!(!path(&data).exists() && !aside.exists());
        assert_eq!(read(&data, true), View { on: true, kept: 0, entries: vec![], detailed: DETAILED_TURNS });
        clear(&data).unwrap();
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn the_scorecard_reads_a_turns_figures_and_none_of_its_words() {
        let data = temp("brief");
        let entry = |ts: u64, outcome: Outcome| Entry {
            ts, outcome, asked: "Fix the pager".into(), thinking: Some("thought".into()), replied: "Done.".into(), duration_ms: 4_200,
            tokens_per_second: Some(17.5), corrections: vec!["survey".into(), "held".into()], ..blank()
        };
        append(&data, &entry(100, Outcome::Answered)).unwrap();
        append(&data, &entry(200, Outcome::HandedOver)).unwrap();
        let mut log = std::fs::OpenOptions::new().append(true).open(path(&data)).unwrap();
        log.write_all(b"{\"cut off by a crash\n").unwrap();
        drop(log);
        assert_eq!(since(&data, 0).len(), 2);
        assert_eq!(since(&data, 200), [Brief {
            requests: Some(1), ts: 200, conversation: "conv".into(), agent: "Qwen".into(), model: "m".into(), duration_ms: 4_200, tokens_per_second: Some(17.5),
            corrections: vec!["survey".into(), "held".into()], outcome: Outcome::HandedOver,
        }]);
        assert!(since(&data, 201).is_empty());
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn only_the_newest_turns_are_sent_with_their_thinking() {
        let data = temp("shown");
        std::fs::create_dir_all(folder(&data)).unwrap();
        let all: String = (0..SHOWN_TURNS + 5)
            .map(|n| serde_json::to_string(&Entry { ts: n as u64, thinking: Some("thought".into()), thinking_chars: 7, ..blank() }).unwrap() + "\n")
            .collect();
        std::fs::write(path(&data), all).unwrap();
        let view = read(&data, true);
        assert_eq!((view.kept, view.entries.len(), view.detailed), (SHOWN_TURNS + 5, SHOWN_TURNS, DETAILED_TURNS));
        assert_eq!(view.entries[0].ts, (SHOWN_TURNS + 4) as u64);
        assert!(view.entries[..DETAILED_TURNS].iter().all(|entry| entry.thinking.is_some()));
        // Older turns still say that the model thought, and how much.
        assert!(view.entries[DETAILED_TURNS..].iter().all(|entry| entry.thinking.is_none() && entry.thinking_chars == 7));
        let _ = std::fs::remove_dir_all(data);
    }

    #[tokio::test]
    async fn a_log_that_cannot_be_written_does_not_fail_the_turn() {
        // A file where the data folder should be: the log's folder cannot be made.
        let data = temp("blocked");
        std::fs::write(&data, "not a folder").unwrap();
        assert!(append(&data, &blank()).is_err());
        let mut turn = recorder(&data, "Fix the pager");
        let reply = turn.ask(900, async { answer("Done.", 300, 4) }).await;
        turn.finish(&reply);
        assert_eq!(reply.unwrap().text, "Done.");
        assert!(data.is_file());
        assert_eq!(read(&data, true).kept, 0);
        let _ = std::fs::remove_file(data);
    }

    #[tokio::test]
    async fn an_answer_that_a_linked_computer_wrote_names_that_computer() {
        let data = std::env::temp_dir().join(format!("consilium-work-log-{}", uuid::Uuid::new_v4()));
        let mut turn = recorder(&data, "Fix the pager");
        let reply = turn.ask(900, async { written_on("studio-desktop".into()); answer("Done.", 300, 4) }).await;
        turn.finish(&reply);
        assert_eq!(lines(&data)[0].computer, "studio-desktop");
        let _ = std::fs::remove_dir_all(data);
    }

    #[tokio::test]
    async fn notes_made_outside_a_recorded_turn_go_nowhere() {
        assert!(!recording());
        sent(10);
        thought(Some("unheard".into()));
        retried("unheard");
        timed_out();
        let (inside, trace) = traced(async {
            thought(Some("  ".into()));
            thought(None);
            thought(Some("heard".into()));
            recording()
        }).await;
        assert!(inside);
        assert_eq!((trace.thinking, trace.sent.len(), trace.retries.len(), trace.timed_out), (vec!["heard".to_string()], 0, 0, false));
    }

    #[test]
    fn the_computer_is_this_one_unless_the_server_is_elsewhere() {
        assert_eq!(computer(local_agent("HereA", "http://localhost:11434/v1")), this_computer());
        assert_eq!(computer(local_agent("HereB", "http://[::1]:1234/v1")), this_computer());
        assert_eq!(computer(local_agent("There", "http://192.168.1.20:11434/v1")), "192.168.1.20");
        assert!(!this_computer().is_empty());
    }

    fn blank() -> Entry {
        Entry {
            id: "id".into(), ts: 1, conversation: "conv".into(), agent: "Qwen".into(), model: "m".into(), computer: "here".into(),
            mode: None, asked: String::new(), request_chars: 0, request_cut: false, window_tokens: None, prompt_tokens: None,
            reply_tokens: None, requests: 1, super_harness: None, duration_ms: 0, first_token_ms: None, tokens_per_second: None, speed_from: None,
            thinking: None, thinking_chars: 0, command_boxes: 0, boxes_posted: 0, corrections: vec![], retries: 0, steps: vec![],
            handover: None, replied: String::new(), outcome: Outcome::Answered, error: None,
        }
    }
}
