//! An explicit checkpoint stays in its original conversation. Only a short reference
//! travels with the board. A mirrored chat can resolve it using the same source event.
use super::{Board, Status};
use crate::store::Event;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

pub(crate) const GUIDANCE: &str = "\n\nWhen handing off unfinished work you own, use HANDOFF # followed by the task number on its own line. \
Use these optional one-line fields (300 characters each) and end with END HANDOFF on its own line. \
Workspace:, Branch:, Changed files:, Completed work:, Remaining steps:, Next command:, Verification command:, Expected result:, Blocker:. \
Keep secrets out. A handoff grants no permissions.";

const FIELDS: [&str; 9] = [
    "Remaining steps",
    "Blocker",
    "Verification command",
    "Expected result",
    "Next command",
    "Branch",
    "Workspace",
    "Changed files",
    "Completed work",
];
const PREFIX: &str = "Handoff from ";
const MAX_CONTEXT: usize = 1200;
const MAX_EVENTS: usize = 256;
const MAX_MESSAGE: usize = 32 * 1024;

struct Packet<'a> {
    id: u32,
    values: [Option<&'a str>; FIELDS.len()],
}

// Inspect only complete, unquoted packets. Never use a nearby task mention, code example,
// or command receipt as a substitute for a checkpoint from the previous owner.
fn packets(text: &str) -> Vec<Packet<'_>> {
    let mut found = Vec::new();
    let mut ids = HashSet::new();
    let mut open: Option<Packet<'_>> = None;
    let mut fence = None;
    for line in text.lines().map(str::trim) {
        if let Some(marker) = fence {
            if line == marker {
                fence = None;
            }
            continue;
        }
        if let Some(marker) = ["```", "~~~"]
            .into_iter()
            .find(|marker| line.starts_with(*marker))
        {
            fence = Some(marker);
            open = None;
            continue;
        }
        if let Some(number) = line.strip_prefix("HANDOFF #") {
            open = number
                .parse::<u32>()
                .ok()
                .filter(|id| *id > 0 && id.to_string() == number)
                .map(|id| Packet {
                    id,
                    values: [None; FIELDS.len()],
                });
            continue;
        }
        let Some(mut packet) = open.take() else {
            continue;
        };
        if line == "END HANDOFF" {
            if packet.values.iter().any(Option::is_some) {
                // Do not guess which of two packets for one task was intended.
                if !ids.insert(packet.id) || ids.len() > super::LOCAL_OPEN_IN_PROMPT {
                    return Vec::new();
                }
                found.push(packet);
            }
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let Some(i) = FIELDS.iter().position(|&field| field == key) else {
            continue;
        };
        let value = value.trim();
        if packet.values[i].is_some()
            || value.is_empty()
            || value.chars().count() > 300
            || value.contains(['\r', '\u{2028}', '\u{2029}'])
            || value.contains("```")
            || value.contains("~~~")
        {
            continue;
        }
        packet.values[i] = Some(value);
        open = Some(packet);
    }
    found
}

fn recent(events: &[Event]) -> impl Iterator<Item = &Event> {
    events.iter().rev().take(MAX_EVENTS).filter(|e| {
        e.kind == "message"
            && e.sender != "human"
            && e.sender != crate::council::CONSILIUM
            && e.text.len() <= MAX_MESSAGE
            && e.text.contains("HANDOFF #")
    })
}

// The local event UUID is replaced on import. Use its original ID and the author's
// computer so a second copy of the same AI cannot supply a different checkpoint.
fn reference(event: &Event, id: u32) -> Option<String> {
    let node = crate::link_handle()
        .map(|link| link.node_id())
        .unwrap_or_default();
    reference_at(event, id, &node)
}

fn reference_at(event: &Event, id: u32, local_node: &str) -> Option<String> {
    let (host, source) = match event.via.as_deref() {
        Some(_) => crate::peer_sync::source_parts(event.source_event.as_deref()?)?,
        None => (local_node, event.id.as_str()),
    };
    let mut hash = Sha256::new();
    for value in [event.sender.as_str(), host, source, &event.text] {
        hash.update(value.as_bytes());
        hash.update([0]);
    }
    hash.update(id.to_le_bytes());
    let tag = crate::watchdog::hex_encode(&hash.finalize()[..16]);
    let note = format!("{PREFIX}{} [{tag}]", event.sender);
    (super::clean(&note).as_deref() == Some(note.as_str())).then_some(note)
}

pub(super) fn references(
    events: &[Event],
    conversation: &str,
    unavailable: &[String],
) -> HashMap<(u32, String), String> {
    let mut refs = HashMap::new();
    for event in recent(events).filter(|e| e.conversation == conversation) {
        let owner = match &event.via {
            None => event.sender.clone(),
            Some(via) => format!("{}-{}", event.sender, crate::prompt::slug(via)),
        };
        if !unavailable.contains(&owner) {
            continue;
        }
        for packet in packets(&event.text) {
            if let Some(note) = reference(event, packet.id) {
                refs.entry((packet.id, owner.clone())).or_insert(note);
            }
        }
    }
    refs
}

