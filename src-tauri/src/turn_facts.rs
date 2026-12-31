//! Facts about turns, for features that measure: which AI answered, who stood in for whom.
//!
//! Every feature that wants to count something would otherwise bring its own log. Instead it
//! declares a kind of fact in `KINDS` and calls `record`, or `Host::fact` from the council. Each
//! fact is one line of `logs/turn-facts.jsonl` in Consilium's data folder.
//!
//! The log is off until the person turns on "Keep facts about each turn". It stays on this
//! computer: nothing here is put into a prompt, sent to a linked computer or added to an export.
//!
//! NO FREE TEXT. A value is a number, a yes or no, an id, or one word of a declared list, and
//! `record` drops a fact that is anything else. A sentence can therefore not end up here, whatever a
//! caller passes. An id is any one word without spaces, so it is up to the caller that an `Id` field
//! gets an id, and never a file name, an address or a word from a message.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The switch in `features::FLAGS`.
pub const SWITCH: &str = "turn_facts";
const FILE: &str = "turn-facts.jsonl";
/// Past `MAX_BYTES` the log is set aside under this name and a new one is started.
const SET_ASIDE: &str = "turn-facts.1.jsonl";
const MAX_BYTES: u64 = 4 * 1024 * 1024;
const ID_CHARS: usize = 80;
/// Facts given to the window at once.
const SHOWN: usize = 500;

/// What a field of a fact may hold.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    Number,
    YesNo,
    /// The id of a conversation, a message, an AI or a model: no spaces, at most 80 characters.
    Id,
    /// One of these words.
    #[allow(dead_code, reason = "for the kinds that features declare under their lanes")]
    One(&'static [&'static str]),
}

pub struct Kind {
    pub name: &'static str,
    /// Every field there can be. A fact may leave some out.
    pub fields: &'static [(&'static str, Shape)],
}

