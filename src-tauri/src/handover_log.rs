//! An opt-in log of hand-overs, for fine-tuning a local model offline.
//!
//! When a local AI hands a request to a cloud AI (`BEYOND:`, or the retry cap), the request, the
//! local attempt and the reason are appended to `logs/handovers.jsonl` in Consilium's data
//! folder, and the cloud AI's next reply in that conversation is appended as its resolution.
//! Keys and tokens are masked and the home folder is shortened before anything is written.
//!
//! The log is off unless the person turns it on, it never leaves the computer, and nothing in
//! the app reads it back: `scripts/curate-handovers.mjs` turns it into training pairs, outside
//! the running app, so serving a model and training one stay apart.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

pub const FILE: &str = "handovers.jsonl";
/// Past this size the log is set aside as `handovers.1.jsonl` and a new one is started.
const MAX_BYTES: u64 = 20 * 1024 * 1024;
const REQUEST_CHARS: usize = 2_000;
const ATTEMPT_CHARS: usize = 4_000;
const REPLY_CHARS: usize = 6_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Entry {
    Handover {
        id: String,
        ts: u64,
        conversation: String,
        /// The local AI's name and the model it runs.
        agent: String,
        model: String,
        request: String,
        attempt: String,
        reason: String,
        /// The cloud AI it went to; None when the council had none.
        handed_to: Option<String>,
    },
    Resolution {
        handover: String,
        ts: u64,
        by: String,
        reply: String,
    },
}

pub fn path(data: &Path) -> PathBuf {
    data.join("logs").join(FILE)
}

/// Hand-overs waiting for the cloud AI's reply, per data folder: (conversation, cloud AI) to the
/// hand-over's id. `None` until the folder's log has been read, which happens once, so a
/// hand-over made before a restart is still paired with the reply that comes after it.
type Waiting = HashMap<(String, String), String>;

fn pending() -> &'static Mutex<HashMap<PathBuf, Waiting>> {
    static PENDING: OnceLock<Mutex<HashMap<PathBuf, Waiting>>> = OnceLock::new();
    PENDING.get_or_init(Default::default)
}

/// The hand-overs in `data`'s log that were given to a cloud AI and have no resolution yet.
fn unresolved(data: &Path) -> Waiting {
    let mut open: HashMap<String, (String, String)> = HashMap::new();
    for entry in std::fs::read_to_string(path(data)).unwrap_or_default().lines().filter_map(|line| serde_json::from_str::<Entry>(line).ok()) {
        match entry {
            Entry::Handover { id, conversation, handed_to: Some(cloud), .. } => {
                // A later hand-over to the same AI in the same conversation replaces the earlier one.
                open.retain(|_, key| *key != (conversation.clone(), cloud.clone()));
                open.insert(id, (conversation, cloud));
            }
            Entry::Handover { .. } => {}
            Entry::Resolution { handover, .. } => {
                open.remove(&handover);
            }
        }
    }
    open.into_iter().map(|(id, key)| (key, id)).collect()
}

/// Runs `with` on the hand-overs waiting in `data`, reading its log first if this is the first use.
fn waiting<T>(data: &Path, with: impl FnOnce(&mut Waiting) -> T) -> T {
    let mut all = pending().lock().unwrap();
    if !all.contains_key(data) {
        all.insert(data.to_path_buf(), unresolved(data));
    }
    with(all.get_mut(data).expect("inserted above"))
}

/// `text` as it may be written: secrets masked, the home folder shortened, and cut to `max`.
/// The local work log (`local_work_log`) writes its text the same way.
pub(crate) fn clean(text: &str, max: usize) -> String {
    let mut out = crate::redact::scrub(text.trim());
    for home in ["HOME", "USERPROFILE"].iter().filter_map(|name| std::env::var(name).ok()).filter(|home| home.len() > 3) {
        out = out.replace(&home, "~").replace(&home.replace('\\', "/"), "~");
    }
    if out.chars().count() > max {
        out = out.chars().take(max).collect::<String>() + " …";
    }
    out
}

fn append(data: &Path, entry: &Entry) -> Result<(), String> {
    let path = path(data);
    std::fs::create_dir_all(path.parent().unwrap_or(data)).map_err(|e| e.to_string())?;
    if std::fs::metadata(&path).is_ok_and(|meta| meta.len() > MAX_BYTES) {
        let _ = std::fs::rename(&path, path.with_file_name("handovers.1.jsonl"));
    }
    let line = serde_json::to_string(entry).map_err(|e| e.to_string())?;
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(&path).map_err(|e| e.to_string())?;
    writeln!(file, "{line}").map_err(|e| e.to_string())
}

/// What a hand-over is made of, as the engine has it when one happens.
pub struct Handover<'a> {
    pub conversation: &'a str,
    pub agent: &'a str,
    pub model: &'a str,
    pub request: &'a str,
    pub attempt: &'a str,
    pub reason: &'a str,
    /// The cloud AI's id, when one took it.
    pub handed_to: Option<&'a str>,
}

