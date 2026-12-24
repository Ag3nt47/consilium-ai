//! AIs switched off in one conversation with the Stop button in their council box. A switched-off
//! AI isn't started there by the box, an @mention, another AI's @mention or an auto-continue
//! round, until the human presses Start again. Saved in `switched-off.json` in the data folder.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

const FILE: &str = "switched-off.json";
static WRITE: Mutex<()> = Mutex::new(());

/// The switches are asked about for every council member on every request; see `file_cache`.
static CACHE: crate::file_cache::FileCache<BTreeMap<String, Vec<String>>> = crate::file_cache::FileCache::new();

fn read(path: &Path) -> BTreeMap<String, Vec<String>> {
    std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn load(dir: &Path) -> BTreeMap<String, Vec<String>> {
    CACHE.get(&dir.join(FILE), read)
}

/// The legacy chat-wide switches shared during initial history sync. Host-specific overrides
/// use keys that can never be conversation UUIDs, preserving the previous on-disk map format.
pub(crate) fn shared_off(dir: impl AsRef<Path>, conversation: &str) -> Vec<String> {
    load(dir.as_ref()).remove(conversation).unwrap_or_default()
}

fn host_key(conversation: &str, on: bool) -> String {
    format!("host-{}:{conversation}", if on { "on" } else { "off" })
}

fn effective_off(all: &BTreeMap<String, Vec<String>>, conversation: &str) -> Vec<String> {
    let mut switched = all.get(conversation).cloned().unwrap_or_default();
    if let Some(host_on) = all.get(&host_key(conversation, true)) {
        switched.retain(|agent| !host_on.contains(agent));
    }
    if let Some(host_off) = all.get(&host_key(conversation, false)) {
        for agent in host_off {
            if !switched.contains(agent) { switched.push(agent.clone()); }
        }
    }
    switched
}

/// The AIs switched off on this computer in `conversation`, including host-specific stops.
pub fn off(dir: impl AsRef<Path>, conversation: &str) -> Vec<String> {
    effective_off(&load(dir.as_ref()), conversation)
}

/// Whether the human explicitly stopped this AI in this conversation.
pub(crate) fn is_chat_off(dir: impl AsRef<Path>, conversation: &str, agent: &str) -> bool {
    off(dir, conversation).iter().any(|a| a == agent)
}

/// Whether `agent` sits out in `conversation`: switched off there, or a local model on this
/// computer that is powered off (see `localpower`), which is never asked until turned on.
pub fn is_off(dir: impl AsRef<Path>, conversation: &str, agent: &str) -> bool {
    crate::localpower::is_powered_off(agent) || is_chat_off(dir, conversation, agent)
}

fn entry(all: &mut BTreeMap<String, Vec<String>>, key: &str, agent: &str, present: bool) {
    let list = all.entry(key.to_owned()).or_default();
    list.retain(|a| a != agent);
    if present { list.push(agent.to_owned()); }
    if list.is_empty() { all.remove(key); }
}

fn update(dir: &Path, conversation: &str, change: impl FnOnce(&mut BTreeMap<String, Vec<String>>)) -> Result<Vec<String>, String> {
    let _guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let path = dir.join(FILE);
    // Read from the disk, not from memory: this value is written back.
    let mut all = read(&path);
    change(&mut all);
    let now = effective_off(&all, conversation);
    let tmp = dir.join(format!("{FILE}.tmp"));
    std::fs::write(&tmp, serde_json::to_vec_pretty(&all).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    crate::store::replace_file(&tmp, &path).map_err(|e| e.to_string())?;
    CACHE.forget(&path);
    Ok(now)
}

/// A legacy shared switch. A specific host override still applies to this computer.
pub fn set(dir: impl AsRef<Path>, conversation: &str, agent: &str, on: bool) -> Result<Vec<String>, String> {
    update(dir.as_ref(), conversation, |all| entry(all, conversation, agent, !on))
}

/// The human changed the local Council switch. It supersedes a prior host-specific override
/// and retains the established shared-chat behavior of the local Start/Stop button.
pub(crate) fn set_local(dir: impl AsRef<Path>, conversation: &str, agent: &str, on: bool) -> Result<Vec<String>, String> {
    update(dir.as_ref(), conversation, |all| {
        entry(all, conversation, agent, !on);
        entry(all, &host_key(conversation, true), agent, false);
        entry(all, &host_key(conversation, false), agent, false);
    })
}

/// An authenticated request for this host alone. It must never become a chat-wide switch in
/// a later history broadcast, and Start may override the old shared Stop for this host alone.
pub(crate) fn set_targeted(dir: impl AsRef<Path>, conversation: &str, agent: &str, on: bool) -> Result<Vec<String>, String> {
    update(dir.as_ref(), conversation, |all| {
        entry(all, &host_key(conversation, true), agent, on);
        entry(all, &host_key(conversation, false), agent, !on);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_switch_overrides_shared_state_without_broadcasting_it() {
        let d = std::env::temp_dir().join(format!("switched-host-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        let agent = "gemini";
        set_targeted(&d, "chat", agent, false).unwrap();
        assert!(is_chat_off(&d, "chat", agent));
        assert!(shared_off(&d, "chat").is_empty());
        set(&d, "chat", agent, true).unwrap();
        assert!(is_chat_off(&d, "chat", agent), "shared replay cannot erase an explicit host stop");
        assert!(!is_chat_off(&d, "other", agent));
        set(&d, "chat", agent, false).unwrap();
        set_targeted(&d, "chat", agent, true).unwrap();
        assert!(!is_chat_off(&d, "chat", agent));
        assert_eq!(shared_off(&d, "chat"), vec![agent]);
        set_local(&d, "chat", agent, false).unwrap();
        assert!(is_chat_off(&d, "chat", agent));
        set_local(&d, "chat", agent, true).unwrap();
        assert!(!is_chat_off(&d, "chat", agent));
        assert!(shared_off(&d, "chat").is_empty());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn off_in_one_chat_only_and_back_on() {
        let d = std::env::temp_dir().join(format!("switched-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        assert!(!is_off(&d, "a", "gemini"));
        assert_eq!(set(&d, "a", "gemini", false).unwrap(), vec!["gemini".to_string()]);
        assert!(is_off(&d, "a", "gemini"));
        assert!(!is_off(&d, "b", "gemini"), "other chats are unaffected");
        assert!(!is_off(&d, "a", "claude"));
        set(&d, "a", "gemini", false).unwrap();
        assert_eq!(off(&d, "a"), vec!["gemini".to_string()], "no duplicates");
        assert!(set(&d, "a", "gemini", true).unwrap().is_empty());
        assert!(!is_off(&d, "a", "gemini"));
        let _ = std::fs::remove_dir_all(&d);
    }
}