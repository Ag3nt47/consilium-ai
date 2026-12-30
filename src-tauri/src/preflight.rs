//! Runs the project's own checks after a cloud AI has worked on it, and sends a failure back.
//!
//! A local model's work is checked while it answers (`work_check`). A cloud AI edits files with its
//! own tools, so its work is checked here, when the turn is over: Consilium's reading of every file
//! the work changed or added, new files Git does not know yet included, then the project's types,
//! lint and tests, as `work_check` finds them. A check that failed before the change does not count.
//!
//! A failure goes back to the AI that did the work, with only the lines that say what failed. It
//! gets as many tries as the person set, and no more once it has used the tokens the person set for
//! one request. Then Consilium stops and says so.
//!
//! By itself this happens only in a chat with Auto-run on: there the person has allowed commands to
//! run unattended, and a command `runcmd::risky` would hold is never a check. In any other chat the
//! panel has a button that runs the listed checks once.

use crate::engine::Engine;
use crate::own_files::JsonFile;
use crate::store::{now_ms, Event};
use crate::work_check::{self, Verdict};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// The switch in `features::FLAGS`.
pub const SWITCH: &str = "cloud_preflight";
const CHANGED: &str = "preflight/changed";
const KEPT: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rules {
    /// How often a failure goes back for one request of the person's. 0 only reports it.
    pub tries: u32,
    /// Tokens the AI may use for one request before nothing more is sent back.
    pub tokens: Option<u64>,
}

impl Default for Rules {
    fn default() -> Self {
        Self { tries: 2, tokens: None }
    }
}

/// Work of a cloud AI that waits to be checked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Waiting {
    agent: String,
    seq: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Passed,
    SentBack,
    GaveUp,
    /// There was nothing to run in this project, or nothing had changed.
    Nothing,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub ts: u64,
    pub conversation: String,
    pub agent: String,
    pub outcome: Outcome,
    /// What ran, or the check that failed.
    pub checks: Vec<String>,
    /// Not run, with the reason.
    #[serde(default)]
    pub skipped: Vec<String>,
    #[serde(default)]
    pub evidence: String,
    pub took_ms: u64,
}

/// The failures sent back for one request of the person's.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Sent {
    /// The number of the person's message.
    request: u64,
    times: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct State {
    rules: Rules,
    waiting: BTreeMap<String, Waiting>,
    sent: BTreeMap<String, Sent>,
    /// The newest last.
    results: Vec<Report>,
}

static FILE: JsonFile<State> = JsonFile::new("preflight.json");
/// Conversations whose checks are running now.
static RUNNING: LazyLock<Mutex<HashSet<(PathBuf, String)>>> = LazyLock::new(Default::default);

/// After a cloud AI's answer that could have changed files, its work is put on the list.
pub(crate) fn after_answer(a: &crate::turn_hooks::Answered) -> crate::turn_hooks::After {
    let access = a.settings.access.get(a.agent.id).copied().unwrap_or(a.settings.default_access);
    // With copies of its own, its work is not in this folder yet.
    let apart = access == crate::config::Access::Unrestricted && a.settings.isolate_agents;
    if !a.local && a.workspace.is_some() && matches!(access, crate::config::Access::Edit | crate::config::Access::Unrestricted) && !apart && crate::auto_run::is_on(a.store.dir(), a.conversation) {
        let waiting = Waiting { agent: a.agent.id.into(), seq: a.event.seq };
        if let Err(error) = FILE.change(a.data, |state| { state.waiting.insert(a.conversation.into(), waiting); Ok(()) }) {
            eprintln!("consilium: an answer will not be checked: {error}");
        }
    }
    Default::default()
}

/// The commit the work began from, and whether anything differs from it now. An AI may commit what
/// it did, so this is the last commit from before the person asked, not simply the last one.
fn began(workspace: &Path, asked_ms: u64) -> (String, bool) {
    let git = |args: &[&str]| crate::ci::run_with_timeout(Path::new("git"), workspace, args, Duration::from_secs(20)).map(|out| out.trim().to_string());
    // Git counts whole seconds. A commit in the second of the request belongs to the work.
    let before = format!("--before=@{} +0000", (asked_ms / 1_000).saturating_sub(1));
    let base = git(&["rev-list", "-1", &before, "HEAD"]).ok().filter(|base| !base.is_empty() && git(&["rev-parse", "HEAD"]).is_ok_and(|head| head != *base));
    let changed = base.is_some() || git(&["status", "--porcelain", "--untracked-files=normal"]).map_or(true, |out| !out.is_empty());
    (base.unwrap_or_else(|| work_check::LAST_COMMIT.into()), changed)
}

