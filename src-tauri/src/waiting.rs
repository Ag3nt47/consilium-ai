//! Durable per-conversation waits requested by an AI with `WAIT: ci <commit>`.
//!
//! The marker is separate from the conversation log: the reply itself is hidden, while the
//! provider usage that produced it stays in the log. A process restart therefore preserves the
//! wait without putting status chatter back into every AI's prompt.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::path::Path;

const FILE: &str = "waiting.json";
const LOCK: &str = "waiting.lock";
pub const MAX_AGE_MS: u64 = 90 * 60 * 1000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct CiWait {
    commit: String,
    created_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", content = "reference", rename_all = "lowercase")]
enum WaitEvent {
    Ci(CiWait),
}

type Agents = BTreeMap<String, WaitEvent>;
type State = BTreeMap<String, Agents>;

fn load(dir: &Path) -> State {
    std::fs::read(dir.join(FILE)).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
}

fn locked<T>(dir: &Path, change: impl FnOnce(&mut State) -> Result<(T, bool), String>) -> Result<T, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(LOCK))
        .map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    let mut state = load(dir);
    let (result, changed) = change(&mut state)?;
    if changed {
        let bytes = serde_json::to_vec_pretty(&state).map_err(|e| e.to_string())?;
        crate::store::write_atomic(&dir.join(FILE), &bytes).map_err(|e| e.to_string())?;
    }
    Ok(result)
}

fn same_commit(waiting: &str, finished: &str) -> bool {
    let waiting = waiting.to_ascii_lowercase();
    let finished = finished.to_ascii_lowercase();
    waiting == finished
        || (waiting.len() >= 7
            && finished.len() >= 7
            && (waiting.starts_with(&finished) || finished.starts_with(&waiting)))
}

pub fn set_ci(dir: &Path, conversation: &str, agent: &str, commit: &str) -> Result<(), String> {
    set_ci_at(dir, conversation, agent, commit, crate::store::now_ms())
}

fn set_ci_at(dir: &Path, conversation: &str, agent: &str, commit: &str, created_at: u64) -> Result<(), String> {
    locked(dir, |state| {
        let event = WaitEvent::Ci(CiWait { commit: commit.to_ascii_lowercase(), created_at });
        let old = state.entry(conversation.to_string()).or_default().insert(agent.to_string(), event.clone());
        Ok(((), old.as_ref() != Some(&event)))
    })
}

/// Fail open: an unreadable wait file must never strand an AI permanently.
pub fn is_waiting(dir: &Path, conversation: &str, agent: &str) -> bool {
    let now = crate::store::now_ms();
    load(dir)
        .get(conversation)
        .and_then(|agents| agents.get(agent))
        .is_some_and(|event| !expired(event, now))
}

pub fn clear_conversation(dir: &Path, conversation: &str) -> Result<(), String> {
    locked(dir, |state| Ok(((), state.remove(conversation).is_some())))
}

pub fn clear_agents(dir: &Path, conversation: &str, agents: &[String]) -> Result<(), String> {
    if agents.is_empty() {
        return Ok(());
    }
    locked(dir, |state| {
        let Some(waiting) = state.get_mut(conversation) else { return Ok(((), false)) };
        let before = waiting.len();
        waiting.retain(|agent, _| !agents.contains(agent));
        let changed = waiting.len() != before;
        if waiting.is_empty() {
            state.remove(conversation);
        }
        Ok(((), changed))
    })
}

pub fn ci_waiters(dir: &Path, conversation: &str, commit: &str) -> Vec<String> {
    let now = crate::store::now_ms();
    load(dir)
        .get(conversation)
        .into_iter()
        .flat_map(|agents| agents.iter())
        .filter_map(|(agent, event)| match event {
            WaitEvent::Ci(wait) if !expired(event, now) && same_commit(&wait.commit, commit) => Some(agent.clone()),
            _ => None,
        })
        .collect()
}

