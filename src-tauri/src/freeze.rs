//! Freeze controls: ends what an AI or a command box is doing, for one of them or for all.
//!
//! - Interrupt ends the answer in progress. The AI stays in the conversation.
//! - Kill also switches the AI off in the conversation until it is started again, and makes sure
//!   that every program it started is gone, also one that had left its process group.
//! - Restart ends matching answers and background runs in the chat, then asks the interrupted AIs again.
//!
//! They need no switch: they only end things, except for Restart, which is the person's own click.

use crate::engine::Engine;
use crate::live_runs::{self, Run, What};
use crate::one_shot::{self, Limits};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long an ending gets before the process is ended by force, and how long a restart waits.
const GRACE: Duration = Duration::from_secs(4);
const GONE: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Interrupt,
    Kill,
    Restart,
}

/// What an action did, for the window to say.
#[derive(Debug, Default, Clone, PartialEq, Serialize)]
pub struct Done {
    /// The AIs and boxes that were at work and are ended.
    pub ended: usize,
    /// Programs that had to be ended one by one.
    pub forced: usize,
    pub asked_again: usize,
    /// Turns that belong to the terminal command, which only a stop of the whole turn reaches.
    pub elsewhere: usize,
}

fn answer(program: &str, args: &[&str]) -> Option<String> {
    let mut cmd = std::process::Command::new(program);
    cmd.args(args);
    let done = one_shot::run_blocking(cmd, Limits { time: Duration::from_secs(8), keep: one_shot::ANSWER, stop: None }).ok()?;
    done.success().then(|| done.stdout.text())
}

fn windows() -> bool {
    std::env::consts::OS == "windows"
}

/// A process, told from a later one that got the same number by when it started.
#[derive(Debug, Clone, PartialEq)]
struct Process {
    pid: u32,
    born: String,
}

/// Every process of this computer: number, parent, group and start.
fn processes() -> HashMap<u32, (u32, u32, String)> {
    if windows() { return HashMap::new(); }
    let text = answer("ps", &["-axo", "pid=,ppid=,pgid=,lstart="]).unwrap_or_default();
    text.lines().filter_map(|line| {
        let mut words = line.split_whitespace();
        let mut number = || words.next()?.parse::<u32>().ok();
        let (pid, parent, group) = (number()?, number()?, number()?);
        Some((pid, (parent, group, words.collect::<Vec<_>>().join(" "))))
    }).collect()
}

/// `leader`, its process group, and all that these started, whatever group they moved to.
fn family(leader: u32, all: &HashMap<u32, (u32, u32, String)>) -> Vec<Process> {
    let mut found: Vec<u32> = all.iter().filter(|(pid, (_, group, _))| **pid == leader || *group == leader).map(|(pid, _)| *pid).collect();
    let mut at = 0;
    while at < found.len() {
        let parent = found[at];
        found.extend(all.iter().filter(|(pid, (above, _, _))| *above == parent && !found.contains(pid)).map(|(pid, _)| *pid).collect::<Vec<_>>());
        at += 1;
    }
    found.into_iter().map(|pid| Process { pid, born: all[&pid].2.clone() }).collect()
}

/// The programs behind `runs` as they are now, before anything is ended: afterwards nobody could
/// tell whose child a process was.
fn families(runs: &[Arc<Run>]) -> Vec<Process> {
    let all = processes();
    runs.iter().filter_map(|run| run.pid()).flat_map(|pid| family(pid, &all)).collect()
}

/// Ends by force what is still there. Returns how many it were.
fn finish_off(family: &[Process]) -> usize {
    if family.is_empty() { return 0; }
    let all = processes();
    let left: Vec<String> = family.iter().filter(|one| all.get(&one.pid).is_some_and(|(_, _, born)| *born == one.born) && one.pid != std::process::id()).map(|one| one.pid.to_string()).collect();
    if left.is_empty() { return 0; }
    let mut args = vec!["-KILL"];
    args.extend(left.iter().map(String::as_str));
    let _ = answer("kill", &args);
    left.len()
}

/// Keep processes found by the initial snapshot and add any still-live descendants found by a
/// second snapshot. A command can create a child between those snapshots; dropping the first
/// snapshot would re-open the race this kill path is intended to close.
fn merge_processes(mut first: Vec<Process>, later: Vec<Process>) -> Vec<Process> {
    for process in later {
        if !first.contains(&process) {
            first.push(process);
        }
    }
    first
}

/// The runs an action is about: one box, one AI, or everything in a conversation or everywhere.
fn chosen(data: &std::path::Path, conversation: Option<&str>, agent: Option<&str>, run: Option<u64>) -> Vec<Arc<Run>> {
    live_runs::all().into_iter().filter(|live| live.data == data && !live.ended())
        .filter(|live| conversation.is_none_or(|id| live.conversation == id))
        .filter(|live| run.is_none_or(|id| live.id == id) && agent.is_none_or(|id| live.agent == id))
        .collect()
}

