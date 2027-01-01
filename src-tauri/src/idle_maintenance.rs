//! Lets the night shift begin by itself when the council has had nothing to do for a while, at any
//! hour, and without a message from the person.
//!
//! It adds no way of working: what runs is the night shift as the person set it up, with its yes to
//! commands, its limits, its copies and its reviews. What is decided here is only when.
//!
//! It gives way to everything else: an AI at work, a command that runs, a message the person wrote
//! within the last minutes, an update that waits for the restart, and Stop all. When the person
//! writes or an update stands ready while such a shift runs, it finishes the job it is on and
//! begins no other. And it is kept from going round for nothing: it begins only when there is a job to take, rests
//! after each shift (longer after one that got nothing done), and spends no more in a day than the
//! person allows one night.

use crate::engine::Engine;
use crate::night_shift::{Shift, Work};
use crate::store::{self, now_ms};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::Path;
use std::sync::{Arc, Mutex};

pub const SWITCH: &str = "idle_maintenance";
const FILE: &str = "idle-maintenance.json";
const MINUTE: u64 = 60_000;
const DAY: u64 = 24 * 60 * MINUTE;
/// How long nobody must have written.
const QUIET: u64 = 20 * MINUTE;
const REST: u64 = 60 * MINUTE;
/// After a shift that finished nothing, or that the person ended.
const LONG_REST: u64 = 12 * 60 * MINUTE;
pub(crate) const UPDATE: &str = "It gave way to an update.";

/// Use the same decision as the installer. Leftover files from an older or equal build
/// do not mean an update is waiting.
pub(crate) fn pending_update(data: &Path) -> bool {
    crate::update::staged(data).is_some()
}

/// The shifts begun here, to add up what a day cost.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
struct Begun { at: u64, tokens: u64 }

static LAST: Mutex<String> = Mutex::new(String::new());

fn begun(data: &Path) -> Vec<Begun> {
    crate::saved::read_to_show(&data.join(FILE))
}

/// Why it does not begin now. None when it may.
fn waits(work: &Work, spent: u64, last_written: u64, busy: Option<&str>, now: u64) -> Option<String> {
    let minutes = |until: u64| until.saturating_sub(now).div_ceil(MINUTE);
    if !work.set_up { return Some("The night shift is not set up yet: choose its project and allow commands in its copies.".into()); }
    if work.running { return Some("The night shift is at work.".into()); }
    if let Some(busy) = busy { return Some(busy.into()); }
    if now < last_written + QUIET { return Some(format!("You wrote a moment ago. It waits {} more minutes.", minutes(last_written + QUIET))); }
    if let Some(Shift { ended: Some(ended), done, in_a_row, why, .. }) = &work.last {
        let good = *done > 0 && *in_a_row == 0 && !why.as_deref().is_some_and(|why| why.starts_with("You "));
        let until = ended + if good { REST } else { LONG_REST };
        if now < until { return Some(format!("It rests after the last shift, for {} more minutes.", minutes(until))); }
    }
    if spent >= work.tokens { return Some("It used the tokens you allow one night within the last day.".into()); }
    work.next.is_none().then(|| "There is no open job.".into())
}

pub fn step(engine: &Arc<Engine>, _first: bool) {
    let now = now_ms();
    let why = match look(engine, now) { Ok(why) => why, Err(why) => why };
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if *last != why {
        *last = why;
        drop(last);
        engine.ui.signal("self-maintenance/changed", &json!({}));
    }
}

