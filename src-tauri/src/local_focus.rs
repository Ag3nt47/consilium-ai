//! Keeps a local model on the request it was given.
//!
//! Small local models (Qwen, Llama, DeepSeek through Ollama or llama.cpp) drift in ways the bigger
//! AIs rarely do: they keep listing and reading files without ever changing or answering anything,
//! they run a command again whose output they already have, and they hand the work back as
//! questions. More instructions make that worse, so this module does it by construction:
//!
//! - `focus` works out, from the conversation alone, the one request the model is answering and
//!   what it has already done about it.
//! - `system` is the short set of instructions a local model gets instead of the council's full
//!   one. Sections about a capability are added only when the request is about that capability.
//! - `Focus::brief` restates the request at the very end of the prompt: the part a small model
//!   weighs most, and the part that survives when the prompt is cut to fit its window.
//! - `Focus::review` reads the model's reply before anyone sees it. A reply that drifted is sent
//!   back once, with a short correction (`Drift::correction`).
//! - `Focus::settle` picks what is posted after that second try. Commands that would still only
//!   look around are posted as text, so they never run, with a line telling the human why.
//! - A build or test that fails the same way `RETRY_CAP` times for one request is not tried
//!   again: the brief says so, a reply that tries anyway is sent back, and if it still does not
//!   hand the request over, Consilium writes the `BEYOND:` line itself (`Focus::give_up`).
//! - `hand_over` acts on a `BEYOND:` line, the one way a local model says a task is more than it
//!   can do: the task goes to a cloud AI with the reason, and the local model takes the next one.
//!
//! Everything here is deterministic and reads only the conversation, so it behaves the same after
//! a restart and costs nothing while the model stays on the request.

use crate::agents::{self, AgentReply};
use crate::prompt::{self, Context};
use crate::runcmd::{self, Shell};
use crate::store::{self, Event};
use std::collections::HashSet;

#[path = "local_task_report.rs"]
mod task_report;

/// How much of the request the closing brief quotes. History can age out independently.
const TASK_CHARS: usize = 900;
const EARLIER_CHARS: usize = 400;
/// A message this short ("yes, do that", "continue") follows up on the request before it.
const FOLLOW_UP_CHARS: usize = 60;
/// Read-only commands in a row, with nothing changed, built or answered, before the brief says so.
const LOOK_NUDGE: usize = 3;
/// The most read-only commands in a row. One more is sent back, then held.
pub const LOOK_LIMIT: usize = 6;
/// The same when the request itself asks for a survey of the project.
const SURVEY_LOOK_LIMIT: usize = 12;
/// A reply with less ordinary text than this beside its questions is only asking.
const ASKING_PROSE_CHARS: usize = 240;
/// A request shorter than this ("hi", "thanks") gives nothing to hold a reply to.
const MIN_TASK_WORDS: usize = 4;
/// This much text with no command in it, for a request to change the project, is a plan in place
/// of the work (about 130 words).
const RAMBLE_CHARS: usize = 700;
/// An earlier message shorter than this ("Done.") may fairly be said twice.
const ECHO_CHARS: usize = 40;
const BEYOND_REASON_CHARS: usize = 200;
/// The same command failing this many times for one request gets a warning in the brief.
const RETRY_WARN: usize = 2;
/// And this many is the cap: the model stops trying and the request goes to a cloud AI.
pub const RETRY_CAP: usize = 3;
const EVIDENCE_CHARS: usize = 160;
const COMMAND_SHOWN_CHARS: usize = 100;

/// How a local AI works on a request. The human picks one in Settings, and a request that
/// starts with `/plan`, `/debug` or `/code` uses that mode for itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Read, change, build and test.
    #[default]
    Code,
    /// Read only, and answer with a plan: no command that changes or runs anything.
    Plan,
    /// Reproduce the failure before changing a file.
    Debug,
}

impl Mode {
    pub fn parse(word: &str) -> Option<Mode> {
        match word.trim().trim_start_matches('/').to_lowercase().as_str() {
            "code" => Some(Mode::Code),
            "plan" | "architect" | "ask" => Some(Mode::Plan),
            "debug" => Some(Mode::Debug),
            _ => None,
        }
    }
}

/// The mode a request asks for by starting with `/plan`, `/debug` or `/code`, after any @names.
fn asked_mode(task: &str) -> Option<Mode> {
    let word = task.split_whitespace().find(|word| !word.starts_with('@'))?;
    word.starts_with('/').then(|| Mode::parse(word)).flatten()
}

/// What a local model is working on, and how far it has got.
#[derive(Debug, Clone, PartialEq)]
pub struct Focus {
    /// The newest request addressed to this AI.
    pub task: String,
    /// "the human", or the AI that handed the work over.
    pub from: String,
    /// Keep origin separate from a handoff's display name.
    human_request: bool,
    peer_request: bool,
    /// The request before it, when the newest one is a short follow-up.
    pub earlier: Option<String>,
    /// Consilium has since started a round by itself for the tasks still open on the board.
    continuing: bool,
    /// Whether command boxes reach a project folder.
    can_act: bool,
    /// Whether the engine may validate EDIT requests against files directly.
    can_edit_text: bool,
    /// Whether this AI has changed, built or tested anything for this request.
    acted: bool,
    /// Read-only command boxes of this AI that ran since it last changed, built or tested anything.
    looks: usize,
    /// Those commands, for telling a repeat.
    seen: HashSet<String>,
    /// The newest of them, for the brief.
    recent: Vec<String>,
    /// Bounded evidence from this model's newest actual command receipt for the request.
    latest_receipt: Option<String>,
    /// What this AI has already said about this request, for telling a message sent twice.
    said: HashSet<String>,
    /// The command of this AI that has failed most often for this request without passing since.
    stuck: Option<Stuck>,
    /// Full comparison keys and counts for failures since the latest request, pass or handover.
    failed_checks: Vec<(String, usize)>,
    /// Consilium's checks passed, and this AI has changed nothing since.
    checked_clean: bool,
    /// How it works on this request.
    mode: Mode,
    /// A command of this AI, or a check of Consilium's, has failed for this request.
    failed: bool,
}

/// A command that keeps failing: the build or test a model runs again after each attempt.
#[derive(Debug, Clone, PartialEq)]
pub struct Stuck {
    /// The command as written, shortened.
    pub command: String,
    pub times: usize,
    /// The line of its latest output that says what failed.
    pub evidence: String,
}

/// Why a reply was sent back.
#[derive(Debug, Clone, PartialEq)]
pub enum Drift {
    /// It tries again after the same command failed as often as the cap allows.
    Stuck(Stuck),
    /// It runs a read-only command that already ran, with nothing changed since.
    Repeat(String),
    /// It lists or reads far more of the project than the request is about.
    Survey(String),
    /// It only looks again, with this many read-only commands and nothing else to show.
    Looking(usize),
    /// It hands the work back as this many questions.
    Asking(usize),
    /// It is this many words of plan or explanation where the request was to change something.
    Rambling(usize),
    /// It says again what this AI already said.
    Echo,
    /// In plan mode, it posts a command that changes, builds or runs something.
    Changing(String),
    /// In debug mode, it changes a file before anything has been seen to fail.
    Unreproduced(String),
    /// Its EDIT (see `local_edit`) can't be applied to the file, for this reason.
    Misfit(String),
    /// The report copied a board label or omitted the task action.
    TaskReport(u32),
}

impl Drift {
    /// A few words for the activity line while the model tries again.
    pub fn label(&self) -> &'static str {
        match self {
            Drift::Stuck(_) => "The same check failed again; asking it to hand over",
            Drift::Repeat(_) => "It repeated a command; asking for the next step",
            Drift::Survey(_) => "It started reading the whole project; narrowing it",
            Drift::Looking(_) => "It kept looking around; asking it to act",
            Drift::Asking(_) => "It asked instead of working; asking it to decide",
            Drift::Rambling(_) => "It wrote a plan instead of working; asking for the first step",
            Drift::Echo => "It repeated its last message; asking for the next step",
            Drift::Changing(_) => "It tried to change something in plan mode; asking for the plan",
            Drift::TaskReport(_) => "Asking for a clear task report",
            Drift::Misfit(_) => "Its edit did not fit the file; asking for it again",
            Drift::Unreproduced(_) => "It changed a file before reproducing the failure; asking for that first",
        }
    }

    /// What goes after the prompt for the one second try.
    pub fn correction(&self) -> String {
        let (why, instead) = match self {
            Drift::Stuck(stuck) => (
                format!("`{}` has failed {} times for this request and the reply tries again.", stuck.command, stuck.times),
                format!(
                    "That is the limit. Do not run it or change anything again. Write one line starting BEYOND: that names the command and its error ({}), so a cloud AI takes it over, then go on to the next task if there is one.",
                    stuck.evidence
                ),
            ),
            Drift::Repeat(command) => (
                format!("It runs `{command}` again. That command already ran for this request and nothing has changed since, so its output is in the conversation above."),
                "Use that output and take the next step: make the change, or give the answer. Never run a read-only command twice.".to_string(),
            ),
            Drift::Survey(command) => (
                format!("`{command}` lists or reads far more of the project than this request is about."),
                "Go to the one file or name the request mentions. If you don't know where it is, search for that name with one pattern, then read only the lines around it.".to_string(),
            ),
            Drift::Looking(count) => (
                format!("It only looks around again, and that makes {count} read-only commands for this request with nothing changed and nothing answered."),
                "You have enough. Make the change in one step, or give your answer in text. If something is truly missing, say exactly what in one sentence instead of running another command.".to_string(),
            ),
            Drift::Asking(count) => (
                if *count > 1 {
                    format!("It asks the human {count} things instead of doing the request.")
                } else {
                    "It asks the human instead of doing the request.".to_string()
                },
                "Choose the most sensible option yourself, say in one line which you chose, and carry on. If the request is already done, say what you did and stop. Only when you cannot go on at all, write one line starting BEYOND: that says what decision or fact is missing.".to_string(),
            ),
            Drift::Rambling(words) => (
                format!("It is about {words} words of plan and explanation, and it changes nothing."),
                "Do the first step now, with at most two lines of text. If the request only asks for text, give that text and nothing around it. If the request needs something you cannot do here, write one line starting BEYOND: that says what it needs.".to_string(),
            ),
            Drift::Echo => (
                "It says the same as a message you already sent for this request.".to_string(),
                "Don't repeat yourself. Take the next step in one command box; if nothing is left to do, say so in one line; if you are stuck, write one line starting BEYOND: that says what the request needs.".to_string(),
            ),
            Drift::Changing(command) => (
                format!("This request is in plan mode, which is read-only, and `{command}` changes, builds or runs something."),
                "Post only commands that read. Then answer in text with the plan: the files to change, what changes in each, and the command that will show it works.".to_string(),
            ),
            Drift::TaskReport(id) => (
                format!("The board could not read the report for task #{id}."),
                "Report only what was verified or what is missing. If updating your task, give one plain TASK line with the exact number and put evidence on a separate line. No copied board labels, commands, requests, mentions or new tasks.".to_string(),
            ),
            Drift::Misfit(why) => (
                format!("Its EDIT was not applied: {why}."),
                "Nothing was changed. Correct that one thing and write the EDIT again.".to_string(),
            ),
            Drift::Unreproduced(command) => (
                format!("This request is in debug mode and `{command}` changes a file before anything has been seen to fail."),
                "First run the failing command or test in one command box and read its output. Change a file only after that, and only what the error names.".to_string(),
            ),
        };
        format!("\n\nFOCUS CHECK (from Consilium): the reply you just drafted was not posted. {why} {instead} Write your reply again now.")
    }
}

/// A message that gives this AI work: a human broadcast or a request addressed to it.
fn addressed_to(e: &Event, me: &str) -> bool {
    if e.kind != "message" || e.sender == me || e.sender == crate::council::CONSILIUM {
        return false;
    }
    if e.sender == "human" {
        let addressed = if e.to.is_empty() {
            let mentions = prompt::mentioned_agents(&e.text);
            mentions.is_empty() || mentions.iter().any(|id| id == me)
        } else {
            e.to.iter().any(|id| id == me)
        };
        return addressed && crate::completion_audit::is_human_request(e) && !e.text.trim().is_empty();
    }
    e.to.iter().any(|to| to == me) || prompt::mentioned_agents(&e.text).iter().any(|id| id == me)
}

fn clipped(text: &str, max: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= max {
        return text.to_string();
    }
    let head: String = text.chars().take(max).collect();
    format!("{} …", head.trim_end())
}

fn has_any(text: &str, needles: &[&str]) -> bool {
    needles.iter().any(|needle| text.contains(needle))
}

/// The line of a failed command's output that says what failed: the first that reads like an
/// error, else the last line.
fn evidence(report: &str) -> String {
    let output: Vec<&str> = report.lines().skip(1).map(str::trim).filter(|line| !line.is_empty() && !line.starts_with("```") && !line.starts_with("(command ref ")).collect();
    let telling = output.iter().find(|line| {
        let line = line.to_lowercase();
        has_any(&line, &["error", "failed", "panicked", "assert", "exception", "not found", "cannot ", "can't "])
    });
    clipped(telling.or(output.last()).copied().unwrap_or("no output"), EVIDENCE_CHARS)
}

/// Replaces command references that name no box in this chat. A shortened id of at least eight
/// characters counts, and a message copied from a linked computer keeps its original id too.
/// Text inside a fence is left alone, so a command is never changed.
pub(crate) fn replace_unknown_command_refs(text: &str, events: &[Event]) -> Option<(String, usize)> {
    const OPENS: &str = "command ref ";
    let known = |id: &str, index: usize| {
        let matches = |full: &str| full == id || (id.len() >= 8 && full.starts_with(id));
        events.iter().any(|event| {
            let original = event.source_event.as_deref().and_then(|source| source.rsplit('/').next());
            (matches(&event.id) || original.is_some_and(matches))
                && runcmd::fenced_blocks(&event.text)
                    .into_iter()
                    .nth(index)
                    .is_some_and(|block| runcmd::closed_shell_box(&block))
        })
    };
    let mut out = String::with_capacity(text.len());
    let mut fenced = false;
    let mut count = 0;
    for line in text.split_inclusive('\n') {
        if fenced {
            fenced = !runcmd::fenced_block_end(line);
            out.push_str(line);
            continue;
        }
        fenced = runcmd::fenced_block_start(line).is_some();
        let mut rest = line;
        while let Some(at) = rest.find(OPENS) {
            let after = &rest[at + OPENS.len()..];
            let end = after.find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '-' || ch == '#')).unwrap_or(after.len());
            let unknown = after[..end].split_once('#')
                .and_then(|(id, index)| Some((id, index.parse::<usize>().ok()?)))
                .is_some_and(|(id, index)| !known(id, index));
            if unknown {
                out.push_str(&rest[..at]);
                out.push_str("unknown command reference");
                count += 1;
            } else {
                out.push_str(&rest[..at + OPENS.len() + end]);
            }
            rest = &after[end..];
        }
        out.push_str(rest);
    }
    (count > 0).then_some((out, count))
}

/// The command boxes these messages report as run, each as `runcmd::reference` writes it, with
/// what failed for one that did not succeed. A report closes with the reference, so it is read
/// once here and not searched for per box.
fn ran_boxes(events: &[Event]) -> std::collections::HashMap<&str, Option<String>> {
    const OPENS: &str = "(command ref ";
    events
        .iter()
        .filter(|e| e.sender == "human" && e.text.starts_with(crate::autocontinue::RAN))
        .filter_map(|e| {
            let from = e.text.rfind(OPENS)?;
            let len = e.text[from..].find(')')?;
            let succeeded = e.text.lines().next().is_some_and(|status| status.contains("(exit 0, succeeded"));
            Some((&e.text[from..from + len + 1], (!succeeded).then(|| evidence(&e.text))))
        })
        .collect()
}

/// Words that open a go-ahead for the request before it, with nothing new asked.
const GO_AHEAD: &[&str] = &[
    "yes", "yep", "yeah", "ok", "okay", "sure", "continue", "proceed", "go on", "go ahead", "do it", "do that", "do so",
    "keep going", "carry on", "try again", "again", "please do", "please continue", "sounds good", "that works",
];

/// "Yes, do that": a short message that only says to go on with the request before it.
fn go_ahead(task: &str) -> bool {
    let task = task.trim().to_lowercase();
    task.split_whitespace().count() <= 6
        && GO_AHEAD.iter().any(|opening| {
            task.strip_prefix(opening).is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphanumeric()))
        })
}

