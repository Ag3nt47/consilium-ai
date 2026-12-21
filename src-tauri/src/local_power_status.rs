//! A profile-local, read-only report of GUI-owned local model power. The terminal may observe
//! it without taking ownership of a server, waking a switched-off model or changing chat Stop.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::time::{Duration, Instant};

const FILE: &str = "local-power-status.json";
const REWRITE_EVERY: Duration = Duration::from_secs(15);
const FRESH_MS: u64 = 30_000;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
struct Card {
    id: String,
    config: String,
    state: String,
}

fn fingerprint(address: &str, model: &str) -> String {
    let body = serde_json::to_vec(&(address, model)).expect("model settings are serializable");
    crate::watchdog::hex_encode(&Sha256::digest(body))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Snapshot {
    at_ms: u64,
    writer_pid: u32,
    writer_generation: String,
    cards: Vec<Card>,
}

impl Snapshot {
    fn fresh(&self, now: u64, generation: Option<&str>) -> bool {
        self.at_ms <= now && now - self.at_ms <= FRESH_MS
            && generation == Some(self.writer_generation.as_str())
    }

    pub(crate) fn observed(&self, agent: &crate::agents::Agent) -> Option<&'static str> {
        let provider = crate::agents::provider_of(agent).filter(|provider| provider.local)?;
        let expected = fingerprint(provider.base_url, provider.prefer.first().copied().unwrap_or_default());
        let card = self.cards.iter().find(|card| card.id == agent.id && card.config == expected)?;
        match card.state.as_str() {
            "on" => Some("on"),
            "off" => Some("off"),
            "starting" => Some("starting"),
            _ => None,
        }
    }
}

pub(crate) fn read(data: &Path) -> Option<Snapshot> {
    let bytes = std::fs::read(data.join(FILE)).ok()?;
    let snapshot: Snapshot = serde_json::from_slice(&bytes).ok()?;
    let now = crate::store::now_ms();
    if snapshot.at_ms > now || now - snapshot.at_ms > FRESH_MS { return None; }
    let generation = crate::startup_receipt::process_generation(snapshot.writer_pid);
    snapshot.fresh(now, generation.as_deref()).then_some(snapshot)
}

pub(crate) struct Writer {
    last: Vec<Card>,
    written: Option<Instant>,
    pid: u32,
    generation: Option<String>,
}

impl Default for Writer {
    fn default() -> Self {
        let pid = std::process::id();
        Self { last: vec![], written: None, pid, generation: crate::startup_receipt::process_generation(pid) }
    }
}

impl Writer {
    pub(crate) fn write(&mut self, data: &Path) -> std::io::Result<()> {
        let Some(generation) = &self.generation else { return Ok(()) };
        let mut cards: Vec<Card> = crate::localpower::snapshot_cards().into_iter().map(|(entry, state)| Card {
            id: entry.id,
            config: fingerprint(&entry.base_url, &entry.model),
            state: state.into(),
        }).collect();
        cards.sort_by(|a, b| a.id.cmp(&b.id));
        let now = Instant::now();
        if self.last == cards && self.written.is_some_and(|written| now.saturating_duration_since(written) < REWRITE_EVERY) {
            return Ok(());
        }
        let snap = Snapshot { at_ms: crate::store::now_ms(), writer_pid: self.pid, writer_generation: generation.clone(), cards: cards.clone() };
        crate::store::write_atomic(&data.join(FILE), &serde_json::to_vec(&snap)?)?;
        self.last = cards;
        self.written = Some(now);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_reader_checks_the_publishing_process_generation() {
        let dir = std::env::temp_dir().join(format!("local-power-status-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let pid = std::process::id();
        let generation = crate::startup_receipt::process_generation(pid).expect("the current test process is identifiable");
        let mut snapshot = Snapshot { at_ms: crate::store::now_ms(), writer_pid: pid, writer_generation: generation, cards: vec![] };
        let path = dir.join(FILE);
        std::fs::write(&path, serde_json::to_vec(&snapshot).unwrap()).unwrap();
        assert!(read(&dir).is_some());
        snapshot.writer_generation = "wrong-generation".into();
        std::fs::write(&path, serde_json::to_vec(&snapshot).unwrap()).unwrap();
        assert!(read(&dir).is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn observation_requires_fresh_live_generation_and_exact_provider_settings() {
        let entry = crate::customai::CustomAi { id: "statusfixture".into(), name: "Fixture".into(), base_url: "http://127.0.0.1:1/v1".into(), model: String::new(), local: true, host: None, launcher: None };
        let agent = crate::customai::test_agent(entry.clone());
        let snapshot = Snapshot { at_ms: 100_000, writer_pid: 1, writer_generation: "fixture-generation".into(), cards: vec![Card { id: entry.id.clone(), config: fingerprint(&entry.base_url, &entry.model), state: "on".into() }] };
        assert!(snapshot.fresh(100_001, Some("fixture-generation")));
        assert!(!snapshot.fresh(100_001, Some("recycled")));
        assert!(!snapshot.fresh(100_001, None));
        assert!(!snapshot.fresh(130_001, Some("fixture-generation")));
        assert!(!snapshot.fresh(99_999, Some("fixture-generation")));
        assert_eq!(snapshot.observed(agent), Some("on"));
        let mut changed = entry;
        changed.model = "another-model".into();
        assert_eq!(snapshot.observed(crate::customai::test_agent(changed)), None);
    }
}