/// One look. What it waits for, or what it began.
pub(crate) fn look(engine: &Arc<Engine>, now: u64) -> Result<String, String> {
    let work = engine.night_work(now)?;
    let mut begun = begun(&engine.data);
    let before = begun.clone();
    begun.retain(|one| now.saturating_sub(one.at) < DAY);
    if let Some((one, shift)) = begun.last_mut().zip(work.last.as_ref()).filter(|(one, shift)| one.at == shift.started) {
        one.tokens = shift.tokens;
    }
    let spent: u64 = begun.iter().map(|one| one.tokens).sum();
    let written = last_written(engine);
    let update = pending_update(&engine.data);
    // Only a shift that began here gives way; one the person started goes on as they set it up.
    if let Some(shift) = work.last.as_ref().filter(|shift| work.running && shift.closing.is_none() && shift.budget.is_some()) {
        if written > shift.started {
            engine.night_close(shift.started, "It gave way to your work.")?;
        } else if update {
            engine.night_close(shift.started, UPDATE)?;
        }
    }
    let busy = busy(engine, now, update);
    let why = waits(&work, spent, written, busy.as_deref(), now);
    let said = match why {
        Some(why) => why,
        None => {
            engine.night_begin_idle(work.tokens.saturating_sub(spent), now)?;
            begun.push(Begun { at: now, tokens: 0 });
            let title = work.next.unwrap_or_default();
            if let Some(home) = &work.home {
                let _ = engine.note(home, &format!("Nobody has written for a while, so the night shift begins by itself. The first job: {title}. Write anything, or press Stop, and the next job does not start."));
            }
            format!("It began with “{title}”.")
        }
    };
    if begun != before {
        store::write_atomic(&engine.data.join(FILE), &serde_json::to_vec(&begun).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    }
    Ok(said)
}

/// What a command printed is told in the person's name, and so is the beginning of a job.
fn by_the_person(event: &crate::store::Event, job: bool) -> bool {
    event.sender == "human" && event.kind == "message" && crate::held::lets_go(event.trigger.as_deref(), &event.text) && !(job && event.text.starts_with("MISSION:"))
}

/// When the person last wrote anywhere on this computer.
fn last_written(engine: &Engine) -> u64 {
    let mut metas = engine.store.list();
    metas.sort_by_key(|meta| std::cmp::Reverse(meta.updated));
    let mut newest = 0;
    for meta in metas {
        // Sorted by the last message of anybody, so nothing after this can hold a newer one.
        if meta.updated <= newest { break; }
        let events = engine.store.load(&meta.id).unwrap_or_default();
        let job = crate::night_shift::is_job(&engine.data, &meta.id);
        newest = events.iter().rev().find(|event| by_the_person(event, job)).map_or(newest, |event| newest.max(event.ts));
    }
    newest
}

fn busy(engine: &Engine, now: u64, update: bool) -> Option<String> {
    if crate::held::everywhere_since(engine.store.dir(), now.saturating_sub(LONG_REST)) { return Some("You pressed Stop all. It waits until tomorrow, or until you start the night shift yourself.".into()); }
    if let Some(id) = engine.running_ids().first() {
        return Some(format!("The AIs are at work in “{}”.", engine.store.meta(id).map(|meta| meta.title).unwrap_or_else(|_| "another conversation".into())));
    }
    if crate::runcmd::running() > 0 { return Some("A command is running.".into()); }
    if update { return Some("An update is ready and comes first.".into()); }
    None
}

#[derive(Debug, Serialize)]
pub struct View {
    pub on: bool,
    /// What it waits for or began, as of its last look.
    pub now: String,
    pub next: Option<String>,
    pub project: Option<String>,
    pub spent: u64,
    pub allowed: u64,
    /// Where each open job stands.
    pub jobs: Vec<Standing>,
}

#[derive(Debug, Serialize)]
pub struct Standing { pub id: String, pub title: String, pub state: crate::night_shift::State, pub conversation: Option<String>, pub checkpoint: Option<crate::night_checkpoint::Checkpoint> }

fn view(engine: &Arc<Engine>) -> Result<View, String> {
    let (now, work) = (now_ms(), engine.night_work(now_ms())?);
    let on = crate::features::is_on(&engine.data, SWITCH);
    let spent = begun(&engine.data).iter().filter(|one| now.saturating_sub(one.at) < DAY).map(|one| one.tokens).sum();
    let said = LAST.lock().unwrap_or_else(|e| e.into_inner()).clone();
    Ok(View {
        now: if !on { String::new() } else if said.is_empty() { "It looks once a minute.".into() } else { said },
        on, next: work.next, project: work.project, spent, allowed: work.tokens,
        jobs: work.open.into_iter().map(|job| Standing { checkpoint: crate::night_checkpoint::read(&engine.data, &job.id), id: job.id, title: job.title, state: job.state, conversation: job.conversation }).collect(),
    })
}

#[tauri::command]
pub async fn idle_maintenance_view(state: tauri::State<'_, crate::AppState>) -> Result<View, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || view(&engine)).await
}

#[cfg(test)]
#[path = "idle_maintenance_tests.rs"]
mod tests;