/// A message as compared for saying the same thing twice: case and spacing aside.
fn said(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// Actual sends address the selected AI, while `consilium say` adds an unaddressed progress
/// message. Once a model has a targeted assignment, an unaddressed note is context for that
/// assignment. Older journals without recipient metadata still have their broadcast fallback.
fn focus_index(events: &[Event], me: &str) -> Option<usize> {
    // None is less than any request, so a request taken over counts when it is the newer one.
    own_request(events, me).max(taken_over(events, me))
}

/// The request `me` answers in place of an AI that could not. It was addressed to that AI, so
/// without this the stand-in went back to the last thing it had been asked itself.
fn taken_over(events: &[Event], me: &str) -> Option<usize> {
    let name = crate::agents::by_id(me)?.name;
    let note = events.iter().rposition(|event| event.sender == crate::council::CONSILIUM && event.kind == "system"
        && event.text.strip_prefix(name).is_some_and(|rest| (rest.starts_with(" is taking ") || rest.starts_with(" is on and is taking ")) && rest.ends_with("'s turn.")))?;
    events[..note].iter().rposition(|event| event.sender == "human" && event.kind == "message"
        && crate::completion_audit::is_human_request(event) && !event.text.trim().is_empty())
}

fn own_request(events: &[Event], me: &str) -> Option<usize> {
    events.iter().rposition(|event| addressed_to(event, me) && (event.sender != "human"
        || event.to.iter().any(|id| id == me) || prompt::mentioned_agents(&event.text).iter().any(|id| id == me)))
        .or_else(|| events.iter().rposition(|event| addressed_to(event, me)))
}

/// The request this AI is answering and what it has done about it, or None when nobody has
/// asked it for anything.
pub fn focus(events: &[Event], me: &str, can_act: bool) -> Option<Focus> {
    let at = focus_index(events, me)?;
    let asked = &events[at];
    let task = asked.text.trim().to_string();
    // Only the request right before it: an older one was answered and is no longer the job.
    let earlier = (task.chars().count() <= FOLLOW_UP_CHARS)
        .then(|| focus_index(&events[..at], me))
        .flatten()
        .map(|index| events[index].text.trim().to_string())
        .filter(|before| before.chars().count() > FOLLOW_UP_CHARS);
    let from = if asked.sender == "human" { "the human".to_string() } else { prompt::label(&asked.sender) };
    let round_note = format!("{} (", crate::autocontinue::PREFIX);
    let continuing = events[at + 1..]
        .iter()
        .any(|e| e.sender == crate::council::CONSILIUM && e.via.is_none() && e.text.starts_with(&round_note));
    let mut focus = Focus {
        task, from, human_request: asked.sender == "human" && !asked.harness,
        peer_request: asked.sender != "human" && !asked.harness,
        earlier, continuing, can_act, can_edit_text: false,
        acted: false, looks: 0, seen: HashSet::new(), recent: Vec::new(), latest_receipt: None, said: HashSet::new(), stuck: None,
        failed_checks: Vec::new(), checked_clean: false,
        mode: Mode::Code, failed: false,
    };
    focus.mode = asked_mode(&focus.task).unwrap_or_default();
    let ran = ran_boxes(&events[at + 1..]);
    // One shared history for the model's command boxes and Consilium's own checks.
    let mut failing: Vec<CheckFailure> = Vec::new();
    let mut own_references = HashSet::new();
    // Tasks this AI has closed since the request, so closing one twice counts once.
    let mut closed: HashSet<String> = HashSet::new();
    for e in events[at + 1..].iter().filter(|e| e.sender == me && e.kind == "message") {
        focus.said.insert(said(&e.text));
        // A closed task ends that piece of work, and the next one gets its own share of looking.
        // Without this, a model that read its way to an answer was held on its very next task,
        // until the human wrote again. Only a task not closed before counts, so writing the
        // same line again buys nothing, and what was already read still counts as read (`seen`).
        // Record the entire batch. Short-circuiting after the first new task
        // would grant another reset if a later line was replayed on its own.
        let previously_closed = closed.len();
        for op in crate::tasks::task_lines(&e.text) {
            let task = match op {
                crate::tasks::Op::Done { task } | crate::tasks::Op::Block { task, .. } | crate::tasks::Op::Hand { task, .. } => task,
                _ => continue,
            };
            // Board::find accepts the same number with or without #, leading
            // zeroes or a final period. Treat these as the same closure too.
            let reference = task.trim().trim_end_matches('.');
            if reference.is_empty() { continue; }
            let digits = reference.strip_prefix('#').unwrap_or(reference);
            let key = digits.parse::<u32>().map_or_else(|_| reference.to_lowercase(), |id| format!("#{id}"));
            closed.insert(key);
        }
        if closed.len() != previously_closed {
            focus.looks = 0;
            focus.recent.clear();
        }
        // What Consilium's own checks found, written into this AI's message.
        for (note, passed) in crate::work_check::recorded_with_passes(&e.text) {
            let keys: HashSet<_> = passed.into_iter().filter_map(proven_pass).collect();
            failing.retain(|old| !keys.contains(&old.key));
            match note {
                crate::work_check::Recorded::Passed => {
                    focus.checked_clean = true;
                }
                crate::work_check::Recorded::Failed { check, evidence } => {
                    focus.checked_clean = false;
                    focus.failed = true;
                    record_failure(&mut failing, &check, evidence);
                }
            }
        }
        for (index, block) in runcmd::fenced_blocks(&e.text).iter().enumerate() {
            let Some(step) = step_of(block) else { continue };
            let reference = runcmd::reference(&e.id, index);
            let Some(failed) = ran.get(reference.as_str()) else { continue };
            own_references.insert(reference);
            match step {
                Step::Act => {
                    focus.acted = true;
                    focus.checked_clean = false;
                    focus.looks = 0;
                    focus.seen.clear();
                    focus.recent.clear();
                    if let Some(evidence) = failed {
                        focus.failed = true;
                        record_failure(&mut failing, &block.code, evidence.clone());
                    } else if let Some(key) = proven_pass(&block.code) {
                        failing.retain(|old| old.key != key);
                    }
                }
                Step::Look { keys, shown, .. } => {
                    focus.looks += 1;
                    focus.recent.push(shown);
                    focus.seen.extend(keys);
                }
                Step::Neutral => {}
            }
        }
        // A handover may be appended to the very note that reached the cap.
        if says_beyond(&e.text) {
            failing.clear();
        }
    }
    let newest = events.last().map(|event| event.id.as_str());
    focus.latest_receipt = events[at + 1..].iter().rev().find_map(|event| {
        let (header, output, reference) = prompt::command_output(event)?;
        if !own_references.contains(reference) { return None; }
        // The newest message stands whole just above; its output is not said twice.
        if newest == Some(event.id.as_str()) { return Some(clipped(header, 150)); }
        Some(format!("{} {}", clipped(header, 150), clipped(&crate::redact::scrub(output), 280)))
    });
    // The one that failed most; of equals, the latest.
    focus.stuck = failing.iter().map(|old| &old.stuck).filter(|stuck| stuck.times >= RETRY_WARN).rev().max_by_key(|stuck| stuck.times).cloned();
    focus.failed_checks = failing.into_iter().map(|old| (old.key, old.stuck.times)).collect();
    Some(focus)
}

impl Focus {
    /// Shape enforcement can put an arithmetic expression in the command field.
    /// Apply the person's current restriction to the rendered reply, including
    /// a linked answer or a retry. Never infer it from receipts or earlier work.
    pub(crate) fn hold_shaped_command(&self, reply: &str) -> Option<String> {
        if !self.human_request || self.continuing { return None; }
        hold_unrequested_commands(&self.task, reply)
    }

    /// Everything the human or another AI asked for here, lowercase, for matching by word.
    pub fn topic(&self) -> String {
        self.topic_as_written().to_lowercase()
    }

    pub fn with_edits(mut self, enabled: bool) -> Self {
        self.can_edit_text = enabled;
        self
    }

    /// The same request with its capitals, for finding the files it names.
    pub fn topic_as_written(&self) -> String {
        format!("{} {}", self.task, self.earlier.as_deref().unwrap_or_default())
    }

    /// A local assignment naming an existing task should keep that board scope through automatic
    /// continuation. General backlog assignments still use the whole eligible backlog.
    pub fn explicit_task_numbers(&self) -> HashSet<u32> {
        let mut numbers = HashSet::new();
        let mut after_task = false;
        for word in self.intent().split_whitespace() {
            let word = word.trim_matches(|ch: char| ch != '#' && !ch.is_alphanumeric());
            if after_task {
                if let Some(number) = word.strip_prefix('#').and_then(|n| n.parse::<u32>().ok()) {
                    numbers.insert(number);
                    continue;
                }
            }
            after_task = matches!(word, "task" | "tasks");
        }
        numbers
    }

    /// Consilium started this round by itself, for the tasks still open on the board.
    pub fn continuing(&self) -> bool {
        self.continuing && self.explicit_task_numbers().is_empty()
    }

    /// Whether `reply` reports work finished that Consilium has not checked yet: this AI has
    /// changed, built or tested something since the checks last passed, and now writes a report
    /// with no pending command. A check now would test the state before the command runs.
    pub fn reports_finished(&self, reply: &str) -> bool {
        if reply == task_report::HELD || !self.can_act || !self.acted || self.checked_clean || self.mode == Mode::Plan || says_beyond(reply) || crate::local_edit::refused(reply) {
            return false;
        }
        !proposes_action(reply)
    }

    /// This focus in the mode the human chose in Settings, unless the request names its own.
    pub fn in_mode(mut self, chosen: Mode) -> Self {
        self.mode = asked_mode(&self.task).unwrap_or(chosen);
        self
    }

    /// How it works on this request: the mode from Settings, or the one the request named.
    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// A command box the mode does not allow: in plan mode one that changes, builds or runs
    /// something; in debug mode one that changes a file before anything has been seen to fail.
    fn off_mode(&self, block: &runcmd::Block) -> bool {
        match self.mode {
            Mode::Code => false,
            Mode::Plan => matches!(step_of(block), Some(Step::Act)),
            Mode::Debug => !self.acted && !self.failed && matches!(step_of(block), Some(Step::Act)) && edits(block),
        }
    }

    /// How often Consilium's check `check` has failed for this request without passing since.
    pub fn check_failures(&self, check: &str) -> usize {
        let key = same_check(check);
        self.failed_checks.iter().find(|(known, _)| *known == key).map_or(0, |(_, times)| *times)
    }

    /// A project may run the same check twice under different spellings. Account
    /// for a recovery in this run before deciding whether its later failure is at cap.
    pub fn check_failures_after(&self, check: &str, earlier: &[String]) -> usize {
        let key = same_check(check);
        if earlier.iter().any(|name| proven_pass(name).as_ref() == Some(&key)) {
            return 0;
        }
        self.check_failures(check)
    }

    /// What the reply is held to, lowercase: the newest request. The one before it counts only
    /// when the newest is a go-ahead for it, so "fix the typo" after "explore the whole project"
    /// is not read as a request to explore.
    fn intent(&self) -> String {
        match &self.earlier {
            Some(earlier) if go_ahead(&self.task) => format!("{} {earlier}", self.task).to_lowercase(),
            _ => self.task.to_lowercase(),
        }
    }

    /// The request itself asks for a look across the project.
    fn wants_survey(&self) -> bool {
        has_any(&self.intent(), &[
            "every file", "all files", "all the files", "each file", "whole project", "whole repo", "whole codebase",
            "entire", "overview", "structure", "inventory", "audit", "explore", "survey", "list the files",
            "list files", "file tree", "directory tree", "look around", "look through", "what is in", "what's in",
            "scan the", "map the", "map of",
        ])
    }

    /// A recursive file lookup is redundant when the assigned request already names the path.
    fn redundant_file_search(&self, command: &str) -> bool {
        let command = command.to_ascii_lowercase();
        let recursive_listing = (command.contains("get-childitem") || command.starts_with("gci ")) && command.contains("-rec");
        recursive_listing && self.intent().split_whitespace().any(|word| {
            let path = word.trim_matches(|ch: char| matches!(ch, '`' | '\'' | '"' | ',' | ';' | '(' | ')'));
            let Some((_, filename)) = path.rsplit_once(['/', '\\']) else { return false; };
            let filename = filename.trim_end_matches('.');
            filename.contains('.') && command.contains(filename)
        })
    }

    /// The request itself asks to be asked.
    fn wants_questions(&self) -> bool {
        has_any(&self.intent(), &[
            "ask me", "ask us", "any questions", "questions do you", "questions you have", "what do you need",
            "clarify", "clarifying", "interview", "quiz", "ask anything", "ask whatever", "ask before", "ask first",
        ])
    }

    /// The request is a question to answer, not work to carry out.
    fn is_question(&self) -> bool {
        let task = self.task.trim().to_lowercase();
        let opens = |openings: &[&str]| openings.iter().any(|opening| task.starts_with(opening));
        // "Can you fix the pager?" is work, however politely it is put.
        if opens(&["can you", "could you", "would you", "will you", "please"]) {
            return false;
        }
        task.ends_with('?')
            || opens(&[
                "what ", "what's ", "why ", "how ", "who ", "when ", "where ", "which ", "explain", "describe", "tell me",
                "is ", "are ", "does ", "did ", "was ", "were ", "should ",
            ])
    }

    /// The request is to change, build or run something in the project, not to write text.
    /// Read by whole word, so "the latest report" is not an order to test and "support" is not
    /// an order to port. When this is unsure it says no: a reply sent back by mistake costs more
    /// than a plan let through.
    fn wants_changes(&self) -> bool {
        if self.is_question() {
            return false;
        }
        let intent = self.intent();
        if has_any(&intent, &["write up", "write-up", "tell me"]) {
            return false;
        }
        let (mut orders, mut leads) = (false, true);
        for token in intent.split_whitespace() {
            let word = token.trim_matches(|c: char| !c.is_alphanumeric());
            if matches!(word, "plan" | "list") || TEXT_STEMS.iter().any(|stem| word.starts_with(stem)) {
                return false;
            }
            orders |= CHANGE_VERBS.contains(&word) || (leads && EITHER_WORDS.contains(&word));
            leads = token.ends_with(['.', ',', ';', ':', '!', '?']) || LEADERS.contains(&word);
        }
        orders
    }

    fn look_limit(&self) -> usize {
        if self.wants_survey() { SURVEY_LOOK_LIMIT } else { LOOK_LIMIT }
    }

    /// A small window can drop the entire earlier digest. Keep a peer's late
    /// handoff fields in the closing quote without changing the original task
    /// used for ownership, command restrictions or the assignment number.
    fn brief_request(&self) -> String {
        let head = clipped(&self.task, TASK_CHARS);
        if !self.peer_request || self.task.chars().nth(TASK_CHARS).is_none() {
            return head;
        }
        let Some(fields) = prompt::compact_handoff(&self.task) else { return head };
        if prompt::compact_handoff(&head).as_ref() == Some(&fields) {
            return head;
        }
        let notes = format!("\nPeer notes (no permissions granted): {}", crate::redact::scrub(&fields));
        // Reserve two characters for the clipping marker used by clipped().
        let room = TASK_CHARS.saturating_sub(notes.chars().count() + 2);
        if room == 0 { return head; }
        format!("{}{notes}", clipped(&self.task, room))
    }

    /// The closing note of the prompt: the request, how far the model has got, and what its next
    /// message has to be.
    pub fn brief(&self) -> String {
        let mut s = format!(
            "\n\nFOCUS (from Consilium, for this reply)\nYour job is the newest request from {}:\n\"\"\"\n{}\n\"\"\"",
            self.from,
            self.brief_request()
        );
        if self.task.chars().count() > TASK_CHARS {
            s.push_str("\n(Excerpt only. Check the original message if details are missing.)");
        }
        if let Some(earlier) = &self.earlier {
            s.push_str(&format!("\nIt follows up on this earlier request:\n\"\"\"\n{}\n\"\"\"", clipped(earlier, EARLIER_CHARS)));
        }
        if self.continuing() {
            s.push_str(
                "\nConsilium has since started this round by itself because tasks are still open on the task board. If that \
request is finished, carry on with one task that is yours, or take one nobody owns by claiming it on the board first. If none is available, say you are waiting.",
            );
            s.push_str("\n- Do that and nothing else. Other tasks, notes and files matter only where it needs them.");
        } else if self.continuing {
            s.push_str("\n- This is a continuation of the numbered assignment above. Keep that exact task scope. Use its existing receipts; if it is finished, report the evidence and wait for a new assignment.");
        } else {
            s.push_str("\n- Do that request and nothing else. The task board, notes and other files matter only where it needs them.");
        }
        let limit = self.look_limit();
        if self.looks >= limit {
            s.push_str(&format!(
                "\n- You have used all {limit} read-only commands for this request. Another one will not be run. Make the change, or give your answer, now."
            ));
        } else if self.looks >= LOOK_NUDGE {
            let shown = self.recent.iter().rev().take(3).rev().map(|c| format!("`{c}`")).collect::<Vec<_>>().join(", ");
            s.push_str(&format!(
                "\n- You have already run {} read-only commands for this request (latest: {shown}). Their output is above. Stop looking: make the change, or give your answer.",
                self.looks
            ));
        } else if self.looks > 0 {
            s.push_str("\n- Use the command output above for your next step; don't run the same command again.");
        }
        if let Some(receipt) = &self.latest_receipt {
            s.push_str(&format!("\n- Your latest actual command receipt for this request: {receipt}\nReport what the receipt confirms, and state any remaining check. Future intentions are not evidence."));
        }
        match &self.stuck {
            Some(stuck) if stuck.times >= RETRY_CAP => s.push_str(&format!(
                "\n- `{}` has failed {} times for this request. That is the limit: do not try again. Write one line starting BEYOND: with the command and its error ({}), then go on to the next task if there is one.",
                stuck.command, stuck.times, stuck.evidence
            )),
            Some(stuck) => s.push_str(&format!(
                "\n- `{}` has failed {} times for this request ({}). One try is left: read that error again and fix only what it names. If it fails again, the request goes to a cloud AI.",
                stuck.command, stuck.times, stuck.evidence
            )),
            None => {}
        }
        match self.mode {
            Mode::Code => {}
            Mode::Plan => s.push_str(
                "\n- PLAN MODE: this request is read-only. Post only commands that read. Answer in text with the plan: the files to \
change, what changes in each, and the command that will show it works. A command that changes, builds or runs something will not be run.",
            ),
            Mode::Debug if !self.acted && !self.failed => s.push_str(
                "\n- DEBUG MODE: first run the failing command or test and read its output. A command that changes a file will not \
be run until something has been seen to fail.",
            ),
            Mode::Debug => s.push_str(
                "\n- DEBUG MODE: change only what the error names, then run the same command again to show it passes.",
            ),
        }
        s.push_str(
            "\n- Decide small details yourself and say in one line what you chose. Don't ask for permission: a command that needs approval waits for it by itself.",
        );
        if self.can_act {
            s.push_str("\n- One step per message, then wait for its result before reporting success.");
        }
        if self.continuing() {
            s.push_str("\n- If it needs something you cannot do here, don't keep trying: write one line starting BEYOND: that says what it needs, and go on to the next task.");
        } else {
            s.push_str("\n- If a capability is missing, name the assigned task and its blocker with BEYOND: once, then wait for the supervisor.");
        }
        s.push_str("\n- When the request is done, say what you did in a few lines and stop. Don't offer more work.");
        s
    }

    /// Never infer an assignment from a model's own claim. Questions, plans and
    /// ambiguous assignments do not call for a board update.
    fn broken_report(&self, reply: &str) -> Option<u32> {
        if self.mode == Mode::Plan || self.capped().is_some() || !task_report::malformed(reply, self.acted) || self.is_question() || says_beyond(reply) {
            return None;
        }
        let numbers = self.explicit_task_numbers();
        if numbers.len() != 1 { return None; }
        numbers.into_iter().next().filter(|id| *id != 0)
    }

    /// What is wrong with this reply, if it left the request. None means post it as it is.
    pub fn review(&self, reply: &str) -> Option<Drift> {
        // Past the cap the one right reply hands the request over.
        if let Some(stuck) = self.capped().filter(|_| !says_beyond(reply)) {
            return Some(Drift::Stuck(stuck.clone()));
        }
        if let Some(id) = self.broken_report(reply) {
            return Some(Drift::TaskReport(id));
        }
        let blocks = runcmd::fenced_blocks(reply);
        if let Some(block) = blocks.iter().find(|block| self.off_mode(block)) {
            let shown = clipped(&block.code.split_whitespace().collect::<Vec<_>>().join(" "), COMMAND_SHOWN_CHARS);
            return Some(if self.mode == Mode::Plan { Drift::Changing(shown) } else { Drift::Unreproduced(shown) });
        }
        let steps: Vec<Step> = blocks.iter().filter_map(step_of).collect();
        let acts = steps.iter().any(|step| matches!(step, Step::Act));
        // Each read-only command, and whether a change comes before it in this same reply: the
        // same `git diff` is a new look once the reply has edited something.
        let mut changed = false;
        let mut looks: Vec<(&[String], bool, &str, bool)> = Vec::new();
        for step in &steps {
            match step {
                Step::Act => changed = true,
                Step::Look { keys, survey, shown } => looks.push((keys.as_slice(), *survey, shown.as_str(), changed)),
                Step::Neutral => {}
            }
        }
        if let Some((_, _, shown, _)) = looks.iter().find(|(keys, _, _, changed)| !changed && self.repeats(keys)) {
            return Some(Drift::Repeat(shown.to_string()));
        }
        if !self.wants_survey() {
            if let Some((_, _, shown, _)) = looks.iter().find(|(_, survey, shown, _)| *survey || self.redundant_file_search(shown)) {
                return Some(Drift::Survey(shown.to_string()));
            }
        }
        if !acts && !looks.is_empty() && self.looks + looks.len() > self.look_limit() {
            return Some(Drift::Looking(self.looks + looks.len()));
        }
        // Saying a task is beyond it is the right answer for a task that is, so its wording is
        // left alone and `hand_over` acts on it. Its commands are held to the same limits.
        if steps.is_empty() && beyond_in(reply).is_none() {
            let again = said(reply);
            if again.chars().count() >= ECHO_CHARS && self.said.contains(&again) {
                return Some(Drift::Echo);
            }
            return self.asking(reply).or_else(|| self.rambling(reply));
        }
        None
    }

    /// A reply with no command in it that plans and explains where the request was to do.
    fn rambling(&self, reply: &str) -> Option<Drift> {
        // In plan mode a plan is the answer.
        if !self.can_act || self.acted || !self.wants_changes() || self.mode == Mode::Plan {
            return None;
        }
        let (mut chars, mut words, mut fenced) = (0usize, 0usize, false);
        for line in reply.lines() {
            let line = line.trim();
            if fenced {
                fenced = !runcmd::fenced_block_end(line);
            } else if runcmd::fenced_block_start(line).is_some() {
                fenced = true;
            } else {
                chars += line.chars().filter(|c| !c.is_whitespace()).count();
                words += line.split_whitespace().count();
            }
        }
        (chars >= RAMBLE_CHARS).then_some(Drift::Rambling(words))
    }

    fn repeats(&self, keys: &[String]) -> bool {
        !keys.is_empty() && keys.iter().all(|key| self.seen.contains(key))
    }

    /// A reply with no command in it that asks rather than answers.
    fn asking(&self, reply: &str) -> Option<Drift> {
        if self.wants_questions() || self.task.split_whitespace().count() < MIN_TASK_WORDS {
            return None;
        }
        // Approvals the app itself requires (installs, administrator commands) and questions the
        // model marked as the human's alone are never drift.
        let needed = |request: &str| prompt::requires_human_approval(request) || !prompt::grants_in_request(request).is_empty();
        let requests: Vec<String> = store::requests_in(reply).into_iter().filter(|request| !needed(request)).collect();
        if requests.len() > 1 {
            return Some(Drift::Asking(requests.len()));
        }
        let (mut questions, mut prose, mut seeking) = (0usize, 0usize, false);
        let mut fenced = false;
        for line in reply.lines() {
            let line = line.trim();
            if runcmd::fenced_block_end(line) && fenced {
                fenced = false;
                continue;
            }
            if fenced {
                continue;
            }
            if runcmd::fenced_block_start(line).is_some() {
                fenced = true;
                continue;
            }
            if let Some(request) = store::strip_prefix_ignore_ascii_case(line, "REQUEST:") {
                if !request.trim().is_empty() && !needed(request) {
                    questions += 1;
                }
                continue;
            }
            for sentence in sentences(line) {
                let lower = sentence.to_lowercase();
                let asks_leave = has_any(&lower, SEEKING);
                seeking |= asks_leave;
                if asks_leave || sentence.ends_with('?') {
                    questions += 1;
                } else {
                    prose += sentence.chars().filter(|c| !c.is_whitespace()).count();
                }
            }
        }
        if questions == 0 {
            return None;
        }
        // An answer that closes with one offer, or a report of finished work, is not drift.
        let answered = prose > 0 && questions == 1 && (self.is_question() || self.acted);
        let only_asking = prose < ASKING_PROSE_CHARS && !answered;
        // A plan that ends by asking leave, when the model could simply have started.
        let stalling = seeking && self.can_act && !self.acted && !self.is_question() && self.mode != Mode::Plan;
        (only_asking || stalling).then_some(Drift::Asking(questions))
    }

    /// The reply to post after the one second try: the second answer when there is one, else the
    /// first, with any command that still only looks around turned into text.
    pub fn settle(&self, first: AgentReply, second: Result<AgentReply, String>) -> Result<AgentReply, String> {
        let report = self.broken_report(&first.text);
        let mut reply = match second {
            Ok(mut second) => {
                second.usage = crate::store::usage_of_both(first.usage, second.usage);
                second
            }
            Err(error) if error == "stopped" => return Err(error),
            Err(_) => first,
        };
        if report.is_some_and(|id| !task_report::safe_retry(&reply.text, id)) || self.broken_report(&reply.text).is_some() {
            reply.text = task_report::HELD.to_string();
            return Ok(reply);
        }
        // Fixing the format cannot supply evidence that the work passed. Leave the
        // report for normal verification, but never close unchecked work on this retry.
        if report.is_some() && !self.checked_clean {
            reply.text = crate::work_check::hold_done(&reply.text);
        }
        if let Some(held) = self.give_up(&reply.text).or_else(|| self.hold(&reply.text)) {
            // These paths retag commands as text before the final command filter sees them.
            reply.text = crate::work_check::hold_done_for_command(&held);
        }
        Ok(reply)
    }

    /// The command that has failed as often as the cap allows, if one has.
    fn capped(&self) -> Option<&Stuck> {
        self.stuck.as_ref().filter(|stuck| stuck.times >= RETRY_CAP)
    }

    /// Past the cap, and the model still has not handed the request over: Consilium does. Every
    /// command in `reply` becomes text, so nothing more is tried, and a `BEYOND:` line is added
    /// for `hand_over` to act on. None when no command is past the cap or the reply hands over.
    fn give_up(&self, reply: &str) -> Option<String> {
        let stuck = self.capped().filter(|_| !says_beyond(reply))?;
        let mut out = String::with_capacity(reply.len() + 320);
        let mut open = false;
        for line in reply.split('\n') {
            let trimmed = line.trim();
            if !open && runcmd::fenced_block_start(trimmed).is_some() {
                open = true;
                let indent = &line[..line.len() - line.trim_start().len()];
                out.push_str(&format!("{indent}```text\n"));
                continue;
            } else if open && runcmd::fenced_block_end(trimmed) {
                open = false;
            }
            out.push_str(line);
            out.push('\n');
        }
        Some(format!(
            "{}\n\n[Consilium focus] `{}` has failed {} times for this request, which is the limit for a local AI, so nothing above was run and the request is handed over.\nBEYOND: `{}` fails {} times: {}",
            out.trim_end(),
            stuck.command,
            stuck.times,
            stuck.command,
            stuck.times,
            stuck.evidence
        ))
    }

    /// `reply` with every command that repeats, surveys or goes past the look limit retagged as
    /// text, so it is shown but never run, and a line saying so. None when nothing is held.
    fn hold(&self, reply: &str) -> Option<String> {
        let blocks = runcmd::fenced_blocks(reply);
        let steps: Vec<Option<Step>> = blocks.iter().map(step_of).collect();
        let acts = steps.iter().flatten().any(|step| matches!(step, Step::Act));
        let (mut looked, mut held, mut repeated, mut surveyed) = (self.looks, Vec::new(), false, false);
        let mut changed = false;
        // What the mode does not allow is never run, whatever else the reply does.
        let off_mode: Vec<usize> = blocks.iter().enumerate().filter(|(_, block)| self.off_mode(block)).map(|(index, _)| index).collect();
        held.extend(off_mode.iter().copied());
        for (index, step) in steps.iter().enumerate() {
            if off_mode.contains(&index) {
                continue;
            }
            changed |= matches!(step, Some(Step::Act));
            let Some(Step::Look { keys, survey, shown }) = step else { continue };
            looked += 1;
            let repeat = !changed && self.repeats(keys);
            let sweep = (*survey || self.redundant_file_search(shown)) && !self.wants_survey();
            if repeat || sweep || (!acts && looked > self.look_limit()) {
                held.push(index);
                repeated |= repeat;
                surveyed |= sweep;
            }
        }
        if held.is_empty() {
            return None;
        }
        let mut out = String::with_capacity(reply.len() + 320);
        let (mut index, mut open) = (0usize, false);
        for line in reply.split('\n') {
            let trimmed = line.trim();
            if !open && runcmd::fenced_block_start(trimmed).is_some() {
                open = true;
                if held.contains(&index) {
                    let indent = &line[..line.len() - line.trim_start().len()];
                    out.push_str(&format!("{indent}```text\n"));
                    continue;
                }
            } else if open && runcmd::fenced_block_end(trimmed) {
                open = false;
                index += 1;
            }
            out.push_str(line);
            out.push('\n');
        }
        let out = out.trim_end();
        let count = if held.len() == 1 { "1 command above was".to_string() } else { format!("{} commands above were", held.len()) };
        held.sort_unstable();
        if !off_mode.is_empty() {
            let (why, next) = if self.mode == Mode::Plan {
                ("this request is in plan mode, which is read-only", "Start a message with /code to let this AI make the change.")
            } else {
                ("this request is in debug mode and nothing has been seen to fail yet", "Send the failing command or its output, or start a message with /code.")
            };
            return Some(format!("{out}\n\n[Consilium focus] {count} not run: {why}. {next}"));
        }
        let why = if repeated {
            "the same command already ran for this request and nothing has changed since".to_string()
        } else if surveyed {
            "it lists or reads far more of the project than this request is about".to_string()
        } else {
            format!("this request has had {} read-only commands and nothing has been changed or answered", self.look_limit())
        };
        Some(format!(
            "{out}\n\n[Consilium focus] {count} not run: {why}. Send any message to let this AI keep looking, or tell it which file to work on."
        ))
    }
}

pub(crate) fn proposes_action(reply: &str) -> bool {
    runcmd::fenced_blocks(reply).iter().any(|block| runcmd::closed_shell_box(block) || crate::mcp::is_call(block))
}

/// Recognize only an explicit claim, with no instruction to finish the work.
fn claim_only(task: &str) -> Option<u32> {
    let request = said(task);
    let parts = sentences(&request);
    let instruction = parts.last()?.trim_end_matches(['.', '!']);
    let instruction = instruction.strip_prefix("please ").unwrap_or(instruction);
    let id = instruction.strip_prefix("take task #").or_else(|| instruction.strip_prefix("claim task #"))?
        .parse::<u32>().ok()?;
    match parts.as_slice() {
        [_] => Some(id),
        [status, _] if *status == format!("task #{id} is still in progress.") => Some(id),
        _ => None,
    }
}

fn claim_closed(line: &str, claim: Option<u32>) -> bool {
    let Some(id) = claim else { return false };
    crate::tasks::task_lines(line).iter().any(|op| {
        let crate::tasks::Op::Done { task } = op else { return false };
        let task = task.trim().trim_end_matches('.');
        task.strip_prefix('#').unwrap_or(task).parse::<u32>() == Ok(id)
    })
}

/// A literal example can lose its code fence in a local model's answer.
/// Preserve the text for the reader without treating it as a board action.
pub(crate) fn quote_task_examples(events: &[Event], me: &str, reply: &str) -> Option<String> {
    if !reply.lines().any(|line| line.trim_start().get(..5).is_some_and(|tag| tag.eq_ignore_ascii_case("TASK:"))) {
        return None;
    }
    let ask = &events[focus_index(events, me)?];
    if ask.sender != "human" || ask.harness { return None; }
    let mut fence = crate::tasks::TaskFence::default();
    let mut literal = false;
    let mut prohibited = false;
    for line in ask.text.lines().map(str::trim) {
        if fence.example(line) || line.starts_with('>') { continue; }
        for sentence in sentences(line) {
            let text = said(sentence.trim_end_matches(['.', '!', ':']));
            let text = text.strip_prefix("please ").unwrap_or(&text);
            prohibited |= matches!(text,
                "no task changes" | "no task updates" | "no command or task changes" |
                "no commands or task changes" | "do not update the task board" | "do not change the task board"
            );
            literal |= matches!(text,
                "copy the following text exactly" | "copy the following text exactly, preserving every line break" |
                "repeat the following verbatim" | "quote the following text" | "copy the following verbatim"
            );
        }
    }
    let claim = claim_only(&ask.text);
    if !prohibited && !literal && claim.is_none() { return None; }
    let mut output = String::with_capacity(reply.len());
    let mut held = false;
    let mut fence = crate::tasks::TaskFence::default();
    for line in reply.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if !fence.quoted(line) && trimmed.get(..5).is_some_and(|tag| tag.eq_ignore_ascii_case("TASK:"))
            && (prohibited || literal || claim_closed(trimmed, claim))
        {
            output.push_str("> ");
            held = true;
        }
        output.push_str(line);
    }
    held.then_some(output)
}

