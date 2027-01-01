//! An opt-in log of hand-overs, for fine-tuning a local model offline.
//!
//! When a local AI hands a request to a cloud AI (`BEYOND:`, or the retry cap), the request, the
//! local attempt and the reason are appended to `logs/handovers.jsonl` in Consilium's data
//! folder, and the cloud AI's next reply in that conversation is appended as its resolution.
//! Keys and tokens are masked and the home folder is shortened before anything is written.
//!
//! Reopen only unresolved IDs from the active log, within one opt-in period.
//! Training pairs are curated separately with scripts/curate-handovers.mjs.

use crate::file_cache::FileCache;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const FILE: &str = "handovers.jsonl";
/// Past this size the log is set aside as `handovers.1.jsonl` and a new one is started.
const MAX_BYTES: u64 = 20 * 1024 * 1024;
const MAX_LINE: u64 = 64 * 1024;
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
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session: Option<String>,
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

/// An empty lock file shared by the desktop, CLI and opt-in switch. A reply
/// cannot consume a pending hand-over while another process is resolving it.
pub(crate) struct Lease(File);

impl Drop for Lease {
    fn drop(&mut self) {
        // A child starting concurrently can briefly share the file description
        // before exec. End our lock now, even if a duplicate is still open.
        let _ = self.0.unlock();
    }
}

pub(crate) fn lease(data: &Path) -> std::io::Result<Lease> {
    let file = std::fs::OpenOptions::new().create(true).truncate(false)
        .read(true).write(true).open(data.join("handover-log.lock"))?;
    match file.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::Error(error)) => return Err(error),
        Err(std::fs::TryLockError::WouldBlock) => return Err(std::io::Error::new(
            std::io::ErrorKind::WouldBlock, "The hand-over log is busy. Try again in a moment.")),
    }
    Ok(Lease(file))
}

/// Background writers allow a brief collision with another reply. The Settings
/// switch itself always uses the immediate, non-blocking lease above.
fn writer(data: &Path) -> Option<Lease> {
    for _ in 0..5 {
        match lease(data) {
            Ok(file) => return Some(file),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(std::time::Duration::from_millis(10)),
            Err(_) => return None,
        }
    }
    lease(data).ok()
}

const MAX_SETTINGS: u64 = 4 * 1024 * 1024;

pub(crate) fn direct_settings(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|meta| meta.is_file() && meta.len() <= MAX_SETTINGS)
}

/// Require the complete saved Council. Parsing only a flag could authorize an
/// incomplete or incompatible file that the rest of the app rejects.
fn enabled(data: &Path) -> Option<crate::config::Council> {
    let settings = data.join("council.json");
    if !direct_settings(&settings) { return None; }
    let reader = BufReader::new(File::open(settings).ok()?).take(MAX_SETTINGS);
    let council: crate::config::Council = serde_json::from_reader(reader).ok()?;
    council.logging_enabled().then_some(council)
}

// Only identifiers, never request or reply text. Check the active file on every
// lookup so deleting, clearing or rotating it also cancels pending matches.
type Waiting = HashMap<(String, String), (String, Option<String>)>;
static PENDING: FileCache<Option<Arc<Waiting>>> = FileCache::new();