/// Whether the newest work in a conversation is checked here. Its files are read then too, so
/// `repair_feedback` leaves them alone: the same fault would go back twice.
pub(crate) fn takes_care_of(data: &Path, conversation: &str) -> bool {
    crate::features::is_on(data, SWITCH) && (FILE.read(data).waiting.contains_key(conversation)
        || RUNNING.lock().unwrap_or_else(|e| e.into_inner()).contains(&(data.to_path_buf(), conversation.to_string())))
}

fn folder(engine: &Engine, conversation: &str) -> Option<PathBuf> {
    crate::working_folder(&engine.store, conversation, engine.config.get().default_workspace.clone()).ok().map(|(path, _)| path)
}

/// One look at the list (see `background`).
pub(crate) fn step(engine: &Arc<Engine>, _first: bool) {
    for (conversation, work) in FILE.read(&engine.data).waiting {
        if engine.busy(&conversation) {
            continue;
        }
        let gone = engine.store.meta(&conversation).is_err() || engine.held(&conversation) || !crate::auto_run::is_on(engine.store.dir(), &conversation);
        let folder = folder(engine, &conversation).filter(|_| !gone);
        let Some(folder) = folder else {
            let _ = FILE.change(&engine.data, |state| { state.waiting.remove(&conversation); Ok(()) });
            continue;
        };
        begin(engine, &conversation, &work, folder, true);
    }
}

/// Takes the conversation off the list of running checks however they end.
struct Ends(Arc<Engine>, String, Option<Outcome>);

impl Drop for Ends {
    fn drop(&mut self) {
        RUNNING.lock().unwrap_or_else(|e| e.into_inner()).remove(&(self.0.data.clone(), self.1.clone()));
        self.0.ui.signal(CHANGED, &serde_json::json!({ "running": false, "outcome": self.2 }));
    }
}

fn running(engine: &Engine, conversation: &str) -> bool {
    RUNNING.lock().unwrap_or_else(|e| e.into_inner()).contains(&(engine.data.clone(), conversation.to_string()))
}

fn begin(engine: &Arc<Engine>, conversation: &str, work: &Waiting, folder: PathBuf, send_back: bool) -> bool {
    if !RUNNING.lock().unwrap_or_else(|e| e.into_inner()).insert((engine.data.clone(), conversation.to_string())) {
        return false;
    }
    let ends = Ends(engine.clone(), conversation.to_string(), None);
    // The list may have been read before the last checks of this chat took the answer off it.
    if send_back && FILE.read(&engine.data).waiting.get(conversation) != Some(work) {
        return false;
    }
    engine.ui.signal(CHANGED, &serde_json::json!({ "running": true }));
    let (engine, conversation, work) = (engine.clone(), conversation.to_string(), work.clone());
    engine.clone().background(async move {
        // The whole value moves in here, and is dropped when the checks are over.
        let mut ends = ends;
        ends.2 = check(&engine, &conversation, &work, &folder, send_back).await;
    });
    true
}