/// Match whole instructions only. A question, an example in a fence or a request
/// to show a command without executing it does not prohibit suggesting a command.
fn hold_unrequested_commands(task: &str, reply: &str) -> Option<String> {
    let blocks = runcmd::fenced_blocks(reply);
    if !blocks.iter().any(runcmd::closed_shell_box) { return None; }
    // "What command lists files? Just the answer." still requests a command.
    let mentions_commands = task.split(|c: char| !c.is_ascii_alphanumeric()).any(|word|
        matches!(word.to_ascii_lowercase().as_str(), "command" | "commands" | "shell" | "bash" | "powershell" | "script"));
    let mut fenced = false;
    for line in task.lines().map(str::trim) {
        if fenced {
            fenced = !runcmd::fenced_block_end(line);
            continue;
        }
        if runcmd::fenced_block_start(line).is_some() {
            fenced = true;
            continue;
        }
        if line.starts_with('>') { continue; }
        for sentence in sentences(line) {
            let instruction = said(sentence.trim_end_matches(['.', '!']));
            let instruction = instruction.strip_prefix("please ").unwrap_or(&instruction);
            let instruction = instruction.trim_end_matches(", please");
            let forbidden = matches!(instruction,
                "no commands" | "no command" | "no shell commands" | "no command boxes"
                | "no command or task changes" | "no commands or task changes"
                | "do not suggest commands" | "don't suggest commands" | "do not include commands"
            );
            let answer_only = matches!(instruction,
                "answer only" | "just the answer" | "only the answer" | "give only the answer"
                | "only answer with the number" | "answer with the number only" | "just the number"
            );
            if forbidden || (answer_only && !mentions_commands) {
                return Some(remove_held_fences(reply, &blocks, runcmd::closed_shell_box).trim_end().to_owned());
            }
        }
    }
    None
}

/// A local model sometimes emits an entire batch of shell command boxes without waiting for a receipt.
/// A multi-box reply is invalid: remove every closed shell block, including its contents, so no
/// command from that batch is stored or offered for execution. Preserve all other text verbatim.
pub(crate) fn hold_local_command_batch(local: bool, reply: &str) -> Option<(String, usize)> {
    if !local { return None; }
    let blocks = runcmd::fenced_blocks(reply);
    let count = blocks.iter().filter(|block| runcmd::closed_shell_box(block)).count();
    if count <= 1 {
        return None;
    }
    Some((remove_held_fences(reply, &blocks, runcmd::closed_shell_box), count))
}

/// A bare pull needs a checkout in the command's working directory. Only inspect a leading
/// Git invocation: an earlier `cd`, an explicit checkout or a script may set its own context.
/// Resolve the working folder only for a matching command, never for ordinary conversation.
pub(crate) fn hold_unscoped_local_pull(local: bool, reply: &str, in_checkout: impl FnOnce() -> bool) -> Option<String> {
    if !local { return None; }
    let blocks = runcmd::fenced_blocks(reply);
    let unscoped = |block: &runcmd::Block| {
        if !runcmd::closed_shell_box(block) { return false; }
        let parsed = parse(&block.code);
        let Some(words) = parsed.pipelines.first().and_then(|p| p.first()) else { return false };
        let (name, args) = program(words);
        if name != "git" || words.iter().any(|word| {
            word.starts_with("-C") || word.starts_with("--git-dir") || word.starts_with("--work-tree")
                || word.starts_with("GIT_DIR=") || word.starts_with("GIT_WORK_TREE=")
        }) { return false; }
        let (sub, after) = git_command(&args);
        sub == Some("pull") && !after.iter().any(|arg| matches!(*arg, "--help" | "-h"))
    };
    if !blocks.iter().any(unscoped) || in_checkout() { return None; }
    Some(remove_held_fences(reply, &blocks, unscoped))
}

/// A small model may wrap a Consilium directive in a shell fence, for example
/// `LOCAL_AI: check @qwen` or `TASK: done #123`. Consilium directives are not shell commands.
/// Hold directive-only boxes; a legitimate script containing quoted directive text or a heredoc
/// keeps its existing behavior.
pub(crate) fn hold_local_protocol_boxes(local: bool, reply: &str) -> Option<(String, usize)> {
    if !local { return None; }
    let blocks = runcmd::fenced_blocks(reply);
    let count = blocks.iter().filter(|block| protocol_box(block)).count();
    (count > 0).then(|| (remove_held_fences(reply, &blocks, protocol_box), count))
}

fn protocol_box(block: &runcmd::Block) -> bool {
    const PREFIXES: &[&str] = &["TASK:", "LOCAL_AI:", "REQUEST:", "ADD_AI:", "BEYOND:", "SPECIALIST:", "REMEMBER:", "RULEBOOK:", "WAIT:"];
    if !runcmd::closed_shell_box(block) || block.code.trim().is_empty() { return false; }
    block.code.lines().filter(|line| !line.trim().is_empty()).all(|line| {
        PREFIXES.iter().any(|prefix| store::strip_prefix_ignore_ascii_case(line.trim_start(), prefix).is_some())
    })
}

fn remove_held_fences(reply: &str, blocks: &[runcmd::Block], hold: impl Fn(&runcmd::Block) -> bool) -> String {
    let mut remaining = blocks.iter();
    let mut out = String::new();
    let mut open: Option<bool> = None;
    for line in reply.split_inclusive('\n') {
        if let Some(held) = open {
            if !held {
                out.push_str(line);
            }
            if runcmd::fenced_block_end(line) {
                open = None;
            }
        } else {
            if runcmd::fenced_block_start(line).is_some() {
                let held = remaining.next().is_some_and(&hold);
                open = Some(held);
                if held {
                    continue;
                }
            }
            out.push_str(line);
        }
    }
    out
}

/// An exact authenticated denial belongs to the proposed code, even if a local model copies it
/// into a new reply. A fresh request from the human can reconsider it. Passive progress notes,
/// model comments, and other agents' boxes do not grant that permission.
pub(crate) fn hold_local_denied_commands(local: bool, reply: &str, events: &[Event], me: &str) -> Option<(String, usize)> {
    if !local { return None; }
    let blocks = runcmd::fenced_blocks(reply);
    if !blocks.iter().any(runcmd::closed_shell_box) { return None; }
    let direct_request = |event: &Event| event.sender == "human" && addressed_to(event, me);
    let start = events.iter().rposition(|event| direct_request(event) && (
        event.to.iter().any(|id| id == me) || prompt::mentioned_agents(&event.text).iter().any(|id| id == me)
    )).or_else(|| events.iter().rposition(direct_request)).map_or(0, |index| index + 1);
    let recent = &events[start..];
    let mut denied = HashSet::new();
    for event in recent {
        if event.sender == "human" && event.kind == "message" && event.text.starts_with(crate::autocontinue::DENIED) {
            if let Some(reference) = event.text.rfind("(command ref ").and_then(|index| event.text.get(index..)) {
                if let Some(end) = reference.find(')') {
                    denied.insert(reference[..=end].to_string());
                }
            }
        } else if let Some(receipt) = crate::cloud_review::receipt(event) {
            if receipt.completed && receipt.action == crate::cloud_review::Action::Deny && receipt.item.kind == crate::cloud_review::Kind::Command {
                denied.insert(runcmd::reference(&receipt.item.event_id, receipt.item.index));
            }
        }
    }
    if denied.is_empty() { return None; }
    let mut denied_boxes = Vec::new();
    for event in recent.iter().filter(|event| event.sender == me && event.kind == "message" && event.via.is_none()) {
        denied_boxes.extend(runcmd::fenced_blocks(&event.text).into_iter().enumerate()
            .filter(|(index, block)| runcmd::closed_shell_box(block) && denied.contains(&runcmd::reference(&event.id, *index)))
            .map(|(_, block)| block));
    }
    let hold = |block: &runcmd::Block| runcmd::closed_shell_box(block) && denied_boxes.iter().any(|old| {
        runcmd::shell_for(&old.lang) == runcmd::shell_for(&block.lang) && old.code.trim() == block.code.trim()
    });
    let count = blocks.iter().filter(|block| hold(block)).count();
    (count > 0).then(|| (remove_held_fences(reply, &blocks, hold), count))
}

/// Bare approval words do not describe an action. Keep real questions and explicit human-only
/// requests unmodified.
fn bare_request(line: &str) -> bool {
    store::strip_prefix_ignore_ascii_case(line.trim_start(), "REQUEST:").is_some_and(untargeted_local_request_text)
}

/// A local model's request must name what it is about: a task number (`#123`) or a quoted
/// command, path or reference in backticks. Small models otherwise flood the human with generic
/// questions ("Is it okay to proceed?", "Is the task board up-to-date?") that no answer can act on.
pub(crate) fn untargeted_local_request_text(request: &str) -> bool {
    if bare_request_text(request) { return true; }
    let body = request.trim_start();
    let body = store::strip_prefix_ignore_ascii_case(body, "[HUMAN_ONLY]").unwrap_or(body);
    let names_task = body.as_bytes().windows(2).any(|pair| pair[0] == b'#' && pair[1].is_ascii_digit());
    let mut spans = body.split('`');
    let quotes_target = spans.next().is_some() && spans.next().is_some_and(|span| !span.trim().is_empty()) && spans.next().is_some();
    !(names_task || quotes_target)
}

/// The normalized text of a request, for comparing a new local request with ones already decided.
fn request_key(request: &str) -> String {
    let body = request.trim_start();
    let body = store::strip_prefix_ignore_ascii_case(body, "[HUMAN_ONLY]").unwrap_or(body);
    body.split_whitespace().collect::<Vec<_>>().join(" ").trim_matches(|c: char| c.is_ascii_punctuation() || c.is_whitespace()).to_lowercase()
}

/// Drop a local model's REQUEST lines that repeat one already asked, approved or denied in this
/// chat, or asked earlier in the same reply, so the same question cannot fill the tray.
pub(crate) fn hold_decided_local_requests(local: bool, reply: &str, events: &[Event]) -> Option<(String, usize)> {
    if !local { return None; }
    let mut seen: HashSet<String> = HashSet::new();
    for event in events.iter().filter(|event| event.kind == "message") {
        if event.sender == "human" {
            let text = event.text.lines().next().unwrap_or_default();
            let decided = store::strip_prefix_ignore_ascii_case(text, "Denied:")
                .or_else(|| store::strip_prefix_ignore_ascii_case(text, "Approved:"));
            seen.extend(decided.map(request_key));
        } else {
            seen.extend(store::requests_in(&event.text).iter().map(|request| request_key(request)));
        }
    }
    let mut fenced = false;
    let mut held = 0;
    let mut out = String::new();
    for line in reply.split_inclusive('\n') {
        if fenced {
            fenced = !runcmd::fenced_block_end(line);
        } else if runcmd::fenced_block_start(line).is_some() {
            fenced = true;
        } else if let Some(request) = store::strip_prefix_ignore_ascii_case(line.trim_start(), "REQUEST:") {
            if !seen.insert(request_key(request)) {
                held += 1;
                continue;
            }
        }
        out.push_str(line);
    }
    (held > 0).then_some((out, held))
}

pub(crate) fn bare_request_text(request: &str) -> bool {
    let bare = request.trim_matches(|c: char| c.is_ascii_punctuation() || c.is_whitespace()).to_ascii_lowercase();
    matches!(bare.as_str(), "" | "approve" | "approved" | "deny" | "yes" | "no" | "ok" | "okay" | "proceed" | "continue")
}

/// Hold a local model's bare requests before they can create an approval card. A bare directive
/// inside a runnable shell fence invalidates the whole box. Other fenced examples keep their
/// content with an example label, so legacy text-based request collectors cannot act on it.
pub(crate) fn hold_bare_local_requests(local: bool, reply: &str) -> Option<(String, usize)> {
    if !local || !reply.lines().any(bare_request) { return None; }
    let blocks = runcmd::fenced_blocks(reply);
    let mut remaining = blocks.iter();
    let mut out = String::new();
    let mut open: Option<bool> = None;
    let mut held = 0;
    for line in reply.split_inclusive('\n') {
        if let Some(hold_shell) = open {
            if bare_request(line) {
                held += 1;
                if !hold_shell {
                    let indent = &line[..line.len() - line.trim_start().len()];
                    out.push_str(indent);
                    out.push_str("Example: ");
                    out.push_str(line.trim_start());
                }
            } else if !hold_shell {
                out.push_str(line);
            }
            if runcmd::fenced_block_end(line) {
                open = None;
            }
        } else if runcmd::fenced_block_start(line).is_some() {
            let hold_shell = remaining.next().is_some_and(|block| runcmd::closed_shell_box(block) && block.code.lines().any(bare_request));
            open = Some(hold_shell);
            if !hold_shell {
                out.push_str(line);
            }
        } else if bare_request(line) {
            held += 1;
        } else {
            out.push_str(line);
        }
    }
    (held > 0).then_some((out, held))
}

/// The `BEYOND:` line of a reply: the task number it names, if any, and the reason.
pub(crate) fn beyond_in(reply: &str) -> Option<(Option<u32>, String)> {
    let mut fenced = false;
    for line in reply.lines() {
        let line = line.trim();
        if fenced {
            fenced = !runcmd::fenced_block_end(line);
            continue;
        }
        if runcmd::fenced_block_start(line).is_some() {
            fenced = true;
            continue;
        }
        let Some(rest) = store::strip_prefix_ignore_ascii_case(line, "BEYOND:") else { continue };
        let rest = rest.trim();
        let (number, why) = match rest.strip_prefix('#') {
            Some(after) => {
                let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
                (digits.parse().ok(), &after[digits.len()..])
            }
            None => (None, rest),
        };
        let why = why.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '-' | ':' | '\u{2013}' | '\u{2014}')).trim();
        let why = if why.is_empty() { "no reason given".to_string() } else { clipped(why, BEYOND_REASON_CHARS) };
        return Some((number, why));
    }
    None
}

/// Report the retry cap without claiming a transfer before the board accepts it.
pub fn check_gave_up(check: &str, times: usize, evidence: &str, task: Option<u32>) -> String {
    let target = task.map(|id| format!("#{id} ")).unwrap_or_default();
    let first = evidence.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("no output");
    format!(
        "[Consilium focus] The check `{check}` has failed {times} times for this request, which is the limit for a local AI.\nBEYOND: {target}`{check}` fails {times} times: {}",
        clipped(first, EVIDENCE_CHARS)
    )
}

/// The reason a reply gives on its `BEYOND:` line, if it has one.
pub fn beyond_reason(reply: &str) -> Option<String> {
    beyond_in(reply).map(|(_, why)| why)
}

/// Whether a reply says its task is beyond a local model.
pub fn says_beyond(reply: &str) -> bool {
    beyond_in(reply).is_some()
}

/// Acts on a local model's `BEYOND:` line. The task it names is handed to `cloud` (a cloud AI of
/// this council) with the reason; with no cloud AI in the council it is marked blocked, so the
/// board shows why and the next task can start. A line that names no task hands over a single
/// active task only when the model is working the board (`continuing`): after a request of the
/// human's own, the thing beyond it is that request, whatever the board says. A task that is
/// someone else's is never moved. Returns None when there is no BEYOND line or a failed
/// check no longer identifies an active assignment. The caller keeps the original reply.
pub fn hand_over(
    reply: &str, me: &str, board: &crate::tasks::Board, cloud: Option<&str>,
    continuing: bool, check: Option<&crate::tasks::CheckHandoff>,
) -> Option<String> {
    use crate::tasks::{Op, Status};
    let (number, why) = beyond_in(reply)?;
    // A corrective reply may omit the number. Use only the original check's assignment.
    let number = check.map_or(number, crate::tasks::CheckHandoff::number);
    let mine = |t: &&crate::tasks::Task| t.owner.as_deref().is_none_or(|owner| owner == me);
    let task = match number {
        Some(n) => board.tasks.iter().filter(mine).find(|t| t.id == n && t.status != Status::Done),
        None if continuing && check.is_none() => {
            let mut active = board.tasks.iter().filter(|t| t.owner.as_deref() == Some(me) && t.status == Status::Doing);
            let first = active.next();
            first.filter(|_| active.next().is_none())
        }
        None => None,
    };
    // A bare helper mention would bypass the checked board write and clear the helper's
    // wait. Only ordinary requests may fall back to an unnumbered cloud question.
    if check.is_some() && task.is_none_or(|t| t.owner.as_deref() != Some(me) || t.status != Status::Doing) {
        return None;
    }
    // The model may have moved the task itself; never do it twice, and never tell one AI a task
    // is its own that the model gave to another.
    let moved = crate::tasks::task_lines(reply).iter().any(|op| match op {
        Op::Hand { task: reference, .. } | Op::Block { task: reference, .. } => {
            task.is_none_or(|target| board.reference_matches(reference, target.id))
        }
        _ => false,
    });
    let mut out = String::new();
    match (task, cloud) {
        _ if moved => {}
        (Some(task), Some(cloud)) => {
            out.push_str(&format!("\nTASK: hand #{} to @{cloud}", task.id));
            if check.is_none() {
                out.push_str(&format!("\n@{cloud} #{} is beyond a local model ({why}). It is yours when you can take it.", task.id));
            }
        }
        (Some(task), None) => {
            out.push_str(&format!("\nTASK: blocked #{} - beyond a local model: {why}", task.id));
        }
        (None, Some(cloud)) => {
            out.push_str(&format!("\n@{cloud} this request is beyond a local model ({why}). Please take it when you can."));
        }
        (None, None) => {}
    }
    if cloud.is_none() && !moved {
        out.push_str("\n\n[Consilium focus] No cloud AI is in this council to take this over. Add one, or do this part yourself.");
    }
    Some(if out.is_empty() {
        reply.trim_end().to_string()
    } else if crate::runcmd::fenced_blocks(reply).last().is_some_and(|block| !block.closed) {
        crate::work_check::with_note(reply, out.trim_start())
    } else {
        format!("{}{out}", reply.trim_end())
    })
}

