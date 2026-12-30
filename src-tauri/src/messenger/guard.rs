//! What a message from outside has to pass before it counts, the same for every bridge: it comes
//! from the one person in the one chat that was paired, it was not seen before, it is not old, and
//! there are not too many. What was seen is on disk before anything is done with it, so a restart
//! or a service that sends twice cannot make the same words count twice.

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

/// Older than this, a message is not acted on: what it says was meant for another moment.
pub(super) const MAX_AGE_MS: u64 = 10 * 60 * 1000;
/// How far ahead of this computer's clock the service's may be.
const MAX_AHEAD_MS: u64 = 2 * 60 * 1000;
const MAX_SEEN: usize = 2_000;
const RATE_WINDOW_MS: u64 = 60 * 1000;
const RATE: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Verdict {
    Fresh,
    Repeated,
    Old,
    TooMany,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Kept {
    /// The bot whose messages these are. Another bot counts its own from the start.
    #[serde(default)]
    bot: String,
    /// Where the service's list was read to, in its own words.
    #[serde(default)]
    cursor: Option<String>,
    /// The newest messages: the service's id and when each came.
    #[serde(default)]
    seen: VecDeque<(String, u64)>,
}

pub(super) struct Ledger {
    path: PathBuf,
    kept: Kept,
}

impl Ledger {
    /// A ledger that cannot be read is an error and not an empty one: with nothing in it, everything
    /// the service sends again would count again.
    pub fn open(path: &Path, bot: &str) -> Result<Self, String> {
        let kept: Kept = crate::saved::read_json(path).map_err(|fault| fault.of(path))?.unwrap_or_default();
        let kept = if kept.bot == bot { kept } else { Kept { bot: bot.to_owned(), ..Kept::default() } };
        Ok(Self { path: path.to_path_buf(), kept })
    }

    pub fn cursor(&self) -> Option<&str> {
        self.kept.cursor.as_deref()
    }

    pub fn moved(&mut self, cursor: Option<String>) -> Result<(), String> {
        if cursor.is_none() || cursor == self.kept.cursor {
            return Ok(());
        }
        self.kept.cursor = cursor;
        self.save()
    }

    fn save(&self) -> Result<(), String> {
        let bytes = serde_json::to_vec(&self.kept).map_err(|e| e.to_string())?;
        crate::link::write_private_whole(&self.path, &bytes)
    }

    /// Judges one message and writes it down. An error means it could not be written down, so it
    /// must not be acted on.
    pub fn admit(&mut self, id: &str, sent_ms: u64, now: u64) -> Result<Verdict, String> {
        if id.is_empty() || self.kept.seen.iter().any(|(seen, _)| seen == id) {
            return Ok(Verdict::Repeated);
        }
        let recent = self.kept.seen.iter().rev().take_while(|(_, at)| now.saturating_sub(*at) < RATE_WINDOW_MS).count();
        self.kept.seen.push_back((id.to_owned(), now));
        while self.kept.seen.len() > MAX_SEEN {
            self.kept.seen.pop_front();
        }
        self.save()?;
        Ok(if now.saturating_sub(sent_ms) > MAX_AGE_MS || sent_ms.saturating_sub(now) > MAX_AHEAD_MS { Verdict::Old }
            else if recent >= RATE { Verdict::TooMany }
            else { Verdict::Fresh })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::temp;

    #[test]
    fn a_message_counts_once_also_after_a_restart() {
        let data = temp("bridge-ledger");
        let path = data.0.join("ledger.json");
        let mut ledger = Ledger::open(&path, "b").unwrap();
        assert_eq!(ledger.admit("m1", 1_000_000, 1_000_500).unwrap(), Verdict::Fresh);
        assert_eq!(ledger.admit("m1", 1_000_000, 1_000_600).unwrap(), Verdict::Repeated);
        ledger.moved(Some("7".into())).unwrap();
        let mut again = Ledger::open(&path, "b").unwrap();
        assert_eq!(again.cursor(), Some("7"));
        assert_eq!(again.admit("m1", 1_000_000, 1_000_700).unwrap(), Verdict::Repeated);
        let mut other = Ledger::open(&path, "another bot").unwrap();
        assert!(other.cursor().is_none());
        assert_eq!(other.admit("m1", 1_000_000, 1_000_700).unwrap(), Verdict::Fresh, "another bot's first message has the same number");
        assert_eq!(again.admit("", 1_000_000, 1_000_700).unwrap(), Verdict::Repeated, "without an id nothing can be told apart");
    }

    #[test]
    fn old_early_and_too_many_messages_do_not_count() {
        let data = temp("bridge-fresh");
        let mut ledger = Ledger::open(&data.0.join("ledger.json"), "b").unwrap();
        let now = 10_000_000_000;
        assert_eq!(ledger.admit("edge", now - MAX_AGE_MS, now).unwrap(), Verdict::Fresh);
        assert_eq!(ledger.admit("old", now - MAX_AGE_MS - 1, now).unwrap(), Verdict::Old);
        assert_eq!(ledger.admit("early", now + MAX_AHEAD_MS + 1, now).unwrap(), Verdict::Old);
        assert_eq!(ledger.admit("never", 0, now).unwrap(), Verdict::Old);
        assert_eq!(ledger.admit("old", now, now).unwrap(), Verdict::Repeated, "an old one does not become fresh");
        for n in 0..RATE - 4 {
            assert_eq!(ledger.admit(&format!("n{n}"), now, now).unwrap(), Verdict::Fresh);
        }
        assert_eq!(ledger.admit("flood", now, now).unwrap(), Verdict::TooMany);
        assert_eq!(ledger.admit("later", now + RATE_WINDOW_MS, now + RATE_WINDOW_MS).unwrap(), Verdict::Fresh);
    }

    #[test]
    fn a_damaged_ledger_stops_the_bridge() {
        let data = temp("bridge-damaged");
        let path = data.0.join("ledger.json");
        std::fs::write(&path, "{ cut").unwrap();
        assert!(Ledger::open(&path, "b").is_err());
    }
}