pub const KINDS: &[Kind] = &[
    // An answer that was posted.
    Kind { name: "answer", fields: &[
        ("conversation", Shape::Id), ("event", Shape::Id), ("agent", Shape::Id), ("local", Shape::YesNo),
        ("chars", Shape::Number), ("input_tokens", Shape::Number), ("output_tokens", Shape::Number),
    ] },
    // One AI took the turn of another that could not answer.
    Kind { name: "stand_in", fields: &[("conversation", Shape::Id), ("failed", Shape::Id), ("agent", Shape::Id)] },
    // lane: safety-exec
    // lane: deconstruct-agents
    // lane: routing-eval
    // How much was sent for one answer: the instructions, and the conversation as it was given.
    Kind { name: "prompt", fields: &[
        ("conversation", Shape::Id), ("agent", Shape::Id), ("system_chars", Shape::Number), ("history_chars", Shape::Number),
    ] },
    // A message went to the AIs that were measured best instead of to everyone.
    Kind { name: "route", fields: &[
        ("conversation", Shape::Id), ("agent", Shape::Id), ("candidates", Shape::Number),
        ("work", Shape::One(&["code", "data", "reason", "writing", "general"])), ("weight", Shape::One(&["light", "normal", "heavy"])),
    ] },
    // lane: retrieval-proofs
    // lane: mesh-storage
    // An answer of a local AI was moved to a linked computer (see `mesh`).
    Kind { name: "mesh_move", fields: &[
        ("agent", Shape::Id), ("node", Shape::Id), ("why", Shape::One(&["battery", "saver", "heat", "busy"])),
        ("worked", Shape::YesNo), ("ms", Shape::Number),
    ] },
    // lane: bridges-vault
    // lane: ui-browser-spatial
    // lane: security-compliance
    // lane: self-improvement
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fact {
    /// When it was recorded, in milliseconds since 1970.
    pub ts: u64,
    pub kind: String,
    pub fields: Value,
}

fn is_id(text: &str) -> bool {
    !text.is_empty() && text.len() <= ID_CHARS && text.chars().all(|c| c.is_ascii_alphanumeric() || "-_.:/+".contains(c))
}

fn fits(shape: Shape, value: &Value) -> bool {
    match shape {
        Shape::Number => value.is_number(),
        Shape::YesNo => value.is_boolean(),
        Shape::Id => value.as_str().is_some_and(is_id),
        Shape::One(words) => value.as_str().is_some_and(|text| words.contains(&text)),
    }
}

/// Why this is not a fact that may be kept, if it is not. The words name the field and never
/// what it holds.
fn refused(kinds: &[Kind], kind: &str, fields: &Value) -> Option<String> {
    let Some(kind) = kinds.iter().find(|known| known.name == kind) else { return Some("not a declared kind".into()) };
    let Some(fields) = fields.as_object() else { return Some("not a list of fields".into()) };
    fields.iter().find_map(|(name, value)| match kind.fields.iter().find(|(known, _)| known == name) {
        None => Some(format!("{} has no field {name}", kind.name)),
        Some((_, shape)) if !fits(*shape, value) => Some(format!("{}.{name} is not {shape:?}", kind.name)),
        Some(_) => None,
    })
}

fn path(data: &Path) -> PathBuf {
    data.join("logs").join(FILE)
}

/// One writer at a time in this process, so setting a full log aside and starting the next never
/// happens between another fact's check and its write.
static WRITING: Mutex<()> = Mutex::new(());

fn append(data: &Path, fact: &Fact) -> std::io::Result<()> {
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let path = path(data);
    std::fs::create_dir_all(data.join("logs"))?;
    if std::fs::metadata(&path).is_ok_and(|meta| meta.len() > MAX_BYTES) {
        let _ = std::fs::rename(&path, path.with_file_name(SET_ASIDE));
    }
    // The line and its end go out in one write: the terminal and the app can both be appending.
    let line = serde_json::to_string(fact)? + "\n";
    std::fs::OpenOptions::new().create(true).append(true).open(&path)?.write_all(line.as_bytes())
}

/// Keeps one fact, when the person has the log on. A fact that is not declared is dropped with a
/// line on the error output, and one that cannot be written is dropped too: the turn matters more.
pub fn record(data: &Path, kind: &str, fields: Value) {
    if !crate::features::is_on(data, SWITCH) {
        return;
    }
    if let Some(why) = refused(KINDS, kind, &fields) {
        eprintln!("turn facts: dropped {kind}: {why}");
        return;
    }
    let _ = append(data, &Fact { ts: crate::store::now_ms(), kind: kind.to_string(), fields });
}

/// The facts recorded at or after `from`, oldest first, from the log and the part set aside. A
/// line that cannot be read is skipped.
pub fn since(data: &Path, from: u64) -> Vec<Fact> {
    [path(data).with_file_name(SET_ASIDE), path(data)].iter()
        .flat_map(|file| std::fs::read_to_string(file).unwrap_or_default().lines()
            .filter_map(|line| serde_json::from_str::<Fact>(line).ok())
            .filter(|fact| fact.ts >= from)
            .collect::<Vec<_>>())
        .collect()
}

/// Deletes the log and the part set aside. A log that is not there is already clear.
pub fn clear(data: &Path) -> Result<(), String> {
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    for file in [path(data), path(data).with_file_name(SET_ASIDE)] {
        match std::fs::remove_file(&file) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(format!("couldn't delete the log: {error}")),
            _ => {}
        }
    }
    Ok(())
}

/// The first of the `turn_hooks`: one fact for each answer.
pub fn after_answer(answer: &crate::turn_hooks::Answered) -> crate::turn_hooks::After {
    let mut fields = serde_json::json!({
        "conversation": answer.conversation,
        "event": answer.event.id,
        "agent": answer.agent.id,
        "local": answer.local,
        "chars": answer.reply.chars().count(),
    });
    if let Some(usage) = &answer.event.usage {
        fields["input_tokens"] = usage.input_tokens.into();
        fields["output_tokens"] = usage.output_tokens.into();
    }
    record(answer.data, "answer", fields);
    Default::default()
}

/// The newest facts at or after `from`, oldest first, for a panel to show.
#[tauri::command]
pub async fn turn_facts_recent(state: tauri::State<'_, crate::AppState>, from: u64) -> Result<Vec<Fact>, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || Ok(newest(since(&engine.data, from)))).await
}

fn newest(mut facts: Vec<Fact>) -> Vec<Fact> {
    facts.drain(..facts.len().saturating_sub(SHOWN));
    facts
}