fn unresolved(path: &Path) -> Option<Arc<Waiting>> {
    let file = File::open(path).ok()?;
    if file.metadata().ok()?.len() > MAX_BYTES { return None; }
    let mut reader = BufReader::new(file.take(MAX_BYTES));
    let mut waiting = Waiting::new();
    let mut closed = HashSet::new();
    let mut line = Vec::new();
    loop {
        line.clear();
        let size = (&mut reader).take(MAX_LINE + 1).read_until(b'\n', &mut line).ok()?;
        if size as u64 > MAX_LINE { return None; }
        // A crash can leave a partial tail. append_line drops it before the next write.
        if !line.ends_with(b"\n") { break; }
        match serde_json::from_slice::<Entry>(&line).ok()? {
            Entry::Handover { id, conversation, handed_to: Some(cloud), session, .. } => {
                waiting.insert((conversation, cloud), (id, session));
            }
            Entry::Handover { .. } => {}
            Entry::Resolution { handover, by, .. } => {
                closed.insert((handover, by));
            }
        }
    }
    // Only the last hand-over to a given AI in this chat may still be open.
    waiting.retain(|(_, cloud), (id, _)| !closed.contains(&(id.clone(), cloud.clone())));
    Some(Arc::new(waiting))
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

fn append(path: &Path, entry: &Entry) -> Option<()> {
    let line = serde_json::to_vec(entry).ok()?;
    let bytes = line.len() as u64 + 1;
    if bytes > MAX_LINE { return None; }
    let size = match path.symlink_metadata() {
        Ok(meta) if meta.is_file() => meta.len(),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound && matches!(entry, Entry::Handover { .. }) => 0,
        _ => return None,
    };
    PENDING.forget(path);
    // Reserve room for the next reply. Never rotate between a hand-over and
    // its resolution or pair a reply with a record in the archived file.
    if matches!(entry, Entry::Handover { .. }) && size > MAX_BYTES - bytes - MAX_LINE {
        std::fs::rename(path, path.with_file_name("handovers.1.jsonl")).ok()?;
    } else if size > MAX_BYTES - bytes {
        return None;
    }
    crate::saved::append_line(path, &line).ok()
}

fn direct_logs(data: &Path) -> bool {
    data.join("logs").symlink_metadata().is_ok_and(|meta| meta.is_dir())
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

// Identifiers used for pairing must compare exactly. Skip suspicious identifiers
// instead of masking two different values to the same string.
fn safe_id(value: &str) -> bool {
    !value.is_empty() && value.len() <= 128 && clean(value, 128) == value
}

/// Logs a hand-over only if the original opt-in is still current. Returns its id.
pub fn record(data: &Path, expected: Option<&str>, handover: &Handover) -> Option<String> {
    let _lease = writer(data)?;
    let session = enabled(data)?.handover_log_session;
    if session.as_deref() != expected || !safe_id(handover.conversation)
        || handover.handed_to.is_some_and(|id| !safe_id(id)) { return None; }
    std::fs::create_dir_all(data.join("logs")).ok()?;
    if !direct_logs(data) { return None; }
    let id = uuid::Uuid::new_v4().to_string();
    let entry = Entry::Handover {
        id: id.clone(),
        ts: crate::store::now_ms(),
        conversation: handover.conversation.to_string(),
        session,
        agent: clean(handover.agent, 120),
        model: clean(handover.model, 200),
        request: clean(handover.request, REQUEST_CHARS),
        attempt: clean(handover.attempt, ATTEMPT_CHARS),
        reason: clean(handover.reason, 400),
        handed_to: handover.handed_to.map(str::to_string),
    };
    append(&path(data), &entry)?;
    Some(id)
}

/// Log at most one reply from the designated cloud AI in this chat and
/// consent period. A failed append leaves the hand-over eligible for retry.
pub fn resolve(data: &Path, conversation: &str, by: &str, reply: &str) -> bool {
    let file = path(data);
    if reply.trim().is_empty() || !direct_logs(data) || !file.symlink_metadata().is_ok_and(|meta| meta.is_file()) {
        return false;
    }
    let Some(_lease) = writer(data) else { return false };
    let Some(consent) = enabled(data) else { return false };
    let Some(open) = PENDING.get(&file, unresolved) else { return false };
    let Some((handover, recorded)) = open.get(&(conversation.to_string(), by.to_string())) else { return false };
    if recorded != &consent.handover_log_session || !safe_id(by) || !safe_id(handover) { return false; }
    let entry = Entry::Resolution { handover: handover.clone(), ts: crate::store::now_ms(), by: by.to_string(), reply: clean(reply, REPLY_CHARS) };
    append(&file, &entry).is_some()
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
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("council.json"), r#"{"members":["claude"],"handover_log":true}"#).unwrap();
        // Put together here, so no file in this repository holds anything shaped like a key.
        let key = format!("AKIA{}", "Q7ZT2MXN4LPD9RWB");
        let attempt = format!("```bash\nAWS_ACCESS_KEY_ID={key} cargo test pager\n```\nBEYOND: the pager test needs the staging database");
        let id = record(&data, None, &Handover {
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
        record(&data, None, &Handover { conversation: "conv-3", agent: "Qwen", model: "m", request: "r", attempt: "a", reason: "b", handed_to: None }).unwrap();
        assert!(!resolve(&data, "conv-3", "claude", "Late."));
        assert_eq!(entries(&data).len(), 3);
        // After a restart nothing is held in memory: the log itself says what is still waiting.
        let before = record(&data, None, &Handover { conversation: "conv-4", agent: "Qwen", model: "m", request: "r", attempt: "a", reason: "b", handed_to: Some("claude") }).unwrap();
        record(&data, None, &Handover { conversation: "conv-5", agent: "Qwen", model: "m", request: "r", attempt: "a", reason: "b", handed_to: Some("gemini") }).unwrap();
        assert!(resolve(&data, "conv-5", "gemini", "Done before the restart."));
        PENDING.forget(&path(&data));
        assert!(!resolve(&data, "conv-5", "gemini", "Already resolved."));
        assert!(!resolve(&data, "conv-1", "claude", "Resolved long ago."));
        assert!(resolve(&data, "conv-4", "claude", "Picked up after the restart."));
        assert!(matches!(entries(&data).last(), Some(Entry::Resolution { handover, .. }) if *handover == before));
        // Long text is cut, so one runaway reply cannot fill the log.
        assert!(clean(&"x".repeat(9_000), ATTEMPT_CHARS).chars().count() <= ATTEMPT_CHARS + 2);
        let _ = std::fs::remove_dir_all(data);
    }

    fn sample() -> Handover<'static> {
        Handover { conversation: "chat", agent: "Pilot", model: "local", request: "request", attempt: "attempt", reason: "reason", handed_to: Some("cloud") }
    }

    fn profile() -> PathBuf {
        let data = std::env::temp_dir().join(format!("consilium-log-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&data).unwrap();
        data
    }

    #[test]
    fn a_duplicate_file_handle_cannot_extend_a_completed_log_write() {
        let data = profile();
        let held = lease(&data).unwrap();
        let duplicate = held.0.try_clone().unwrap();
        assert!(matches!(lease(&data), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock));
        drop(held);
        let next = lease(&data).unwrap();
        drop(duplicate);
        assert!(matches!(lease(&data), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock));
        drop(next);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn settings_create_a_new_profile_and_refuse_a_busy_log() {
        let root = profile();
        let data = root.join("new");
        let config = crate::config::Config::load(data.join("council.json"));
        config.set_handover_log(true).unwrap();
        let held = lease(&data).unwrap();
        assert!(config.set_handover_log(false).is_err());
        drop(held);
        assert!(enabled(&data).is_some());
        config.set_handover_log(false).unwrap();
        assert!(enabled(&data).is_none());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn opt_out_ends_pending_pairs_and_rejects_in_flight_attempts() {
        let data = profile();
        let config = crate::config::Config::load(data.join("council.json"));
        assert!(record(&data, None, &sample()).is_none());
        let first = config.set_handover_log(true).unwrap().handover_log_session;
        assert!(first.is_some());
        assert!(record(&data, first.as_deref(), &sample()).is_some());
        config.set_handover_log(false).unwrap();
        assert!(!resolve(&data, "chat", "cloud", "Disabled."));
        assert!(record(&data, first.as_deref(), &sample()).is_none());
        let next = config.set_handover_log(true).unwrap().handover_log_session;
        assert_ne!(first, next);
        assert!(record(&data, first.as_deref(), &sample()).is_none());
        PENDING.forget(&path(&data));
        assert!(!resolve(&data, "chat", "cloud", "Unrelated reply."));
        assert_eq!(entries(&data).len(), 1);
        let id = record(&data, next.as_deref(), &sample()).unwrap();
        assert_eq!(config.set_handover_log(true).unwrap().handover_log_session, next);
        PENDING.forget(&path(&data));
        assert!(resolve(&data, "chat", "cloud", "After restart."));
        assert!(matches!(entries(&data).last(), Some(Entry::Resolution { handover, .. }) if *handover == id));
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn cleared_logs_and_unreadable_settings_cannot_leak_replies() {
        let data = profile();
        let settings = data.join("council.json");
        let active = path(&data);
        std::fs::write(&settings, r#"{"members":["claude"],"handover_log":true}"#).unwrap();
        for truncate in [false, true] {
            record(&data, None, &sample()).unwrap();
            assert!(!resolve(&data, "other", "cloud", "Elsewhere."));
            if truncate { std::fs::write(&active, "").unwrap(); } else { std::fs::remove_file(&active).unwrap(); }
            assert!(!resolve(&data, "chat", "cloud", "Must not be saved."));
            assert_eq!(active.exists(), truncate);
            assert!(entries(&data).is_empty());
        }
        record(&data, None, &sample()).unwrap();
        for invalid in [
            "{", "{}", r#"{"handover_log":true}"#,
            r#"{"members":[],"handover_log":true,"default_access":"unknown"}"#,
            r#"{"members":[],"handover_log":true,"handover_log_session":"invalid"}"#,
        ] {
            std::fs::write(&settings, invalid).unwrap();
            assert!(!resolve(&data, "chat", "cloud", "No consent."));
            assert!(record(&data, None, &sample()).is_none());
        }
        std::fs::remove_file(settings).unwrap();
        assert!(!resolve(&data, "chat", "cloud", "No settings."));
        assert_eq!(entries(&data).len(), 1);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn oversized_logs_rotate_before_new_requests_and_old_pairs_stay_archived() {
        let data = profile();
        std::fs::write(data.join("council.json"), r#"{"members":["claude"],"handover_log":true}"#).unwrap();
        let file = path(&data);
        record(&data, None, &sample()).unwrap();
        assert!(!resolve(&data, "other", "cloud", "Populate the cache."));
        std::fs::OpenOptions::new().write(true).open(&file).unwrap().set_len(MAX_BYTES + 1).unwrap();
        assert!(!resolve(&data, "chat", "cloud", "Outside the replay limit."));
        record(&data, None, &Handover { conversation: "new", ..sample() }).unwrap();
        assert!(file.with_file_name("handovers.1.jsonl").is_file());
        assert!(!resolve(&data, "chat", "cloud", "An unrelated reply."));
        assert!(resolve(&data, "new", "cloud", "An eligible reply."));
        assert_eq!(entries(&data).len(), 2);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_partial_tail_and_racing_replies_do_not_duplicate_or_swallow_the_latest_pair() {
        use std::io::Write;
        let data = profile();
        std::fs::write(data.join("council.json"), r#"{"members":["claude"],"handover_log":true}"#).unwrap();
        let key = format!("AKIA{}", "Q7ZT2MXN4LPD9RWB");
        let handover = Handover { agent: &key, model: &key, ..sample() };
        record(&data, None, &handover).unwrap();
        let id = record(&data, None, &handover).unwrap();
        let file = path(&data);
        std::fs::OpenOptions::new().append(true).open(&file).unwrap().write_all(b"{partial").unwrap();
        let results = std::thread::scope(|scope| {
            let a = scope.spawn(|| resolve(&data, "chat", "cloud", "One"));
            let b = scope.spawn(|| resolve(&data, "chat", "cloud", "Two"));
            (a.join().unwrap(), b.join().unwrap())
        });
        assert_ne!(results.0, results.1);
        PENDING.forget(&file);
        assert!(!resolve(&data, "chat", "cloud", "Again"));
        assert_eq!(entries(&data).len(), 3);
        assert!(matches!(entries(&data).last(), Some(Entry::Resolution { handover, .. }) if *handover == id));
        assert!(!std::fs::read_to_string(file).unwrap().contains(&key));
        std::fs::remove_dir_all(data).unwrap();
    }
}
