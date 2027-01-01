//! Missions: one job the person gives and then leaves alone.
//!
//! The parts that keep AIs working exist without this: the shared task list, automatic rounds,
//! Auto-run and approvals. A mission puts a frame around one job: a goal, the conditions it is
//! done under, a restore point of the project folder from before it, and an end that counts only
//! when it was checked. An AI claims the end with `MISSION: done` and a proof for each condition.
//! Consilium looks each proof up in what it recorded itself, runs the project's own checks under
//! the rules `work_check` always has, and sends back what is missing. Then it writes one report:
//! what changed, what proves it, what is only the AI's word, and what it took. The person can put
//! every file back with one click (`restore`).
//!
//! A mission approves nothing and switches nothing on. What needs the person still waits for them.

use crate::restore::{self, Change, Point, Undone};
use crate::{autocontinue, council, engine::Engine, runcmd, store::Event, tasks, work_check};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

const FOLDER: &str = "missions";
/// Missions remembered for one conversation, with their restore points.
const KEPT: usize = 10;
const MAX_GOAL: usize = 4_000;
const MAX_CONDITIONS: usize = 12;
const MAX_CONDITION: usize = 300;
/// Times "done" is sent back before the mission ends with its gaps named.
const TRIES: u32 = 3;
const FILES_IN_REPORT: usize = 300;
/// How the report begins, in the conversation.
pub const REPORT: &str = "Mission report";
const NOT_YET: &str = "The mission is not done yet";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Working,
    /// Every condition has a proof and nothing Consilium could check is open.
    Finished,
    /// Ended, with something missing that the report names.
    Gaps,
    /// The person ended it.
    Stopped,
}

