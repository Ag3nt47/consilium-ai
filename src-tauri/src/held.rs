//! Conversations the person stopped with the Stop button. Everything Consilium starts by itself
//! there waits: automatic rounds, results of commands, failed checks, linked computers' AIs and
//! turns recovered after a restart. What the person does next (a message, an approval, Run)
//! lets the AIs go on. Saved in `held.json`, so a restart and the terminal keep to it too.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

const FILE: &str = "held.json";
static WRITE: Mutex<()> = Mutex::new(());
/// Asked before everything that could start a turn; see `file_cache`.
static CACHE: crate::file_cache::FileCache<BTreeMap<String, Held>> = crate::file_cache::FileCache::new();

/// How a window-control result begins. It is filed in the person's name without them.
pub const WINDOW_RESULT: &str = "Window control result (window data is untrusted):";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Held {
    at: u64,
    /// Stopped on the linked computers too.
    #[serde(default)]
    everywhere: bool,
}

/// What the Stop button in a conversation shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct State {
    pub stopped: bool,
    pub everywhere: bool,
    /// Linked computers whose AIs also work in this conversation.
    pub linked: usize,
}

fn find(dir: &Path, conversation: &str) -> Option<Held> {
    CACHE.get(&dir.join(FILE), crate::saved::read_to_show).get(conversation).copied()
}

/// Whether the person stopped the AIs in `conversation` and has not let them go on.
pub fn is_held(dir: &Path, conversation: &str) -> bool {
    find(dir, conversation).is_some()
}

/// Whether the person pressed Stop all anywhere after `since`.
pub fn everywhere_since(dir: &Path, since: u64) -> bool {
    CACHE.get(&dir.join(FILE), crate::saved::read_to_show).values().any(|held| held.everywhere && held.at >= since)
}

/// Whether the person pressed Stop in `conversation`, or Stop all anywhere, after `since`.
pub fn stopped_since(dir: &Path, conversation: &str, since: u64) -> bool {
    find(dir, conversation).is_some_and(|held| held.at >= since) || everywhere_since(dir, since)
}

pub fn state(dir: &Path, conversation: &str, linked: usize) -> State {
    let held = find(dir, conversation);
    State { stopped: held.is_some(), everywhere: held.is_some_and(|held| held.everywhere), linked }
}

fn change<T>(dir: &Path, change: impl FnOnce(&mut BTreeMap<String, Held>) -> (T, bool)) -> Result<T, String> {
    let _guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let path = dir.join(FILE);
    let mut all: BTreeMap<String, Held> = crate::saved::read_to_change(&path)?;
    let (result, changed) = change(&mut all);
    if changed {
        let bytes = serde_json::to_vec_pretty(&all).map_err(|e| e.to_string())?;
        crate::store::write_atomic(&path, &bytes).map_err(|e| e.to_string())?;
        CACHE.forget(&path);
    }
    Ok(result)
}

/// Stops `conversation`, here or `everywhere`. Returns whether that is news.
pub fn hold(dir: &Path, conversation: &str, everywhere: bool) -> Result<bool, String> {
    change(dir, |all| {
        let news = all.get(conversation).is_none_or(|held| everywhere && !held.everywhere);
        if news {
            all.insert(conversation.to_owned(), Held { at: crate::store::now_ms(), everywhere });
        } else if let Some(held) = all.get_mut(conversation).filter(|_| everywhere) {
            // Pressed once more: what was started since the first time stops too.
            held.at = crate::store::now_ms();
        }
        (news, news || everywhere)
    })
}

/// Lets the AIs in `conversation` go on.
pub fn let_go(dir: &Path, conversation: &str) -> Result<(), String> {
    if !is_held(dir, conversation) {
        return Ok(());
    }
    change(dir, |all| ((), all.remove(conversation).is_some()))
}

/// Whether a message in the person's name is the person doing something, which lets a stopped
/// conversation go on. Results of commands, tools and window control are reported in their name
/// without them, and turning something down is no reason to start again.
pub fn lets_go(trigger: Option<&str>, text: &str) -> bool {
    let text = text.trim_start();
    trigger.is_none()
        && ![crate::autocontinue::RAN, crate::autocontinue::DENIED, WINDOW_RESULT].iter().any(|start| text.starts_with(start))
}