/// Deletes every fact kept so far.
#[tauri::command]
pub async fn turn_facts_clear(state: tauri::State<'_, crate::AppState>) -> Result<(), String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || clear(&engine.data)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::temp;
    use serde_json::json;

    #[test]
    fn nothing_is_kept_until_the_person_turns_the_log_on() {
        let data = temp("facts-switch");
        record(&data.0, "stand_in", json!({ "conversation": "c-1", "failed": "gpt", "agent": "claude" }));
        assert!(!data.0.join("logs").exists());
        crate::features::set(&data.0, SWITCH, true).unwrap();
        record(&data.0, "stand_in", json!({ "conversation": "c-1", "failed": "gpt", "agent": "claude" }));
        let kept = since(&data.0, 0);
        assert_eq!((kept.len(), kept[0].kind.as_str(), kept[0].fields["agent"].as_str()), (1, "stand_in", Some("claude")));
        assert!(since(&data.0, kept[0].ts + 1).is_empty());
        crate::features::set(&data.0, SWITCH, false).unwrap();
        record(&data.0, "stand_in", json!({ "conversation": "c-1", "failed": "gpt", "agent": "claude" }));
        assert_eq!(since(&data.0, 0).len(), 1);
        clear(&data.0).unwrap();
        assert!(since(&data.0, 0).is_empty());
        clear(&data.0).unwrap();
    }

    /// The promise of the log: whatever a caller passes, no sentence of a person or an AI is kept.
    #[test]
    fn free_text_is_never_kept() {
        const TEST: &[Kind] = &[Kind { name: "t", fields: &[
            ("n", Shape::Number), ("b", Shape::YesNo), ("id", Shape::Id), ("why", Shape::One(&["limit", "error"])),
        ] }];
        assert_eq!(refused(TEST, "t", &json!({ "n": 1.5, "b": true, "id": "qwen3:8b", "why": "limit" })), None);
        for bad in [
            json!({ "id": "two words" }), json!({ "id": "" }), json!({ "id": "x".repeat(81) }), json!({ "id": "line\nbreak" }),
            json!({ "why": "the server said no" }), json!({ "n": "12" }), json!({ "b": "yes" }), json!({ "id": ["a"] }), json!({ "id": "name@place" }),
            json!({ "id": { "a": 1 } }), json!({ "note": "hello" }), json!("hello"), json!(null),
        ] {
            assert!(refused(TEST, "t", &bad).is_some(), "{bad}");
        }
        assert!(refused(TEST, "unknown", &json!({})).is_some());

        let data = temp("facts-text");
        crate::features::set(&data.0, SWITCH, true).unwrap();
        record(&data.0, "answer", json!({ "agent": "please delete the old drafts" }));
        record(&data.0, "made_up", json!({}));
        assert!(since(&data.0, 0).is_empty());
    }

    #[test]
    fn the_declared_kinds_are_told_apart() {
        for (at, kind) in KINDS.iter().enumerate() {
            assert!(is_id(kind.name) && KINDS[..at].iter().all(|other| other.name != kind.name), "{}", kind.name);
            for (at, (name, shape)) in kind.fields.iter().enumerate() {
                assert!(is_id(name) && kind.fields[..at].iter().all(|(other, _)| other != name), "{}.{name}", kind.name);
                if let Shape::One(words) = shape {
                    assert!(words.iter().all(|word| is_id(word)), "{}.{name}: a list holds words, not sentences", kind.name);
                }
            }
        }
    }

    #[test]
    fn a_full_log_is_set_aside_and_a_broken_line_is_skipped() {
        let data = temp("facts-full");
        crate::features::set(&data.0, SWITCH, true).unwrap();
        let note = |agent: &str| record(&data.0, "stand_in", json!({ "agent": agent }));
        note("first");
        let mut big = std::fs::OpenOptions::new().append(true).open(path(&data.0)).unwrap();
        big.write_all(&vec![b' '; MAX_BYTES as usize]).unwrap();
        big.write_all(b"\n{\"cut off\n").unwrap();
        drop(big);
        note("second");
        assert!(path(&data.0).with_file_name(SET_ASIDE).exists());
        let agents: Vec<_> = since(&data.0, 0).into_iter().map(|fact| fact.fields["agent"].as_str().unwrap().to_string()).collect();
        assert_eq!(agents, ["first", "second"]);
        let many: Vec<Fact> = (0..SHOWN as u64 + 3).map(|ts| Fact { ts, kind: "answer".into(), fields: json!({}) }).collect();
        let shown = newest(many);
        assert_eq!((shown.len(), shown[0].ts), (SHOWN, 3));
    }

    #[test]
    fn a_log_that_cannot_be_written_never_troubles_the_turn() {
        let data = temp("facts-blocked");
        crate::features::set(&data.0, SWITCH, true).unwrap();
        std::fs::write(data.0.join("logs"), "a file where the folder should be").unwrap();
        record(&data.0, "stand_in", json!({ "agent": "gpt" }));
        assert!(since(&data.0, 0).is_empty());
    }
}
