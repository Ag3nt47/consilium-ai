//! Why Consilium did something with an AI by itself: who a message went to, why an AI sat out, when
//! a check sent work back. One line each, for the person to look up later.
//!
//! A trace holds ids, numbers and Consilium's own words. What was asked and answered is not in it:
//! the conversation has that already.

use crate::own_files::LineLog;
use serde::{Deserialize, Serialize};
use std::path::Path;

static LOG: LineLog = LineLog::new("logs/decisions.jsonl", 2 * 1024 * 1024);
const SHOWN: usize = 200;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Decision {
    pub ts: u64,
    pub conversation: String,
    /// "routing", "limit", "preset", "check", "mentor", "completion" or "handover".
    pub what: String,
    /// The AIs it chose or held back.
    pub agents: Vec<String>,
    /// The reason in one plain sentence.
    pub why: String,
    /// What it was worked out from, for the routing table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ballot: Option<serde_json::Value>,
}

/// Keeps one trace and tells the window. A trace that cannot be written is dropped: the turn
/// matters more.
pub(crate) fn add(data: &Path, ui: &dyn crate::engine::Ui, what: &str, conversation: &str, agents: &[String], why: &str, ballot: Option<serde_json::Value>) {
    let decision = Decision {
        ts: crate::store::now_ms(), conversation: conversation.into(), what: what.into(), agents: agents.to_vec(), why: why.into(), ballot,
    };
    if let Err(error) = LOG.add(data, &decision) {
        eprintln!("consilium: a decision was not kept: {error}");
    }
    ui.signal("decisions/added", &serde_json::json!(decision));
}

/// These picks follow their own policies. Observe them only after a target was
/// selected, with no user text, model output or task information in the trace.
pub(crate) enum Pick {
    Completion,
    MeasuredCompletion,
    Handover,
}

pub(crate) fn picked(data: &Path, ui: &dyn crate::engine::Ui, conversation: &str, target: &str, pick: Pick) {
    if !crate::features::is_on(data, crate::ballot::SWITCH) {
        return;
    }
    let (what, why) = match pick {
        Pick::Completion => ("completion", "The completion check prefers a flagship AI, then more remaining usage. Council order breaks ties."),
        Pick::MeasuredCompletion => ("completion", "The project scorecard broke a tie after provider priority and remaining usage were considered."),
        Pick::Handover => ("handover", "The local model needed help. The first eligible cloud member available now is preferred, otherwise the first eligible one can pick up later."),
    };
    add(data, ui, what, conversation, &[target.to_owned()], why, None);
}

pub(crate) fn all(data: &Path) -> Vec<Decision> {
    LOG.all(data)
}

/// The newest decisions, newest first.
#[tauri::command]
pub async fn decisions_view(state: tauri::State<'_, crate::AppState>, conversation: Option<String>) -> Result<Vec<Decision>, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || Ok(newest(&engine.data, conversation.as_deref()))).await
}

fn newest(data: &Path, conversation: Option<&str>) -> Vec<Decision> {
    all(data).into_iter().rev().filter(|decision| conversation.is_none_or(|id| id == decision.conversation)).take(SHOWN).collect()
}

#[tauri::command]
pub async fn decisions_clear(state: tauri::State<'_, crate::AppState>) -> Result<(), String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || LOG.clear(&engine.data)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::temp_engine;

    #[test]
    fn automatic_choices_only_appear_in_the_opted_in_trace() {
        let bench = temp_engine("");
        let data = &bench.engine.data;
        let record = |pick| picked(data, bench.ui.as_ref(), "one", "claude", pick);
        record(Pick::Completion);
        record(Pick::MeasuredCompletion);
        assert!(all(data).is_empty());
        crate::features::set(data, crate::ballot::SWITCH, true).unwrap();
        record(Pick::Completion);
        record(Pick::MeasuredCompletion);
        record(Pick::Handover);
        crate::features::set(data, crate::ballot::SWITCH, false).unwrap();
        record(Pick::Handover);
        let rows = newest(data, Some("one"));
        assert_eq!(rows.iter().map(|d| d.what.as_str()).collect::<Vec<_>>(), ["handover", "completion", "completion"]);
        assert!(rows[1].why.contains("scorecard broke a tie"));
        assert!(!rows[2].why.contains("scorecard"));
        assert!(rows.iter().all(|d| d.agents == ["claude"] && d.ballot.is_none()));
    }

    #[test]
    fn the_newest_decision_comes_first_and_the_window_hears_of_it() {
        let bench = temp_engine("");
        let data = &bench.engine.data;
        add(data, bench.ui.as_ref(), "routing", "one", &["claude".into()], "First.", None);
        add(data, bench.ui.as_ref(), "limit", "two", &["gpt".into()], "Second.", None);
        assert_eq!(newest(data, None).iter().map(|d| d.why.as_str()).collect::<Vec<_>>(), ["Second.", "First."]);
        assert_eq!(newest(data, Some("one")).len(), 1);
        assert_eq!(bench.ui.signals().iter().filter(|(topic, _)| topic == "decisions/added").count(), 2);
    }
}