pub fn take_ci(dir: &Path, conversation: &str, commit: &str) -> Result<Vec<String>, String> {
    locked(dir, |state| {
        let now = crate::store::now_ms();
        let Some(waiting) = state.get_mut(conversation) else { return Ok((vec![], false)) };
        let agents: Vec<String> = waiting
            .iter()
            .filter_map(|(agent, event)| match event {
                WaitEvent::Ci(wait) if !expired(event, now) && same_commit(&wait.commit, commit) => Some(agent.clone()),
                _ => None,
            })
            .collect();
        for agent in &agents {
            waiting.remove(agent);
        }
        if waiting.is_empty() {
            state.remove(conversation);
        }
        let changed = !agents.is_empty();
        Ok((agents, changed))
    })
}

fn expired(event: &WaitEvent, now: u64) -> bool {
    match event {
        WaitEvent::Ci(wait) => now.saturating_sub(wait.created_at) >= MAX_AGE_MS,
    }
}

/// Removes waits whose producer never arrived, grouped by conversation for one wake note each.
pub fn take_expired(dir: &Path, now: u64) -> Result<Vec<(String, Vec<String>)>, String> {
    locked(dir, |state| {
        let mut expired_by_conversation = Vec::new();
        state.retain(|conversation, agents| {
            let expired_agents: Vec<String> = agents
                .iter()
                .filter(|(_, event)| expired(event, now))
                .map(|(agent, _)| agent.clone())
                .collect();
            for agent in &expired_agents {
                agents.remove(agent);
            }
            if !expired_agents.is_empty() {
                expired_by_conversation.push((conversation.clone(), expired_agents));
            }
            !agents.is_empty()
        });
        let changed = !expired_by_conversation.is_empty();
        Ok((expired_by_conversation, changed))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("consilium-waiting-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn waits_are_conversation_scoped_and_persist() {
        let dir = dir();
        set_ci(&dir, "one", "gpt", "ABC1234").unwrap();
        assert!(is_waiting(&dir, "one", "gpt"));
        assert!(!is_waiting(&dir, "two", "gpt"));
        assert!(!is_waiting(&dir, "one", "claude"));
        assert!(std::fs::read_to_string(dir.join(FILE)).unwrap().contains("abc1234"));
        clear_conversation(&dir, "one").unwrap();
        assert!(!is_waiting(&dir, "one", "gpt"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn only_the_matching_terminal_commit_wakes_waiters() {
        let dir = dir();
        set_ci(&dir, "chat", "gpt", "abcdef1234567890").unwrap();
        set_ci(&dir, "chat", "claude", "7654321").unwrap();
        assert!(ci_waiters(&dir, "chat", "abcdef1").contains(&"gpt".to_string()));
        assert!(take_ci(&dir, "chat", "deadbee").unwrap().is_empty());
        assert!(is_waiting(&dir, "chat", "gpt"));
        assert_eq!(take_ci(&dir, "chat", "abcdef1").unwrap(), vec!["gpt"]);
        assert!(!is_waiting(&dir, "chat", "gpt"));
        assert!(is_waiting(&dir, "chat", "claude"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_mention_clears_only_the_addressed_waiter() {
        let dir = dir();
        set_ci(&dir, "chat", "gpt", "abcdef1").unwrap();
        set_ci(&dir, "chat", "claude", "abcdef1").unwrap();
        clear_agents(&dir, "chat", &["claude".into()]).unwrap();
        assert!(is_waiting(&dir, "chat", "gpt"));
        assert!(!is_waiting(&dir, "chat", "claude"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_unreported_wait_expires_and_is_taken_for_a_wake() {
        let dir = dir();
        let now = crate::store::now_ms();
        set_ci_at(&dir, "chat", "gpt", "abcdef1", now - MAX_AGE_MS).unwrap();
        set_ci_at(&dir, "chat", "claude", "7654321", now - MAX_AGE_MS + 60_000).unwrap();

        assert!(!is_waiting(&dir, "chat", "gpt"));
        assert!(ci_waiters(&dir, "chat", "abcdef1").is_empty());
        assert_eq!(take_expired(&dir, now).unwrap(), vec![("chat".into(), vec!["gpt".into()])]);
        assert!(is_waiting(&dir, "chat", "claude"));
        assert!(take_expired(&dir, now).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }
}
