//! The breaker for ordinary chats: AIs that go round in circles are stopped, as the night shift
//! stops a job that does.
//!
//! After every answer it looks at what happened since the person last wrote:
//! - the project's files are as they already were twice before, with something else in between;
//! - the same command failed three times with the same output;
//! - one AI wrote the same answer three times.
//!
//! Then the conversation is stopped as by the Stop button, and Consilium says why and which files
//! keep changing back and forth. The file states it saw are restore points (`restore.rs`), so the
//! person can go back to one of them. Nothing goes back by itself.

use crate::restore::{self, Point};
use crate::runcmd;
use crate::store::{now_ms, Event, Store};
use crate::turn_hooks::{After, Answered};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub const SWITCH: &str = "chat_breaker";
/// How often is too often.
const SAME: usize = 3;
/// File states kept of one conversation, and file names said.
const KEPT: usize = 12;
const NAMED: usize = 6;
/// A shorter answer ("Done.") may well come three times.
const SHORTEST: usize = 40;
static CHANGE: Mutex<()> = Mutex::new(());

/// The project as it was after one answer.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct State {
    id: u64,
    ts: u64,
    /// The AI that had answered last, or "you" for the state before going back.
    by: String,
    /// The Git trees of the files: equal for equal files.
    files: String,
    points: Vec<Point>,
    /// Seen before the person last wrote or the breaker last stopped the chat. It no longer counts.
    #[serde(default)]
    past: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Tripped {
    pub ts: u64,
    pub why: String,
    pub files: Vec<String>,
    #[serde(default)]
    seq: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Watched {
    /// The person's last message, by its number.
    #[serde(default)]
    since: u64,
    #[serde(default)]
    next: u64,
    #[serde(default)]
    workspace: String,
    #[serde(default)]
    states: Vec<State>,
    #[serde(default)]
    tripped: Option<Tripped>,
}

fn path(data: &Path, conversation: &str) -> Result<PathBuf, String> {
    if !crate::store::valid_id(conversation) { return Err("unknown conversation".into()); }
    Ok(data.join("chat-breaker").join(format!("{conversation}.json")))
}

fn save(path: &Path, watched: &Watched) -> Result<(), String> {
    if let Some(folder) = path.parent() { std::fs::create_dir_all(folder).map_err(|e| e.to_string())?; }
    crate::store::write_atomic(path, &serde_json::to_vec(watched).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

fn point_name(conversation: &str, id: u64) -> String {
    format!("breaker-{conversation}-{id}")
}

/// The trees behind the points. Commits differ by their time, trees only by the files.
fn trees(points: &[Point]) -> Result<String, String> {
    points.iter().map(|point| restore::git(&point.repo, &["rev-parse", &format!("{}^{{tree}}", point.commit)])).collect::<Result<Vec<_>, _>>().map(|all| all.join(" "))
}

/// Notes how the files are now. An unchanged project adds nothing.
fn look(watched: &mut Watched, conversation: &str, workspace: &Path, by: &str) -> Result<bool, String> {
    let name = point_name(conversation, watched.next);
    let points = restore::take(workspace, &name)?;
    let files = trees(&points)?;
    if watched.states.last().is_some_and(|last| last.files == files && !last.past) {
        restore::forget(&points, &name);
        return Ok(false);
    }
    watched.states.push(State { id: watched.next, ts: now_ms(), by: by.into(), files, points, past: false });
    watched.next += 1;
    while watched.states.len() > KEPT {
        let old = watched.states.remove(0);
        restore::forget(&old.points, &point_name(conversation, old.id));
    }
    Ok(true)
}

fn quoted(files: &[String]) -> String {
    let mut text = files.iter().take(NAMED).map(|file| format!("`{file}`")).collect::<Vec<_>>().join(", ");
    if files.len() > NAMED { text.push_str(&format!(" and {} more", files.len() - NAMED)); }
    text
}

/// The files that keep changing back and forth, when the newest state is there for the third time.
fn files_in_circles(watched: &Watched, workspace: &Path) -> Option<Vec<String>> {
    let last = watched.states.last()?;
    let counted: Vec<&State> = watched.states.iter().filter(|state| !state.past).collect();
    if counted.iter().filter(|state| state.files == last.files).count() < SAME { return None; }
    let mut files: Vec<String> = Vec::new();
    for other in counted.iter().filter(|state| state.files != last.files) {
        for change in restore::changes(workspace, &other.points, &last.points).unwrap_or_default() {
            if !files.contains(&change.path) { files.push(change.path); }
        }
    }
    files.sort();
    Some(files)
}

/// Where the person last did something themselves; a command's result is only filed in their name.
fn persons_last(events: &[Event]) -> u64 {
    events.iter().rev().find(|event| event.sender == "human" && event.kind == "message" && crate::held::lets_go(event.trigger.as_deref(), &event.text)).map_or(0, |event| event.seq)
}

/// Without the digits: times and process numbers differ in every run.
fn gist(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().filter(|c| !c.is_ascii_digit()).collect()
}

/// The block a result belongs to, from the line at its end.
fn block_of(events: &[Event], result: &str) -> Option<String> {
    let line = result.trim_end().lines().last()?;
    let (id, index) = line.strip_prefix("(command ref ")?.strip_suffix(')')?.rsplit_once('#')?;
    let event = events.iter().find(|event| event.id == id)?;
    runcmd::fenced_blocks(&event.text).into_iter().nth(index.parse().ok()?).map(|block| block.code.trim().to_owned())
}

/// Why the words of the chat show a circle, from the events after `since`.
fn words_in_circles(events: &[Event], since: u64) -> Option<String> {
    let recent: Vec<&Event> = events.iter().filter(|event| event.seq > since && event.kind == "message").collect();
    let last = recent.iter().rev().find(|event| event.sender != "human" && event.sender != crate::council::CONSILIUM)?;
    let said = gist(&last.text);
    if last.text.trim().chars().count() >= SHORTEST && recent.iter().filter(|event| event.sender == last.sender && gist(&event.text) == said).count() >= SAME {
        return Some(format!("{} gave the same answer {SAME} times", crate::prompt::label(&last.sender)));
    }
    let mut failures: HashMap<(String, String), usize> = HashMap::new();
    let mut newest = None;
    for event in recent.iter().filter(|event| event.sender == "human" && event.text.starts_with(crate::autocontinue::RAN)) {
        let Some(code) = block_of(events, &event.text) else { continue };
        let status = event.text.lines().next().unwrap_or_default();
        if status.contains("succeeded") {
            failures.retain(|(command, _), _| *command != code);
            newest = None;
            continue;
        }
        let output = event.text.split_once('\n').map(|(_, rest)| rest.rsplit_once("\n(command ref ").map_or(rest, |(output, _)| output)).unwrap_or_default();
        let key = (code, gist(output));
        *failures.entry(key.clone()).or_default() += 1;
        newest = Some(key);
    }
    let key = newest?;
    (failures[&key] >= SAME).then(|| {
        let line = key.0.lines().next().unwrap_or_default();
        let short = crate::redact::scrub(&line[..line.floor_char_boundary(120)]).replace('`', "'");
        format!("the same command failed {SAME} times with the same output (`{short}`)")
    })
}

/// Looks once. Returns the note when the chat goes round in circles.
fn check(data: &Path, store: &Store, conversation: &str, workspace: Option<&Path>, by: &str) -> Result<Option<String>, String> {
    let _change = CHANGE.lock().unwrap_or_else(|error| error.into_inner());
    let path = path(data, conversation)?;
    let mut watched: Watched = crate::saved::read_to_change(&path)?;
    let events = store.load(conversation).map_err(|error| error.to_string())?;
    let since = persons_last(&events);
    let folder = workspace.map(|folder| folder.to_string_lossy().into_owned()).unwrap_or_default();
    if folder != watched.workspace {
        for state in watched.states.drain(..) { restore::forget(&state.points, &point_name(conversation, state.id)); }
        watched.workspace = folder;
    }
    if since > watched.since {
        watched.since = since;
        for state in &mut watched.states { state.past = true; }
    }
    // Stopped already: an answer that was still on its way says nothing new.
    let tripped = watched.tripped.as_ref().map_or(0, |tripped| tripped.seq);
    let mut files = None;
    if let Some(workspace) = workspace {
        // A folder without Git has no states; the words are still looked at.
        if look(&mut watched, conversation, workspace, by).unwrap_or(false) { files = files_in_circles(&watched, workspace); }
    }
    let (why, files) = match files {
        Some(files) => (format!("the project's files are as they were {} times before", SAME - 1), files),
        None => match words_in_circles(&events, since.max(tripped)) {
            Some(why) => (why, Vec::new()),
            None => { save(&path, &watched)?; return Ok(None); }
        },
    };
    for state in &mut watched.states { state.past = true; }
    let note = if files.is_empty() {
        format!("I stopped the AIs here, because they go round in circles: {why}. Say how to go on, and they will.")
    } else {
        format!("I stopped the AIs here, because they go round in circles: {why}. What changes back and forth: {}. Say which way is right, or go back to one of the states under Loop breaker in the Control Room.", quoted(&files))
    };
    watched.tripped = Some(Tripped { ts: now_ms(), why, files, seq: events.last().map_or(0, |event| event.seq) });
    save(&path, &watched)?;
    Ok(Some(note))
}

/// After every answer. Reading the files takes a moment, so it is done beside the turn.
pub fn after_answer(a: &Answered) -> After {
    let (data, store, conversation) = (a.data.to_path_buf(), a.store.clone(), a.conversation.to_owned());
    let (workspace, by, stop) = (a.workspace.map(PathBuf::from), a.agent.id, a.stop.clone());
    let later = async move {
        let looked = {
            let (data, store, conversation): (_, Arc<Store>, _) = (data, store.clone(), conversation.clone());
            tokio::task::spawn_blocking(move || check(&data, &store, &conversation, workspace.as_deref(), by)).await
        };
        match looked {
            Ok(Ok(Some(note))) => {
                // As the Stop button does it: held first, so that nothing starts while the turn ends.
                if let Err(error) = crate::held::hold(store.dir(), &conversation, false) { eprintln!("loop breaker: {error}"); }
                stop.cancel();
                if let Err(error) = store.record_approval_stop(&conversation) { eprintln!("loop breaker: {error}"); }
                vec![note]
            }
            Ok(Ok(None)) => Vec::new(),
            Ok(Err(error)) => { eprintln!("loop breaker: {error}"); Vec::new() }
            Err(error) => { eprintln!("loop breaker: {error}"); Vec::new() }
        }
    };
    After { notes: Vec::new(), later: vec![Box::pin(later)] }
}

/// One state as the window shows it.
#[derive(Debug, Serialize)]
pub struct Shown {
    pub id: u64,
    pub ts: u64,
    pub by: String,
    /// The first files that differ from the state before, and how many in all.
    pub files: Vec<String>,
    pub count: usize,
    /// How often this exact state is in the list.
    pub same: usize,
}

#[derive(Debug, Default, Serialize)]
pub struct View {
    pub states: Vec<Shown>,
    pub tripped: Option<Tripped>,
}

pub fn view(data: &Path, conversation: &str) -> Result<View, String> {
    let watched: Watched = crate::saved::read_to_show(&path(data, conversation)?);
    let workspace = PathBuf::from(&watched.workspace);
    let states = watched.states.iter().enumerate().map(|(at, state)| {
        let before = at.checked_sub(1).map(|at| &watched.states[at]);
        let files: Vec<String> = before.and_then(|before| restore::changes(&workspace, &before.points, &state.points).ok()).unwrap_or_default().into_iter().map(|change| change.path).collect();
        Shown { id: state.id, ts: state.ts, by: state.by.clone(), count: files.len(), files: files.into_iter().take(NAMED).collect(), same: watched.states.iter().filter(|other| other.files == state.files).count() }
    }).collect();
    Ok(View { states, tripped: watched.tripped })
}

/// Puts the project's files back to a state of the list. What is there now becomes a state itself,
/// so that going back can be undone the same way.
pub fn go_back(data: &Path, conversation: &str, id: u64) -> Result<restore::Undone, String> {
    let _change = CHANGE.lock().unwrap_or_else(|error| error.into_inner());
    let path = path(data, conversation)?;
    let mut watched: Watched = crate::saved::read_to_change(&path)?;
    let workspace = PathBuf::from(&watched.workspace);
    // Before `look`, which may drop the oldest state.
    let to = watched.states.iter().find(|state| state.id == id).ok_or("this state is no longer kept")?.points.clone();
    look(&mut watched, conversation, &workspace, "you")?;
    for state in &mut watched.states { state.past = true; }
    save(&path, &watched)?;
    let now = watched.states.last().map(|state| state.points.clone()).unwrap_or_default();
    restore::undo(&workspace, &to, &now, &format!("breaker-{conversation}-undone"))
}

/// After a conversation was deleted: its file states go too.
pub fn forget(data: &Path, conversation: &str) {
    let _change = CHANGE.lock().unwrap_or_else(|error| error.into_inner());
    let Ok(path) = path(data, conversation) else { return };
    if !path.exists() { return; }
    let watched: Watched = crate::saved::read_to_show(&path);
    for state in &watched.states { restore::forget(&state.points, &point_name(conversation, state.id)); }
    let undone: Vec<Point> = watched.states.last().map(|state| state.points.clone()).unwrap_or_default();
    restore::forget(&undone, &format!("breaker-{conversation}-undone"));
    let _ = std::fs::remove_file(&path);
}

#[tauri::command]
pub async fn oscillation_view(state: tauri::State<'_, crate::AppState>, conversation: String) -> Result<View, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || view(&engine.data, &conversation)).await
}

#[tauri::command]
pub async fn oscillation_back(state: tauri::State<'_, crate::AppState>, conversation: String, id: u64) -> Result<restore::Undone, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        if engine.busy(&conversation) { return Err("Stop the AIs first. They are still at work on these files.".into()); }
        go_back(&engine.data, &conversation, id)
    }).await
}

#[cfg(test)]
#[path = "oscillation_tests.rs"]
mod tests;