/// What stands behind a condition, from strongest to none.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Proof {
    /// This command succeeded in a command box here, and has not failed since.
    Command { command: String },
    /// This file is in the project folder.
    File { path: String, changed: bool },
    /// Only the AI's own words.
    Stated { text: String },
    /// Nothing, or a proof that does not hold; `why` says which.
    Missing { why: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Condition {
    pub text: String,
    pub proof: Proof,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Report {
    /// The AI that said it was done.
    pub by: Option<String>,
    pub took_ms: u64,
    pub tokens: u64,
    pub conditions: Vec<Condition>,
    pub files: usize,
    pub added: u64,
    pub removed: u64,
    /// The first `FILES_IN_REPORT` of them.
    pub changes: Vec<Change>,
    /// None where the branch was rewritten or switched meanwhile.
    pub commits: Option<Vec<String>>,
    pub checks: String,
    pub commands: usize,
    pub commands_failed: usize,
    /// What is missing, in words.
    pub gaps: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Mission {
    pub id: String,
    pub goal: String,
    pub done_when: Vec<String>,
    pub state: State,
    pub started: u64,
    pub started_seq: u64,
    pub workspace: Option<String>,
    pub before: Vec<Point>,
    /// Why there is no restore point, where there is none.
    pub no_undo: Option<String>,
    /// The newest claim that was looked at.
    pub reviewed: u64,
    pub tries: u32,
    pub ended: Option<u64>,
    pub after: Vec<Point>,
    pub report: Option<Report>,
    pub undone: Option<Undone>,
}

/// A mission as the window shows it.
#[derive(Debug, Clone, Serialize)]
pub struct View {
    pub id: String,
    pub goal: String,
    pub done_when: Vec<String>,
    pub state: State,
    pub started: u64,
    pub ended: Option<u64>,
    pub tries: u32,
    pub report: Option<Report>,
    pub undone: Option<Undone>,
    pub can_undo: bool,
    pub no_undo: Option<String>,
}

impl From<&Mission> for View {
    fn from(m: &Mission) -> Self {
        Self {
            id: m.id.clone(), goal: m.goal.clone(), done_when: m.done_when.clone(), state: m.state, started: m.started, ended: m.ended,
            tries: m.tries, report: m.report.clone(), undone: m.undone.clone(), no_undo: m.no_undo.clone(),
            can_undo: m.state != State::Working && !m.before.is_empty() && !m.after.is_empty() && m.undone.is_none()
                && m.report.as_ref().is_some_and(|report| report.files > 0),
        }
    }
}

static FILES: Mutex<()> = Mutex::new(());
/// Conversations whose mission is being checked now.
static CHECKING: Mutex<Option<HashSet<String>>> = Mutex::new(None);

struct Checking(String);

impl Checking {
    fn enter(conversation: &str) -> Option<Self> {
        let mut all = CHECKING.lock().unwrap_or_else(|e| e.into_inner());
        all.get_or_insert_with(HashSet::new).insert(conversation.to_owned()).then(|| Self(conversation.to_owned()))
    }
}

impl Drop for Checking {
    fn drop(&mut self) {
        if let Some(all) = CHECKING.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            all.remove(&self.0);
        }
    }
}

/// Whether a claim is being looked at now, which can take as long as the project's checks do.
pub(crate) fn is_checking(conversation: &str) -> bool {
    CHECKING.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|all| all.contains(conversation))
}

fn file(data: &Path, conversation: &str) -> PathBuf {
    data.join(FOLDER).join(format!("{conversation}.json"))
}

/// The conversation's missions, oldest first.
fn load(data: &Path, conversation: &str) -> Result<Vec<Mission>, String> {
    if !crate::store::valid_id(conversation) {
        return Err("that isn't a conversation".into());
    }
    match std::fs::read(file(data, conversation)) {
        Ok(raw) => serde_json::from_slice(&raw).map_err(|e| format!("couldn't read this conversation's missions: {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(format!("couldn't read this conversation's missions: {e}")),
    }
}

/// Changes the saved missions of a conversation in one step.
fn edit<T>(data: &Path, conversation: &str, change: impl FnOnce(&mut Vec<Mission>) -> Result<T, String>) -> Result<T, String> {
    let _guard = FILES.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = load(data, conversation)?;
    let out = change(&mut all)?;
    while all.len() > KEPT {
        forget_points(&all.remove(0));
    }
    let at = file(data, conversation);
    let fail = |e: std::io::Error| format!("couldn't save the mission: {e}");
    std::fs::create_dir_all(data.join(FOLDER)).map_err(fail)?;
    crate::store::write_atomic(&at, &serde_json::to_vec_pretty(&all).map_err(|e| e.to_string())?).map_err(fail)?;
    Ok(out)
}

fn forget_points(mission: &Mission) {
    for name in ["before", "after", "undone"] {
        restore::forget(&mission.before, &point_name(&mission.id, name));
    }
}

/// The conversation was deleted: its missions and their restore points go with it.
pub fn forget(data: &Path, conversation: &str) {
    let _guard = FILES.lock().unwrap_or_else(|e| e.into_inner());
    load(data, conversation).unwrap_or_default().iter().for_each(forget_points);
    if crate::store::valid_id(conversation) {
        let _ = std::fs::remove_file(file(data, conversation));
    }
}

/// Ends the open mission without a check, because the job it belongs to is over.
pub(crate) fn give_up(data: &Path, conversation: &str, why: &str) -> Result<(), String> {
    if active(data, conversation).is_none() {
        return Ok(());
    }
    edit(data, conversation, |all| {
        for mission in all.iter_mut().filter(|mission| mission.state == State::Working) {
            mission.state = State::Gaps;
            mission.ended = Some(crate::store::now_ms());
            mission.report = Some(Report { gaps: vec![why.to_owned()], checks: "not run, because the job ended".into(), ..Report::default() });
        }
        Ok(())
    })
}

fn point_name(id: &str, which: &str) -> String {
    format!("mission-{id}-{which}")
}

pub fn active(data: &Path, conversation: &str) -> Option<Mission> {
    load(data, conversation).ok()?.into_iter().rev().find(|mission| mission.state == State::Working)
}

/// Newest first, for the window.
pub fn list(data: &Path, conversation: &str) -> Result<Vec<View>, String> {
    Ok(load(data, conversation)?.iter().rev().map(View::from).collect())
}

/// Reading a checkpoint must never trigger a claim review or run a check in the other chat.
/// Match the folder saved at mission start as well as both current assignments. The caller
/// explicitly chooses a conversation, so no scan of other transcripts or folders is needed.
pub fn for_handoff(engine: &Engine, from: &str, to: &str) -> Result<Vec<View>, String> {
    let local_folder = |id: &str| -> Result<String, String> {
        let meta = engine.store.meta(id)?;
        if meta.mirrored_at.is_some() || crate::peer_sync::is_mirror(id) {
            return Err("Use a conversation owned by this computer.".into());
        }
        meta.workspace.filter(|path| !path.trim().is_empty())
            .ok_or_else(|| "Choose a project for both conversations.".to_string())
    };
    let folder = local_folder(to)?;
    if local_folder(from)? != folder {
        return Err("The conversations no longer have the same project.".into());
    }
    Ok(load(&engine.data, from)?.iter().rev().filter(|m| {
        matches!(m.state, State::Stopped | State::Gaps) && m.undone.is_none()
            && m.workspace.as_deref() == Some(folder.as_str())
    }).map(View::from).collect())
}

/// The restore points before and after a mission, for reading what it changed.
pub(crate) fn points(data: &Path, conversation: &str, id: &str) -> Option<(Vec<Point>, Vec<Point>)> {
    load(data, conversation).ok()?.into_iter().find(|mission| mission.id == id).map(|mission| (mission.before, mission.after))
}

/// Another conversation at work on a mission in the same folder: undoing one would undo the other.
fn same_folder(engine: &Engine, conversation: &str, workspace: &str) -> Option<String> {
    engine.store.list().into_iter().filter(|meta| meta.id != conversation)
        .find(|meta| active(&engine.data, &meta.id).is_some_and(|mission| mission.workspace.as_deref() == Some(workspace)))
        .map(|meta| meta.title)
}

fn one_line(text: &str, limit: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= limit { line } else { format!("{}…", line.chars().take(limit - 1).collect::<String>()) }
}

/// A command box that ran here: its commands, and whether they succeeded.
struct Ran {
    code: String,
    succeeded: bool,
}

/// Every command box that ran in `events` after `since`, oldest first, from Consilium's receipts.
fn ran(events: &[Event], since: u64) -> Vec<Ran> {
    events.iter().filter(|event| event.seq > since && event.sender == "human" && event.kind == "message" && event.text.starts_with(autocontinue::RAN))
        .filter_map(|event| {
            let reference = event.text.trim_end().lines().next_back()?.trim().strip_prefix("(command ref ")?.strip_suffix(')')?;
            let (id, index) = reference.rsplit_once('#')?;
            let source = events.iter().find(|event| event.id == id)?;
            let block = runcmd::fenced_blocks(&source.text).into_iter().nth(index.parse().ok()?)?;
            Some(Ran { code: block.code, succeeded: event.text.lines().next()?.contains("(exit 0, succeeded") })
        })
        .collect()
}

/// How far back a conversation without a mission is read for commands that failed.
const LOOK_BACK: usize = 120;

/// What went wrong here before, so nobody tries it a second time: commands that failed and have
/// not succeeded since, and commands that were cut off, whose outcome nobody knows. It changes
/// from turn to turn, so it belongs in the live status and not in the instructions.
pub fn tried(data: &Path, conversation: &str, events: &[Event]) -> String {
    let since = match active(data, conversation) {
        Some(mission) => mission.started_seq,
        None => events.iter().rev().nth(LOOK_BACK).map_or(0, |event| event.seq),
    };
    let found = tried_since(events, since);
    if found.is_empty() { found } else { format!("\n\nTRIED HERE (from Consilium's receipts):{found}") }
}

/// How the commands after `since` ended.
#[derive(Default)]
pub struct Outcomes {
    pub commands: usize,
    /// Failed and not succeeded since, oldest first.
    pub failed: Vec<String>,
    /// Cut off partway, so their outcome is unknown.
    pub cut_off: Vec<String>,
}

fn outcomes_of(events: &[Event], since: u64) -> Outcomes {
    let runs = ran(events, since);
    let mut failed: Vec<String> = Vec::new();
    for (i, run) in runs.iter().enumerate() {
        // Masked before it is cut: half a key is no longer recognised as one.
        let shown = one_line(&crate::redact::scrub(&run.code), 120);
        if !run.succeeded && !runs[i + 1..].iter().any(|later| later.succeeded && later.code == run.code) && !failed.contains(&shown) {
            failed.push(shown);
        }
    }
    let cut_off = events.iter().filter(|event| event.seq > since && event.sender == council::CONSILIUM && event.text.starts_with(runcmd::UNKNOWN_OUTCOME))
        .filter_map(|event| {
            let reference = event.text.lines().next_back()?.trim().strip_prefix("(command ref ")?.strip_suffix(')')?;
            let (id, index) = reference.rsplit_once('#')?;
            let source = events.iter().find(|event| event.id == id)?;
            Some(one_line(&crate::redact::scrub(&runcmd::fenced_blocks(&source.text).into_iter().nth(index.parse().ok()?)?.code), 120))
        }).collect();
    Outcomes { commands: runs.len(), failed, cut_off }
}

/// The same for everything after a moment, in milliseconds since the epoch.
pub fn outcomes(events: &[Event], since: u64) -> Outcomes {
    outcomes_of(events, events.iter().filter(|event| event.ts <= since).map(|event| event.seq).max().unwrap_or(0))
}

/// Missions of a conversation that ended after `since`, oldest first.
pub fn ended_since(data: &Path, conversation: &str, since: u64) -> Vec<View> {
    load(data, conversation).unwrap_or_default().iter().filter(|mission| mission.ended.is_some_and(|ended| ended > since)).map(View::from).collect()
}

fn tried_since(events: &[Event], since: u64) -> String {
    let Outcomes { failed, cut_off, .. } = outcomes_of(events, since);
    let newest = |found: &[String], most: usize| found.iter().rev().take(most).map(|code| format!("`{code}`")).collect::<Vec<_>>().join(", ");
    let mut text = String::new();
    if !failed.is_empty() {
        text.push_str(&format!("\n- Failed here and not solved since: {}. Change something before running one again.", newest(&failed, 4)));
    }
    if !cut_off.is_empty() {
        text.push_str(&format!("\n- Cut off partway, outcome unknown: {}. Look at what it already changed before suggesting it again.", newest(&cut_off, 3)));
    }
    text
}

/// What every AI is told while a mission runs. Empty without one.
pub fn guidance(data: &Path, conversation: &str) -> String {
    let Some(mission) = active(data, conversation) else { return String::new() };
    let conditions = mission.done_when.iter().enumerate().map(|(i, text)| format!("\n  {}. {text}", i + 1)).collect::<String>();
    format!(
        "\n\nMISSION\nThe human gave the council this job and may be away until it is done.\nGoal: {}\nDone when:{conditions}\n\
- Split it into TASK: lines, share them out and keep going without being asked.\n\
- Settle ordinary questions yourselves and say what you chose. Use REQUEST: only for what the human alone can decide or allow.\n\
- When every condition is met, one AI ends its message with these lines, each on its own:\n\
MISSION: done\n\
PROOF 1: command <the exact command that succeeded in a command box here>\n\
PROOF 2: file <its path in the project>\n\
A condition neither can show takes PROOF 3: <how you know>, and is marked for the human as your word only. \
Consilium checks the proofs and the project's own checks, and sends back what is missing. Never claim a proof you don't have.",
        one_line(&mission.goal, 900),
    )
}

/// The proofs an AI gave with `MISSION: done`, by condition number. None if it claimed nothing.
fn claim(text: &str) -> Option<Vec<(usize, String)>> {
    let (mut fenced, mut done, mut proofs) = (false, false, Vec::new());
    for line in text.lines().map(str::trim) {
        if line.starts_with("```") {
            fenced = !fenced;
        }
        if fenced {
            continue;
        }
        if let Some(word) = crate::prompt::strip_prefix_ci(line, "MISSION:") {
            done |= word.trim().trim_end_matches('.').eq_ignore_ascii_case("done");
        } else if let Some((number, proof)) = crate::prompt::strip_prefix_ci(line, "PROOF").and_then(|rest| rest.split_once(':')) {
            if let Ok(number) = number.trim().parse::<usize>() {
                proofs.push((number, proof.trim().to_owned()));
            }
        }
    }
    done.then_some(proofs)
}

/// The newest claim nobody has looked at yet.
fn newest_claim<'a>(mission: &Mission, events: &'a [Event]) -> Option<(&'a Event, Vec<(usize, String)>)> {
    events.iter().rev().take_while(|event| event.seq > mission.reviewed.max(mission.started_seq))
        .filter(|event| event.kind == "message" && event.sender != "human" && event.sender != council::CONSILIUM && event.via.is_none())
        .find_map(|event| claim(&event.text).map(|proofs| (event, proofs)))
}

fn bare(text: &str) -> &str {
    text.trim().trim_matches('`').trim()
}

fn check_proof(given: Option<&str>, runs: &[Ran], workspace: Option<&Path>, changes: &[Change]) -> Proof {
    let missing = |why: String| Proof::Missing { why };
    let Some(given) = given.filter(|given| !given.is_empty()) else { return missing("no proof was given".into()) };
    if let Some(command) = crate::prompt::strip_prefix_ci(given, "command ").map(bare) {
        let same = |run: &&Ran| run.code.trim() == command || run.code.lines().any(|line| line.trim() == command);
        return match runs.iter().rev().find(same) {
            Some(run) if run.succeeded => Proof::Command { command: command.to_owned() },
            Some(_) => missing(format!("`{}` failed the last time it ran here", one_line(command, 120))),
            None => missing(format!("`{}` did not run in a command box during this mission", one_line(command, 120))),
        };
    }
    if let Some(path) = crate::prompt::strip_prefix_ci(given, "file ").map(bare) {
        let clean = path.replace('\\', "/");
        let relative = Path::new(&clean);
        let inside = !clean.is_empty() && relative.components().all(|part| matches!(part, Component::Normal(_) | Component::CurDir));
        let Some(workspace) = workspace.filter(|_| inside) else { return missing(format!("{} is not a path in the project folder", one_line(path, 120))) };
        return if workspace.join(relative).is_file() {
            Proof::File { changed: changes.iter().any(|change| change.path == clean.trim_start_matches("./")), path: clean }
        } else {
            missing(format!("there is no file {}", one_line(path, 120)))
        };
    }
    Proof::Stated { text: one_line(given, 300) }
}

/// Open tasks this conversation wrote during the mission. The list is shared by every
/// conversation, so another job's tasks must not hold this one up.
fn open_tasks(board: &tasks::Board, events: &[Event], since: u64) -> Vec<String> {
    let said: Vec<String> = events.iter().filter(|event| event.seq > since)
        .flat_map(|event| event.text.lines()).filter(|line| crate::prompt::strip_prefix_ci(line.trim(), "TASK:").is_some())
        .map(str::to_lowercase).collect();
    board.tasks.iter().filter(|task| matches!(task.status, tasks::Status::Todo | tasks::Status::Doing))
        .filter(|task| said.iter().any(|line| line.contains(&task.title.to_lowercase())))
        .map(|task| format!("#{} {}", task.id, task.title)).collect()
}

fn duration(ms: u64) -> String {
    let minutes = ms / 60_000;
    match minutes {
        0 => "under a minute".into(),
        1..60 => format!("{minutes} min"),
        _ => format!("{} h {} min", minutes / 60, minutes % 60),
    }
}

fn thousands(n: u64) -> String {
    let digits = n.to_string();
    digits.bytes().enumerate().fold(String::new(), |mut out, (i, digit)| {
        if i > 0 && (digits.len() - i).is_multiple_of(3) { out.push(','); }
        out.push(digit as char);
        out
    })
}

/// The report as it stands in the conversation.
fn report_text(mission: &Mission, report: &Report) -> String {
    let state = match mission.state {
        State::Finished => "finished",
        State::Gaps => "ended with something missing",
        State::Stopped => "stopped by you",
        State::Working => "in progress",
    };
    let mut text = format!("{REPORT}: {state}\n{}\n\n", one_line(&mission.goal, 300));
    for (i, condition) in report.conditions.iter().enumerate() {
        let proof = match &condition.proof {
            Proof::Command { command } => format!("proved: `{}` succeeded here", one_line(command, 160)),
            Proof::File { path, changed } => format!("proved: {path} is there{}", if *changed { ", made or changed by this mission" } else { "" }),
            Proof::Stated { text } => format!("not checked, the AI says: {text}"),
            Proof::Missing { why } => format!("NOT SHOWN: {why}"),
        };
        text.push_str(&format!("{}. {}\n   {proof}\n", i + 1, condition.text));
    }
    text.push_str(&format!("\nChanged: {}", match report.files {
        0 => "no project files".into(),
        n => format!("{n} {} (+{} −{} lines)", if n == 1 { "file" } else { "files" }, report.added, report.removed),
    }));
    if let Some(commits) = report.commits.as_ref().filter(|commits| !commits.is_empty()) {
        text.push_str(&format!(", in {} new {}", commits.len(), if commits.len() == 1 { "commit" } else { "commits" }));
    }
    text.push_str(&format!("\nChecks: {}\nCommands here: {} run, {} failed\nTook {}, {} tokens", report.checks, report.commands, report.commands_failed,
        duration(report.took_ms), thousands(report.tokens)));
    if !report.gaps.is_empty() {
        text.push_str(&format!("\n\nStill missing:\n{}", report.gaps.iter().map(|gap| format!("- {gap}")).collect::<Vec<_>>().join("\n")));
    }
    text.push_str(&match (&mission.no_undo, report.files) {
        (Some(why), _) => format!("\n\nThere is no undo for this mission: {why}."),
        (None, 0) => String::new(),
        _ => "\n\nMission → Undo puts these files back. It can't take back what left this folder, such as a push, a message or an install.".into(),
    });
    text
}

impl Engine {
    /// Starts a mission: saves the restore point, then sends the goal to the council.
    pub fn start_mission(self: &Arc<Self>, conversation: &str, goal: &str, done_when: &[String], targets: Vec<String>) -> Result<View, String> {
        let goal = goal.trim();
        if goal.is_empty() {
            return Err("Say what the mission is.".into());
        }
        if goal.chars().count() > MAX_GOAL {
            return Err(format!("Keep the goal under {MAX_GOAL} characters; put the details in a file in the project folder."));
        }
        let mut done_when: Vec<String> = done_when.iter().map(|text| one_line(text, MAX_CONDITION)).filter(|text| !text.is_empty()).take(MAX_CONDITIONS).collect();
        if done_when.is_empty() {
            done_when.push("The goal is met".into());
        }
        if crate::peer_sync::is_mirror(conversation) {
            return Err("Start a mission in a conversation this computer owns.".into());
        }
        if self.busy(conversation) {
            return Err("The AIs are still answering here. Start the mission when they are done, or stop them first.".into());
        }
        if active(&self.data, conversation).is_some() {
            return Err("This conversation already has a mission. Stop it before starting another.".into());
        }
        let workspace = self.store.meta(conversation)?.workspace.filter(|folder| !folder.trim().is_empty());
        if let Some(title) = workspace.as_deref().and_then(|folder| same_folder(self, conversation, folder)) {
            return Err(format!("“{title}” has a mission in the same project folder. Wait for it or stop it first."));
        }
        let id = uuid::Uuid::new_v4().to_string();
        let (before, no_undo) = match workspace.as_deref().map(|folder| restore::take(Path::new(folder), &point_name(&id, "before"))) {
            Some(Ok(points)) => (points, None),
            Some(Err(why)) => (vec![], Some(why)),
            None => (vec![], Some("this conversation has no project folder".into())),
        };
        let conditions = done_when.iter().enumerate().map(|(i, text)| format!("\n{}. {text}", i + 1)).collect::<String>();
        let mission = Mission {
            id: id.clone(), goal: goal.to_owned(), done_when, state: State::Working, started: crate::store::now_ms(),
            started_seq: self.store.last_seq(conversation), workspace, before: before.clone(), no_undo, reviewed: 0, tries: 0,
            ended: None, after: vec![], report: None, undone: None,
        };
        let view = View::from(&mission);
        // Saved first, so the AIs' very first turn already knows of it.
        edit(&self.data, conversation, |all| { all.push(mission); Ok(()) })?;
        if let Err(why) = self.send_with(conversation, &format!("MISSION: {goal}\n\nDone when:{conditions}"), vec![], targets, 1) {
            let _ = edit(&self.data, conversation, |all| { all.retain(|mission| mission.id != id); Ok(()) });
            restore::forget(&before, &point_name(&id, "before"));
            return Err(why);
        }
        Ok(view)
    }

    /// Looks at a claim that the mission is done. True while that is going on, so that no other
    /// round starts under it. Called when a turn has ended.
    pub(crate) fn review_mission(self: &Arc<Self>, conversation: &str) -> bool {
        let Some(mission) = active(&self.data, conversation) else { return false };
        let Ok(events) = self.store.load(conversation) else { return false };
        if newest_claim(&mission, &events).is_none() {
            return false;
        }
        let Some(guard) = Checking::enter(conversation) else { return true };
        let (engine, conversation) = (self.clone(), conversation.to_owned());
        self.background(async move {
            let _guard = guard;
            if let Err(why) = engine.settle_claim(&conversation, mission).await {
                eprintln!("consilium: mission: {why}");
            }
        });
        true
    }

    async fn settle_claim(self: &Arc<Self>, conversation: &str, mut mission: Mission) -> Result<(), String> {
        let events = self.store.load(conversation)?;
        let Some((event, proofs)) = newest_claim(&mission, &events) else { return Ok(()) };
        let (by, seq) = (event.sender.clone(), event.seq);
        let mut report = self.look(conversation, &mut mission, &events, &proofs, true).await?;
        report.by = Some(by.clone());
        mission.reviewed = seq;
        mission.tries += 1;
        if !report.gaps.is_empty() && mission.tries < TRIES {
            // Still going: the point taken for this look is taken again at the end.
            mission.after.clear();
            self.keep(conversation, &mission)?;
            let gaps = report.gaps.iter().map(|gap| format!("- {gap}")).collect::<Vec<_>>().join("\n");
            let note = format!("{NOT_YET}. Consilium looked for what was claimed and found this missing:\n{gaps}\nFix it, or say plainly what cannot be done, then claim the end again with a proof for each condition (look {} of {TRIES}).", mission.tries);
            return self.hand_back(conversation, &note, vec![by]).map(|_| ());
        }
        mission.state = if report.gaps.is_empty() { State::Finished } else { State::Gaps };
        self.close(conversation, mission, report)
    }

    /// Everything the report says, from Consilium's own records and the files as they are now.
    async fn look(self: &Arc<Self>, conversation: &str, mission: &mut Mission, events: &[Event], proofs: &[(usize, String)], check: bool) -> Result<Report, String> {
        let workspace = mission.workspace.as_deref().map(PathBuf::from);
        let mut report = Report { took_ms: crate::store::now_ms().saturating_sub(mission.started), ..Report::default() };
        let mut changes = Vec::new();
        if let (Some(folder), false) = (workspace.clone(), mission.before.is_empty()) {
            let (before, name) = (mission.before.clone(), point_name(&mission.id, "after"));
            let looked = tokio::task::spawn_blocking(move || {
                let after = restore::take(&folder, &name)?;
                let changes = restore::changes(&folder, &before, &after)?;
                Ok::<_, String>((restore::commits(&before, &after), after, changes))
            }).await.map_err(|e| e.to_string())?;
            match looked {
                Ok((commits, after, found)) => (report.commits, mission.after, changes) = (commits, after, found),
                Err(why) => mission.no_undo = Some(why),
            }
        }
        let runs = ran(events, mission.started_seq);
        report.commands = runs.len();
        report.commands_failed = runs.iter().filter(|run| !run.succeeded).count();
        report.tokens = events.iter().filter(|event| event.seq > mission.started_seq).filter_map(|event| event.usage.as_ref()).map(|usage| usage.total_tokens).sum();
        report.conditions = mission.done_when.iter().enumerate().map(|(i, text)| Condition {
            text: text.clone(),
            proof: check_proof(proofs.iter().rev().find(|(number, _)| *number == i + 1).map(|(_, proof)| proof.as_str()), &runs, workspace.as_deref(), &changes),
        }).collect();
        if check {
            for (i, condition) in report.conditions.iter().enumerate() {
                if let Proof::Missing { why } = &condition.proof {
                    report.gaps.push(format!("Condition {} ({}): {why}", i + 1, one_line(&condition.text, 80)));
                }
            }
            let board = self.store.dir().to_path_buf();
            match tokio::task::spawn_blocking(move || tasks::load_checked(&board)).await.map_err(|e| e.to_string()).and_then(|board| board) {
                Ok(board) => {
                    let open = open_tasks(&board, events, mission.started_seq);
                    if !open.is_empty() {
                        report.gaps.push(format!("Tasks of this mission still open: {}", open.join("; ")));
                    }
                }
                // Not "no open tasks": nobody knows.
                Err(error) => report.gaps.push(format!("The task board could not be read, so its open tasks were not checked: {error}")),
            }
        }
        report.checks = match workspace {
            _ if !check => "not run, because the mission was stopped".into(),
            None => "none, because there is no project folder".into(),
            // The rule every check Consilium runs by itself follows (see `work_check`).
            Some(_) if !crate::auto_run::is_on(self.store.dir(), conversation) => "not run by Consilium, because Auto-run is off in this conversation".into(),
            Some(folder) => {
                let os = std::env::consts::OS;
                let checks = work_check::plan(&folder, os, &crate::skills::library_dir(&self.data));
                let stop = tokio_util::sync::CancellationToken::new();
                // The commit the mission began from: its AIs commit their own work as they go.
                let began = mission.before.iter().find(|point| point.repo == folder).and_then(|point| point.head.as_deref());
                match work_check::run(&checks, &folder, &self.data.join("run"), os, &stop, began.or(Some(work_check::LAST_COMMIT)), |_| {}).await {
                    Ok(work_check::Verdict::Failed { check, evidence }) => {
                        report.gaps.push(format!("The project's check `{check}` fails:\n{evidence}"));
                        format!("`{check}` fails")
                    }
                    Ok(work_check::Verdict::Passed { ran, skipped, .. }) => {
                        let list = |names: &[String]| names.iter().map(|name| format!("`{name}`")).collect::<Vec<_>>().join(", ");
                        let mut text = if ran.is_empty() { "none could run".to_owned() } else { format!("{} passed", list(&ran)) };
                        if !skipped.is_empty() { text.push_str(&format!("; not counted: {}", skipped.join(", "))); }
                        text
                    }
                    Ok(work_check::Verdict::Nothing) => "this project has none Consilium knows how to run".into(),
                    Err(why) => format!("could not be run ({why})"),
                }
            }
        };
        report.files = changes.len();
        report.added = changes.iter().filter_map(|change| change.added).sum();
        report.removed = changes.iter().filter_map(|change| change.removed).sum();
        changes.truncate(FILES_IN_REPORT);
        report.changes = changes;
        Ok(report)
    }

    fn keep(&self, conversation: &str, mission: &Mission) -> Result<(), String> {
        edit(&self.data, conversation, |all| {
            // Ended by the person in the meantime: their word stands.
            let saved = all.iter_mut().find(|saved| saved.id == mission.id && saved.state == State::Working).ok_or("this mission has ended")?;
            *saved = mission.clone();
            Ok(())
        })
    }

    fn close(self: &Arc<Self>, conversation: &str, mut mission: Mission, report: Report) -> Result<(), String> {
        let text = report_text(&mission, &report);
        mission.ended = Some(crate::store::now_ms());
        mission.report = Some(report);
        self.keep(conversation, &mission)?;
        self.note(conversation, &text).map(|_| ())
    }

    /// The person ends it: the AIs stop, and the report says how far they came.
    pub async fn stop_mission(self: &Arc<Self>, conversation: &str) -> Result<(), String> {
        let mut mission = active(&self.data, conversation).ok_or("There is no mission to stop here.")?;
        self.stop_by_person(conversation)?;
        // What the AIs were writing when they were stopped belongs to the report and to its undo.
        for _ in 0..50 {
            if !self.busy(conversation) { break; }
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        }
        let events = self.store.load(conversation)?;
        let report = self.look(conversation, &mut mission, &events, &[], false).await?;
        mission.state = State::Stopped;
        self.close(conversation, mission, report)
    }

    /// Puts back every file the mission changed, except those edited since it ended.
    pub fn undo_mission(self: &Arc<Self>, conversation: &str, id: &str) -> Result<Undone, String> {
        let _lock = crate::project_workspace::lock_edits(&self.data)?;
        let mission = load(&self.data, conversation)?.into_iter().find(|mission| mission.id == id).ok_or("that mission is no longer kept")?;
        if !View::from(&mission).can_undo {
            return Err("There is nothing to undo for this mission.".into());
        }
        let folder = mission.workspace.clone().ok_or("the mission had no project folder")?;
        if self.busy(conversation) || active(&self.data, conversation).is_some() {
            return Err("The AIs are at work here. Stop them first, so nothing is written while the files go back.".into());
        }
        if let Some(title) = same_folder(self, conversation, &folder) {
            return Err(format!("“{title}” has a mission at work in the same folder. Stop it first."));
        }
        let undone = restore::undo(Path::new(&folder), &mission.before, &mission.after, &point_name(id, "undone"))?;
        edit(&self.data, conversation, |all| {
            if let Some(saved) = all.iter_mut().find(|saved| saved.id == id) { saved.undone = Some(undone.clone()); }
            Ok(())
        })?;
        let files = |n: usize| format!("{n} {}", if n == 1 { "file" } else { "files" });
        let mut note = format!("The human undid the mission “{}”: {} put back as before it.", one_line(&mission.goal, 120), files(undone.restored.len()));
        if !undone.kept.is_empty() {
            note.push_str(&format!(" Left as they are, because they were edited since: {}.", undone.kept.join(", ")));
        }
        if mission.report.as_ref().and_then(|report| report.commits.as_ref()).is_some_and(|commits| !commits.is_empty()) {
            note.push_str(" Its commits are still in the Git history.");
        }
        self.note(conversation, &note)?;
        Ok(undone)
    }
}

#[cfg(test)]
#[path = "mission_tests.rs"]
mod tests;
