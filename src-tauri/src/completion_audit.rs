//! Completion check: when every task on a conversation's board is finished, Consilium asks one AI
//! to compare everything the human asked for in the chat with the board, so a request that never
//! became a task (or was only partly done) is caught instead of silently dropped.
//!
//! To keep it cheap, Consilium does the gathering itself: it writes every message the human sent
//! (not approvals, command reports or the AIs' replies) and the whole board, finished tasks
//! included, to one file in the conversation's files folder, and wakes only the AI with the most
//! plan usage left. That AI adds a `TASK:` line for each gap, or answers PASS.
//!
//! It runs once each time the board reaches 100%: a check that adds nothing isn't repeated until
//! the board changes again, and at most `MAX_PER_HUMAN_MESSAGE` checks run between two messages
//! from the human, so a check that keeps finding work can't loop forever.

use crate::council::CONSILIUM;
use crate::store::Event;
use crate::tasks::{Board, Status};
use std::path::{Path, PathBuf};

/// How Consilium's completion-check notes begin; also how they are counted.
pub const PREFIX: &str = "Completion check";
/// The file the check is written to, in the conversation's files folder.
pub const FILE: &str = "completion-check.md";
/// Checks allowed between two messages from the human.
pub const MAX_PER_HUMAN_MESSAGE: usize = 3;
/// Longest a single human message is quoted in the file, in characters.
const MAX_MESSAGE_CHARS: usize = 4000;

fn is_check_note(e: &Event) -> bool {
    e.sender == CONSILIUM && e.via.is_none() && e.text.starts_with(PREFIX)
}

/// A message the human actually wrote: not an Approve/Deny answer or a command box's report,
/// which Consilium sends in the human's name.
fn is_human_request(e: &Event) -> bool {
    if e.sender != "human" || e.kind != "message" {
        return false;
    }
    let t = e.text.trim_start();
    !(t.is_empty()
        || t.starts_with(crate::autocontinue::RAN)
        || t.starts_with(crate::autocontinue::DENIED)
        || t.starts_with("Approved:")
        || t.starts_with("Denied:"))
}

/// Whether the board has just reached 100% and hasn't been checked since it last changed.
pub fn due(events: &[Event], board: &Board) -> bool {
    if board.tasks.is_empty()
        || board.tasks.iter().any(|t| matches!(t.status, Status::Todo | Status::Doing))
        || !board.tasks.iter().any(|t| t.status == Status::Done)
    {
        return false;
    }
    let last_change = board.tasks.iter().map(|t| t.updated).max().unwrap_or(0);
    if events.iter().rev().find(|e| is_check_note(e)).is_some_and(|n| n.ts >= last_change) {
        return false;
    }
    let start = events.iter().rposition(is_human_request).map_or(0, |i| i + 1);
    events[start..].iter().filter(|e| is_check_note(e)).count() < MAX_PER_HUMAN_MESSAGE
}

/// The AI that does the check: the one with the most plan usage left, flagship AIs before local
/// models; ties and unknown usage keep the council's order.
pub fn pick(members: &[String], remaining: impl Fn(&str) -> Option<u8>) -> Option<String> {
    members
        .iter()
        .enumerate()
        .max_by_key(|(i, id)| (!crate::agents::is_local_id(id), remaining(id).unwrap_or(0), std::cmp::Reverse(*i)))
        .map(|(_, id)| id.clone())
}

fn status_word(s: Status) -> &'static str {
    match s {
        Status::Todo => "todo",
        Status::Doing => "doing",
        Status::Blocked => "blocked",
        Status::Done => "done",
    }
}

fn clip(text: &str) -> String {
    let text = text.trim();
    if text.chars().count() <= MAX_MESSAGE_CHARS {
        return text.to_string();
    }
    let cut: String = text.chars().take(MAX_MESSAGE_CHARS).collect();
    format!("{cut}\n[… cut at {MAX_MESSAGE_CHARS} characters]")
}

/// The file's contents: the whole board, then every human message, oldest first.
pub fn render(events: &[Event], board: &Board) -> String {
    let mut out = String::from("# Completion check\n\n## Task board (all tasks)\n\n");
    let mut tasks: Vec<_> = board.tasks.iter().collect();
    tasks.sort_by_key(|t| t.id);
    for t in tasks {
        let owner = t.owner.as_deref().unwrap_or("nobody");
        out.push_str(&format!("- #{} [{} · {}] {}", t.id, status_word(t.status), owner, t.title));
        if let Some(note) = t.note.as_deref().filter(|n| !n.trim().is_empty()) {
            out.push_str(&format!(" (note: {})", note.trim()));
        }
        out.push('\n');
    }
    out.push_str("\n## Everything the human asked, oldest first\n");
    let mut n = 0;
    for e in events.iter().filter(|e| is_human_request(e)) {
        n += 1;
        out.push_str(&format!("\n### {n} · event {} · ts {}\n\n{}\n", e.id, e.ts, clip(&e.text)));
    }
    if n == 0 {
        out.push_str("\n(none)\n");
    }
    out
}

/// Writes the check file and returns its path.
pub fn write(files_dir: &Path, events: &[Event], board: &Board) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(files_dir)?;
    let path = files_dir.join(FILE);
    std::fs::write(&path, render(events, board))?;
    Ok(path)
}

