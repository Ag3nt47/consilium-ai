//! Faults in what an AI just wrote, handed back to it while it still knows what it did.
//!
//! After an answer in a conversation with a project folder, the files that changed since the
//! person's message are read the way `file_check` reads them: does it parse, are there marks of a
//! merge left, does an import lead nowhere. No command of the project runs and no AI is asked. What
//! is found goes back to the AI that answered last (which file is whose cannot be told when several
//! answered), once with the exact lines, and once more if
//! other faults are left after that. Then the person is told and it stops.
//!
//! A mission and the night shift check their work at the end by themselves, and so does "Check a
//! cloud AI's work" where it runs; this is for every other conversation.

use crate::engine::Engine;
use crate::turn_hooks::{After, Answered};
use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

pub const SWITCH: &str = "repair_feedback";
/// How often it goes back before the person is told instead.
const TRIES: u32 = 2;

#[derive(Clone)]
struct Look { agent: String, workspace: String }
#[derive(Default)]
struct Told { faults: Vec<String>, times: u32, message: u64 }

/// Conversations whose newest answer was not looked at yet.
static WAITING: Mutex<Option<HashMap<String, Look>>> = Mutex::new(None);
static TOLD: Mutex<Option<HashMap<String, Told>>> = Mutex::new(None);

pub fn after_answer(a: &Answered) -> After {
    if let Some(workspace) = a.workspace.filter(|_| !a.stop.is_cancelled()) {
        WAITING.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default()
            .insert(a.conversation.to_owned(), Look { agent: a.agent.id.to_owned(), workspace: workspace.to_owned() });
    }
    After::default()
}

pub fn step(engine: &Arc<Engine>, first: bool) {
    let mut waiting = WAITING.lock().unwrap_or_else(|e| e.into_inner());
    let all = waiting.get_or_insert_default();
    // What was answered while it was off is not looked at now.
    if first { all.clear(); }
    let ready: Vec<(String, Look)> = all.iter().filter(|(id, _)| !engine.busy(id)).map(|(id, look)| (id.clone(), look.clone())).collect();
    for (id, _) in &ready { all.remove(id); }
    drop(waiting);
    for (conversation, look) in ready {
        if let Err(why) = one(engine, &conversation, &look) { eprintln!("repair feedback: {why}"); }
    }
}

/// The files that differ from the last commit and were written since `since`.
fn written(project: &Path, since: u64) -> Result<BTreeSet<String>, String> {
    let mut found = BTreeSet::new();
    for args in [["diff", "--name-only", "--relative", "-z", "--diff-filter=d", "HEAD"].as_slice(), ["ls-files", "--others", "--exclude-standard", "-z"].as_slice()] {
        found.extend(crate::ci::run_with_timeout(Path::new("git"), project, args, Duration::from_secs(10))?.split('\0').filter(|name| !name.is_empty()).map(str::to_owned));
    }
    found.retain(|name| std::fs::metadata(project.join(name)).and_then(|about| about.modified()).ok()
        .and_then(|at| at.duration_since(UNIX_EPOCH).ok()).is_some_and(|at| at.as_millis() as u64 >= since));
    Ok(found)
}

fn one(engine: &Arc<Engine>, conversation: &str, look: &Look) -> Result<(), String> {
    if engine.held(conversation) || crate::preflight::takes_care_of(&engine.data, conversation) || crate::peer_sync::is_mirror(conversation) || crate::night_shift::is_job(&engine.data, conversation)
        || crate::mission::active(&engine.data, conversation).is_some() {
        return Ok(());
    }
    let events = engine.store.load(conversation)?;
    // Only an AI that may change files here can have made them, or mend them.
    if matches!(engine.config.access(&look.agent), crate::config::Access::Chat | crate::config::Access::Read) { return Ok(()); }
    // What a command printed is told in the person's name, and does not begin the count anew.
    let Some(asked) = events.iter().rev().find(|event| event.sender == "human" && event.kind == "message" && crate::held::lets_go(event.trigger.as_deref(), &event.text)) else { return Ok(()) };
    let project = Path::new(&look.workspace);
    // Without Git nobody can say what changed, and that is no fault of the answer.
    let Ok(changed) = written(project, asked.ts) else { return Ok(()) };
    let python = if std::env::consts::OS == "windows" { "python" } else { "python3" };
    let mut faults: Vec<String> = if changed.is_empty() { vec![] } else { crate::file_check::look(project, changed, Some("HEAD"), python) };
    let more = faults.len().saturating_sub(12);
    faults.truncate(12);
    let mut told = TOLD.lock().unwrap_or_else(|e| e.into_inner());
    let known = told.get_or_insert_default().entry(conversation.to_owned()).or_default();
    if faults.is_empty() || known.message != asked.seq {
        *known = Told { message: asked.seq, ..Told::default() };
    }
    if faults.is_empty() || known.times > TRIES { return Ok(()); }
    let list = faults.iter().map(|fault| format!("\n- {}", crate::redact::scrub(fault))).collect::<String>() + &if more > 0 { format!("\n- ...and {more} more") } else { String::new() };
    let again = known.faults == faults;
    known.times += 1;
    if again || known.times > TRIES {
        known.times = TRIES + 1;
        drop(told);
        return engine.note(conversation, &format!("Faults are still in the files after they were handed back:{list}\nNo AI is asked about them again until your next message.")).map(|_| ());
    }
    known.faults = faults;
    drop(told);
    engine.hand_back(conversation, &format!("Consilium read the files you just changed and found faults that were not there in the last commit:{list}\nMend only these, and say in one sentence what was wrong."), vec![look.agent.clone()]).map(|_| ())
}

#[cfg(test)]
#[path = "repair_feedback_tests.rs"]
mod tests;