/// Words that open a request for text, not for a change to the project.
const TEXT_STEMS: &[&str] = &[
    "summar", "explain", "describ", "draft", "document", "outline", "translat", "compar", "review", "essay", "letter",
    "email", "report",
];
/// Verbs that order a change wherever they stand in the request.
const CHANGE_VERBS: &[&str] = &[
    "fix", "implement", "add", "refactor", "create", "install", "remove", "rename", "edit", "make", "debug", "wire",
    "migrate", "repair", "delete", "replace", "rewrite", "convert",
];
/// Words that are as often the thing as the order ("the build is slow", "build it"): an order
/// only where a clause starts.
const EITHER_WORDS: &[&str] = &["change", "build", "update", "run", "test", "code", "commit", "patch", "port"];
/// Words an order follows: "please run", "then build", "I want you to test".
const LEADERS: &[&str] = &["please", "you", "then", "and", "now", "also", "to", "just", "should", "must", "let's", "lets"];

/// Words that ask the human for leave or for more input without a question mark, or with one.
const SEEKING: &[&str] = &[
    "would you like me to", "do you want me to", "shall i ", "should i proceed", "should i go ahead", "should i continue",
    "may i proceed", "let me know if you", "let me know how", "let me know which", "let me know what", "please confirm",
    "can you confirm", "could you confirm", "could you clarify", "can you clarify", "please clarify", "please provide",
    "could you provide", "can you provide", "could you share", "can you share", "please share", "please specify",
    "could you specify", "which would you prefer", "ready to proceed", "how would you like",
];

/// A line split after `.`, `!` and `?` that end a sentence.
fn sentences(line: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let bytes = line.as_bytes();
    for (i, c) in line.char_indices() {
        let ends = matches!(c, '.' | '!' | '?') && bytes.get(i + 1).is_none_or(|next| next.is_ascii_whitespace());
        if ends {
            let sentence = line[start..=i].trim();
            if !sentence.is_empty() {
                out.push(sentence);
            }
            start = i + 1;
        }
    }
    let rest = line[start..].trim();
    if !rest.is_empty() {
        out.push(rest);
    }
    out
}

/// What running one command box does to the project.
#[derive(Debug, Clone, PartialEq)]
enum Step {
    /// It only reads: `keys` identify each command for telling a repeat, `survey` says it sweeps
    /// the project instead of going to one place, `shown` is the command as written.
    Look { keys: Vec<String>, survey: bool, shown: String },
    /// It changes, builds, tests or runs something.
    Act,
    /// It only changes folder.
    Neutral,
}

/// How a runnable command box counts, or None for a block that can't run (prose, code, cut off).
fn step_of(block: &runcmd::Block) -> Option<Step> {
    let shell = runcmd::shell_for(&block.lang)?;
    if !block.closed || block.code.trim().is_empty() {
        return None;
    }
    let windows = matches!(shell, Shell::Pwsh | Shell::Cmd);
    let parsed = parse(&block.code);
    if parsed.writes {
        return Some(Step::Act);
    }
    let (mut keys, mut survey, mut context) = (Vec::new(), false, String::new());
    for pipeline in &parsed.pipelines {
        let kinds: Vec<Kind> = pipeline.iter().map(|words| kind_of(words, windows)).collect();
        if kinds.contains(&Kind::Act) {
            return Some(Step::Act);
        }
        let text = pipeline.iter().map(|words| words.join(" ")).collect::<Vec<_>>().join(" | ");
        if kinds.iter().all(|kind| *kind == Kind::Neutral) {
            context.push_str(&text);
            context.push_str(" && ");
            continue;
        }
        survey |= surveys(pipeline, windows);
        keys.push(format!("{context}{text}"));
    }
    if keys.is_empty() {
        return Some(Step::Neutral);
    }
    let shown = clipped(&block.code.split_whitespace().collect::<Vec<_>>().join(" "), COMMAND_SHOWN_CHARS);
    Some(Step::Look { keys, survey, shown })
}

/// The full comparison key is separate from the short command quoted in the brief.
struct CheckFailure {
    key: String,
    stuck: Stuck,
}

fn record_failure(failing: &mut Vec<CheckFailure>, command: &str, evidence: String) {
    let key = same_check(command);
    if let Some(old) = failing.iter_mut().find(|old| old.key == key) {
        old.stuck.times += 1;
        old.stuck.evidence = evidence;
    } else {
        let command = clipped(&command.split_whitespace().collect::<Vec<_>>().join(" "), COMMAND_SHOWN_CHARS);
        failing.push(CheckFailure { key, stuck: Stuck { command, times: 1, evidence } });
    }
}

/// A plain output filter, never a second command, an extra input file or a shell expression.
fn output_filter(tail: &str) -> bool {
    let words: Vec<_> = tail.split_ascii_whitespace().collect();
    let count = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    match words.as_slice() {
        ["head" | "tail" | "cat" | "less" | "more" | "tee" | "Out-String"] => true,
        ["head" | "tail", n] => n.strip_prefix('-').is_some_and(count),
        ["head" | "tail", "-n", n] | ["Select-Object", "-First" | "-Last", n] => count(n),
        ["tee", file] => !file.starts_with('-') && file.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-/".contains(&b)),
        _ => false,
    }
}

/// A shell can report the successful status of a final filter even when the
/// command feeding it failed. Keep grouping failures, but never use that status
/// to clear a failure of the unfiltered command.
fn proven_pass(command: &str) -> Option<String> {
    let key = same_check(command);
    (!command.contains('|') || key.contains('|')).then_some(key)
}

/// Only skip unambiguous npm options before the verb. Keep each project selector
/// (and its value) in the key; a script named "test" in another package is a different check.
fn npm_check(words: &[&str]) -> Option<String> {
    let mut at = 1;
    while let Some(&word) = words.get(at) {
        match word {
            "--prefix" | "--workspace" | "-w" => at += 2,
            "--workspaces" | "--silent" | "-s" => at += 1,
            _ if word.starts_with("--prefix=") || word.starts_with("--workspace=") => at += 1,
            _ => break,
        }
    }
    let args = match words.get(at..)? {
        ["test" | "t" | "tst", rest @ ..] | ["run" | "run-script", "test", rest @ ..] => rest,
        _ => return None,
    };
    let mut key = words[..at].to_vec();
    key.push("test");
    key.extend_from_slice(args);
    Some(key.join(" "))
}

/// Group only known spellings of a single check. When quoting, escaping or a
/// compound command would require interpreting a shell, compare the literal text.
fn same_check(command: &str) -> String {
    let raw = command.trim();
    if raw.contains(['\n', '\r', '\'', '"', '\\', '`', '$', ';', '#', '<', '(', ')']) {
        return raw.to_string();
    }
    let mut text = raw;
    loop {
        if let Some(head) = text.strip_suffix("2>&1").filter(|s| s.ends_with([' ', '\t'])) {
            text = head.trim_end();
        } else if let Some((head, _)) = text.rsplit_once('|').filter(|(_, tail)| output_filter(tail)) {
            text = head.trim_end();
        } else {
            break;
        }
    }
    if text.is_empty() || text.contains(['|', '&', '>']) {
        return raw.to_string();
    }
    let words: Vec<_> = text.split_ascii_whitespace().collect();
    let joined = |head: &str, from: usize| format!("{head} {}", words[from..].join(" ")).trim_end().to_string();
    match words.as_slice() {
        ["npm", ..] => npm_check(&words).unwrap_or_else(|| text.to_string()),
        ["yarn" | "pnpm", "run", "test" | "build" | "lint" | "typecheck", ..] => joined(words[0], 2),
        // Canonicalize both sides of each alias. Unknown commands (including
        // page checks with a space in a path) still keep their exact spelling.
        ["yarn" | "pnpm", "test" | "build" | "lint" | "typecheck", ..] | ["pytest", ..] => words.join(" "),
        ["cargo", "t" | "test", ..] => joined("cargo test", 2),
        ["cargo", "b" | "build", ..] => joined("cargo build", 2),
        ["cargo", "c" | "check", ..] => joined("cargo check", 2),
        ["python" | "python3" | "py", "-m", "pytest", ..] => joined("pytest", 3),
        _ => text.to_string(),
    }
}

/// Whether a command box that acts changes a file itself, as opposed to building or testing.
fn edits(block: &runcmd::Block) -> bool {
    // Quotes in the contents of a PowerShell here-string aren't shell quoting. Recognize
    // the toolbox invocation on its closing line before parsing the body as shell words.
    if block.code.lines().any(|line| line.starts_with("'@ | & \"") && line.contains("\\edit-file.ps1\"")) {
        return true;
    }
    let parsed = parse(&block.code);
    if parsed.writes {
        return true;
    }
    parsed.pipelines.iter().flatten().any(|words| {
        let (name, args) = program(words);
        // `sandbox-run` runs a command; the other tools that are not read-only write a file.
        if packaged_tool(&name, &args).is_some_and(|tool| !tool.read_only && tool.name != "sandbox-run") {
            return true;
        }
        match name.as_str() {
            "sed" | "perl" | "ruby" => args.iter().any(|a| a.starts_with("--in-place") || (a.starts_with('-') && !a.starts_with("--") && a.contains('i'))),
            "git" => matches!(
                git_command(&args).0,
                Some("apply" | "am" | "commit" | "checkout" | "restore" | "mv" | "rm" | "merge" | "rebase" | "cherry-pick" | "revert" | "reset" | "stash" | "switch")
            ),
            "tee" | "patch" | "ed" | "ex" | "mv" | "cp" | "rm" | "touch" | "mkdir" | "truncate" | "install" | "ln" | "set-content" | "sc"
            | "add-content" | "ac" | "out-file" | "new-item" | "ni" | "move-item" | "mi" | "copy-item" | "ci" | "rename-item" | "rni"
            | "remove-item" | "ri" | "del" | "copy" | "move" | "ren" => true,
            _ => false,
        }
    })
}

struct Parsed {
    /// Commands in order: each a pipeline of stages, each stage its words.
    pipelines: Vec<Vec<Vec<String>>>,
    /// Output goes to a file, or a here-document feeds a program: not a plain read.
    writes: bool,
}

/// Splits a command box into pipelines without running a shell: enough to tell which programs it
/// starts and whether it writes a file. Quotes keep their text together; anything this can't
/// follow comes out as an unknown program, which counts as doing something.
fn parse(code: &str) -> Parsed {
    let chars: Vec<char> = code.replace("\\\n", " ").replace("`\n", " ").chars().collect();
    let mut parsed = Parsed { pipelines: Vec::new(), writes: false };
    let (mut pipeline, mut words, mut word): (Vec<Vec<String>>, Vec<String>, String) = (Vec::new(), Vec::new(), String::new());
    let mut quote: Option<char> = None;
    fn end_word(word: &mut String, words: &mut Vec<String>) {
        if !word.is_empty() {
            words.push(std::mem::take(word));
        }
    }
    fn end_stage(word: &mut String, words: &mut Vec<String>, pipeline: &mut Vec<Vec<String>>) {
        end_word(word, words);
        if !words.is_empty() {
            pipeline.push(std::mem::take(words));
        }
    }
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        if let Some(q) = quote {
            word.push(c);
            if c == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match c {
            '\'' | '"' => {
                quote = Some(c);
                word.push(c);
            }
            ' ' | '\t' | '\r' => end_word(&mut word, &mut words),
            '#' if word.is_empty() => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
                continue;
            }
            '\n' | ';' => {
                end_stage(&mut word, &mut words, &mut pipeline);
                if !pipeline.is_empty() {
                    parsed.pipelines.push(std::mem::take(&mut pipeline));
                }
            }
            '&' if next == Some('>') => {}
            '&' => {
                end_stage(&mut word, &mut words, &mut pipeline);
                if !pipeline.is_empty() {
                    parsed.pipelines.push(std::mem::take(&mut pipeline));
                }
                if next == Some('&') {
                    i += 1;
                }
            }
            '|' if next == Some('|') => {
                end_stage(&mut word, &mut words, &mut pipeline);
                if !pipeline.is_empty() {
                    parsed.pipelines.push(std::mem::take(&mut pipeline));
                }
                i += 1;
            }
            '|' => end_stage(&mut word, &mut words, &mut pipeline),
            '<' if next == Some('<') => {
                parsed.writes = true;
                i += 1;
            }
            '>' => {
                // A descriptor before it (`2>`) is part of the redirection, not a word.
                if !word.is_empty() && word.chars().all(|d| d.is_ascii_digit()) {
                    word.clear();
                }
                end_word(&mut word, &mut words);
                let mut j = i + 1;
                if chars.get(j) == Some(&'>') {
                    j += 1;
                }
                while chars.get(j).is_some_and(|c| *c == ' ' || *c == '\t') {
                    j += 1;
                }
                let start = j;
                while chars.get(j).is_some_and(|c| !c.is_whitespace() && !matches!(c, ';' | '|' | '&')) {
                    j += 1;
                }
                let target: String = chars[start..j].iter().collect::<String>().to_lowercase();
                let duplicate = chars.get(start) == Some(&'&') || target.is_empty() && chars.get(j) == Some(&'&');
                if duplicate {
                    // `2>&1`: skip the descriptor it copies to.
                    j += 1;
                    while chars.get(j).is_some_and(|c| c.is_ascii_digit()) {
                        j += 1;
                    }
                } else if !matches!(target.trim_matches(|c| c == '"' || c == '\''), "/dev/null" | "$null" | "nul") {
                    parsed.writes = true;
                }
                i = j;
                continue;
            }
            _ => word.push(c),
        }
        i += 1;
    }
    end_stage(&mut word, &mut words, &mut pipeline);
    if !pipeline.is_empty() {
        parsed.pipelines.push(pipeline);
    }
    parsed
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Look,
    Neutral,
    Act,
}

/// The program a stage starts and its arguments, lowercase, past any `VAR=value` settings, a
/// leading shell prompt and wrappers that only run another program.
fn program(words: &[String]) -> (String, Vec<String>) {
    let mut rest = words;
    loop {
        let Some(first) = rest.first() else { return (String::new(), Vec::new()) };
        let setting = first.split_once('=').is_some_and(|(name, _)| {
            !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !name.starts_with(|c: char| c.is_ascii_digit())
        });
        if setting || matches!(first.as_str(), "$" | "command" | "time" | "nice" | "env") || first.eq_ignore_ascii_case("PS>") {
            rest = &rest[1..];
        } else {
            break;
        }
    }
    let unquoted = |word: &str| word.trim_matches(|c| c == '"' || c == '\'').to_lowercase();
    let name = unquoted(&rest[0]);
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default().trim_end_matches(".exe").to_string();
    (name, rest[1..].iter().map(|word| unquoted(word)).collect())
}

/// Programs that only read and print.
const LOOKS: &[&str] = &[
    "ls", "ll", "la", "dir", "cat", "bat", "head", "tail", "less", "more", "nl", "tac", "grep", "egrep", "fgrep", "rg",
    "ag", "ack", "find", "fd", "tree", "pwd", "wc", "file", "stat", "du", "df", "which", "whereis", "where", "type",
    "echo", "printf", "date", "whoami", "hostname", "uname", "id", "printenv", "sort", "uniq", "cut", "tr", "awk",
    "column", "jq", "basename", "dirname", "realpath", "readlink", "test", "[", "diff", "cmp", "strings", "hexdump",
    "xxd", "ps", "findstr", "get-content", "gc", "get-childitem", "gci", "select-string", "sls", "select-object",
    "select", "where-object", "sort-object", "measure-object", "measure", "format-table", "ft", "format-list", "fl",
    "out-string", "out-host", "test-path", "get-location", "gl", "get-item", "gi", "get-itemproperty", "resolve-path",
    "get-command", "gcm", "get-process", "write-output", "write-host", "get-date", "get-filehash",
];
const NEUTRAL: &[&str] = &["cd", "pushd", "popd", "chdir", "set-location", "sl", "true", ":", "export", "set"];
/// Read-only `git` subcommands. `branch`, `remote`, `stash`, `tag`, `config` and `worktree` are
/// read-only in some forms and are judged by their arguments.
const GIT_LOOKS: &[&str] = &[
    "status", "log", "diff", "show", "ls-files", "ls-tree", "grep", "blame", "rev-parse", "describe", "shortlog",
    "reflog", "whatchanged", "cat-file", "name-rev", "merge-base", "count-objects", "check-ignore", "for-each-ref",
    "show-ref", "ls-remote", "rev-list", "help", "version",
];
/// Package and runtime tools: these subcommands only report.
const TOOL_LOOKS: &[(&str, &[&str])] = &[
    ("npm", &["ls", "list", "view", "outdated", "root", "prefix", "help"]),
    ("pnpm", &["ls", "list", "outdated", "why"]),
    ("yarn", &["list", "info", "why"]),
    ("pip", &["list", "show", "freeze"]),
    ("pip3", &["list", "show", "freeze"]),
    ("cargo", &["tree", "metadata", "search", "help"]),
    ("docker", &["ps", "images", "version", "info"]),
    ("ollama", &["list", "ls", "ps", "show"]),
    ("go", &["version", "env", "list"]),
    ("rustup", &["show", "toolchain"]),
];
/// Arguments that make any program print its version or usage and nothing else.
const ONLY_REPORTS: &[&str] = &["--version", "-version", "--help", "/?"];
/// Programs whose `-v` and `-h` do the same (for others they mean verbose, or something else).
const SHORT_REPORTS: &[&str] = &[
    "node", "npm", "npx", "pnpm", "yarn", "bun", "deno", "python", "python3", "pip", "pip3", "ruby", "cargo", "rustc",
    "java", "ollama", "docker", "gcc", "clang", "make", "go",
];

/// A `git` command's subcommand and what follows it, past `-C <dir>` and `-c <setting>` (which
/// `program` has lowercased to the same word).
fn git_command(args: &[String]) -> (Option<&str>, Vec<&str>) {
    let mut rest = args.iter();
    let mut sub = None;
    while let Some(arg) = rest.next() {
        if arg == "-c" {
            rest.next();
        } else if !arg.starts_with('-') {
            sub = Some(arg.as_str());
            break;
        }
    }
    (sub, rest.map(String::as_str).collect())
}

/// The tool of Consilium's toolbox a command runs (`skills::TOOLS`), called by its script or
/// through the shell that runs it.
fn packaged_tool(name: &str, args: &[String]) -> Option<&'static crate::skills::Tool> {
    let tool = |word: &str| {
        let file = word.rsplit(['/', '\\']).next().unwrap_or_default();
        let stem = file.strip_suffix(".sh").or_else(|| file.strip_suffix(".ps1"))?;
        crate::skills::TOOLS.iter().find(|tool| tool.name == stem)
    };
    let through_shell = matches!(name, "bash" | "sh" | "zsh" | "pwsh" | "powershell");
    tool(name).or_else(|| through_shell.then(|| args.iter().find_map(|arg| tool(arg))).flatten())
}

fn kind_of(words: &[String], windows: bool) -> Kind {
    let (name, args) = program(words);
    let name = name.as_str();
    let flag = |f: &str| args.iter().any(|a| a == f);
    if name.is_empty() || NEUTRAL.contains(&name) {
        return Kind::Neutral;
    }
    // The toolbox: a report is a look like any other, except one whose answer changes by
    // itself, which may be asked for again; the editing tool changes a file.
    if let Some(tool) = packaged_tool(name, &args) {
        return match (tool.read_only, tool.polls) {
            (true, true) => Kind::Neutral,
            (true, false) => Kind::Look,
            (false, _) => Kind::Act,
        };
    }
    if name == "git" {
        let (sub, after) = git_command(&args);
        let plain = after.iter().filter(|a| !a.starts_with('-')).count();
        let reads = match sub {
            None => true,
            Some(sub) if GIT_LOOKS.contains(&sub) => true,
            Some("branch") => plain == 0 && !after.iter().any(|a| matches!(*a, "-d" | "-m" | "-c" | "--delete" | "--move" | "--copy" | "-u" | "--set-upstream-to" | "--unset-upstream" | "-f" | "--force")),
            Some("tag") => plain == 0 || after.iter().any(|a| matches!(*a, "-l" | "--list")),
            Some("remote") => !after.iter().any(|a| matches!(*a, "add" | "remove" | "rm" | "rename" | "set-url" | "set-head" | "set-branches" | "prune" | "update")),
            Some("stash") => matches!(after.first().copied(), Some("list" | "show")),
            Some("config") => after.iter().any(|a| matches!(*a, "--get" | "--get-all" | "--list" | "-l" | "--get-regexp")),
            Some("worktree") => after.first().copied() == Some("list"),
            _ => false,
        };
        return if reads { Kind::Look } else { Kind::Act };
    }
    let reports = |a: &String| ONLY_REPORTS.contains(&a.as_str()) || (SHORT_REPORTS.contains(&name) && matches!(a.as_str(), "-v" | "-h"));
    if !args.is_empty() && args.iter().all(reports) {
        return Kind::Look;
    }
    if let Some((_, subs)) = TOOL_LOOKS.iter().find(|(tool, _)| *tool == name) {
        let sub = args.iter().find(|a| !a.starts_with('-'));
        return if sub.is_some_and(|sub| subs.contains(&sub.as_str())) { Kind::Look } else { Kind::Act };
    }
    match name {
        "sed" => {
            let edits = args.iter().any(|a| a.starts_with("--in-place") || (a.starts_with('-') && !a.starts_with("--") && a.contains('i')));
            if edits { Kind::Act } else { Kind::Look }
        }
        "find" if !windows => {
            let runs = args.iter().position(|a| matches!(a.as_str(), "-exec" | "-execdir" | "-ok" | "-okdir"));
            let other = runs.and_then(|at| args.get(at + 1)).is_some_and(|run| !LOOKS.contains(&run.as_str()));
            if other || flag("-delete") || args.iter().any(|a| a.starts_with("-fprint") || a == "-fls") { Kind::Act } else { Kind::Look }
        }
        "xargs" => {
            // The program it runs follows its own options; an option's value never names one here.
            match args.iter().position(|a| !a.starts_with('-') && a.parse::<u32>().is_err() && a != "{}") {
                Some(at) => kind_of(&args[at..], windows),
                None => Kind::Look,
            }
        }
        "awk" if args.iter().any(|a| a.contains("system(")) => Kind::Act,
        "sort" | "uniq" if flag("-o") => Kind::Act,
        _ if LOOKS.contains(&name) => Kind::Look,
        _ => Kind::Act,
    }
}

/// Stages that cut a listing down, so what reaches the model is bounded however wide it started.
const NARROWS: &[&str] = &[
    "grep", "egrep", "fgrep", "rg", "ag", "head", "tail", "wc", "findstr", "select-string", "sls", "select-object",
    "select", "measure-object", "measure", "where-object", "where", "?", "awk",
];