/// Logs a hand-over and remembers it until the cloud AI answers. Returns its id.
pub fn record(data: &Path, handover: &Handover) -> Option<String> {
    let id = uuid::Uuid::new_v4().to_string();
    let entry = Entry::Handover {
        id: id.clone(),
        ts: crate::store::now_ms(),
        conversation: handover.conversation.to_string(),
        agent: handover.agent.to_string(),
        model: handover.model.to_string(),
        request: clean(handover.request, REQUEST_CHARS),
        attempt: clean(handover.attempt, ATTEMPT_CHARS),
        reason: clean(handover.reason, 400),
        handed_to: handover.handed_to.map(str::to_string),
    };
    // Read what is already waiting before this entry is written, so it is not counted twice.
    waiting(data, |_| ());
    append(data, &entry).ok()?;
    if let Some(cloud) = handover.handed_to {
        waiting(data, |open| open.insert((handover.conversation.to_string(), cloud.to_string()), id.clone()));
    }
    Some(id)
}

/// Logs `by`'s reply as the resolution of the hand-over it was given in `conversation`, if one
/// is waiting. Returns whether it did.
pub fn resolve(data: &Path, conversation: &str, by: &str, reply: &str) -> bool {
    if reply.trim().is_empty() {
        return false;
    }
    let Some(handover) = waiting(data, |open| open.remove(&(conversation.to_string(), by.to_string()))) else { return false };
    let entry = Entry::Resolution { handover, ts: crate::store::now_ms(), by: by.to_string(), reply: clean(reply, REPLY_CHARS) };
    append(data, &entry).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(data: &Path) -> Vec<Entry> {
        std::fs::read_to_string(path(data)).unwrap_or_default().lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    }

    #[test]
    fn a_hand_over_and_its_resolution_are_logged_with_secrets_masked() {
        let data = std::env::temp_dir().join(format!("consilium-handover-log-{}", uuid::Uuid::new_v4()));
        // Put together here, so no file in this repository holds anything shaped like a key.
        let key = format!("AKIA{}", "Q7ZT2MXN4LPD9RWB");
        let attempt = format!("```bash\nAWS_ACCESS_KEY_ID={key} cargo test pager\n```\nBEYOND: the pager test needs the staging database");
        let id = record(&data, &Handover {
            conversation: "conv-1",
            agent: "Qwen",
            model: "qwen2.5-coder:7b",
            request: "Fix the off-by-one error in src/pager.rs",
            attempt: &attempt,
            reason: "the pager test needs the staging database",
            handed_to: Some("claude"),
        })
        .unwrap();
        // Another AI's reply, or a reply in another conversation, resolves nothing.
        assert!(!resolve(&data, "conv-1", "gemini", "I looked too."));
        assert!(!resolve(&data, "conv-2", "claude", "Elsewhere."));
        assert!(!resolve(&data, "conv-1", "claude", "   "));
        assert!(resolve(&data, "conv-1", "claude", "The test only needed a fixture: `tests/fixtures/pager.sql`."));
        // Once resolved it is not resolved again.
        assert!(!resolve(&data, "conv-1", "claude", "And another thing."));

        let logged = entries(&data);
        assert_eq!(logged.len(), 2);
        let text = std::fs::read_to_string(path(&data)).unwrap();
        assert!(!text.contains(&key), "{text}");
        match &logged[0] {
            Entry::Handover { id: logged_id, model, request, attempt, handed_to, .. } => {
                assert_eq!((logged_id, model.as_str(), handed_to.as_deref()), (&id, "qwen2.5-coder:7b", Some("claude")));
                assert_eq!(request, "Fix the off-by-one error in src/pager.rs");
                assert!(attempt.contains("cargo test pager") && attempt.contains("BEYOND:"), "{attempt}");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(logged[1], Entry::Resolution {
            handover: id,
            ts: match &logged[1] { Entry::Resolution { ts, .. } => *ts, _ => 0 },
            by: "claude".into(),
            reply: "The test only needed a fixture: `tests/fixtures/pager.sql`.".into(),
        });

        // With no cloud AI to take it, the hand-over is logged and nothing waits.
        record(&data, &Handover { conversation: "conv-3", agent: "Qwen", model: "m", request: "r", attempt: "a", reason: "b", handed_to: None }).unwrap();
        assert!(!resolve(&data, "conv-3", "claude", "Late."));
        assert_eq!(entries(&data).len(), 3);
        // After a restart nothing is held in memory: the log itself says what is still waiting.
        let before = record(&data, &Handover { conversation: "conv-4", agent: "Qwen", model: "m", request: "r", attempt: "a", reason: "b", handed_to: Some("claude") }).unwrap();
        record(&data, &Handover { conversation: "conv-5", agent: "Qwen", model: "m", request: "r", attempt: "a", reason: "b", handed_to: Some("gemini") }).unwrap();
        assert!(resolve(&data, "conv-5", "gemini", "Done before the restart."));
        pending().lock().unwrap().remove(&data);
        assert!(!resolve(&data, "conv-5", "gemini", "Already resolved."));
        assert!(!resolve(&data, "conv-1", "claude", "Resolved long ago."));
        assert!(resolve(&data, "conv-4", "claude", "Picked up after the restart."));
        assert!(matches!(entries(&data).last(), Some(Entry::Resolution { handover, .. }) if *handover == before));
        // Long text is cut, so one runaway reply cannot fill the log.
        assert!(clean(&"x".repeat(9_000), ATTEMPT_CHARS).chars().count() <= ATTEMPT_CHARS + 2);
        let _ = std::fs::remove_dir_all(data);
    }
}
