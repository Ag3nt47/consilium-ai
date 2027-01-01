//! Faults in what an AI just wrote, handed back to it while it still knows what it did.
//!
//! After an answer in a conversation with a project folder, the files that changed since the
//! person's message are read the way `file_check` reads them: does it parse, are there marks of a
//! merge left, does an import lead nowhere. No command of the project runs and no AI is asked. What
//! is found goes back at most twice. When several AIs answer, only a verified writer gets a
//! repair request. Tell the person about files whose writer cannot be established.
//!
//! A mission and the night shift check their work at the end by themselves, and so does "Check a
//! cloud AI's work" where it runs; this is for every other conversation.

#[path = "repair_receipt.rs"]
pub(crate) mod receipt;

use crate::engine::Engine;
use crate::turn_hooks::{After, Answered};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

pub const SWITCH: &str = "repair_feedback";
/// How often it goes back before the person is told instead.
const TRIES: u32 = 2;

#[derive(Clone)]
struct Look { agent: String, workspace: String }
#[derive(Default)]
struct Told { faults: Vec<(String, String)>, unassigned: Vec<String>, times: u32, message: u64 }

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
    // What a command printed is told in the person's name, and does not begin the count anew.
    let Some(asked) = events.iter().rposition(|event| event.sender == "human" && event.kind == "message" && crate::held::lets_go(event.trigger.as_deref(), &event.text)) else { return Ok(()) };
    let answers = &events[asked + 1..];
    let asked = &events[asked];
    let multiple = answers.iter().any(|e| e.kind == "message" && e.sender != "human" && e.sender != crate::council::CONSILIUM && e.sender != look.agent);
    let can_edit = |agent: &str| engine.config.is_member(agent)
        && !matches!(engine.config.access(agent), crate::config::Access::Chat | crate::config::Access::Read)
        && !crate::switched::is_off(engine.store.dir(), conversation, agent);
    if !multiple && !can_edit(&look.agent) { return Ok(()); }
    let project = Path::new(&look.workspace);
    // Without Git nobody can say what changed, and that is no fault of the answer.
    let Ok(changed) = written(project, asked.ts) else { return Ok(()) };
    let python = if std::env::consts::OS == "windows" { "python" } else { "python3" };
    let writes = (multiple && !changed.is_empty()).then(|| receipt::Writes::load(engine, project, answers));
    let mut faults = Vec::new();
    let mut unassigned = Vec::new();
    let mut verified = BTreeMap::new();
    crate::file_check::inspect(project, changed, Some("HEAD"), python, |path, before, now, found| {
        let agent = match &writes {
            None => look.agent.as_str(),
            Some(writes) => match writes.author(path, before, now) {
                Some((agent, hash)) if can_edit(agent) => {
                    verified.insert(path.to_owned(), hash.to_owned());
                    agent
                }
                _ => { unassigned.extend(found); return; }
            }
        };
        faults.extend(found.into_iter().map(|fault| (agent.to_owned(), fault)));
    });
    // Parsing can take a while. Do not act on a previous request, a previous project or an
    // edit which has since been replaced. A newer answer will schedule its own check.
    if engine.held(conversation) || (multiple && engine.busy(conversation))
        || engine.store.load(conversation)?.last() != events.last()
        || crate::command_workspace(engine, conversation).and_then(|path| path.canonicalize().map_err(|e| e.to_string())).ok() != project.canonicalize().ok()
        || verified.iter().any(|(path, hash)| !crate::local_edit::current(project, path, hash))
        || faults.iter().any(|(agent, _)| !can_edit(agent)) { return Ok(()); }

    let mut told = TOLD.lock().unwrap_or_else(|e| e.into_inner());
    let known = told.get_or_insert_default().entry(conversation.to_owned()).or_default();
    if (faults.is_empty() && unassigned.is_empty()) || known.message != asked.seq {
        *known = Told { message: asked.seq, ..Told::default() };
    }
    let mut notes = Vec::new();
    let list_unassigned = list(&unassigned);
    unassigned.truncate(12);
    if !unassigned.is_empty() && known.unassigned != unassigned {
        notes.push(format!("Consilium could not verify one available editor for these faults. No AI was asked to fix them:{list_unassigned}"));
    }
    known.unassigned = unassigned;
    let mut targets = BTreeSet::new();
    let mut message = String::new();
    if !faults.is_empty() && known.times <= TRIES {
        let details: Vec<_> = faults.iter().map(|(agent, fault)| {
            if multiple { format!("{} — {fault}", crate::prompt::label(agent)) } else { fault.clone() }
        }).collect();
        let list = list(&details);
        faults.truncate(12);
        known.times += 1;
        if known.faults == faults || known.times > TRIES {
            known.times = TRIES + 1;
            notes.push(format!("Faults are still in the files after they were handed back:{list}\nNo AI is asked about them again until your next message."));
        } else {
            targets.extend(faults.iter().map(|(agent, _)| agent.clone()));
            known.faults = faults;
            let scope = if multiple { "Mend only the faults labelled with your own name" } else { "Mend only these" };
            message = format!("Consilium read the files you just changed and found faults that were not there in the last commit:{list}\n{scope}, and say in one sentence what was wrong.");
        }
    }
    drop(told);
    for note in notes { engine.note(conversation, &note)?; }
    if !targets.is_empty() { engine.hand_back(conversation, &message, targets.into_iter().collect())?; }
    Ok(())
}

fn list(faults: &[String]) -> String {
    let mut list = faults.iter().take(12).map(|fault| format!("\n- {}", crate::redact::scrub(fault))).collect::<String>();
    if faults.len() > 12 { list.push_str(&format!("\n- ...and {} more", faults.len() - 12)); }
    list
}

#[cfg(test)]
#[path = "repair_feedback_tests.rs"]
mod tests;