/// The note that wakes the checking AI.
pub fn note(board: &Board, auditor_name: &str, file: &Path) -> String {
    let done = board.tasks.iter().filter(|t| t.status == Status::Done).count();
    let blocked = board.tasks.iter().filter(|t| t.status == Status::Blocked).count();
    let blocked = if blocked > 0 { format!(" ({blocked} blocked)") } else { String::new() };
    format!(
        "{PREFIX}: every task on the board is finished: {done} done{blocked}. {auditor_name}, read {} . It lists the \
         whole board and every message the human sent in this chat. Compare each request, including follow-ups and \
         details added in later messages, with the board and with what was actually merged or shipped. For each one \
         that has no task, or was only partly done, add it with a TASK: add line and take it or hand it to someone. \
         Don't re-add finished work, requests the human withdrew or answered themselves, or plain questions that \
         were already answered. If nothing is missing, reply with exactly PASS.",
        file.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tasks::{Priority, Task};

    fn ev(seq: u64, ts: u64, sender: &str, text: &str) -> Event {
        serde_json::from_value(serde_json::json!({
            "id": format!("e{seq}"), "seq": seq, "ts": ts, "conversation": "c",
            "sender": sender, "kind": if sender == CONSILIUM { "system" } else { "message" }, "to": [], "text": text,
        }))
        .unwrap()
    }

    fn task(id: u32, status: Status, updated: u64) -> Task {
        Task {
            id,
            title: format!("Task {id}"),
            owner: Some("claude".into()),
            status,
            priority: Priority::Normal,
            note: None,
            by: "claude".into(),
            updated,
        }
    }

    fn board(tasks: Vec<Task>) -> Board {
        let next = tasks.len() as u32 + 1;
        Board { tasks, next }
    }

    #[test]
    fn due_only_when_everything_is_finished() {
        let events = vec![ev(1, 10, "human", "Build it")];
        assert!(!due(&events, &board(vec![])), "empty board");
        assert!(!due(&events, &board(vec![task(1, Status::Done, 20), task(2, Status::Doing, 20)])));
        assert!(!due(&events, &board(vec![task(1, Status::Todo, 20)])));
        assert!(!due(&events, &board(vec![task(1, Status::Blocked, 20)])), "nothing done");
        assert!(due(&events, &board(vec![task(1, Status::Done, 20), task(2, Status::Blocked, 20)])));
    }

    #[test]
    fn a_check_is_not_repeated_until_the_board_changes() {
        let b = board(vec![task(1, Status::Done, 20)]);
        let mut events = vec![ev(1, 10, "human", "Build it"), ev(2, 30, CONSILIUM, "Completion check: …")];
        assert!(!due(&events, &b), "checked after the last change");
        events.push(ev(3, 40, "claude", "PASS"));
        assert!(!due(&events, &b));
        let changed = board(vec![task(1, Status::Done, 20), task(2, Status::Done, 50)]);
        assert!(due(&events, &changed), "a new task finished after the check");
    }

    #[test]
    fn checks_are_capped_between_human_messages() {
        let mut events = vec![ev(1, 1, "human", "Build it")];
        for i in 0..MAX_PER_HUMAN_MESSAGE as u64 {
            events.push(ev(2 + i, 10 + i * 10, CONSILIUM, "Completion check: …"));
        }
        let b = board(vec![task(1, Status::Done, 1000)]);
        assert!(!due(&events, &b), "cap reached");
        events.push(ev(99, 2000, "human", "Approved: something"));
        assert!(!due(&events, &b), "an Approve answer isn't the human writing");
        events.push(ev(100, 2001, "human", "Also add a button"));
        assert!(due(&events, &b), "a new human message resets the cap");
    }

    #[test]
    fn picks_the_flagship_with_most_usage_left() {
        let members: Vec<String> = ["gpt", "claude", "gemini"].iter().map(|s| s.to_string()).collect();
        let usage = |id: &str| match id {
            "gpt" => Some(94),
            "claude" => Some(85),
            _ => Some(0),
        };
        assert_eq!(pick(&members, usage).as_deref(), Some("gpt"));
        assert_eq!(pick(&members, |_| None).as_deref(), Some("gpt"), "unknown usage keeps council order");
        assert_eq!(pick(&[], |_| None), None);
    }

    #[test]
    fn file_lists_human_requests_and_the_whole_board() {
        let events = vec![
            ev(1, 1, "human", "Add a Wi-Fi bar"),
            ev(2, 2, "claude", "Done in PR #480"),
            ev(3, 3, "human", "Approved: Release v0.3.75?"),
            ev(4, 4, "human", "Ran command from Claude's message (exit 0)"),
            ev(5, 5, "human", "Also add a delete button"),
        ];
        let mut t = task(7, Status::Blocked, 9);
        t.note = Some("needs a key".into());
        let text = render(&events, &board(vec![task(3, Status::Done, 9), t]));
        assert!(text.contains("- #3 [done · claude] Task 3"));
        assert!(text.contains("- #7 [blocked · claude] Task 7 (note: needs a key)"));
        assert!(text.contains("Add a Wi-Fi bar") && text.contains("Also add a delete button"));
        assert!(!text.contains("PR #480") && !text.contains("Approved:") && !text.contains("Ran command"));
        let long = "x".repeat(MAX_MESSAGE_CHARS + 50);
        assert!(render(&[ev(1, 1, "human", &long)], &board(vec![])).contains("[… cut at"));
    }
}