async fn gone(runs: &[Arc<Run>], within: Duration) -> bool {
    let until = Instant::now() + within;
    while runs.iter().any(|run| !run.ended()) {
        if Instant::now() >= until { return false; }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    true
}

/// `agent` or `run` for one, neither for all; without `conversation`, in every conversation.
pub async fn act(engine: &Arc<Engine>, conversation: Option<&str>, agent: Option<&str>, run: Option<u64>, action: Action) -> Result<Done, String> {
    if action == Action::Restart && run.is_some() { return Err("A command box runs once. Ask the AI for a new one.".into()); }
    let mut runs = chosen(&engine.data, conversation, agent, run);
    // A single AI's Interrupt and Kill still apply only to its answer. Restart may
    // also end its current background work in this chat, never a command box or a loose job.
    runs.retain(|live| match action {
        Action::Restart => live.what == What::Turn
            || (live.what == What::Beside && conversation.is_some() && !live.conversation.is_empty()),
        Action::Interrupt | Action::Kill => agent.is_none() || live.what == What::Turn,
    });
    // Only its own panel can tell a worker's job from the try it is at: ended here, it would be tried again.
    if run.is_some() && runs.iter().any(|run| run.what == What::Beside) { return Err("This is background work. End it in its own panel, or end everything here.".into()); }
    let mut done = Done { ended: runs.len(), ..Done::default() };
    let family = if action == Action::Kill {
        let runs = runs.clone();
        tokio::task::spawn_blocking(move || families(&runs)).await.unwrap_or_default()
    } else { Vec::new() };
    if windows() && action == Action::Kill {
        // Windows finds what a program started only while that program runs.
        for pid in runs.iter().filter_map(|run| run.pid()) { let _ = tokio::task::spawn_blocking(move || answer("taskkill", &["/PID", &pid.to_string(), "/T", "/F"])).await; }
    }
    let mut again: Vec<(String, Vec<String>)> = Vec::new();
    let mut remember = |conversation: &str, agent: &str| match again.iter_mut().find(|(id, _)| id == conversation) {
        Some((_, agents)) => if !agents.iter().any(|id| id == agent) { agents.push(agent.into()) },
        None => again.push((conversation.into(), vec![agent.into()])),
    };
    for live in &runs {
        if live.what == What::Box { live.stop.cancel(); continue; }
        if live.what == What::Beside { continue; }
        remember(&live.conversation, &live.agent);
        if agent.is_none() { continue; }
        match action {
            Action::Kill => { engine.set_ai_on(&live.conversation, &live.agent, false)?; }
            _ => { engine.stop_agent_in(&live.conversation, &live.agent); }
        }
    }
    if let (Some(conversation), Some(agent), true, Action::Kill) = (conversation, agent, runs.is_empty(), action) {
        engine.set_ai_on(conversation, agent, false)?;
    }
    if agent.is_none() && run.is_none() {
        let mut everywhere: Vec<String> = match conversation { Some(id) => vec![id.into()], None => engine.running_ids() };
        if action != Action::Restart { everywhere.extend(runs.iter().map(|run| run.conversation.clone()).filter(|id| !id.is_empty())); }
        everywhere.sort();
        everywhere.dedup();
        for id in &everywhere {
            if engine.busy(id) && !engine.running_here(id) { done.elsewhere += 1; }
            if action == Action::Restart { engine.stop_and_wait(id).await; } else { engine.stop_by_person(id)?; }
        }
    }
    // After the conversations are stopped, so that a worker rests instead of trying again.
    for live in runs.iter().filter(|live| live.what == What::Beside) { live.stop.cancel(); }
    // Re-read before waiting for the leader to exit, while its descendants are still identifiable.
    // The first snapshot is retained for children that exit between snapshots; the second catches
    // a child created just as Kill began without weakening the birth-time guard in `finish_off`.
    let family = if action == Action::Kill {
        let late_runs = runs.clone();
        let original = family.clone();
        tokio::task::spawn_blocking(move || merge_processes(family, families(&late_runs)))
            .await
            .unwrap_or(original)
    } else { family };
    let ended = gone(&runs, if action == Action::Restart { GONE } else { GRACE }).await;
    if action == Action::Kill {
        done.forced = tokio::task::spawn_blocking(move || finish_off(&family)).await.unwrap_or_default();
    }
    if action != Action::Restart { return Ok(done); }
    if !ended { return Err("It has not ended yet, so it was not asked again. Use Kill, then Start.".into()); }
    // The panel also uses Restart for "Start again" after Kill. An idle AI or a
    // background run alone is not an interrupted turn.
    if let (Some(conversation), Some(agent), true) = (conversation, agent, runs.is_empty()) {
        if crate::switched::is_chat_off(engine.store.dir(), conversation, agent) {
            again.push((conversation.into(), vec![agent.into()]));
        }
    }
    for (conversation, agents) in again {
        let names = agents.iter().map(|id| crate::prompt::label(id)).collect::<Vec<_>>().join(", ");
        for agent in &agents { if crate::switched::is_chat_off(engine.store.dir(), &conversation, agent) { engine.set_ai_on(&conversation, agent, true)?; } }
        engine.let_go(&conversation);
        engine.ask_again(&conversation, &agents, &format!("Restarted {names}. The answer before this was cut off by the person. Start again from the last request, and look first at what is already done.")).await?;
        done.asked_again += agents.len();
    }
    Ok(done)
}

#[tauri::command]
pub async fn freeze_act(state: tauri::State<'_, crate::AppState>, conversation: Option<String>, agent: Option<String>, run: Option<u64>, action: Action) -> Result<Done, String> {
    let engine = state.engine.clone();
    act(&engine, conversation.as_deref(), agent.as_deref(), run, action).await
}

/// The AIs switched off in a conversation, and whether all are held there.
#[derive(Debug, Serialize)]
pub struct Still {
    pub off: Vec<String>,
    pub held: bool,
}

#[tauri::command]
pub async fn freeze_still(state: tauri::State<'_, crate::AppState>, conversation: String) -> Result<Still, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || Ok(Still { off: crate::switched::off(engine.store.dir(), &conversation), held: engine.held(&conversation) })).await
}

#[cfg(test)]
#[path = "freeze_tests.rs"]
mod tests;