async fn check(engine: &Arc<Engine>, conversation: &str, work: &Waiting, folder: &Path, send_back: bool) -> Option<Outcome> {
    let started = std::time::Instant::now();
    let stop = CancellationToken::new();
    // Only what is said from here on can mean that the files changed under the checks.
    let heard = engine.store.last_seq(conversation);
    let asked = request(&engine.store.load(conversation).unwrap_or_default()).map_or_else(now_ms, |event| event.ts);
    let look = folder.to_path_buf();
    // Nothing changed since the work began: there is nothing to check.
    let (base, any) = tokio::task::spawn_blocking(move || began(&look, asked)).await.unwrap_or_else(|_| (work_check::LAST_COMMIT.into(), true));
    let checks = if any { work_check::plan(folder, std::env::consts::OS, &crate::skills::library_dir(&engine.data)) } else { Vec::new() };
    let scratch = engine.data.join("run");
    let work_through = work_check::run(&checks, folder, &scratch, std::env::consts::OS, &stop, Some(&base), |_| {});
    tokio::pin!(work_through);
    // Stop in this chat, Auto-run or this feature switched off, all end the checks too.
    let verdict = loop {
        tokio::select! {
            verdict = &mut work_through => break verdict,
            _ = tokio::time::sleep(Duration::from_millis(500)) => {
                let still = !send_back || !engine.held(conversation) && crate::auto_run::is_on(engine.store.dir(), conversation);
                if !still || !crate::features::is_on(&engine.data, SWITCH) {
                    stop.cancel();
                }
            }
        }
    };
    let Ok(verdict) = verdict else {
        let _ = FILE.change(&engine.data, |state| { state.waiting.remove(conversation); Ok(()) });
        return None;
    };
    let mut result = Report {
        ts: now_ms(), conversation: conversation.into(), agent: work.agent.clone(), outcome: Outcome::Nothing,
        checks: vec![], skipped: vec![], evidence: String::new(), took_ms: started.elapsed().as_millis() as u64,
    };
    let mut note = None;
    match verdict {
        Verdict::Nothing => {}
        Verdict::Passed { ran, skipped, .. } => {
            result.outcome = Outcome::Passed;
            (result.checks, result.skipped) = (ran, skipped);
        }
        Verdict::Failed { check, evidence } => {
            let evidence = crate::handover_log::clean(&evidence, 700);
            result.checks = vec![check.clone()];
            result.evidence = evidence.clone();
            let events = engine.store.load(conversation).unwrap_or_default();
            // Something else began meanwhile: what failed may be half of the next change. It is
            // checked again when that is done.
            if send_back && (engine.busy(conversation) || events.iter().any(|event| event.seq > heard && event.kind == "message")) {
                return None;
            }
            let state = FILE.read(&engine.data);
            let (request, used) = this_request(&events, &work.agent);
            let times = state.sent.get(conversation).filter(|sent| sent.request == request).map_or(0, |sent| sent.times);
            let why = if !send_back { Some("You ran the checks yourself.".to_string()) } else { enough(&state.rules, times, used) };
            result.outcome = if why.is_none() { Outcome::SentBack } else { Outcome::GaveUp };
            note = send_back.then_some((check, evidence, request, times, why));
        }
    }
    let saved = FILE.change(&engine.data, |state| {
        // An answer that came meanwhile keeps its place on the list.
        if state.waiting.get(conversation).is_some_and(|waiting| waiting.seq <= work.seq) {
            state.waiting.remove(conversation);
        }
        if let Some((_, _, request, times, None)) = &note {
            state.sent.insert(conversation.into(), Sent { request: *request, times: times + 1 });
        }
        state.results.push(result.clone());
        let extra = state.results.len().saturating_sub(KEPT);
        state.results.drain(..extra);
        Ok(())
    });
    // Without the count on disk a restart could send the same failure back for ever.
    if let (Ok(()), Some((check, evidence, _, times, why))) = (saved, note) {
        tell(engine, conversation, &work.agent, &check, &evidence, times, why);
    }
    Some(result.outcome)
}

fn tell(engine: &Arc<Engine>, conversation: &str, agent: &str, check: &str, evidence: &str, times: u32, why: Option<String>) {
    let name = crate::agents::by_id(agent).map_or(agent, |agent| agent.name);
    let seen = format!("Consilium ran the project's checks after {name}'s work. `{check}` fails:\n```text\n{evidence}\n```\n");
    let (what, sent) = match &why {
        None => {
            let note = format!("{seen}{name}: fix the cause of exactly this. Do not switch the check off, skip a test or delete an assertion.");
            (format!("`{check}` failed after {name}'s work, so it went back, try {}.", times + 1), engine.hand_back(conversation, &note, vec![agent.into()]))
        }
        Some(why) => (format!("`{check}` still fails after {name}'s work. {why}"), engine.note(conversation, &format!("{seen}{why}"))),
    };
    if let Err(error) = sent {
        eprintln!("consilium: a failed check was not reported: {error}");
    }
    crate::decisions::add(&engine.data, engine.ui.as_ref(), "check", conversation, &[agent.to_string()], &what, None);
}

/// Why nothing more is sent back, if so.
fn enough(rules: &Rules, times: u32, used: u64) -> Option<String> {
    if times >= rules.tries {
        return Some(match rules.tries {
            0 => "It was not sent back, because you set no tries.".into(),
            1 => "It was sent back once, as you set, so Consilium stops here.".into(),
            tries => format!("It was sent back {tries} times, as you set, so Consilium stops here."),
        });
    }
    rules.tokens.filter(|most| used >= *most)
        .map(|most| format!("{used} tokens were used for this request and you set {most}, so Consilium stops here."))
}

