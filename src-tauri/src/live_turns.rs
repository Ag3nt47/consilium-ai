//! What the window was last told about each running turn: who is answering and what each AI is
//! doing.
//!
//! Turn and activity updates are sent to the window once, as they happen. A window that wasn't
//! listening yet (the app just restarted and resumed a turn before its page loaded) or that was
//! showing another conversation never hears them again, so every council box looked idle while
//! the AIs were working. The newest update of each kind is kept here and handed to the window
//! when it asks (`live_turn` in `lib.rs`).

use crate::engine::{AgentActivity, AgentDraft, TurnState};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::Mutex;

/// A running turn as the window should show it.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct LiveTurn {
    pub turn: TurnState,
    /// The newest activity of each AI still answering.
    pub activities: Vec<AgentActivity>,
    /// What each of them has written so far, where it says.
    pub drafts: Vec<AgentDraft>,
}

#[derive(Default)]
struct Live {
    turn: Option<TurnState>,
    /// Keyed by agent id.
    activities: HashMap<String, AgentActivity>,
    drafts: HashMap<String, AgentDraft>,
}

#[derive(Default)]
pub struct LiveTurns {
    turns: Mutex<HashMap<String, Live>>,
}

impl LiveTurns {
    /// Records a turn update. An idle one forgets the conversation; a running one also drops the
    /// activity of every AI that has finished its answer.
    pub fn turn(&self, t: &TurnState) {
        let mut turns = self.turns.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if t.state != "running" {
            turns.remove(&t.conversation);
            return;
        }
        let live = turns.entry(t.conversation.clone()).or_default();
        live.activities.retain(|agent, _| t.agents.contains(agent));
        live.drafts.retain(|agent, _| t.agents.contains(agent));
        live.turn = Some(t.clone());
    }

    /// Records what one AI is doing now.
    pub fn activity(&self, a: &AgentActivity) {
        let mut turns = self.turns.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        turns.entry(a.conversation.clone()).or_default().activities.insert(a.agent.clone(), a.clone());
    }

    /// Records how far one AI's answer has got; an empty text forgets it.
    pub fn draft(&self, d: &AgentDraft) {
        let mut turns = self.turns.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(live) = turns.get_mut(&d.conversation) else { return };
        if d.text.is_empty() {
            live.drafts.remove(&d.agent);
        } else {
            live.drafts.insert(d.agent.clone(), d.clone());
        }
    }

    /// Forgets the draft of an answer that has been recorded.
    pub fn answered(&self, conversation: &str, agent: &str) {
        let mut turns = self.turns.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(live) = turns.get_mut(conversation) {
            live.drafts.remove(agent);
        }
    }

    /// The running turn in `conversation`, if the window was told of one that hasn't ended.
    pub fn get(&self, conversation: &str) -> Option<LiveTurn> {
        let turns = self.turns.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let live = turns.get(conversation)?;
        let turn = live.turn.clone()?;
        let mut activities: Vec<AgentActivity> =
            live.activities.values().filter(|a| turn.agents.contains(&a.agent)).cloned().collect();
        activities.sort_by(|a, b| a.agent.cmp(&b.agent));
        let mut drafts: Vec<AgentDraft> = live.drafts.values().filter(|d| turn.agents.contains(&d.agent)).cloned().collect();
        drafts.sort_by(|a, b| a.agent.cmp(&b.agent));
        Some(LiveTurn { turn, activities, drafts })
    }

    /// A bounded snapshot for paired computers. Only activities belonging to an AI in a
    /// currently running turn are eligible; late telemetry never revives a finished answer.
    pub fn activities(&self, limit: usize) -> Vec<AgentActivity> {
        let turns = self.turns.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut activities: Vec<_> = turns.values().flat_map(|live| {
            live.activities.values().filter(|a| {
                live.turn.as_ref().is_some_and(|turn| turn.state == "running" && turn.agents.contains(&a.agent))
            }).cloned()
        }).collect();
        activities.sort_by(|a, b| b.updated_at.cmp(&a.updated_at)
            .then_with(|| a.conversation.cmp(&b.conversation)).then_with(|| a.agent.cmp(&b.agent)));
        activities.truncate(limit);
        activities
    }

    /// Forgets a conversation whose turn is known to be over.
    pub fn forget(&self, conversation: &str) {
        self.turns.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).remove(conversation);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn running(conversation: &str, agents: &[&str], round: u32) -> TurnState {
        TurnState {
            conversation: conversation.into(),
            state: "running".into(),
            agent: agents.first().map(|a| a.to_string()),
            agents: agents.iter().map(|a| a.to_string()).collect(),
            round,
            rounds: 2,
        }
    }

    fn doing(conversation: &str, agent: &str, label: &str) -> AgentActivity {
        AgentActivity {
            conversation: conversation.into(),
            agent: agent.into(),
            kind: "preparing".into(),
            label: label.into(),
            detail: String::new(),
            started_at: 1,
            updated_at: 2,
            progress: None,
        }
    }

