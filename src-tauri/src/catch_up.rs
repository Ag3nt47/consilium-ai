//! What happened since a moment: the briefing for a person who was away.
//!
//! Everything here is read from saved records (messages, command receipts, missions, the task
//! board). No AI is asked, so it costs nothing and cannot make anything up.

use crate::{engine::Engine, mission, store::Event, tasks};
use serde::Serialize;

/// Nobody reads a longer absence line by line.
const MOST_MS: u64 = 7 * 24 * 60 * 60 * 1000;
/// Conversations told in full; `more` counts the others.
const MAX_CHATS: usize = 12;
const MAX_LINES: usize = 6;
const LINE_CHARS: usize = 160;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Newest {
    pub event: String,
    pub sender: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Chat {
    pub conversation: String,
    pub title: String,
    /// When something last happened here.
    pub latest: u64,
    /// Messages from AIs, and who wrote them, most first.
    pub replies: usize,
    pub by: Vec<String>,
    /// Missions that ended meanwhile, oldest first.
    pub missions: Vec<mission::View>,
    pub commands: usize,
    /// Commands that failed and have not succeeded since, newest first, and how many there are.
    pub failed: Vec<String>,
    pub failed_total: usize,
    /// Commands that were cut off, so nobody knows what they did.
    pub cut_off: Vec<String>,
    /// Answers that ended in an error.
    pub errors: usize,
    pub newest: Option<Newest>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct CatchUp {
    pub since: u64,
    pub until: u64,
    /// What went wrong or ended first, then the liveliest.
    pub chats: Vec<Chat>,
    pub more: usize,
    /// Titles of tasks finished on the shared board, newest first, and how many there are.
    pub tasks: Vec<String>,
    pub tasks_total: usize,
    /// Conversations that could not be read, so silence is never mistaken for "nothing happened".
    pub unread: usize,
}

fn line(text: &str) -> String {
    // Masked before it is cut: half a key is no longer recognised as one.
    let text = crate::redact::scrub(text).split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() > LINE_CHARS { format!("{}…", text.chars().take(LINE_CHARS - 1).collect::<String>()) } else { text }
}

/// The first line of a message that says something: not a box, a heading's marks or a directive.
fn gist(text: &str) -> String {
    let mut fenced = false;
    for text in text.lines().map(str::trim) {
        if text.starts_with("```") {
            fenced = !fenced;
            continue;
        }
        let text = text.trim_start_matches(['#', '>', '*', '-', ' ']);
        if !fenced && text.chars().any(char::is_alphanumeric) {
            return line(text);
        }
    }
    String::new()
}

fn chat(engine: &Engine, meta: &crate::store::ConversationMeta, events: &[Event], since: u64) -> Option<Chat> {
    let new: Vec<&Event> = events.iter().filter(|event| event.ts > since).collect();
    let said: Vec<&&Event> = new.iter().filter(|event| event.kind == "message" && event.sender != "human" && event.sender != crate::council::CONSILIUM).collect();
    let missions = mission::ended_since(&engine.data, &meta.id, since);
    let runs = mission::outcomes(events, since);
    let errors = new.iter().filter(|event| event.kind == "error").count();
    if said.is_empty() && missions.is_empty() && runs.commands == 0 && runs.cut_off.is_empty() && errors == 0 {
        return None;
    }
    let mut by: Vec<(String, usize)> = Vec::new();
    for event in &said {
        match by.iter_mut().find(|(who, _)| *who == event.sender) {
            Some((_, count)) => *count += 1,
            None => by.push((event.sender.clone(), 1)),
        }
    }
    by.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    let shown = |found: &[String]| found.iter().rev().take(MAX_LINES).cloned().collect();
    Some(Chat {
        conversation: meta.id.clone(),
        title: meta.title.clone(),
        latest: new.iter().map(|event| event.ts).max().unwrap_or(since),
        replies: said.len(),
        by: by.into_iter().map(|(who, _)| who).collect(),
        missions,
        commands: runs.commands,
        failed: shown(&runs.failed),
        failed_total: runs.failed.len(),
        cut_off: shown(&runs.cut_off),
        errors,
        newest: said.last().map(|event| Newest { event: event.id.clone(), sender: event.sender.clone(), text: gist(&event.text) }).filter(|newest| !newest.text.is_empty()),
    })
}

/// Keep unresolved work visible before the panel and HUD receive their limited list.
fn select_chats(out: &mut CatchUp) {
    out.chats.sort_by_key(|chat| {
        let priority = if chat.failed_total > 0 || !chat.cut_off.is_empty() {
            0
        } else if chat.errors > 0 || chat.missions.iter().any(|m| m.state == mission::State::Gaps) {
            1
        } else if !chat.missions.is_empty() {
            2
        } else {
            3
        };
        (priority, std::cmp::Reverse(chat.latest))
    });
    out.more = out.chats.len().saturating_sub(MAX_CHATS);
    out.chats.truncate(MAX_CHATS);
}

/// What happened after `since` in every conversation on this computer.
pub fn since(engine: &Engine, since: u64, now: u64) -> CatchUp {
    let since = since.max(now.saturating_sub(MOST_MS));
    let mut out = CatchUp { since, until: now, ..Default::default() };
    for meta in engine.store.list().into_iter().filter(|meta| meta.updated > since) {
        match engine.store.load(&meta.id) {
            Ok(events) => out.chats.extend(chat(engine, &meta, &events, since)),
            Err(_) => out.unread += 1,
        }
    }
    select_chats(&mut out);
    let mut done: Vec<tasks::Task> = tasks::load(engine.store.dir(), "").tasks.into_iter()
        .filter(|task| task.status == tasks::Status::Done && task.updated > since && task.by != "human").collect();
    done.sort_by_key(|task| std::cmp::Reverse(task.updated));
    out.tasks_total = done.len();
    out.tasks = done.iter().take(MAX_LINES * 2).map(|task| line(&task.title)).collect();
    out
}

#[cfg(test)]
#[path = "catch_up_tests.rs"]
mod tests;