/// The person's last own message.
fn request(events: &[Event]) -> Option<&Event> {
    events.iter().rev().find(|event| event.sender == "human" && event.kind == "message" && event.trigger.is_none()
        && !event.text.starts_with(crate::autocontinue::RAN) && crate::autocontinue::decided_request(&event.text).is_none())
}

/// The number of the person's last own message, and what `agent` has used since.
fn this_request(events: &[Event], agent: &str) -> (u64, u64) {
    let request = request(events).map_or(0, |event| event.seq);
    let used = events.iter().filter(|event| event.seq > request && event.sender == agent).filter_map(|event| event.usage.as_ref())
        .map(|usage| usage.total_tokens).sum();
    (request, used)
}

/// A deleted conversation takes its results along.
pub(crate) fn forget_conversation(data: &Path, conversation: &str) {
    let state = FILE.read(data);
    if state.waiting.contains_key(conversation) || state.sent.contains_key(conversation) || state.results.iter().any(|result| result.conversation == conversation) {
        let _ = FILE.change(data, |state| {
            state.waiting.remove(conversation);
            state.sent.remove(conversation);
            state.results.retain(|result| result.conversation != conversation);
            Ok(())
        });
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct View {
    pub rules: Rules,
    /// The checks that would run here, as commands.
    pub checks: Vec<String>,
    pub has_folder: bool,
    pub auto_run: bool,
    pub running: bool,
    /// Of this conversation, the newest first.
    pub results: Vec<Report>,
}

fn view(engine: &Engine, conversation: Option<&str>) -> View {
    let state = FILE.read(&engine.data);
    let folder = conversation.and_then(|id| folder(engine, id));
    let checks = folder.as_ref().map(|folder| work_check::plan(folder, std::env::consts::OS, &crate::skills::library_dir(&engine.data))
        .into_iter().map(|check| check.shown).collect()).unwrap_or_default();
    View {
        rules: state.rules, checks, has_folder: folder.is_some(),
        auto_run: conversation.is_some_and(|id| crate::auto_run::is_on(engine.store.dir(), id)),
        running: conversation.is_some_and(|id| running(engine, id)),
        results: state.results.into_iter().rev().filter(|result| Some(result.conversation.as_str()) == conversation).collect(),
    }
}

#[tauri::command]
pub async fn preflight_view(state: tauri::State<'_, crate::AppState>, conversation: Option<String>) -> Result<View, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || Ok(view(&engine, conversation.as_deref()))).await
}

#[tauri::command]
pub async fn preflight_rules(state: tauri::State<'_, crate::AppState>, rules: Rules) -> Result<(), String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || set_rules(&engine, rules)).await
}

fn set_rules(engine: &Engine, rules: Rules) -> Result<(), String> {
    if rules.tries > 5 || rules.tokens == Some(0) {
        return Err("Set at most 5 tries, and more than zero tokens or none at all.".into());
    }
    FILE.change(&engine.data, |state| { state.rules = rules; Ok(()) })?;
    engine.ui.signal(CHANGED, &serde_json::Value::Null);
    Ok(())
}

/// Runs the checks the panel lists, once, because the person pressed the button. `checks` is what
/// they saw: if the project asks for others by now, nothing runs.
#[tauri::command]
pub async fn preflight_run(state: tauri::State<'_, crate::AppState>, conversation: String, checks: Vec<String>) -> Result<(), String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || run_now(&engine, &conversation, &checks)).await
}

fn run_now(engine: &Arc<Engine>, conversation: &str, seen: &[String]) -> Result<(), String> {
    if !crate::features::is_on(&engine.data, SWITCH) {
        return Err("Checks after a cloud AI's work are switched off.".into());
    }
    if engine.busy(conversation) {
        return Err("The council is at work in this conversation. Wait until it is done.".into());
    }
    let folder = folder(engine, conversation).ok_or("This conversation has no project folder.")?;
    let now = view(engine, Some(conversation)).checks;
    if now.is_empty() {
        return Err("Consilium knows no check for this project.".into());
    }
    if now != seen {
        return Err("The project's checks have changed since you saw the list. Look at it again.".into());
    }
    let events = engine.store.load(conversation)?;
    let agent = events.iter().rev().find(|event| event.kind == "message" && event.sender != "human" && event.sender != crate::council::CONSILIUM)
        .map_or(crate::council::CONSILIUM.to_string(), |event| event.sender.clone());
    let work = Waiting { agent, seq: events.last().map_or(0, |event| event.seq) };
    if begin(engine, conversation, &work, folder, false) { Ok(()) } else { Err("The checks are running already.".into()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{played, temp, Bench};

    fn git(dir: &Path, args: &[&str]) {
        let done = std::process::Command::new("git").args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"]).args(args).current_dir(dir).output().unwrap();
        assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    }

    /// A project with one commit whose files Consilium can read without any tool installed.
    fn project(name: &str) -> crate::test_support::Folder {
        let dir = temp(name);
        std::fs::write(dir.0.join("data.json"), "{\"a\": 1}\n").unwrap();
        git(&dir.0, &["init", "-q"]);
        git(&dir.0, &["add", "."]);
        git(&dir.0, &["commit", "-q", "-m", "start"]);
        dir
    }

    async fn settle(bench: &Bench, conversation: &str) {
        for _ in 0..1_500 {
            step(&bench.engine, false);
            tokio::time::sleep(Duration::from_millis(20)).await;
            if !running(&bench.engine, conversation) && !bench.engine.busy(conversation) && !FILE.read(&bench.engine.data).waiting.contains_key(conversation) {
                return;
            }
        }
        panic!("the checks never ended: {:?}", bench.texts(conversation));
    }

    fn chat(bench: &Bench, dir: &Path) -> String {
        let conv = bench.engine.store.create("Work").unwrap().id;
        bench.engine.store.set_workspace(&conv, Some(&dir.display().to_string())).unwrap();
        crate::auto_run::set(bench.engine.store.dir(), &conv, true).unwrap();
        conv
    }

    /// The AI writes a new file that does not parse, one Git has never seen. It is told, fixes it,
    /// and nothing more is sent.
    #[tokio::test]
    async fn a_broken_new_file_goes_back_and_the_fix_passes() {
        let dir = project("preflight-fix");
        let file = dir.0.join("new.json");
        let written = file.clone();
        let bench = played(r#"{"members":["claude"],"default_access":"edit"}"#, move |_, events| {
            let told = events.iter().any(|event| event.text.contains("new.json"));
            std::fs::write(&written, if told { "{\"b\": 2}" } else { "{\"b\": " }).unwrap();
            if told { "Fixed.".into() } else { "Done.".into() }
        });
        crate::features::set(&bench.engine.data, SWITCH, true).unwrap();
        let conv = chat(&bench, &dir.0);
        bench.engine.send(&conv, "Add a settings file", vec!["claude".into()], 1).unwrap();
        bench.idle(&conv).await;
        settle(&bench, &conv).await;
        let results = view(&bench.engine, Some(&conv)).results;
        assert_eq!(results.iter().map(|result| result.outcome).collect::<Vec<_>>(), [Outcome::Passed, Outcome::SentBack], "{results:?} {:?}", bench.texts(&conv));
        assert!(results[1].evidence.contains("new.json"), "{}", results[1].evidence);
        assert_eq!(bench.texts(&conv).iter().filter(|text| *text == "Fixed.").count(), 1);
    }

    #[tokio::test]
    async fn a_failure_that_stays_is_sent_back_as_often_as_was_set_and_no_more() {
        let dir = project("preflight-stuck");
        let file = dir.0.join("new.json");
        let bench = played(r#"{"members":["claude"],"default_access":"edit"}"#, move |_, _| {
            std::fs::write(&file, "{\"b\": ").unwrap();
            "Done.".into()
        });
        let engine = &bench.engine;
        crate::features::set(&engine.data, SWITCH, true).unwrap();
        set_rules(engine, Rules { tries: 1, tokens: None }).unwrap();
        let conv = chat(&bench, &dir.0);
        engine.send(&conv, "Add a settings file", vec!["claude".into()], 1).unwrap();
        bench.idle(&conv).await;
        settle(&bench, &conv).await;
        assert_eq!(bench.texts(&conv).iter().filter(|text| *text == "Done.").count(), 2);
        assert!(bench.texts(&conv).last().unwrap().contains("sent back once, as you set"), "{:?}", bench.texts(&conv));
        assert_eq!(crate::decisions::all(&engine.data).len(), 2);
    }

    /// Another AI answered after the one whose work is checked. That is not a change under the
    /// checks, and must not start them over and over.
    #[tokio::test]
    async fn an_answer_that_came_later_in_the_turn_does_not_repeat_the_checks_for_ever() {
        let dir = project("preflight-two");
        std::fs::write(dir.0.join("new.json"), "{\"b\": ").unwrap();
        let bench = crate::test_support::temp_engine("");
        let engine = &bench.engine;
        crate::features::set(&engine.data, SWITCH, true).unwrap();
        set_rules(engine, Rules { tries: 0, tokens: None }).unwrap();
        let conv = chat(&bench, &dir.0);
        engine.store.append(&conv, "human", "message", vec![], "Add a settings file").unwrap();
        let work = engine.store.append(&conv, "claude", "message", vec![], "Done.").unwrap();
        engine.store.append(&conv, "gpt", "message", vec![], "I agree.").unwrap();
        FILE.change(&engine.data, |state| { state.waiting.insert(conv.clone(), Waiting { agent: "claude".into(), seq: work.seq }); Ok(()) }).unwrap();
        settle(&bench, &conv).await;
        let results = view(engine, Some(&conv)).results;
        assert_eq!(results.iter().map(|result| result.outcome).collect::<Vec<_>>(), [Outcome::GaveUp]);

        forget_conversation(&engine.data, &conv);
        assert!(view(engine, Some(&conv)).results.is_empty());
    }

    /// An AI that commits what it did is checked all the same.
    #[tokio::test]
    async fn committed_work_is_checked_too() {
        let dir = project("preflight-commit");
        // The first commit has to be older than the request, in whole seconds.
        tokio::time::sleep(Duration::from_millis(1_200)).await;
        let folder = dir.0.clone();
        let bench = played(r#"{"members":["claude"],"default_access":"edit"}"#, move |_, events| {
            let told = events.iter().any(|event| event.text.contains("new.json"));
            std::fs::write(folder.join("new.json"), if told { "{\"b\": 2}" } else { "{\"b\": " }).unwrap();
            git(&folder, &["add", "."]);
            git(&folder, &["commit", "-q", "-m", "work"]);
            if told { "Fixed.".into() } else { "Done.".into() }
        });
        crate::features::set(&bench.engine.data, SWITCH, true).unwrap();
        let conv = chat(&bench, &dir.0);
        bench.engine.send(&conv, "Add a settings file", vec!["claude".into()], 1).unwrap();
        bench.idle(&conv).await;
        settle(&bench, &conv).await;
        let results = view(&bench.engine, Some(&conv)).results;
        assert_eq!(results.iter().map(|result| result.outcome).collect::<Vec<_>>(), [Outcome::Passed, Outcome::SentBack], "{results:?}");
    }

    /// Without Auto-run nothing runs by itself; the button runs what was shown, and only that.
    #[tokio::test]
    async fn without_auto_run_the_checks_run_only_when_asked_for() {
        let dir = project("preflight-button");
        let file = dir.0.join("new.json");
        let bench = played(r#"{"members":["claude"],"default_access":"edit"}"#, move |_, _| {
            std::fs::write(&file, "{\"b\": ").unwrap();
            "Done.".into()
        });
        let engine = &bench.engine;
        crate::features::set(&engine.data, SWITCH, true).unwrap();
        let conv = chat(&bench, &dir.0);
        crate::auto_run::set(engine.store.dir(), &conv, false).unwrap();
        engine.send(&conv, "Add a settings file", vec!["claude".into()], 1).unwrap();
        bench.idle(&conv).await;
        assert!(FILE.read(&engine.data).waiting.is_empty());
        let before = bench.texts(&conv);
        assert!(run_now(engine, &conv, &["something else".into()]).is_err());
        run_now(engine, &conv, &view(engine, Some(&conv)).checks).unwrap();
        settle(&bench, &conv).await;
        let results = view(engine, Some(&conv)).results;
        assert_eq!((results.len(), results[0].outcome), (1, Outcome::GaveUp));
        assert_eq!(bench.texts(&conv), before, "the result is in the panel, and nobody is asked");
    }

    #[test]
    fn the_token_budget_ends_the_tries_too() {
        let rules = Rules { tries: 3, tokens: Some(1_000) };
        assert_eq!(enough(&rules, 0, 999), None);
        assert!(enough(&rules, 0, 1_000).unwrap().contains("you set 1000"));
        assert!(enough(&rules, 3, 0).unwrap().contains("3 times"));
    }
}