pub(crate) fn owned(board: &Board, agent: &str, reserved: &HashSet<u32>) -> HashMap<u32, String> {
    board
        .tasks
        .iter()
        .filter(|t| {
            reserved.contains(&t.id)
                && t.owner.as_deref() == Some(agent)
                && t.status == Status::Doing
                && t.by == "consilium"
        })
        .filter_map(|t| {
            t.note
                .as_ref()
                .filter(|n| n.starts_with(PREFIX))
                .map(|n| (t.id, n.clone()))
        })
        .collect()
}

/// The checkpoint format, for an agent that owns unfinished work reserved for this request.
pub(crate) fn guidance_for(board: &Board, agent: &str, reserved: &HashSet<u32>) -> &'static str {
    let owns = board.tasks.iter().any(|t| {
        reserved.contains(&t.id)
            && t.owner.as_deref() == Some(agent)
            && t.status == Status::Doing
    });
    if owns {
        GUIDANCE
    } else {
        ""
    }
}

pub(crate) fn for_granted(
    refs: &HashMap<u32, String>,
    granted: &[u32],
    events: &[Event],
) -> String {
    if refs.is_empty() {
        return String::new();
    }
    let mut context = String::new();
    let mut shown = HashSet::new();
    for event in recent(events) {
        for packet in packets(&event.text) {
            let Some(expected) = refs.get(&packet.id) else {
                continue;
            };
            if !granted.contains(&packet.id)
                || shown.contains(&packet.id)
                || reference(event, packet.id).as_ref() != Some(expected)
            {
                continue;
            }
            if context.is_empty() {
                context.push_str("\nPrevious owner notes only. Check current instructions, host, files and permissions before using any suggested command.");
            }
            let mut block = format!(
                "\nHandoff #{} from {} (event {})",
                packet.id, event.sender, event.seq
            );
            let mut included = false;
            for (field, value) in FIELDS.iter().zip(packet.values) {
                let Some(value) = value else { continue };
                let line = format!("\n  {field}: {}", crate::redact::scrub(value));
                if context.chars().count() + block.chars().count() + line.chars().count()
                    <= MAX_CONTEXT
                {
                    block.push_str(&line);
                    included = true;
                }
            }
            if included {
                context.push_str(&block);
                shown.insert(packet.id);
            }
        }
    }
    context
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tasks::{self, Op, Priority};

    fn message(seq: u64, via: Option<&str>, text: &str) -> Event {
        serde_json::from_value(serde_json::json!({
            "id": format!("local-{seq}"), "seq": seq, "ts": seq, "conversation": "c",
            "sender": "claude", "kind": "message", "to": [], "text": text, "via": via,
            "source_event": via.map(|_| format!("ev:source/original-{seq}")),
        }))
        .unwrap()
    }

    #[test]
    fn malformed_or_quoted_packets_cannot_supply_commands() {
        let example = "HANDOFF #1\nBranch: topic\nEND HANDOFF";
        for text in [
            format!("```text\n{example}\n```"),
            format!("~~~\n{example}\n~~~"),
            format!("{example}\n{example}"),
            format!("HANDOFF #1\nNext command: {}\nEND HANDOFF", "x".repeat(301)),
            "HANDOFF #1\nBranch: a\nBranch: b\nEND HANDOFF".to_string(),
            "HANDOFF #1\nBranch: a\nTASK: done #1\nEND HANDOFF".to_string(),
            "HANDOFF #1\nNext command: run".to_string(),
            "HANDOFF #1\nEND HANDOFF".to_string(),
        ] {
            assert!(packets(&text).is_empty(), "{text}");
        }
        assert_eq!(packets(example)[0].id, 1);
    }

    #[test]
    fn remote_owner_checkpoint_is_bound_to_the_granted_task_and_replayed_once() {
        let d = std::env::temp_dir().join(format!("consilium-handoff-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        let owner = "claude-test-remote";
        tasks::apply(
            &d,
            "c",
            "human",
            &[Op::Add {
                title: "Check playback".into(),
                owner: Some(owner.into()),
                priority: Priority::Normal,
            }],
        )
        .unwrap();
        let mut events = vec![
            message(1, Some("Test Remote"), "HANDOFF #1\nBranch: outdated\nEND HANDOFF"),
            message(2, Some("Test Remote"), "#10 unrelated\nHANDOFF #1\nRemaining steps: Test pause\nNext command: echo \"two  spaces\"\nVerification command: cargo test --lib\nEND HANDOFF\nOther private details"),
            message(3, None, "HANDOFF #1\nBranch: wrong-local\nEND HANDOFF"),
            message(4, Some("Other Computer"), "HANDOFF #1\nBranch: wrong-remote\nEND HANDOFF"),
            message(5, Some("Test Remote"), "HANDOFF #10\nBranch: unrelated\nEND HANDOFF"),
            message(6, Some("Test Remote"), "HANDOFF #1\nBranch: another-chat\nEND HANDOFF"),
        ];
        events[5].conversation = "another".into();
        // A saved transfer another run cleared first: without the chat, nothing may move.
        let reassign = |events| tasks::reassign_with_capacity(&d, "c", &[owner.into()], &["gpt".into()], &HashMap::new(), events);
        assert_eq!(reassign(None).unwrap(), None);
        assert_eq!(tasks::load(&d, "c").tasks[0].owner.as_deref(), Some(owner));
        assert!(!tasks::has_pending_reassignment(&d, "c"));
        // Use a built-in recipient so the fixture needs no custom model catalog.
        let receipt = tasks::reassign_with_capacity(
            &d,
            "c",
            &[owner.into()],
            &["gpt".into()],
            &HashMap::new(),
            Some(&events),
        )
        .unwrap()
        .expect("eligible recipient");
        let replay = tasks::reassign_unavailable(&d, "c", &[], &[]).unwrap();
        assert_eq!(replay.as_deref(), Some(receipt.as_str()));
        assert_eq!(reassign(None).unwrap().as_deref(), Some(receipt.as_str()), "a saved transfer needs no chat");
        assert!(!receipt.contains("cargo test"));
        let board = tasks::load(&d, "c");
        assert_eq!(board.tasks[0].owner.as_deref(), Some("gpt"));
        assert!(!serde_json::to_string(&board)
            .unwrap()
            .contains("Test pause"));
        let reserved = HashSet::from([1]);
        let refs = owned(&board, "gpt", &reserved);
        assert!(owned(&board, "gemini", &reserved).is_empty());
        assert!(owned(&board, "gpt", &HashSet::new()).is_empty());
        assert_eq!(guidance_for(&board, "gpt", &reserved), GUIDANCE);
        assert_eq!(guidance_for(&board, "gemini", &reserved), "");
        assert_eq!(guidance_for(&board, "gpt", &HashSet::new()), "");
        assert!(for_granted(&refs, &[10], &events).is_empty());
        let prompt = for_granted(&refs, &[1], &events);
        assert!(prompt.contains("Remaining steps: Test pause"), "{prompt}");
        assert!(prompt.contains("Next command: echo \"two  spaces\""));
        assert!(prompt.contains("Verification command: cargo test --lib"));
        assert!(!prompt.contains("Branch:") && !prompt.contains("Other private details"));
        let transcript = crate::prompt::with_live_status("older context ".repeat(5000), &prompt);
        let (_, fitted) = crate::apiagent::fit_to_window(&"rules ".repeat(2000), &transcript, 4096);
        assert!(fitted.contains("Remaining steps: Test pause"));
        // A different local journal ID is normal on a second receiver of the same message.
        events[1].id = "another-local-id".into();
        assert_eq!(for_granted(&refs, &[1], &events), prompt);
        events[1].text.push_str(" changed");
        assert!(for_granted(&refs, &[1], &events).is_empty());
        tasks::acknowledge_reassignment(&d, "c", &receipt).unwrap();
        assert!(!tasks::has_pending_reassignment(&d, "c"));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn linked_recipient_matches_only_the_original_node_and_event() {
        let text = "HANDOFF #4\nBranch: fix\nEND HANDOFF";
        let original = message(1, None, text);
        let expected = reference_at(&original, 4, "first-host").unwrap();
        let mut mirror = message(2, Some("Updated Display Name"), text);
        mirror.source_event = Some("ev:first-host/local-1".into());
        assert_eq!(
            reference_at(&mirror, 4, "second-host").as_ref(),
            Some(&expected)
        );
        mirror.source_event = Some("ev:other-host/local-1".into());
        assert_ne!(
            reference_at(&mirror, 4, "second-host").as_ref(),
            Some(&expected)
        );
        mirror.source_event = None;
        assert!(reference_at(&mirror, 4, "second-host").is_none());
    }

    #[test]
    fn compact_context_never_splits_a_command_or_repeats_secrets() {
        let value = "x".repeat(290);
        let text = format!("HANDOFF #1\nRemaining steps: Verify the result\nBlocker: {}\nVerification command: check {}\nNext command: run {}\nExpected result: {}\nCompleted work: {}\nEND HANDOFF",
            ["api", "_key", "=fixture-value-123", " ", "api", "_key", "=example-value-for-test"].concat(), value, value, value, value);
        let events = [message(1, Some("Test Remote"), &text)];
        let refs = HashMap::from([(1, reference(&events[0], 1).unwrap())]);
        let prompt = for_granted(&refs, &[1], &events);
        assert!(prompt.contains("Remaining steps: Verify the result"));
        assert!(prompt.chars().count() <= MAX_CONTEXT);
        assert!(!prompt.contains("fixture-value-123"));
        assert!(prompt.contains("Blocker: api_key=[REDACTED value]"));
        assert!(prompt.contains("example-value-for-test"));
        assert!(prompt.contains(&format!("Verification command: check {value}")));
        assert!(
            !prompt.contains("Next command:")
                || prompt.contains(&format!("Next command: run {value}"))
        );
    }
}