    #[test]
    fn a_draft_is_kept_only_while_its_answer_is_being_written() {
        let live = LiveTurns::default();
        let draft = |agent: &str, text: &str| AgentDraft { conversation: "c".into(), agent: agent.into(), text: text.into() };
        let texts = || live.get("c").map(|turn| turn.drafts.into_iter().map(|d| d.text).collect::<Vec<_>>());
        live.draft(&draft("gpt", "before any turn"));
        assert_eq!(texts(), None);
        live.turn(&running("c", &["gpt", "claude"], 1));
        live.draft(&draft("gpt", "The loop"));
        live.draft(&draft("gpt", "The loop stops"));
        live.draft(&draft("claude", "I agree"));
        assert_eq!(texts().unwrap(), ["I agree", "The loop stops"]);
        // Recorded, taken back, and no longer working: each ends its draft.
        live.answered("c", "gpt");
        assert_eq!(texts().unwrap(), ["I agree"]);
        live.draft(&draft("claude", ""));
        assert!(texts().unwrap().is_empty());
        live.draft(&draft("claude", "Again"));
        live.turn(&running("c", &["gpt"], 1));
        assert!(texts().unwrap().is_empty());
        live.draft(&draft("gpt", "Last"));
        live.turn(&TurnState::idle("c"));
        assert_eq!(texts(), None);
    }

    #[test]
    fn a_window_that_missed_the_updates_still_learns_who_is_working() {
        let live = LiveTurns::default();
        assert_eq!(live.get("c"), None);
        live.turn(&running("c", &["gpt", "claude"], 1));
        live.activity(&doing("c", "gpt", "Starting ChatGPT"));
        live.activity(&doing("c", "claude", "Queuing Claude"));
        live.activity(&doing("c", "gpt", "Reading files"));
        let got = live.get("c").expect("the turn is running");
        assert_eq!(got.turn.agents, vec!["gpt", "claude"]);
        assert_eq!(got.turn.round, 1);
        let labels: Vec<(&str, &str)> = got.activities.iter().map(|a| (a.agent.as_str(), a.label.as_str())).collect();
        assert_eq!(labels, vec![("claude", "Queuing Claude"), ("gpt", "Reading files")]);
    }

    #[test]
    fn an_ai_that_finished_is_no_longer_shown_working() {
        let live = LiveTurns::default();
        live.turn(&running("c", &["gpt", "claude"], 1));
        live.activity(&doing("c", "gpt", "Starting ChatGPT"));
        live.activity(&doing("c", "claude", "Starting Claude"));
        live.turn(&running("c", &["claude"], 1));
        let got = live.get("c").unwrap();
        assert_eq!(got.turn.agents, vec!["claude"]);
        assert_eq!(got.activities.len(), 1);
        assert_eq!(got.activities[0].agent, "claude");
    }

    #[test]
    fn a_finished_turn_is_forgotten_and_other_conversations_are_untouched() {
        let live = LiveTurns::default();
        live.turn(&running("a", &["gpt"], 1));
        live.turn(&running("b", &["gemini"], 2));
        live.activity(&doing("a", "gpt", "Starting ChatGPT"));
        live.turn(&TurnState::idle("a"));
        assert_eq!(live.get("a"), None);
        assert_eq!(live.get("b").unwrap().turn.agents, vec!["gemini"]);
        live.forget("b");
        assert_eq!(live.get("b"), None);
    }

    #[test]
    fn an_activity_without_a_running_turn_shows_nothing() {
        let live = LiveTurns::default();
        // A late update from an AI that was just stopped must not bring the turn back.
        live.activity(&doing("c", "gpt", "Reading files"));
        assert_eq!(live.get("c"), None);
        // It is kept, though, in case the turn update is still on its way.
        live.turn(&running("c", &["gpt"], 1));
        assert_eq!(live.get("c").unwrap().activities.len(), 1);
    }

    #[test]
    fn paired_progress_snapshot_is_scoped_bounded_and_forgets_finished_answers() {
        let live = LiveTurns::default();
        live.turn(&running("a", &["gpt", "claude"], 1));
        live.turn(&running("b", &["gpt"], 1));
        live.activity(&doing("a", "gpt", "Deploying"));
        live.activity(&doing("a", "claude", "Reviewing"));
        live.activity(&doing("b", "gpt", "Testing"));
        assert_eq!(live.activities(2).len(), 2);
        assert_eq!(live.activities(8).len(), 3, "same AI in two chats keeps both conversation ids");
        live.turn(&running("a", &["claude"], 1));
        assert!(!live.activities(8).iter().any(|a| a.conversation == "a" && a.agent == "gpt"));
        live.turn(&TurnState::idle("a"));
        live.activity(&doing("a", "gpt", "Late completion"));
        let remaining = live.activities(8);
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].conversation, "b");
    }
}