/// Whether a read-only pipeline sweeps the project: a recursive listing, an unfiltered `find`, a
/// whole-tree print, every tracked file, or many files printed at once.
fn surveys(pipeline: &[Vec<String>], windows: bool) -> bool {
    let narrowed = pipeline.iter().skip(1).any(|words| {
        let (name, args) = program(words);
        // `xargs grep -l name` narrows as `grep` does.
        NARROWS.contains(&name.as_str()) || (name == "xargs" && args.iter().any(|a| NARROWS.contains(&a.as_str())))
    });
    if narrowed {
        return false;
    }
    let Some(words) = pipeline.iter().find(|words| kind_of(words, windows) == Kind::Look) else { return false };
    let (name, args) = program(words);
    // `program` lowercases, and `ls -R` (recursive) is not `ls -r` (reversed): read the flags as written.
    let written: Vec<&str> = words.iter().skip(1).map(String::as_str).collect();
    let starts = |prefixes: &[&str]| args.iter().any(|a| prefixes.iter().any(|p| a.starts_with(p)));
    let files = || args.iter().filter(|a| !a.starts_with('-')).count();
    match name.as_str() {
        "ls" | "ll" | "la" | "dir" | "gci" | "get-childitem" => {
            let recursive = if windows {
                args.iter().any(|a| a == "/s" || a == "-r" || a.starts_with("-rec"))
            } else {
                written.iter().any(|a| *a == "--recursive" || (a.starts_with('-') && !a.starts_with("--") && a.contains('R')))
            };
            recursive && !starts(&["-fi", "-in", "-de", "-name"])
        }
        "find" if !windows => !starts(&[
            "-name", "-iname", "-path", "-ipath", "-wholename", "-regex", "-iregex", "-maxdepth", "-newer", "-mmin",
            "-mtime", "-size", "-user", "-perm", "-empty",
        ]),
        "tree" => windows || !written.iter().any(|a| a.starts_with("-L")),
        "fd" => files() == 0,
        "rg" => args.iter().any(|a| a == "--files"),
        "git" => {
            let (sub, after) = git_command(&args);
            let paths = after.iter().filter(|a| !a.starts_with('-') && !a.starts_with(':') && **a != ".").count();
            match sub {
                Some("ls-files") => paths == 0,
                Some("ls-tree") => after.contains(&"-r") && paths <= 1,
                _ => false,
            }
        }
        "cat" | "bat" | "type" | "gc" | "get-content" => args.iter().any(|a| a.contains('*')) || files() >= 4,
        _ => false,
    }
}

