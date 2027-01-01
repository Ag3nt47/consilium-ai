//! What is waiting for the person, across every conversation on this computer.
//!
//! The tray above the message box shows this for the open chat. A job left alone usually stops in
//! another one, so this reads them all: requests, command boxes, MCP tool calls and window
//! control. It only lists. Each answer goes through the command its own card uses, which reads
//! the stored message again and refuses what was answered in the meantime, so nothing here decides
//! what needs approval and nothing can be approved twice.

use crate::{autocontinue, computer_control, engine::Engine, mcp, runcmd, store::Event};
use serde::Serialize;
use std::{collections::HashMap, path::PathBuf, sync::Mutex};

/// Older items stay in their chat with their buttons, as in the tray.
const FRESH_MS: u64 = 24 * 60 * 60 * 1000;
/// Items returned; `total` counts the rest.
const MAX_ITEMS: usize = 100;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Request,
    Command,
    Tool,
    /// Needs the window picker, so it is answered in its chat.
    Control,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Item {
    pub kind: Kind,
    pub event: String,
    /// The box in the message, or for a request the line it stands on, as its card counts them.
    pub index: usize,
    pub sender: String,
    pub ts: u64,
    /// The whole request, command or arguments: what is approved is what is shown.
    pub text: String,
    /// The shell of a command, or `server / tool` of a call.
    pub label: String,
    /// Why this could do lasting damage, if it could.
    pub risk: Option<&'static str>,
    /// It came from a linked computer, so an answer goes to whoever is addressed there.
    pub linked: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Group {
    pub conversation: String,
    pub title: String,
    /// Auto-run is on in this chat, so most items here are answered without a click.
    pub auto_run: bool,
    /// Oldest first: the one that has held work up longest.
    pub items: Vec<Item>,
}

#[derive(Debug, Default, Serialize, PartialEq)]
pub struct Waiting {
    pub groups: Vec<Group>,
    pub total: usize,
    /// Counts before the display cap. Signal only receives numbers, never the items.
    pub conversations: usize,
    pub tool_calls: usize,
    /// Conversations that could not be read, so an empty list is never mistaken for "nothing".
    pub unread: usize,
}

/// The line of request `index` of a message, and its words there. A stored request with no line
/// of its own has no card either.
fn request_line(event: &Event, index: usize) -> Option<(usize, &str)> {
    event
        .text
        .lines()
        .enumerate()
        .filter_map(|(line, text)| {
            crate::prompt::strip_prefix_ci(text.trim(), "REQUEST:").map(str::trim).filter(|text| !text.is_empty()).map(|text| (line, text))
        })
        .nth(index)
}

pub(crate) fn items(engine: &Engine, conversation: &str, events: &[Event], now: u64) -> Vec<Item> {
    scan(engine, conversation, events, now).0
}

// A server coming online can make a call ready without adding a message. Remember whether
// we saw a local MCP box using the very same parsed fences that identify its type and index.
fn scan(engine: &Engine, conversation: &str, events: &[Event], now: u64) -> (Vec<Item>, bool) {
    let mut has_tool = false;
    let fresh_after = now.saturating_sub(FRESH_MS);
    let mut found: Vec<(usize, usize, Item)> = Vec::new();
    let place = |id: &str| events.iter().position(|event| event.id == id);
    for (event, index) in autocontinue::waiting_requests(events, fresh_after) {
        let (Some(at), Some((line, text))) = (place(&event.id), request_line(event, index)) else { continue };
        found.push((at, line, Item {
            kind: Kind::Request,
            event: event.id.clone(),
            index: line,
            sender: event.sender.clone(),
            ts: event.ts,
            text: text.to_owned(),
            label: String::new(),
            risk: None,
            linked: event.via.is_some(),
        }));
    }
    // What an optional feature asks for itself. It is answered like every other request.
    for (event, line, text) in crate::feature_approval::waiting(events, fresh_after) {
        let Some(at) = place(&event.id) else { continue };
        found.push((at, line, Item {
            kind: Kind::Request, event: event.id.clone(), index: line, sender: event.sender.clone(), ts: event.ts,
            text: text.to_owned(), label: String::new(), risk: None, linked: false,
        }));
    }
    // Commands, tool calls and window control are approved on the computer that owns the chat.
    if !crate::peer_sync::is_mirror(conversation) {
        let started = engine.data.join("run-started");
        for (id, index) in autocontinue::waiting_boxes(events, 0, now, FRESH_MS) {
            if runcmd::is_running(conversation, &id, index) || runcmd::was_started(&started, conversation, &id, index) {
                continue;
            }
            let Some(at) = place(&id) else { continue };
            let event = &events[at];
            let Some(block) = runcmd::fenced_blocks(&event.text).into_iter().nth(index) else { continue };
            found.push((at, 1_000 + index, Item {
                kind: Kind::Command,
                event: id,
                index,
                sender: event.sender.clone(),
                ts: event.ts,
                risk: runcmd::risky(&block.code),
                text: block.code,
                label: block.lang,
                linked: false,
            }));
        }
        for (at, event) in events.iter().enumerate() {
            if event.ts < fresh_after || event.kind != "message" || event.sender == "human"
                || event.sender == crate::council::CONSILIUM || event.via.is_some() || event.source_event.is_some()
                || !event.text.contains("```")
            {
                continue;
            }
            for (index, block) in runcmd::fenced_blocks(&event.text).iter().enumerate() {
                let (kind, text, label) = if mcp::is_call(block) {
                    has_tool = true;
                    match mcp::call_state_in(engine, conversation, events, &event.id, index) {
                        Ok(call) if call.status == "waiting" => (Kind::Tool, call.arguments, format!("{} / {}", call.server, call.tool)),
                        _ => continue,
                    }
                } else if computer_control::AVAILABLE && computer_control::waiting(events, event, index, block, &engine.data.join("computer-control-started"), conversation) {
                    (Kind::Control, block.code.clone(), String::new())
                } else {
                    continue;
                };
                found.push((at, 1_000 + index, Item {
                    kind, event: event.id.clone(), index, sender: event.sender.clone(), ts: event.ts, text, label, risk: None, linked: false,
                }));
            }
        }
    }
    found.sort_by_key(|(at, place, _)| (*at, *place));
    (found.into_iter().map(|(_, _, item)| item).collect(), has_tool)
}

/// Conversations where the last look found nothing and no MCP box could start to wait without
/// a new message, with the length their log had then. Until the log grows they are not read
/// again: reading every long chat after each message would cost more than the rest of the window.
type Quiet = HashMap<PathBuf, u64>;
static QUIET: Mutex<Option<Quiet>> = Mutex::new(None);

/// Everything waiting, with the conversation whose oldest item waits longest first.
pub fn waiting(engine: &Engine, now: u64) -> Waiting {
    let mut out = Waiting::default();
    for meta in engine.store.list() {
        // Nothing was written here for a day, so nothing here is fresh.
        if meta.updated < now.saturating_sub(FRESH_MS) {
            continue;
        }
        let log = engine.store.dir().join(format!("{}.jsonl", meta.id));
        let length = std::fs::metadata(&log).map(|file| file.len()).ok();
        let quiet = |known: &Quiet| length.is_some() && known.get(&log).copied() == length;
        if QUIET.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(quiet) {
            continue;
        }
        let Ok(events) = engine.store.load(&meta.id) else {
            out.unread += 1;
            continue;
        };
        let (items, has_tool) = scan(engine, &meta.id, &events, now);
        if let (true, false, Some(length)) = (items.is_empty(), has_tool, length) {
            QUIET.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(log, length);
        }
        if !items.is_empty() {
            out.groups.push(Group {
                auto_run: crate::auto_run::is_on(engine.store.dir(), &meta.id),
                conversation: meta.id,
                title: meta.title,
                items,
            });
        }
    }
    finish_list(&mut out);
    out
}

// Cap the items, not the conversations. A recent burst in the oldest chat must not hide
// an older request elsewhere. Keep at most MAX_ITEMS positions, without copying arguments.
fn finish_list(out: &mut Waiting) {
    out.conversations = out.groups.len();
    out.total = out.groups.iter().map(|group| group.items.len()).sum();
    out.tool_calls = out.groups.iter().flat_map(|group| &group.items).filter(|item| item.kind == Kind::Tool).count();
    out.groups.sort_by_key(|group| group.items[0].ts);
    if out.total <= MAX_ITEMS {
        return;
    }
    let mut oldest = std::collections::BinaryHeap::with_capacity(MAX_ITEMS + 1);
    for (g, group) in out.groups.iter().enumerate() {
        for (i, item) in group.items.iter().enumerate() {
            oldest.push((item.ts, g, i));
            if oldest.len() > MAX_ITEMS {
                oldest.pop();
            }
        }
    }
    let Some(&cutoff) = oldest.peek() else { return };
    for (g, group) in out.groups.iter_mut().enumerate() {
        let mut i = 0;
        group.items.retain(|item| {
            let keep = (item.ts, g, i) <= cutoff;
            i += 1;
            keep
        });
    }
    out.groups.retain(|group| !group.items.is_empty());
}

#[cfg(test)]
#[path = "approvals_tests.rs"]
mod tests;