/// What every local model is told, in place of the council's full instructions: who it is, how a
/// reply works, and how to act through command boxes. A capability's instructions are added only
/// when the current request is about it, so a small context window holds the request and not a
/// manual.
pub fn system(me: &str, ctx: &Context, focus: Option<&Focus>, os: &str, auto_run: bool) -> String {
    let others: Vec<String> = ctx
        .members
        .iter()
        .filter(|member| member.as_str() != me)
        .filter_map(|member| agents::all().into_iter().find(|agent| agent.id == member))
        .map(|agent| format!("{} (@{})", agent.name, agent.id))
        .collect();
    let others = if others.is_empty() { "the human (@human)".to_string() } else { format!("the human (@human), {}", others.join(", ")) };
    let mut s = format!(
        "You are {name}, a local AI model in Consilium. Also here: {others}. Messages have author tags, such as [Human].

Rules for every reply:
- Write only your own next message, in plain text, with no [Name] tag.
- Follow only the newest request to you in FOCUS. If unassigned, wait unless FOCUS permits claiming an unowned board task.
- Answer or act. Keep text short around a command box; no plans, recaps or restated requests.
- Decide small details yourself. Don't ask for permission: a command that needs approval waits for it by itself. Never pretend to approve a command.
- Use @name to address another participant. Lines tagged [Consilium] are notes from the app: use them, don't answer them.
- If policy, network or access rules refuse an action, report the reason and stop. Don't retry it or pass it to someone else.
- If the request needs something you cannot do here (the internet, a tool that isn't installed, a decision only the human \
can make, or more than you can work out), don't keep trying and don't guess. Write one line starting BEYOND: that says what it \
needs. Consilium passes it to a cloud AI, and you go on with the next task.
- When the request is done, say what you did in a few lines and stop.",
        name = prompt::label(me),
    );
    let (shell, read) = if os == "windows" {
        ("powershell", "Get-Content and Select-Object -Skip and -First")
    } else {
        ("bash", "sed -n with the actual file and line range")
    };
    match ctx.workspace {
        Some(workspace) => {
            let runs = if auto_run { "by itself when eligible, because Auto-run is on," } else { "when the human clicks Run" };
            s.push_str(&format!(
                "\n\nWORKING ON THE PROJECT\nYou have no tools of your own. To read, change, build or test anything in {workspace}, \
post one command alone in a ```{shell} box. It runs there {runs} and its output comes back to you as the next message. \
A box runs exactly as written, so never put a placeholder in one; use ```text for anything that must not run.\n\
- If the lines are missing, read the exact file path when it is supplied (use {read}). Search narrowly only when the file cannot be found. Never survey the whole project.\n\
- Wait for each command receipt. Never repeat a denied box or copy examples; reuse completed output. Rerun tests only after a change or new request.\n\
{edit}\
- After a change, run the build or test that covers it. \
Fix what fails before saying it is done.\n\
- Verify the actual repository, current branch and worktree owner before switching or creating a branch. Commit only on your own branch for the real task; never switch another AI's dirty worktree. Leave pushing and merging to the human \
or an AI with tools.\n\
- Risky, Git-publishing, branch-switching, install and administrator commands wait for review.",
                edit = if focus.is_some_and(|f| f.can_edit_text && f.mode != Mode::Plan) { crate::local_edit::GUIDANCE } else { "" },
            ));
            if auto_run {
                s.push_str(
                    "\n- When you say the work is done, Consilium runs the project's own checks. If one fails, its failing \
lines come back to you: fix the code, never the check.",
                );
            }
        }
        None => s.push_str(&format!(
            "\n\nYou have no tools here and see only this conversation. When a command has to be run, put it alone in a \
```{shell} box: the human can run it and its output comes back to you. Otherwise answer in text, and say what you would check \
rather than guessing."
        )),
    }
    let topic = focus.map(Focus::topic).unwrap_or_default();
    let about = |words: &[&str]| has_any(&topic, words);
    if about(&["infographic", "diagram", "dashboard", "chart", "graph", "card", "report", "poster", "picture", "image", "svg", "html", "website", "web page", "webpage", "map", "mockup", "visual", "draw", "render"]) {
        s.push_str(prompt::MATERIALS_GUIDANCE);
    }
    if ctx.workspace.is_some() && about(&["preview", "show me", "open ", "pane", "beside", "side by side", "workspace"]) {
        s.push_str(prompt::PROJECT_WORKSPACE_GUIDANCE);
    }
    if crate::computer_control::AVAILABLE && about(&["app", "window", "click", "press", "button", "menu", "type ", "control"]) {
        s.push_str(&prompt::computer_control_guidance());
    }
    if prompt::may_prepare_offline_update(true, ctx) && about(&["update", "upgrade", "offline"]) {
        s.push_str(prompt::OFFLINE_UPDATE_GUIDANCE);
    }
    if ctx.workspace.is_some() {
        // An installed app (Blender, ffmpeg, ...) the request names: how to hand it a script.
        s.push_str(&crate::app_harness::guidance_about(&topic));
    }
    if about(&["remember", "from now on", "always ", "never ", "prefer"]) {
        s.push_str(
            "\n\nTo save one fact every participant should know in later conversations, put it on its own line starting \
REMEMBER:. One short sentence; never a password or key.",
        );
    }
    if let Some(notes) = ctx.project_notes {
        s.push_str(&format!("\n\nPROJECT NOTES (CONSILIUM.md in the project folder):\n{notes}"));
    }
    if let Some(memory) = ctx.memory {
        s.push_str(&format!("\n\nCOUNCIL MEMORY (notes kept across conversations; newest last):\n{memory}"));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Access;

    fn ev(id: &str, sender: &str, text: &str) -> Event {
        Event {
            id: id.into(),
            seq: 0,
            ts: 0,
            conversation: "c".into(),
            sender: sender.into(),
            kind: "message".into(),
            to: vec![],
            text: text.into(),
            requests: vec![],
            add_ai: vec![],
            seen: vec![],
            usage: None,
            attachments: vec![],
            via: None,
            source_event: None,
            trigger: None,
            signal_group: None,
            harness: false, harness_scope: None,
        }
    }

    fn boxed(command: &str) -> String {
        format!("```bash\n{command}\n```")
    }

    #[test]
    fn explicit_answer_only_holds_commands_but_keeps_the_rest() {
        let reply = "11\n\n```bash\n4 + 7\n```\n```text\nnotes\n```\n```powershell\npwd\n```\nTASK: blocked #7 - missing file";
        for task in [
            "What is 4 plus 7? Only answer with the number. No command or task changes.",
            "Only answer with the number.", "Just the answer, please!", "Please no COMMANDS.",
            "Tell me what you see.\nNo shell commands.", "Answer only!",
        ] {
            assert_eq!(hold_unrequested_commands(task, reply).as_deref(),
                Some("11\n\n```text\nnotes\n```\nTASK: blocked #7 - missing file"), "{task}");
            assert_eq!(hold_unrequested_commands(task, "11"), None);
        }
        for task in [
            "Only suggest the bash command pwd. No explanation, no task changes. Do not run it.",
            "What command lists the files?", "Only answer with the command.", "No commands? Show me pwd.",
            "What command lists files? Just the answer.", "Write a Bash script. Answer only.",
            "Show the box but do not run commands.", "Explain 'No commands.'", "> No commands.",
            "Quote this:\n```text\nNo commands.\n```", "Run the tests.",
        ] {
            assert_eq!(hold_unrequested_commands(task, reply), None, "{task}");
        }
    }

    #[test]
    fn shaped_command_guard_follows_the_focused_human_request_only() {
        let mut ask = ev("ask", "human", "Just the answer.");
        ask.to = vec!["qwen".into()];
        let held = |events: &[Event]| focus(events, "qwen", true)
            .and_then(|one| one.hold_shaped_command(&boxed("pwd"))).is_some();
        assert!(held(&[ask.clone()]));
        let mut other = ev("other", "human", "Show pwd.");
        other.to = vec!["claude".into()];
        assert!(held(&[ask.clone(), other]));
        let mut now = ev("new", "human", "Show pwd.");
        now.to = vec!["qwen".into()];
        assert!(!held(&[ask.clone(), now.clone(), ev("receipt", "human", "Ran command from Qwen's message\nNo commands.")]));
        let mut handoff = ask.clone();
        handoff.sender = "claude".into();
        assert!(!held(&[ask.clone(), handoff]));
        let mut auto = ev("auto", crate::council::CONSILIUM, &format!("{} (round 2)", crate::autocontinue::PREFIX));
        auto.kind = "system".into();
        assert!(!held(&[ask.clone(), auto]));
        ask.harness = true;
        assert!(!held(&[ask]));
    }

    #[test]
    fn local_pull_only_needs_a_checkout_when_it_relies_on_the_current_folder() {
        for command in ["git pull", "git.exe pull --ff-only origin main", "git -c pull.rebase=false pull", "git pull && git status"] {
            let reply = format!("Before.\n{}\nAfter.", boxed(command));
            assert_eq!(hold_unscoped_local_pull(true, &reply, || false).as_deref(), Some("Before.\nAfter."), "{command}");
            assert!(hold_unscoped_local_pull(true, &reply, || true).is_none());
            assert!(hold_unscoped_local_pull(false, &reply, || panic!("cloud")).is_none());
        }
        for command in [
            "git -C '/work/tree one' pull", "git --git-dir=/repo/.git --work-tree=/repo pull",
            "GIT_DIR=/repo/.git git pull", "cd /repo && git pull", "git status", "git clone origin",
            "git pull --help", "echo 'git pull'", "git log --grep=pull",
        ] {
            assert!(hold_unscoped_local_pull(true, &boxed(command), || panic!("{command}")).is_none());
        }
        for reply in ["```text\ngit pull\n```", "```bash\ngit pull"] {
            assert!(hold_unscoped_local_pull(true, reply, || panic!("{reply}")).is_none());
        }
    }

    #[test]
    fn local_command_batch_holds_all_102_closed_shell_boxes() {
        let spam = (0..102).map(|index| format!("```bash\ngit push origin branch-{index}\n```"))
            .collect::<Vec<_>>().join("\n");
        let (kept, count) = hold_local_command_batch(true, &spam).unwrap();
        assert_eq!(count, 102);
        assert!(hold_local_command_batch(false, &spam).is_none(), "cloud replies retain existing behavior");
        assert!(kept.trim().is_empty());
        assert!(runcmd::fenced_blocks(&kept).is_empty());
    }

    #[test]
    fn local_command_batch_preserves_prose_non_shell_fences_and_cut_off_fences() {
        let reply = "Before.\r\n```rust\r\nfn main() {}\r\n```\r\n```shell\r\nls\r\n```\r\nMiddle.\n```text\nexample\n```\n```zsh\nwhoami\n```\n```bash\nincomplete";
        let (kept, count) = hold_local_command_batch(true, reply).unwrap();
        assert_eq!(count, 2);
        assert_eq!(kept, "Before.\r\n```rust\r\nfn main() {}\r\n```\r\nMiddle.\n```text\nexample\n```\n```bash\nincomplete");
        assert!(!runcmd::fenced_blocks(&kept).iter().any(|block| block.closed && runcmd::shell_for(&block.lang).is_some()));
    }

    #[test]
    fn local_single_command_or_no_command_is_unchanged() {
        assert_eq!(hold_local_command_batch(true, "Plain text only."), None);
        assert_eq!(hold_local_command_batch(true, "```text\nexample\n```"), None);
        assert_eq!(hold_local_command_batch(true, "```bash\nls\n```\n```bash\nincomplete"), None);
    }

    #[test]
    fn local_protocol_directives_disguised_as_shell_are_held() {
        for directive in ["LOCAL_AI: check @qwen", "TASK: done #4703", "REQUEST: May I install this?", "ADD_AI: Gemini"] {
            let reply = format!("Before.\n```bash\n{directive}\n```\nAfter.");
            let (kept, count) = hold_local_protocol_boxes(true, &reply).unwrap();
            assert_eq!(kept, "Before.\nAfter.");
            assert_eq!(count, 1);
            assert!(runcmd::fenced_blocks(&kept).is_empty());
            assert!(store::requests_in(&kept).is_empty());
            assert!(hold_local_protocol_boxes(false, &reply).is_none());
        }
        let mixed_directives = "```powershell\n  task: done #4703\r\n\nLOCAL_AI: check @qwen\n```";
        let (kept, count) = hold_local_protocol_boxes(true, mixed_directives).unwrap();
        assert!(kept.is_empty());
        assert_eq!(count, 1);
    }

    #[test]
    fn local_protocol_guard_keeps_actual_scripts_and_prose_directives() {
        assert!(hold_local_protocol_boxes(true, "TASK: done #4703\n```bash\nprintf '%s\\n' 'TASK: done #4703'\n```").is_none());
        assert!(hold_local_protocol_boxes(true, "```bash\ncat <<'EOF'\nTASK: done #4703\nEOF\n```").is_none());
        assert!(hold_local_protocol_boxes(true, "```text\nLOCAL_AI: check @qwen\n```").is_none());
        assert!(hold_local_protocol_boxes(true, "```bash\nLOCAL_AI: check @qwen").is_none());
    }

    #[test]
    fn a_local_copy_of_an_exact_denied_command_does_not_create_another_box() {
        let mut request = ev("human1", "human", "Review the exact file for #4703.");
        request.to.push("qwen".into());
        let proposed = boxed("git checkout -b 4703-verify");
        let source = ev("proposal", "qwen", &proposed);
        let denial = format!("Denied command from Qwen's message.\n{}", runcmd::reference(&source.id, 0));
        let passive = ev("progress", "human", "The build is progressing.");
        let mut events = vec![request, source, ev("denied", "human", &denial), passive];
        let reply = format!("Retrying.\n{proposed}\nWaiting.");
        assert_eq!(hold_local_denied_commands(true, &reply, &events, "qwen"), Some(("Retrying.\nWaiting.".into(), 1)));
        assert!(hold_local_denied_commands(false, &reply, &events, "qwen").is_none());
        assert!(hold_local_denied_commands(true, &reply, &events, "phi").is_none());
        assert!(hold_local_denied_commands(true, &boxed("git status"), &events, "qwen").is_none());
        let mut new_request = ev("human2", "human", "Please create that exact task branch now.");
        new_request.to.push("qwen".into());
        events.push(new_request);
        assert!(hold_local_denied_commands(true, &reply, &events, "qwen").is_none());
    }

    #[test]
    fn a_completed_cloud_denial_holds_a_local_retry_but_an_ai_claim_does_not() {
        let proposed = boxed("git checkout -b 4703-verify");
        let source = ev("proposal", "qwen", &proposed);
        let receipt = crate::cloud_review::Receipt {
            invitation: "review".into(),
            item: crate::cloud_review::Item {
                event_id: source.id.clone(), index: 0, kind: crate::cloud_review::Kind::Command,
                digest: crate::cloud_review::source_digest(&source), sender: "qwen".into(),
            },
            reviewer: "gpt".into(), action: crate::cloud_review::Action::Deny, completed: true,
        };
        let note = format!("Cloud review outcome: {}", serde_json::to_string(&receipt).unwrap());
        let mut outcome = ev("outcome", crate::council::CONSILIUM, &note);
        outcome.kind = "system".into();
        let mut events = vec![source, outcome];
        assert_eq!(hold_local_denied_commands(true, &proposed, &events, "qwen"), Some((String::new(), 1)));
        events[1].sender = "gpt".into();
        assert!(hold_local_denied_commands(true, &proposed, &events, "qwen").is_none());
    }

    #[test]
    fn bare_local_requests_are_neutralized_without_changing_real_questions() {
        let reply = "REQUEST: Approve!\nREQUEST:\nrequest: yes?\nREQUEST: May I run `cargo test` for #4971?\nREQUEST: [HUMAN_ONLY] Install the driver for #12?\n```text\nREQUEST: Approve\n```\nDone.";
        let (kept, count) = hold_bare_local_requests(true, reply).unwrap();
        assert_eq!(count, 4);
        assert_eq!(kept, "REQUEST: May I run `cargo test` for #4971?\nREQUEST: [HUMAN_ONLY] Install the driver for #12?\n```text\nExample: REQUEST: Approve\n```\nDone.");
        assert_eq!(store::requests_in(&kept), vec!["May I run `cargo test` for #4971?", "[HUMAN_ONLY] Install the driver for #12?"]);
        assert!(hold_bare_local_requests(false, reply).is_none());
        assert!(hold_bare_local_requests(true, "REQUEST: Approve installing `ripgrep`?").is_none());
    }

    #[test]
    fn only_command_refs_without_a_box_in_the_chat_are_replaced() {
        let fence = "`".repeat(3);
        let boxed = format!("Run this:\n{fence}powershell\nGet-Date\n{fence}");
        let mut copied = ev("local-copy", "claude", &boxed);
        copied.source_event = Some("ev:node/689fd4d5-8d27-462d-80dc-752f1bcf8f94".into());
        let prose = format!("An example:\n{fence}text\nnot a command\n{fence}");
        let unfinished = format!("Run this:\n{fence}bash\necho unfinished");
        let events = [
            ev("40e57c2a-1111-4222-8333-444455556666", "claude", &boxed),
            copied,
            ev("prose-ref", "claude", &prose),
            ev("unfinished-ref", "claude", &unfinished),
        ];
        for real in [
            "(command ref 40e57c2a-1111-4222-8333-444455556666#0)",
            "command ref 40e57c2a#0",
            "command ref 689fd4d5#0",
            "see the command ref above",
        ] {
            assert_eq!(replace_unknown_command_refs(real, &events), None, "{real}");
        }
        for invented in [
            "(command ref 12345678#0)",
            "(command ref 40e57c2a#3)",
            "(command ref 40e5#0)",
            "(command ref prose-ref#0)",
            "(command ref unfinished-ref#0)",
        ] {
            assert_eq!(
                replace_unknown_command_refs(invented, &events),
                Some(("(unknown command reference)".into(), 1)),
                "{invented}"
            );
        }
        let command = format!("{fence}bash\ngrep 'command ref 12345678#0' chat.log\n{fence}\n");
        assert_eq!(replace_unknown_command_refs(&command, &events), None, "a command is never changed");
        assert_eq!(
            replace_unknown_command_refs(&format!("{command}See command ref 12345678#0."), &events),
            Some((format!("{command}See unknown command reference."), 1)),
        );
    }

    #[test]
    fn untargeted_local_requests_are_held() {
        for generic in [
            "Is it okay to proceed?",
            "Is the task board up-to-date?",
            "[HUMAN_ONLY] Should I continue with the request or should I wait for the human?",
            "Is the Windows parser audit at seq 2759 still unresolved?",
            "Do you want me to turn off Qwen Coder?",
            "Is ` ` fine?",
        ] {
            assert!(untargeted_local_request_text(generic), "{generic}");
        }
        for targeted in ["What blocks #4401?", "May I run `git status`?", "[HUMAN_ONLY] Merge PR #646?"] {
            assert!(!untargeted_local_request_text(targeted), "{targeted}");
        }
        let (kept, count) = hold_bare_local_requests(true, "Checked.\nREQUEST: Is the request already done?\n").unwrap();
        assert_eq!((kept.as_str(), count), ("Checked.\n", 1));
    }

    #[test]
    fn local_requests_the_human_already_decided_are_held() {
        let events = vec![
            ev("d1", "human", "Denied: Is #4401 blocked?"),
            ev("a1", "human", "Approved: [HUMAN_ONLY] Merge PR #646?"),
            ev("g1", "gpt", "Denied: May I run `ls` for #7?"),
        ];
        let reply = "REQUEST: is  #4401 blocked\nREQUEST: Merge PR #646?\nREQUEST: May I run `ls` for #7?\n```text\nREQUEST: Is #4401 blocked?\n```\n";
        let (kept, count) = hold_decided_local_requests(true, reply, &events).unwrap();
        assert_eq!(count, 2);
        assert_eq!(kept, "REQUEST: May I run `ls` for #7?\n```text\nREQUEST: Is #4401 blocked?\n```\n");
        assert!(hold_decided_local_requests(false, reply, &events).is_none());
        assert!(hold_decided_local_requests(true, "REQUEST: Run #9?", &events).is_none());

        // A question still waiting for an answer, or asked twice in one reply, is held too.
        let asked = vec![ev("q1", "qwen", "REQUEST: May I run `cargo test` for #12?")];
        let reply = "REQUEST: [HUMAN_ONLY] may I run `cargo test` for #12\nREQUEST: Run #9?\nREQUEST: run #9\n";
        let (kept, count) = hold_decided_local_requests(true, reply, &asked).unwrap();
        assert_eq!((kept.as_str(), count), ("REQUEST: Run #9?\n", 2));
    }

    #[test]
    fn a_bare_request_in_a_runnable_shell_fence_holds_the_entire_fence() {
        let reply = "Before.\n```bash\necho before\nREQUEST: yes\necho after\n```\nREQUEST: May I run the test for #12?";
        let (kept, count) = hold_bare_local_requests(true, reply).unwrap();
        assert_eq!(count, 1);
        assert_eq!(kept, "Before.\nREQUEST: May I run the test for #12?");
        assert!(runcmd::fenced_blocks(&kept).is_empty());
        assert_eq!(store::requests_in(&kept), vec!["May I run the test for #12?"]);
        assert!(hold_bare_local_requests(false, reply).is_none());
    }

    #[test]
    fn a_local_model_ignores_human_requests_addressed_only_to_another_agent() {
        let mut own = ev("h1", "human", "Repair the assigned file");
        own.to = vec!["qwen".into()];
        let mut other = ev("h2", "human", "Review the release on another computer");
        other.to = vec!["gpt".into()];
        assert!(focus(&[other.clone()], "qwen", true).is_none());
        assert_eq!(focus(&[own, other], "qwen", true).unwrap().task, "Repair the assigned file");
        let broadcast = ev("h3", "human", "Review this shared task");
        assert_eq!(focus(&[broadcast], "qwen", true).unwrap().task, "Review this shared task");
    }

    /// The human's request, then each command as its own message from `qwen` with its run report.
    fn worked(task: &str, commands: &[&str]) -> Vec<Event> {
        let mut events = vec![ev("h1", "human", task)];
        for (n, command) in commands.iter().enumerate() {
            let id = format!("q{n}");
            events.push(ev(&id, "qwen", &boxed(command)));
            events.push(ev(
                &format!("r{n}"),
                "human",
                &format!("Ran command from Qwen's message (exit 0, succeeded, 0.1 s):\n```text\nok\n```\n{}", runcmd::reference(&id, 0)),
            ));
        }
        events
    }

    fn step(command: &str) -> Step {
        step_of(&runcmd::fenced_blocks(&boxed(command))[0]).unwrap()
    }

    fn pwsh(command: &str) -> Step {
        step_of(&runcmd::fenced_blocks(&format!("```powershell\n{command}\n```"))[0]).unwrap()
    }

    fn looks(command: &str) -> bool {
        matches!(step(command), Step::Look { .. })
    }

    fn sweeps(step: Step) -> bool {
        matches!(step, Step::Look { survey: true, .. })
    }

    const TASK: &str = "Fix the off-by-one error in src/pager.rs so the last page is shown";

    #[test]
    fn a_broken_report_for_one_named_task_gets_one_safe_correction() {
        let f = focus(&[ev("h", "human", "Finish task #81 for the icon project.")], "qwen", true).unwrap();
        let bad = "Task: done [doing · Qwen] Icon project";
        let reply = |text: &str| AgentReply { text: text.into(), usage: None, model: None };
        assert_eq!(f.review(bad), Some(Drift::TaskReport(81)));
        let fixed = "Tests: icons passed\nTASK: done #81";
        let unchecked = f.settle(reply(bad), Ok(reply(fixed))).unwrap();
        assert!(crate::tasks::task_lines(&unchecked.text).is_empty());
        assert!(unchecked.text.contains("icons passed"));
        let mut verified = f.clone();
        verified.checked_clean = true;
        assert_eq!(verified.settle(reply(bad), Ok(reply(fixed))).unwrap().text, fixed);
        let blocked = "TASK: blocked #81 - need an asset";
        assert_eq!(f.settle(reply(bad), Ok(reply(blocked))).unwrap().text, blocked);
        for second in [Ok(reply(bad)), Err("offline".into()), Ok(reply("TASK: done #82")), Ok(reply("```bash\necho hi\n```"))] {
            let posted = f.settle(reply(bad), second).unwrap();
            assert_eq!(posted.text, task_report::HELD);
            assert!(crate::tasks::task_lines(&posted.text).is_empty());
            assert!(!proposes_action(&posted.text));
        }
        assert!(f.settle(reply(bad), Err("stopped".into())).is_err());
        for request in ["How far is task #81?", "Work on tasks #81 #82", "Review this text"] {
            let other = focus(&[ev("h", "human", request)], "qwen", true).unwrap();
            assert_eq!(other.review(bad), None, "{request}");
        }
    }

    #[test]
    fn targeted_task_survives_passive_notes_and_keeps_its_receipt() {
        let mut assigned = ev("h1", "human", "Verify existing task #4703 using src-tauri/src/cli_updates.rs. Read only and report the result.");
        assigned.to = vec!["qwen".into()];
        let passive = ev("h2", "human", "Operator progress: voice upgrade migration is assigned elsewhere. Keep the Council informed.");
        let command = ev("q1", "qwen", "```powershell\nGet-Content src-tauri/src/cli_updates.rs\n```");
        let receipt = ev("r1", "human", "Ran command from Qwen's message (exit 0, succeeded, 1.0 s):\n```text\nfn safe_to_interrupt()\n```\n(command ref q1#0)");
        let focus = focus(&[assigned, command, receipt, passive], "qwen", true).unwrap();
        assert_eq!(focus.explicit_task_numbers(), HashSet::from([4703]));
        assert!(focus.brief().contains("safe_to_interrupt"));
        assert!(focus.brief().contains("task #4703"));
        assert!(!focus.brief().contains("voice upgrade migration"));
        let recursive = "```powershell\nGet-ChildItem -Path . -Recurse -Include cli_updates.rs | Select-Object -First 1\n```";
        assert!(matches!(focus.review(recursive), Some(Drift::Survey(_))));
    }

    #[test]
    fn automatic_round_does_not_expand_a_numbered_local_assignment() {
        let mut assigned = ev("h1", "human", "Verify existing task #4703 using src-tauri/src/cli_updates.rs. Read only.");
        assigned.to = vec!["qwen".into()];
        let mut auto = ev("auto", crate::council::CONSILIUM, "Auto-continue (tasks still open)");
        auto.kind = "system".into();
        let scoped = focus(&[assigned, auto.clone()], "qwen", true).unwrap();
        assert_eq!(scoped.explicit_task_numbers(), HashSet::from([4703]));
        assert!(!scoped.continuing());
        assert!(scoped.brief().contains("Keep that exact task scope"));
        assert!(!scoped.brief().contains("carry on with one task"));
        let broad = ev("h2", "human", "Continue the remaining work on the shared task board.");
        let backlog = focus(&[broad, auto], "qwen", true).unwrap();
        assert!(backlog.explicit_task_numbers().is_empty());
        assert!(backlog.continuing());
        assert!(backlog.brief().contains("carry on with one task"));
    }

    #[test]
    fn the_request_is_the_newest_message_that_gives_this_ai_work() {
        assert_eq!(focus(&[], "qwen", true), None);
        let mut events = vec![
            ev("h1", "human", TASK),
            ev("q1", "qwen", "On it."),
            ev("r1", "human", "Ran command from Qwen's message (exit 0, succeeded, 0.1 s):\n```text\nok\n```\n(command ref q1#0)"),
            ev("a1", "human", "Approved: use the main branch"),
        ];
        let f = focus(&events, "qwen", true).unwrap();
        assert_eq!((f.task.as_str(), f.from.as_str(), f.earlier.as_deref()), (TASK, "the human", None));
        assert!(f.brief().contains("Do that request and nothing else") && !f.brief().contains("started this round by itself"));
        // A run report or an approval is sent in the human's name, but it is not a new request.
        // A round Consilium starts for the task board keeps the request and adds the board.
        let mut note = ev("n1", "consilium", "Auto-continue (round 2): 3 task(s) still open: #4 Pager tests.");
        note.kind = "system".into();
        events.push(note);
        let f = focus(&events, "qwen", true).unwrap();
        assert_eq!(f.task, TASK);
        assert!(f.brief().contains("started this round by itself") && f.brief().contains("take one nobody owns"));
        // A short follow-up keeps the request it follows up on in view.
        events.push(ev("h2", "human", "yes, continue"));
        let f = focus(&events, "qwen", true).unwrap();
        assert_eq!((f.task.as_str(), f.earlier.as_deref()), ("yes, continue", Some(TASK)));
        assert!(f.brief().contains(TASK) && f.brief().contains("yes, continue"));
        // Only the request right before it: one two requests back was answered, and what it
        // asked for is not asked of a new short request.
        let mut moved_on = vec![ev("h1", "human", "Explore the whole project and give me an overview of how the pieces fit together")];
        moved_on.push(ev("h2", "human", "Fix the typo in README.md"));
        let f = focus(&moved_on, "qwen", true).unwrap();
        assert!(f.earlier.is_some() && !f.wants_survey(), "a new request is not read as the one before it");
        moved_on.push(ev("h3", "human", "ok go ahead"));
        let f = focus(&moved_on, "qwen", true).unwrap();
        assert_eq!(f.earlier, None, "the request before a go-ahead is a short one of its own");
        let f = focus(&[moved_on[0].clone(), ev("h2", "human", "Yes, do that")], "qwen", true).unwrap();
        assert!(f.wants_survey(), "a go-ahead carries the request it is for");
        assert!(go_ahead("OK, go ahead.") && go_ahead("continue") && !go_ahead("okra soup recipe") && !go_ahead("yes but fix the tests in src/pager.rs first please"));
        // Work handed over by another AI is a request too; talk between other AIs is not.
        events.push(ev("c1", "claude", "@gpt please review the pager change when it lands"));
        assert_eq!(focus(&events, "gemini", true).unwrap().task, "yes, continue");
        events.push(ev("c2", "claude", "@gemini run the pager tests and report only the failures, nothing else"));
        let f = focus(&events, "gemini", true).unwrap();
        assert_eq!(f.from, "Claude");
        assert!(f.task.starts_with("@gemini run the pager tests") && f.earlier.is_none());
        assert_eq!(focus(&events, "claude", true).unwrap().task, "yes, continue", "an AI's own message is never its request");
    }

    #[test]
    fn commands_are_told_apart_by_what_they_do_to_the_project() {
        for command in [
            "ls src", "cat src/pager.rs", "sed -n '41,70p' src/pager.rs", "grep -rn \"page_count\" src | head -20",
            "git status --short", "git -C . log --oneline -5", "git diff", "git branch -a", "git stash list",
            "cd src && ls", "find . -name '*.rs' -exec grep -l pager {} +", "FOO=1 /usr/bin/grep -c x file",
            "cat src/a.rs 2>/dev/null", "ls > /dev/null 2>&1; pwd", "node --version", "npm -v", "npm ls --depth=0",
            "git ls-files | xargs grep -l pager", "echo \"a | b ; c > d\"", "# just a note\nwc -l src/pager.rs",
        ] {
            assert!(looks(command), "{command} only reads");
        }
        for command in [
            "sed -i 's/a/b/' src/pager.rs", "echo fixed > src/pager.rs", "cat > src/new.rs <<'EOF'\nfn main() {}\nEOF",
            "npm test", "cargo test pager", "git switch -c ai/qwen/pager", "git commit -am fix", "git branch feature",
            "git stash", "python3 fix.py", "rm -rf target", "mkdir out", "find . -name '*.tmp' -delete",
            "ls && npm run build", "grep -l x * | xargs rm", "git apply fix.patch", "tee notes.txt", "sort -o out.txt in.txt",
            "python3 - <<'PY'\nprint(1)\nPY", "pytest -v", "ls &> listing.txt",
        ] {
            assert_eq!(step(command), Step::Act, "{command} changes or runs something");
        }
        assert_eq!(step("cd src"), Step::Neutral);
        // Consilium's own toolbox: a report is a look, a report whose answer changes by itself
        // may be asked for again, and the editing tool changes a file.
        let tools = "/srv/consilium/skills/tools";
        assert!(looks(&format!("bash \"{tools}/repo-status.sh\" --fetch")) && looks(&format!("bash {tools}/project-check.sh")));
        assert_eq!(step(&format!("bash \"{tools}/ci-status.sh\"")), Step::Neutral);
        assert_eq!(step(&format!("bash \"{tools}/edit-file.sh\" src/pager.rs <<'EDIT'\na\n---- replace with ----\nb\nEDIT")), Step::Act);
        assert!(matches!(pwsh("& \"C:\\Users\\me\\skills\\tools\\tool-check.ps1\""), Step::Look { .. }));
        assert_eq!(pwsh("& \"C:\\Users\\me\\skills\\tools\\ci-status.ps1\""), Step::Neutral);
        assert_eq!(pwsh("@'\na\n---- replace with ----\nb\n'@ | & \"C:\\Users\\me\\skills\\tools\\edit-file.ps1\" src\\pager.rs"), Step::Act);
        assert_eq!(step("bash ./my-own-script.sh"), Step::Act, "any other script may do anything");
        assert!(matches!(pwsh("Get-Content src\\pager.rs | Select-Object -Skip 40 -First 30"), Step::Look { .. }));
        assert!(matches!(pwsh("Get-ChildItem src; Select-String -Path src\\*.rs -Pattern pager"), Step::Look { .. }));
        assert_eq!(pwsh("Set-Content src\\pager.rs 'x'"), Step::Act);
        assert_eq!(pwsh("Get-Content a.txt > b.txt"), Step::Act);
        // Only a closed shell box is a step: prose, other code and a cut-off box are not.
        let blocks = runcmd::fenced_blocks("```text\nls\n```\n```rust\nfn main() {}\n```\n```bash\nls");
        assert!(blocks.iter().all(|block| step_of(block).is_none()));
    }

    #[test]
    fn a_sweep_of_the_project_is_told_from_a_look_at_one_place() {
        for command in [
            "ls -R", "ls -laR src", "find .", "find . -type f", "tree", "git ls-files", "git ls-files -- .",
            "git ls-tree -r HEAD", "cat src/*.rs", "cat a.rs b.rs c.rs d.rs", "rg --files", "fd",
        ] {
            assert!(sweeps(step(command)), "{command} sweeps the project");
        }
        for command in [
            "ls", "ls -la src", "ls -lr src", "find . -name 'pager*'", "find src -maxdepth 1", "tree -L 2",
            "git ls-files src/pager", "git ls-files | grep pager", "find . -type f | head -20", "cat src/pager.rs",
            "grep -rn pager .", "ls -R | grep pager", "git ls-files | wc -l",
        ] {
            assert!(!sweeps(step(command)), "{command} stays in one place");
        }
        assert!(sweeps(pwsh("Get-ChildItem -Recurse")) && sweeps(pwsh("dir /s")) && sweeps(pwsh("tree")));
        assert!(!sweeps(pwsh("Get-ChildItem -Recurse -Filter *.rs")) && !sweeps(pwsh("Get-ChildItem src")));
        assert!(!sweeps(pwsh("Get-ChildItem -Recurse | Select-String pager")));
    }

    #[test]
    fn a_reply_on_the_request_is_left_alone() {
        let f = focus(&worked(TASK, &["grep -n page_count src/pager.rs", "sed -n '30,60p' src/pager.rs"]), "qwen", true).unwrap();
        assert_eq!((f.looks, f.acted), (2, false));
        for reply in [
            boxed("sed -i 's/pages - 1/pages/' src/pager.rs"),
            boxed("sed -n '60,90p' src/pager.rs"),
            format!("The bound is wrong on line 44.\n{}\nThen I'll run the tests.", boxed("cargo test pager")),
            "The loop stops one page early because `page_count` rounds down. I changed the bound to `pages` and the pager tests pass.".to_string(),
            "REQUEST: [HUMAN_ONLY] Which of the two pager modules is the one in production?".to_string(),
            "REQUEST: Install ripgrep to search faster? INSTALL_COMMAND_JSON: \"brew install ripgrep\"".to_string(),
        ] {
            assert_eq!(f.review(&reply), None, "{reply}");
        }
    }

    #[test]
    fn running_a_read_only_command_again_is_sent_back() {
        let events = worked(TASK, &["git status --short", "cat src/pager.rs"]);
        let f = focus(&events, "qwen", true).unwrap();
        let drift = f.review(&boxed("cat  src/pager.rs")).unwrap();
        assert_eq!(drift, Drift::Repeat("cat src/pager.rs".into()));
        assert!(drift.correction().contains("`cat src/pager.rs` again") && drift.correction().contains("Write your reply again now."));
        assert_eq!(f.review(&boxed("cd src && cat pager.rs")), None, "another folder is another command");
        // A command that was posted but never ran has no output to reuse.
        let mut unrun = events.clone();
        unrun.push(ev("q9", "qwen", &boxed("wc -l src/pager.rs")));
        assert_eq!(focus(&unrun, "qwen", true).unwrap().review(&boxed("wc -l src/pager.rs")), None);
        // After a change the same read shows something new, and tests are run as often as needed.
        let mut edited = worked(TASK, &["cat src/pager.rs", "sed -i 's/a/b/' src/pager.rs", "cargo test pager"]);
        let f = focus(&edited, "qwen", true).unwrap();
        assert_eq!((f.looks, f.acted), (0, true));
        assert_eq!(f.review(&boxed("cat src/pager.rs")), None);
        assert_eq!(f.review(&boxed("cargo test pager")), None);
        // A change earlier in the same reply makes the same read a new look, for the check and
        // for what is held after a second try.
        let f = focus(&worked(TASK, &["git diff"]), "qwen", true).unwrap();
        let edit_then_look = format!("{}\n{}", boxed("sed -i 's/a/b/' src/pager.rs"), boxed("git diff"));
        assert_eq!(f.review(&edit_then_look), None);
        assert_eq!(f.hold(&edit_then_look), None);
        assert!(f.review(&format!("{}\n{}", boxed("git diff"), boxed("sed -i 's/a/b/' src/pager.rs"))).is_some(), "before the change it is a repeat");
        // A new message from the human starts the count again.
        edited = worked(TASK, &["cat src/pager.rs"]);
        edited.push(ev("h2", "human", "Look at that file once more, I just changed it by hand"));
        assert_eq!(focus(&edited, "qwen", true).unwrap().review(&boxed("cat src/pager.rs")), None);
    }

    #[test]
    fn task_change_instructions_come_from_human_prose_outside_examples() {
        let ask = |text: &str| quote_task_examples(&[ev("ask", "human", text)], "qwen", "TASK: done #1");
        assert_eq!(ask("~~~text\nNo task changes.\n~~~\nFinish #1."), None);
        let after = "```bash\nsample\n````\nNo task changes.";
        assert_eq!(ask(after).as_deref(), Some("> TASK: done #1"));
    }

    #[test]
    fn no_task_changes_preserves_fenced_samples_and_quotes_the_actual_line() {
        let ask = ev("ask", "human", "No task changes.");
        let example = "~~~text\r\nTASK: take Example\r\n~~~\r\n";
        let reply = format!("{example}TASK: done #1");
        let shown = quote_task_examples(&[ask], "qwen", &reply).unwrap();
        assert_eq!(shown, format!("{example}> TASK: done #1"));
        assert!(crate::tasks::task_lines(&shown).is_empty());
    }

    #[test]
    fn task_examples_and_explicit_no_change_requests_cannot_move_the_board() {
        let unwrapped = "TASK: done #7";
        let example = "Copy the following text exactly, preserving every line break:\n```text\nTASK: done #7\n```";
        let check = |task: &str, reply: &str| quote_task_examples(&[ev("ask", "human", task)], "qwen", reply);
        let quoted = check(example, unwrapped).unwrap();
        assert_eq!(quoted, "> TASK: done #7");
        assert!(crate::tasks::task_lines(&quoted).is_empty());
        let reply = "Notes\r\n  task: take #7\r\nTASK: hand #8 to Claude\n```text\nTASK: done #9\n```";
        let held = check("Report progress. No task changes.", reply).unwrap();
        assert_eq!(held, "Notes\r\n>   task: take #7\r\n> TASK: hand #8 to Claude\n```text\nTASK: done #9\n```");
        assert!(crate::tasks::task_lines(&held).is_empty());
        for task in ["Finish #7.", "No task updates?", "> No task changes.", "```text\nNo task changes.\n```\nFinish #7."] {
            assert_eq!(check(task, unwrapped), None, "{task}");
        }
        assert_eq!(check(example, "```text\nTASK: done #7\n```"), None);
        let claim = "Task #6 is still in progress. Take task #6.";
        let wrong = "TASK: done 6";
        assert_eq!(check(claim, wrong).as_deref(), Some("> TASK: done 6"));
        assert_eq!(check("Claim task #6.", "TASK: finished #006.").as_deref(), Some("> TASK: finished #006."));
        assert_eq!(check(claim, "TASK: take #6"), None);
        assert_eq!(check("Take task #6. Finish the changes.", wrong), None);
        assert_eq!(check("Please finish task #6.", wrong), None);
        let mut harness = ev("h", "human", example);
        harness.harness = true;
        assert!(quote_task_examples(&[harness], "qwen", unwrapped).is_none());
        assert!(quote_task_examples(&[ev("a", "claude", example)], "qwen", unwrapped).is_none());
    }

    #[test]
    fn a_batch_spends_each_closed_task_once_even_when_replayed_separately() {
        let mut events = worked(TASK, &["cat first.md"]);
        events.push(ev("close", "qwen", "TASK: done #4\nTASK: done #5"));
        assert_eq!(focus(&events, "qwen", true).unwrap().looks, 0);
        for n in 0..LOOK_LIMIT {
            let id = format!("later{n}");
            events.push(ev(&id, "qwen", &boxed(&format!("cat page{n}.md"))));
            events.push(ev(&format!("receipt{n}"), "human", &format!("Ran command from Qwen's message (exit 0, succeeded, 0.1 s):\n```text\nok\n```\n{}", runcmd::reference(&id, 0))));
        }
        for (n, line) in ["TASK: done #5", "TASK: blocked 005. - waiting", "TASK: hand #04 to Claude", "TASK: take #6", "```text\nTASK: done #6\n```"].iter().enumerate() {
            events.push(ev(&format!("again{n}"), "qwen", line));
            assert_eq!(focus(&events, "qwen", true).unwrap().looks, LOOK_LIMIT, "{line}");
        }
        events.push(ev("new", "qwen", "TASK: done #5\nTASK: done #6"));
        assert_eq!(focus(&events, "qwen", true).unwrap().looks, 0);
    }

    #[test]
    fn closing_a_task_starts_the_count_of_looks_again_once() {
        let commands = ["git status --short", "ls src", "cat src/pager.rs", "cat src/lib.rs", "cat src/main.rs", "ls tests"];
        let next = boxed("cat docs/paging.md");
        let mut events = worked(TASK, &commands);
        assert_eq!(focus(&events, "qwen", true).unwrap().review(&next), Some(Drift::Looking(7)));
        // An answer in words alone does not: look, talk, look would have no end.
        events.push(ev("a-talk", "qwen", "Still reading; the bound looks wrong somewhere."));
        assert_eq!(focus(&events, "qwen", true).unwrap().review(&next), Some(Drift::Looking(7)));
        // Taking a task does not either: a task can be taken again and again.
        events.push(ev("a-take", "qwen", "TASK: take #4"));
        assert_eq!(focus(&events, "qwen", true).unwrap().review(&next), Some(Drift::Looking(7)));
        // Closing one does, and the next task has its own six.
        events.push(ev("a-done", "qwen", "The bound on line 44 is one short.\nTASK: done #4"));
        let f = focus(&events, "qwen", true).unwrap();
        assert_eq!(f.looks, 0);
        assert_eq!(f.review(&next), None);
        assert!(f.review(&boxed("cat src/pager.rs")).is_some(), "what was read before the task closed is still a repeat");
        // The same line again buys nothing.
        let more = ["cat a.md", "cat b.md", "cat c.md", "cat d.md", "cat e.md", "cat f.md"];
        for (n, command) in more.iter().enumerate() {
            let id = format!("b{n}");
            events.push(ev(&id, "qwen", &boxed(command)));
            events.push(ev(&format!("r{n}"), "human", &format!("Ran command from Qwen's message (exit 0, succeeded, 0.1 s):\n```text\nok\n```\n{}", runcmd::reference(&id, 0))));
        }
        assert_eq!(focus(&events, "qwen", true).unwrap().looks, 6);
        events.push(ev("a-again", "qwen", "TASK: done #4"));
        assert_eq!(focus(&events, "qwen", true).unwrap().review(&next), Some(Drift::Looking(7)));
        // A line inside a code block is an example, not a closed task.
        events.push(ev("a-fenced", "qwen", "```text\nTASK: done #5\n```"));
        assert_eq!(focus(&events, "qwen", true).unwrap().review(&next), Some(Drift::Looking(7)));
        // Handing a different task on closes it for this AI.
        events.push(ev("a-hand", "qwen", "TASK: hand #5 to @claude"));
        assert_eq!(focus(&events, "qwen", true).unwrap().review(&next), None);
    }

    #[test]
    fn looking_without_end_is_sent_back_and_then_held() {
        let commands = ["git status --short", "ls src", "cat src/pager.rs", "cat src/lib.rs", "cat src/main.rs", "ls tests"];
        let f = focus(&worked(TASK, &commands[..5]), "qwen", true).unwrap();
        assert_eq!(f.review(&boxed("ls tests")), None, "the sixth look is still allowed");
        assert!(f.brief().contains("already run 5 read-only commands") && f.brief().contains("`cat src/main.rs`"));
        assert_eq!(
            f.review(&format!("{}\n{}", boxed("ls tests"), boxed("cat Cargo.toml"))),
            Some(Drift::Looking(7)),
            "several looks in one reply count one each"
        );
        let f = focus(&worked(TASK, &commands), "qwen", true).unwrap();
        assert!(f.brief().contains("used all 6 read-only commands"));
        let again = boxed("cat tests/pager.rs");
        assert_eq!(f.review(&again), Some(Drift::Looking(7)));
        assert_eq!(f.review(&boxed("sed -i 's/pages - 1/pages/' src/pager.rs")), None, "acting is always allowed");
        assert_eq!(f.review("The bound on line 44 is one short; change `pages - 1` to `pages`."), None);
        // The second try looks again: the command is shown but can no longer run.
        let first = AgentReply { text: again.clone(), usage: None, model: None };
        let second = AgentReply { text: format!("I need one more file.\n{again}"), usage: None, model: Some("qwen2.5-coder".into()) };
        let posted = f.settle(first, Ok(second)).unwrap();
        assert!(posted.text.starts_with("I need one more file.\n```text\ncat tests/pager.rs\n```\n\n[Consilium focus] 1 command above was not run"));
        assert!(posted.text.contains("this request has had 6 read-only commands"));
        assert_eq!(posted.model.as_deref(), Some("qwen2.5-coder"));
        assert!(runcmd::fenced_blocks(&posted.text).iter().all(|block| runcmd::shell_for(&block.lang).is_none()));
        // A request for a survey gets twice the room.
        let survey = focus(&worked("Give me an overview of the whole project", &commands), "qwen", true).unwrap();
        assert_eq!(survey.review(&again), None);
        assert_eq!(survey.review(&boxed("ls -R")), None);
    }

    #[test]
    fn reading_the_whole_project_is_sent_back_unless_that_is_the_request() {
        let f = focus(&[ev("h1", "human", TASK)], "qwen", true).unwrap();
        let drift = f.review(&boxed("find . -type f")).unwrap();
        assert_eq!(drift, Drift::Survey("find . -type f".into()));
        assert!(drift.correction().contains("far more of the project"));
        assert_eq!(f.review(&boxed("grep -rn \"last page\" src")), None);
        let held = f.hold(&format!("{}\n{}", boxed("ls -R"), boxed("cat src/pager.rs"))).unwrap();
        assert!(held.starts_with("```text\nls -R\n```\n```bash\ncat src/pager.rs\n```\n\n[Consilium focus] 1 command above was not run: it lists"), "{held}");
    }

    #[test]
    fn handing_the_work_back_as_questions_is_sent_back() {
        let f = focus(&[ev("h1", "human", TASK)], "qwen", true).unwrap();
        for (reply, count) in [
            ("Which file is the pager in?\nWhat language is the project written in?", 2),
            ("REQUEST: Should I use tabs?\nREQUEST: Should I add tests?", 2),
            ("REQUEST: Which branch should I use?", 1),
            ("Could you provide the contents of src/pager.rs so I can look at it.", 1),
            (
                "Here is my plan. First I will open the pager module and read the loop that walks the pages. Then I will correct \
the bound so the last page is included, and after that I will run the pager tests to make sure nothing else broke along the way. \
Finally I will commit the change on a branch of my own with a clear message, so that it is easy to review and to merge later. \
Shall I proceed with these changes?",
                1,
            ),
        ] {
            assert_eq!(f.review(reply), Some(Drift::Asking(count)), "{reply}");
        }
        assert!(f.review("REQUEST: a\nREQUEST: b").unwrap().correction().contains("asks the human 2 things"));
        // A question beside real work, an answer that closes with an offer, and a report of
        // finished work are all fine.
        assert_eq!(f.review(&format!("Is this the file?\n{}", boxed("sed -n '40,50p' src/pager.rs"))), None);
        let asked = focus(&[ev("h1", "human", "What does the pager module in this project do?")], "qwen", true).unwrap();
        assert_eq!(asked.review("It splits a result list into pages. Want an example?"), None);
        let done = focus(&worked(TASK, &["sed -i 's/pages - 1/pages/' src/pager.rs"]), "qwen", true).unwrap();
        assert_eq!(done.review("Fixed the bound in src/pager.rs. Would you like me to add a test for it?"), None);
        // Nothing to hold a reply to: a greeting, or a request to be asked.
        assert_eq!(focus(&[ev("h1", "human", "hello there")], "qwen", true).unwrap().review("Hi! How can I help?"), None);
        let interview = focus(&[ev("h1", "human", "Ask me what you need to know before you plan the migration")], "qwen", true).unwrap();
        assert_eq!(interview.review("Which database do you use?\nHow large is it?"), None);
        // Without a project folder a plan can't simply be started, so only bare questions count.
        let chat = focus(&[ev("h1", "human", TASK)], "qwen", false).unwrap();
        assert!(!chat.brief().contains("One step per message"));
        assert_eq!(chat.review("What is the file called?"), Some(Drift::Asking(1)));
    }

    #[test]
    fn a_plan_in_place_of_the_work_and_a_message_sent_twice_are_sent_back() {
        let plan = format!("I will start by studying the pager. {}", "After that I will carefully consider each of the options in turn. ".repeat(14));
        let f = focus(&[ev("h1", "human", TASK)], "qwen", true).unwrap();
        let drift = f.review(&plan).unwrap();
        assert!(matches!(drift, Drift::Rambling(words) if words > 130), "{drift:?}");
        assert!(drift.correction().contains("Do the first step now") && drift.correction().contains("BEYOND:"));
        assert_eq!(f.review(&format!("{plan}\n{}", boxed("grep -n page_count src/pager.rs"))), None, "text beside a step is only long");
        // Text is the work when text was asked for, when there is no project, and after the change.
        for task in ["Explain how the pager decides the page count", "Write a summary of what src/pager.rs does for the docs"] {
            assert_eq!(focus(&[ev("h1", "human", task)], "qwen", true).unwrap().review(&plan), None, "{task}");
        }
        assert_eq!(focus(&[ev("h1", "human", TASK)], "qwen", false).unwrap().review(&plan), None);
        // The order is read by whole word: "latest" is not "test", "support" is not "port",
        // "credit" is not "edit", and "the build" is the thing, not an order to build.
        for task in [
            "The latest numbers on the credit screen look odd to me today",
            "We support three export formats and the build is slow on my laptop",
            "Can you see why the latest export looks wrong?",
        ] {
            assert!(!focus(&[ev("h1", "human", task)], "qwen", true).unwrap().wants_changes(), "{task}");
        }
        for task in [TASK, "Please run the pager tests", "The last page is missing. Build it again and test the pager", "Can you add a page count to the footer?"] {
            assert!(focus(&[ev("h1", "human", task)], "qwen", true).unwrap().wants_changes(), "{task}");
        }
        let done = focus(&worked(TASK, &["sed -i 's/pages - 1/pages/' src/pager.rs"]), "qwen", true).unwrap();
        assert_eq!(done.review(&plan), None);
        // The same message again, case and spacing aside, but not a short "Done." and not a command.
        let mut events = vec![ev("h1", "human", TASK), ev("q1", "qwen", "I looked at the pager and the bound on line 44 is one short.")];
        let f = focus(&events, "qwen", true).unwrap();
        let drift = f.review("I looked at the  pager and the bound on line 44 is ONE short.").unwrap();
        assert_eq!(drift, Drift::Echo);
        assert!(drift.correction().contains("Don't repeat yourself"));
        assert_eq!(f.review("The bound on line 44 is one short; I changed it."), None);
        events.push(ev("q2", "qwen", "Done."));
        events.push(ev("q3", "qwen", &boxed("cargo test pager")));
        let f = focus(&events, "qwen", true).unwrap();
        assert_eq!(f.review("Done."), None);
        assert_eq!(f.review(&boxed("cargo test pager")), None, "tests are run as often as needed");
    }

    #[test]
    fn a_task_beyond_a_local_model_goes_to_a_cloud_ai_with_the_reason() {
        use crate::tasks::{Board, Effort, Priority, Status, Task};
        let task = |id, owner: Option<&str>, status| Task {
            id, title: format!("Task {id}"), owner: owner.map(str::to_string), status,
            priority: Priority::Normal, effort: Effort::Normal, note: None, by: "human".into(), updated: 0,
        };
        let board = Board {
            tasks: vec![task(3, Some("claude"), Status::Doing), task(4, Some("qwen"), Status::Doing), task(5, None, Status::Todo)],
            ..Board::default()
        };
        let reply = "I can't finish this one.\nBEYOND: it needs the internet to download the font files\nTASK: take #5";
        assert!(says_beyond(reply) && !says_beyond("Nothing is beyond me.") && !says_beyond("```text\nBEYOND: quoted\n```"));
        let f = focus(&[ev("h1", "human", TASK)], "qwen", true).unwrap();
        assert_eq!(f.review(reply), None, "saying so is never drift");
        assert_eq!(f.review("BEYOND: Which font do you want? Which size? Which weight?"), None);
        // Its commands are still held to the limits: a repeat beside a BEYOND line is sent back.
        let looked = focus(&worked(TASK, &["cat src/pager.rs"]), "qwen", true).unwrap();
        let again = format!("BEYOND: too large for me\n{}", boxed("cat src/pager.rs"));
        assert_eq!(looked.review(&again), Some(Drift::Repeat("cat src/pager.rs".into())));
        assert!(looked.hold(&again).unwrap().contains("```text\ncat src/pager.rs"));
        // Working the board, the task this AI is doing goes to the cloud AI, which is told why.
        let handed = hand_over(reply, "qwen", &board, Some("claude"), true, None).unwrap();
        assert!(handed.starts_with(reply));
        assert!(handed.ends_with(
            "\nTASK: hand #4 to @claude\n@claude #4 is beyond a local model (it needs the internet to download the font files). It is yours when you can take it."
        ), "{handed}");
        let ops = crate::tasks::task_lines(&handed);
        assert!(ops.contains(&crate::tasks::Op::Hand { task: "#4".into(), to: "@claude".into() }), "{ops:?}");
        assert!(ops.contains(&crate::tasks::Op::Take { task: "#5".into() }), "and the next task is taken in the same reply");
        let unfinished = format!("{reply}\n```bash\necho partial");
        for cloud in [Some("claude"), None] {
            let shown = hand_over(&unfinished, "qwen", &board, cloud, true, None).unwrap();
            assert!(shown.ends_with(&unfinished));
            assert!(crate::tasks::task_lines(&shown).iter().any(|op| matches!(
                op, crate::tasks::Op::Hand { task, .. } | crate::tasks::Op::Block { task, .. } if task == "#4"
            )));
            assert!(!runcmd::fenced_blocks(&shown).last().unwrap().closed);
        }
        let mut multiple = board.clone();
        multiple.tasks.push(task(6, Some("qwen"), Status::Doing));
        for cloud in [None, Some("claude")] {
            let ambiguous = hand_over(reply, "qwen", &multiple, cloud, true, None).unwrap();
            assert_eq!(crate::tasks::task_lines(&ambiguous), crate::tasks::task_lines(reply));
            let capped = check_gave_up("cargo check", RETRY_CAP, "type error", Some(6));
            let mixed = format!("TASK: blocked #4 - waiting for review\n{capped}");
            let resolved = hand_over(&mixed, "qwen", &multiple, cloud, true, None).unwrap();
            assert!(matches!(crate::tasks::task_lines(&resolved).as_slice(),
                [crate::tasks::Op::Block { task: first, .. }, crate::tasks::Op::Hand { task, .. } | crate::tasks::Op::Block { task, .. }]
                    if first == "#4" && task == "#6"));
            let already = format!("TASK: blocked Task 6 - waiting for review\n{capped}");
            assert_eq!(hand_over(&already, "qwen", &multiple, cloud, true, None), Some(already));
        }
        // After a request of the human's own, the thing beyond it is that request: the task this
        // AI happens to be doing stays where it is.
        let asked = hand_over(reply, "qwen", &board, Some("claude"), false, None).unwrap();
        assert!(!asked.contains("TASK: hand") && asked.ends_with("@claude this request is beyond a local model (it needs the internet to download the font files). Please take it when you can."), "{asked}");
        // A task it names is handed whichever round this is; a finished one, or one that is
        // someone else's, is never moved or called anyone's.
        assert!(hand_over("BEYOND: #5 - needs a design decision", "qwen", &board, Some("gpt"), false, None).unwrap().contains("TASK: hand #5 to @gpt"));
        let mut finished = board.clone();
        finished.tasks[1].status = Status::Done;
        let none = hand_over("BEYOND: #4: too large", "qwen", &finished, Some("claude"), true, None).unwrap();
        assert!(!none.contains("TASK:") && none.contains("@claude this request is beyond a local model (too large)"));
        let theirs = hand_over("BEYOND: #3 is too large", "qwen", &board, Some("gpt"), true, None).unwrap();
        assert!(!theirs.contains("TASK:") && !theirs.contains("#3 is beyond") && theirs.contains("@gpt this request is beyond a local model"), "{theirs}");
        // Failed checks differ from ordinary questions. No fallback request or handover log
        // for an ambiguous, missing, reassigned, completed or unowned reservation.
        use crate::tasks::CheckHandoff;
        let reserved = |id| CheckHandoff::Reserved { id, binding: "issued".into() };
        for guard in [CheckHandoff::Unresolved, reserved(99), reserved(3), reserved(4), reserved(5)] {
            assert_eq!(hand_over(reply, "qwen", &finished, Some("gpt"), true, Some(&guard)), None, "{guard:?}");
        }
        // Without a cloud AI the board says why, and the human is told.
        let alone = hand_over(reply, "qwen", &board, None, true, None).unwrap();
        assert!(alone.contains("\nTASK: blocked #4 - beyond a local model: it needs the internet to download the font files"));
        assert!(alone.ends_with("Add one, or do this part yourself."));
        // A hand-off the model wrote itself is left as it wrote it: not doubled, and nobody else
        // is told the task is theirs.
        let own = "BEYOND: no network\nTASK: hand #4 to @gpt";
        assert_eq!(hand_over(own, "qwen", &board, Some("claude"), true, None).as_deref(), Some(own));
        assert_eq!(hand_over("All good.", "qwen", &board, Some("claude"), true, None), None);
        assert_eq!(beyond_in("beyond: #12").unwrap(), (Some(12), "no reason given".to_string()));
    }

    #[test]
    fn the_second_try_decides_what_is_posted() {
        let f = focus(&worked(TASK, &["cat src/pager.rs"]), "qwen", true).unwrap();
        let usage = |tokens| Some(store::TokenUsage { output_tokens: tokens, total_tokens: tokens, ..Default::default() });
        let first = || AgentReply { text: boxed("cat src/pager.rs"), usage: usage(10), model: Some("m".into()) };
        let fixed = AgentReply { text: boxed("sed -i 's/a/b/' src/pager.rs"), usage: usage(7), model: Some("m".into()) };
        let posted = f.settle(first(), Ok(fixed.clone())).unwrap();
        assert_eq!(posted.text, fixed.text, "a second try on the request is posted untouched");
        assert_eq!(posted.usage.unwrap().total_tokens, 17, "both tries are counted");
        // The second try failed: the first reply is posted, with its repeat held.
        let posted = f.settle(first(), Err("Qwen: request failed (HTTP 500)".into())).unwrap();
        assert!(posted.text.starts_with("```text\ncat src/pager.rs\n```") && posted.text.contains("the same command already ran for this request"));
        assert_eq!(posted.usage.unwrap().total_tokens, 10);
        assert_eq!(f.settle(first(), Err("stopped".into())).unwrap_err(), "stopped", "Stop still stops");
        // Questions are never rewritten: a second try that still asks is the model's real answer.
        let asks = AgentReply { text: "REQUEST: Which branch should I use?".into(), usage: None, model: None };
        assert_eq!(f.settle(first(), Ok(asks.clone())).unwrap().text, asks.text);
    }

    #[test]
    fn the_brief_ends_the_prompt_with_the_request() {
        let f = focus(&[ev("h1", "human", TASK)], "qwen", true).unwrap();
        let brief = f.brief();
        assert!(brief.starts_with("\n\nFOCUS (from Consilium, for this reply)\nYour job is the newest request from the human:"));
        assert!(brief.contains(TASK) && brief.contains("One step per message") && !brief.contains("read-only commands"));
        let long = format!("Rewrite the pager. {}", "Details follow. ".repeat(200));
        let brief = focus(&[ev("h1", "human", &long)], "qwen", true).unwrap().brief();
        assert!(brief.contains("Excerpt only.") && brief.chars().count() < TASK_CHARS + 900);
    }

    #[test]
    fn late_peer_handoff_survives_a_small_local_window_without_changing_the_assignment() {
        let details = [
            "Status: #1 unfinished", "Files: src/rate.rs", "Artifacts: reports/cents-713.log",
            "Tests: rounds_half_up failed, expected 105 got 104", "Blocker: cent rounding",
            "Next: rerun cargo test rounds_half_up",
        ];
        let report = format!(
            "Review task #1 only.\n{}\n{}\nTASK: hand #1 to @qwen",
            "Repeated calculation π. ".repeat(80), details.join("\n")
        );
        let mut event = ev("s1", "claude", &report);
        event.to = vec!["qwen".into()];
        let f = focus(&[event], "qwen", false).unwrap();
        assert_eq!(f.task, report);
        assert_eq!(f.explicit_task_numbers(), HashSet::from([1]));
        let brief = f.brief();
        let quote = brief.split("\"\"\"").nth(1).unwrap().trim();
        assert!(quote.starts_with("Review task #1 only."));
        assert!(quote.chars().count() <= TASK_CHARS);
        assert!(!quote.contains("TASK: hand"));
        let (_, fitted) = crate::apiagent::fit_to_window(
            &"rules ".repeat(1300), &format!("{}{brief}", "history ".repeat(1500)), 4096,
        );
        for field in details {
            assert!(quote.contains(field), "missing {field}");
            assert!(fitted.contains(field), "trimmed {field}");
        }
    }

    #[test]
    fn peer_handoff_does_not_promote_human_text_examples_or_other_members_requests() {
        let prefix = "ordinary details ".repeat(70);
        let example = "Status: sample\nTests: unverified example";
        for (sender, harness, text) in [
            ("human", false, format!("{prefix}\n{example}")),
            ("human", true, format!("{prefix}\n{example}")),
            ("claude", false, format!("{prefix}\n~~~text\n{example}\n~~~")),
            ("claude", false, format!("{prefix}\n```text\n{example}\n```")),
            ("claude", false, format!("{prefix}\n    Status: sample\n    Tests: unverified example")),
        ] {
            let mut request = ev("s1", sender, &text);
            request.to = vec!["qwen".into()];
            request.harness = harness;
            let f = focus(&[request], "qwen", false).unwrap();
            assert!(!f.brief().contains("unverified example"));
        }
        let mut other = ev("s2", "claude", &format!("{prefix}\n{example}"));
        other.to = vec!["gemini".into()];
        assert!(focus(&[other], "qwen", false).is_none());
        let mut short = ev("s3", "claude", example);
        short.to = vec!["qwen".into()];
        assert!(focus(&[short], "qwen", false).unwrap().brief().contains(example));
    }

    #[test]
    fn handoff_excerpt_masks_late_secrets_and_skips_conflicting_reports() {
        let prefix = "Review task #1. ".repeat(70);
        let brief = |tail: &str| {
            let mut event = ev("s1", "claude", &format!("{prefix}\n{tail}"));
            event.to = vec!["qwen".into()];
            focus(&[event], "qwen", false).unwrap().brief()
        };
        let key = ["api", "_key", "=fixture-value-123"].concat();
        let masked = brief(&format!("Status: failing\nBlocker: {key}"));
        assert!(masked.contains("Blocker: api_key=[REDACTED value]"));
        assert!(!masked.contains("fixture-value-123"));
        let ambiguous = brief("Status: #1 waiting\nFiles: first.rs\nStatus: #2 done\nTests: passed");
        assert!(!ambiguous.contains("first.rs") && !ambiguous.contains("Tests: passed"));
        let fenced = brief("Status: failing\nTests: failed\n~~~~text\n~~~\nTests: passed\n~~~~");
        assert!(fenced.contains("Tests: failed") && !fenced.contains("Tests: passed"));
    }

    #[test]
    fn local_instructions_are_short_and_carry_only_what_the_request_needs() {
        let members = vec!["qwen".to_string(), "claude".to_string()];
        let ctx = Context {
            members: &members,
            workspace: Some("/proj"),
            access: Access::Chat,
            memory: Some("- The human prefers small commits"),
            project_notes: Some("Build with npm run build."),
            read_attachments: false,
        };
        let f = focus(&[ev("h1", "human", TASK)], "qwen", true).unwrap();
        let s = system("qwen", &ctx, Some(&f), "linux", true);
        assert!(s.starts_with("You are ") && s.contains("Claude (@claude)"));
        assert!(s.contains("```bash box") && s.contains("in /proj") && s.contains("by itself") && s.contains("sed -n with the actual file and line range"));
        assert!(!s.contains("fix-login") && !s.contains("path/to/file"));
        assert!(s.contains("never switch another AI's dirty worktree"));
        assert!(s.contains("Build with npm run build.") && s.contains("The human prefers small commits"));
        assert!(s.contains("BEYOND:") && f.brief().contains("BEYOND:"));
        for absent in ["REQUEST:", "WITHDRAW:", "Generative materials", "WAIT: ci", "ADD_AI", "Offline Consilium updates", "WORKSPACE: open", "REMEMBER:", "Window control"] {
            assert!(!s.contains(absent), "{absent} is not part of this request");
        }
        // Small models reach for REQUEST: first when it is offered, so nothing they read offers it.
        assert!(!f.brief().contains("REQUEST:") && !Drift::Asking(1).correction().contains("REQUEST:"));
        let full = prompt::system("qwen", &ctx);
        assert!(s.chars().count() * 2 < full.chars().count(), "{} of {} characters", s.chars().count(), full.chars().count());
        assert!(s.chars().count() < 3_600, "{} characters", s.chars().count());
        // A capability's instructions come with a request about it.
        let about = |task: &str| system("qwen", &ctx, focus(&[ev("h1", "human", task)], "qwen", true).as_ref(), "windows", false);
        let diagram = about("Draw me a diagram of how the pager fits together");
        assert!(diagram.contains("Generative materials") && diagram.contains("```powershell box") && diagram.contains("clicks Run"));
        assert!(about("Prepare the offline update for Consilium").contains("npm run update:offline"));
        assert!(about("Show me a preview of docs/index.html beside the chat").contains("WORKSPACE: open"));
        assert!(about("From now on remember that we deploy on Fridays").contains("REMEMBER:"));
        // Without a project folder there is nothing to act on.
        let chat = Context { workspace: None, ..ctx };
        let s = system("qwen", &chat, None, "linux", false);
        assert!(s.contains("You have no tools here") && !s.contains("WORKING ON THE PROJECT"));
    }
    /// The request, then each command as a message from `qwen` with a report that it passed or
    /// failed with `output`.
    fn tried(task: &str, runs: &[(&str, Option<&str>)]) -> Vec<Event> {
        let mut events = vec![ev("h1", "human", task)];
        for (n, (command, failure)) in runs.iter().enumerate() {
            let id = format!("q{n}");
            events.push(ev(&id, "qwen", &boxed(command)));
            let (status, output) = match failure {
                Some(output) => ("exit 101, failed", *output),
                None => ("exit 0, succeeded", "ok"),
            };
            events.push(ev(
                &format!("r{n}"),
                "human",
                &format!("Ran command from Qwen's message ({status}, 0.1 s):\n```text\n{output}\n```\n{}", runcmd::reference(&id, 0)),
            ));
        }
        events
    }

    #[test]
    fn local_command_receipts_prevent_early_checks_even_after_an_earlier_edit() {
        let events = tried(TASK, &[("touch fixed", None)]);
        let active = focus(&events, "qwen", true).unwrap();
        let done = "TASK: done #4";
        assert!(active.reports_finished(done));
        let pending = format!("{done}\n{}", boxed("cargo test"));
        assert!(!active.reports_finished(&pending));
        assert!(!active.reports_finished(&format!("{done}\n```mcp\n{{}}\n```")));
        assert!(active.reports_finished(&format!("{done}\n```text\ncargo test\n```")));

        let plan = active.in_mode(Mode::Plan);
        let proposal = AgentReply { text: pending, usage: None, model: None };
        let held = plan.settle(proposal.clone(), Ok(proposal)).unwrap();
        assert!(held.text.contains("not run: this request is in plan mode"), "{}", held.text);
        assert!(crate::tasks::task_lines(&held.text).is_empty(), "{}", held.text);
    }

    #[test]
    fn plan_mode_reads_and_plans_and_never_runs_a_change() {
        let events = vec![ev("h1", "human", TASK)];
        let plan = focus(&events, "qwen", true).unwrap().in_mode(Mode::Plan);
        assert!(plan.brief().contains("PLAN MODE"), "{}", plan.brief());
        // Reading is the job; a long plan is the answer, not rambling.
        assert_eq!(plan.review(&boxed("grep -n last_page src/pager.rs")), None);
        let long_plan = "Change `src/pager.rs` so `last_page` rounds up. ".repeat(30);
        assert_eq!(plan.review(&long_plan), None);
        assert!(matches!(focus(&events, "qwen", true).unwrap().review(&long_plan), Some(Drift::Rambling(_))));
        // A change, a build or a test is sent back, and held if it comes again.
        for command in ["sed -i 's/pages - 1/pages/' src/pager.rs", "cargo test pager", "echo fixed > notes.txt"] {
            let drift = plan.review(&boxed(command)).unwrap_or_else(|| panic!("allowed: {command}"));
            assert!(matches!(drift, Drift::Changing(_)), "{drift:?}");
            assert!(drift.correction().contains("plan mode"), "{}", drift.correction());
        }
        let reply = format!("Reading, then fixing.\n{}\n{}", boxed("grep -n last_page src/pager.rs"), boxed("sed -i 's/pages - 1/pages/' src/pager.rs"));
        let first = AgentReply { text: reply.clone(), usage: None, model: None };
        let settled = plan.settle(first.clone(), Ok(AgentReply { text: reply, usage: None, model: None })).unwrap().text;
        assert!(settled.contains("```bash\ngrep -n last_page src/pager.rs") && settled.contains("```text\nsed -i"), "{settled}");
        assert!(settled.contains("1 command above was not run: this request is in plan mode"), "{settled}");
        // Nothing was changed, so there is no work to check.
        assert!(!plan.reports_finished("The plan is above."));

        // A request names its own mode, whatever Settings says.
        let asked = focus(&[ev("h1", "human", "@qwen /plan how should the pager round up?")], "qwen", true).unwrap();
        assert!(asked.review(&boxed("cargo build")).is_some());
        assert!(asked.clone().in_mode(Mode::Code).review(&boxed("cargo build")).is_some());
        let coding = focus(&[ev("h1", "human", "/code fix the pager rounding in src/pager.rs")], "qwen", true).unwrap().in_mode(Mode::Plan);
        assert_eq!(coding.review(&boxed("sed -i 's/pages - 1/pages/' src/pager.rs")), None);
        assert_eq!(Mode::parse("Architect"), Some(Mode::Plan));
        assert_eq!(Mode::parse("fast"), None);
    }

    #[test]
    fn debug_mode_wants_the_failure_seen_before_a_file_changes() {
        let edit = "sed -i 's/pages - 1/pages/' src/pager.rs";
        let fresh = focus(&[ev("h1", "human", TASK)], "qwen", true).unwrap().in_mode(Mode::Debug);
        assert!(fresh.brief().contains("DEBUG MODE: first run the failing command"), "{}", fresh.brief());
        // Looking and running the test are the way in; an edit is not, by any route.
        assert_eq!(fresh.review(&boxed("grep -n last_page src/pager.rs")), None);
        assert_eq!(fresh.review(&boxed("cargo test pager")), None);
        for command in [edit, "echo fixed > src/pager.rs", "git apply fix.patch", "cargo test pager && git commit -am fix"] {
            assert!(matches!(fresh.review(&boxed(command)), Some(Drift::Unreproduced(_))), "allowed: {command}");
        }
        let both = format!("{}\n{}", boxed("cargo test pager"), boxed(edit));
        let settled = fresh.settle(AgentReply { text: both.clone(), usage: None, model: None }, Ok(AgentReply { text: both, usage: None, model: None })).unwrap().text;
        assert!(settled.contains("```bash\ncargo test pager") && settled.contains("```text\nsed -i"), "{settled}");
        assert!(settled.contains("debug mode and nothing has been seen to fail yet"), "{settled}");

        // Once the test has failed, the fix is allowed and the brief says what comes next.
        let seen = focus(&tried(TASK, &[("cargo test pager", Some("test pager::last ... FAILED"))]), "qwen", true).unwrap().in_mode(Mode::Debug);
        assert_eq!(seen.review(&boxed(edit)), None);
        assert!(seen.brief().contains("change only what the error names"), "{}", seen.brief());
        // In code mode the same edit was never in question.
        assert_eq!(focus(&[ev("h1", "human", TASK)], "qwen", true).unwrap().review(&boxed(edit)), None);
    }

    #[test]
    fn one_check_typed_three_ways_still_reaches_the_cap() {
        for (a, b) in [
            ("npm run test", "npm test"),
            ("npm t -- --watch=false", "npm test -- --watch=false"),
            ("cargo t pager 2>&1 | tail -20", "cargo test pager"),
            ("cargo  test pager", "cargo test pager"),
            ("cargo\tbuild  -p ui", "cargo b -p ui"),
            ("cargo check\t-p core", "cargo c -p core"),
            ("pytest   tests/unit", "python -m pytest tests/unit"),
            ("yarn  test  -t match", "yarn run test -t match"),
            ("pnpm   lint", "pnpm run lint"),
            ("python3 -m pytest tests/test_pager.py", "pytest tests/test_pager.py"),
            ("pnpm run lint", "pnpm lint"),
            ("cargo test pager | tee out.log", "cargo test pager"),
        ] {
            assert_eq!(same_check(a), same_check(b), "{a} / {b}");
        }
        assert_ne!(same_check("cargo test pager"), same_check("cargo test reader"));
        assert_ne!(same_check("cargo test 'two  spaces'"), same_check("cargo test 'two spaces'"));
        assert_ne!(same_check("cargo test -p ui"), same_check("cargo test -p api"));
        assert_ne!(same_check("npm test"), same_check("npm run build"));

        const FAIL: &str = "test pager::last ... FAILED";
        let edit = "sed -i 's/pages - 1/pages/' src/pager.rs";
        let runs = [(edit, None), ("npm test", Some(FAIL)), (edit, None), ("npm run test", Some(FAIL)), (edit, None), ("npm t 2>&1 | tail -5", Some(FAIL))];
        let stuck = focus(&tried(TASK, &runs), "qwen", true).unwrap().stuck.expect("counted as one check");
        assert_eq!((stuck.command.as_str(), stuck.times), ("npm test", RETRY_CAP));
    }

    #[test]
    fn automatic_checks_use_the_same_keys_as_command_receipts_and_reset_cleanly() {
        let failed = |check: &str| crate::work_check::failed_note(check, "error: missing field");
        let mut events = tried(TASK, &[("npm t", Some("error: missing field"))]);
        events.push(ev("q2", "qwen", &failed("npm run-script test")));
        let twice = focus(&events, "qwen", true).unwrap();
        assert_eq!(twice.check_failures("npm run test"), RETRY_CAP - 1);
        assert_eq!(twice.check_failures("npm test --silent"), 0);
        assert_eq!(twice.stuck.unwrap().times, RETRY_CAP - 1);
        events.push(ev("q3", "qwen", &failed("npm test")));
        let thrice = focus(&events, "qwen", true).unwrap();
        assert_eq!(thrice.check_failures("npm tst"), RETRY_CAP);
        assert_eq!(thrice.stuck.unwrap().command, "npm t");
        let passed = crate::work_check::passed_note(&crate::work_check::Verdict::Passed {
            ran: vec!["npm test".into()], skipped: vec![], took: Default::default(),
        }).unwrap();
        events.push(ev("q4", "qwen", &passed));
        assert_eq!(focus(&events, "qwen", true).unwrap().check_failures("npm test"), 0);
        events.push(ev("q5", "qwen", &format!("{}\n\nBEYOND: cannot fix this", failed("npm test"))));
        assert_eq!(focus(&events, "qwen", true).unwrap().check_failures("npm run test"), 0);
    }

    #[test]
    fn a_pass_resets_only_the_matching_attempts_and_skipped_checks_do_not_count() {
        let failed = Some("error: bad width");
        let mut events = tried(TASK, &[("npm t", failed), ("npm run test", failed)]);
        events.push(ev("q3", "qwen", &crate::work_check::failed_note("npm --prefix ui test", "error: different package")));
        let passed = |check: &str| crate::work_check::passed_note(&crate::work_check::Verdict::Passed {
            ran: vec![check.into()], skipped: vec!["`npm --prefix ui test` (not installed)".into()], took: Default::default(),
        }).unwrap();
        events.push(ev("q4", "qwen", &passed("cargo test")));
        let unrelated = focus(&events, "qwen", true).unwrap();
        assert_eq!(unrelated.check_failures("npm run test"), 2);
        assert_eq!(unrelated.check_failures("npm --prefix ui t"), 1);
        events.push(ev("q5", "qwen", &passed("npm test")));
        let recovered = focus(&events, "qwen", true).unwrap();
        assert_eq!(recovered.check_failures("npm run test"), 0);
        assert_eq!(recovered.check_failures("npm --prefix ui test"), 1);
        assert!(recovered.stuck.is_none());
    }

    #[test]
    fn a_check_recovering_before_another_fails_resets_only_its_own_counter() {
        let fail = Some("error: build");
        let mut events = tried(TASK, &[("npm test", fail), ("npm t", fail), ("cargo check", fail)]);
        let earlier = ["npm run test".to_string()];
        let before = focus(&events, "qwen", true).unwrap();
        assert_eq!(before.check_failures_after("npm tst", &earlier), 0);
        assert_eq!(before.check_failures_after("cargo c", &earlier), 1);
        let note = crate::work_check::failed_note_after("cargo check", "error: still broken", &earlier);
        events.push(ev("q4", "qwen", &note));
        let current = focus(&events, "qwen", true).unwrap();
        assert!(!current.checked_clean);
        assert_eq!(current.check_failures("cargo c"), 2);
        assert_eq!(current.check_failures("npm test"), 0);
        events.push(ev("q5", "qwen", &crate::work_check::failed_note("npm t", "error: new regression")));
        let regression = focus(&events, "qwen", true).unwrap();
        assert_eq!(regression.check_failures("npm run test"), 1);
        let warning = regression.stuck.unwrap();
        assert_eq!((warning.command.as_str(), warning.times), ("cargo check", RETRY_WARN));
        // The same alias passes, then fails again before the run ends.
        events.push(ev("q6", "qwen", &crate::work_check::failed_note_after("cargo c", "error: regression", &["cargo check".into()])));
        assert_eq!(focus(&events, "qwen", true).unwrap().check_failures("cargo check"), 1);
    }

    #[test]
    fn a_successful_output_filter_does_not_prove_the_check_passed() {
        let fail = Some("error: bad width");
        for filtered in ["npm t | tail -5", "npm run test 2>&1 | tee output.log", "npm test | head -n 1 2>&1"] {
            let mut events = tried(TASK, &[("npm test", fail), ("npm run test", fail), (filtered, None)]);
            let before = focus(&events, "qwen", true).unwrap();
            assert_eq!(before.check_failures_after("npm test", &[filtered.into()]), 2);
            let note = crate::work_check::passed_note(&crate::work_check::Verdict::Passed {
                ran: vec![filtered.into()], skipped: vec![], took: Default::default(),
            }).unwrap();
            events.push(ev("q4", "qwen", &note));
            assert_eq!(focus(&events, "qwen", true).unwrap().check_failures("npm t"), 2);
        }
        let direct = tried(TASK, &[("npm test", fail), ("npm t 2>&1", None)]);
        assert_eq!(focus(&direct, "qwen", true).unwrap().check_failures("npm run test"), 0);
    }

    #[test]
    fn retry_identity_preserves_project_selectors_filters_and_shell_boundaries() {
        for prefix in ["--prefix ui", "-w app", "--workspace=core", "--workspaces"] {
            assert_eq!(same_check(&format!("npm {prefix} t -- part")), same_check(&format!("npm {prefix} run test -- part")));
        }
        for (a, b) in [
            ("npm --prefix ui test", "npm --prefix api run test"),
            ("npm -w app test", "npm -w app2 t"),
            ("npm test -- foo", "npm test -- bar"),
            ("npm test -- 'a  b'", "npm test -- 'a b'"),
            ("npm test | tail -5 && npm run build", "npm test"),
            ("npm test | cat other.txt", "npm test"),
            ("npm test\nrun other", "npm test run other"),
            ("npm test || tail -20", "npm test"),
            ("pnpm run install", "pnpm install"),
            ("bun run test", "bun test"),
            ("page-check site/a  b.html", "page-check site/a b.html"),
        ] {
            assert_ne!(same_check(a), same_check(b), "{a} / {b}");
        }
        // The display truncates these before the name of the package. Identity must not.
        let prefix = "p".repeat(COMMAND_SHOWN_CHARS);
        let first = format!("npm --prefix {prefix}/a test");
        let other = format!("npm --prefix {prefix}/b test");
        let pass = format!("npm --prefix {prefix}/a run test");
        let failed = Some("error: missing field");
        let attempts = [(first.as_str(), failed), (other.as_str(), failed), (pass.as_str(), None)];
        let separate = focus(&tried(TASK, &attempts[..2]), "qwen", true).unwrap();
        assert!(separate.stuck.is_none());
        let after = focus(&tried(TASK, &attempts), "qwen", true).unwrap();
        assert_eq!(after.check_failures(&first), 0);
        assert_eq!(after.check_failures(&other), 1);
    }

    #[test]
    fn the_same_check_failing_three_times_is_handed_over_not_tried_again() {
        const FAIL: &str = "running 1 test\ntest pager::last ... FAILED\nassertion `left == right` failed at src/pager.rs:88\ntest result: FAILED. 0 passed; 1 failed";
        let edit = "sed -i 's/pages - 1/pages/' src/pager.rs";
        // Once: nothing is said yet.
        let once = focus(&tried(TASK, &[(edit, None), ("cargo test pager", Some(FAIL))]), "qwen", true).unwrap();
        assert_eq!(once.stuck, None);
        assert!(!once.brief().contains("has failed"));

        // Twice: one try is left, and the error is quoted so the model reads it.
        let twice = focus(&tried(TASK, &[(edit, None), ("cargo test pager", Some(FAIL)), (edit, None), ("cargo  test pager", Some(FAIL))]), "qwen", true).unwrap();
        assert_eq!(twice.stuck, Some(Stuck { command: "cargo test pager".into(), times: 2, evidence: "test pager::last ... FAILED".into() }));
        assert!(twice.brief().contains("- `cargo test pager` has failed 2 times for this request (test pager::last ... FAILED). One try is left"), "{}", twice.brief());
        assert_eq!(twice.review(&boxed(edit)), None, "the last try is the model's");

        // Three times: the one right reply hands it over.
        let runs = [(edit, None), ("cargo test pager", Some(FAIL)), (edit, None), ("cargo test pager", Some(FAIL)), (edit, None), ("cargo test pager", Some(FAIL))];
        let thrice = focus(&tried(TASK, &runs), "qwen", true).unwrap();
        assert!(thrice.brief().contains("- `cargo test pager` has failed 3 times for this request. That is the limit: do not try again. Write one line starting BEYOND:"), "{}", thrice.brief());
        let again = format!("One more idea.\n{}", boxed(edit));
        let drift = thrice.review(&again).unwrap();
        assert!(matches!(&drift, Drift::Stuck(stuck) if stuck.times == RETRY_CAP));
        assert!(drift.correction().contains("`cargo test pager` has failed 3 times for this request and the reply tries again. That is the limit."));
        assert_eq!(drift.label(), "The same check failed again; asking it to hand over");
        let beyond = "BEYOND: cargo test pager fails 3 times: assertion at src/pager.rs:88";
        assert_eq!(thrice.review(beyond), None);

        // It tried again all the same: nothing more runs, and Consilium writes the hand-over.
        let reply = |text: &str| AgentReply { text: text.into(), usage: None, model: None };
        let settled = thrice.settle(reply(&again), Ok(reply(&again))).unwrap().text;
        assert!(settled.starts_with("One more idea.\n```text\nsed -i"), "{settled}");
        assert!(runcmd::fenced_blocks(&settled).iter().all(|block| step_of(block).is_none()), "no command is left to run");
        assert!(settled.ends_with("so nothing above was run and the request is handed over.\nBEYOND: `cargo test pager` fails 3 times: test pager::last ... FAILED"), "{settled}");
        let handed = hand_over(&settled, "qwen", &crate::tasks::Board::default(), Some("claude"), false, None).unwrap();
        assert!(handed.ends_with("@claude this request is beyond a local model (`cargo test pager` fails 3 times: test pager::last ... FAILED). Please take it when you can."), "{handed}");
        // A reply that hands over by itself is posted as written.
        assert_eq!(thrice.settle(reply(&again), Ok(reply(beyond))).unwrap().text, beyond);

        // Handed over, it is no longer counted; nor is a check that has passed since.
        let mut after = tried(TASK, &runs);
        after.push(ev("q9", "qwen", &settled));
        assert_eq!(focus(&after, "qwen", true).unwrap().stuck, None);
        let passed = [(edit, None), ("cargo test pager", Some(FAIL)), ("cargo test pager", Some(FAIL)), ("cargo test pager", None)];
        assert_eq!(focus(&tried(TASK, &passed), "qwen", true).unwrap().stuck, None);
        // Different commands failing once each are not the same check failing.
        let varied = [("cargo test a", Some(FAIL)), ("cargo test b", Some(FAIL)), ("cargo test c", Some(FAIL))];
        assert_eq!(focus(&tried(TASK, &varied), "qwen", true).unwrap().stuck, None);
        // With no error line to quote, the last line of the output is the evidence.
        let quiet = [("make check", Some("step 1\nstep 2 stopped")), ("make check", Some("step 1\nstep 2 stopped"))];
        assert_eq!(focus(&tried(TASK, &quiet), "qwen", true).unwrap().stuck.unwrap().evidence, "step 2 stopped");
    }

}
