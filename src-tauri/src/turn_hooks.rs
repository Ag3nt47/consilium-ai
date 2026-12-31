//! What happens after an AI's reply was stored, in one table.
//!
//! The council calls `run` once for each reply it posted, after the reply's own lines (REMEMBER,
//! TASK, RULEBOOK and the rest) were carried out. It does not for a reply that finished after the
//! person pressed Stop, a cloud review, an answer of a red team specialist, or a reply that came
//! from a linked computer.
//!
//! To add one: a line in `HOOKS` under your lane's anchor. A hook runs in the middle of the turn,
//! so it reads what it is given, writes a small file at most and returns. Anything slow goes into
//! `After::later`, which runs beside the turn. A hook must not act on what a reply asks for: a
//! reply is what an AI wrote, not what the person allowed. Ask first, with `feature_approval`.

use crate::agents::Agent;
use crate::store::{Event, Store};
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

/// A reply that was posted, and where.
#[allow(dead_code, reason = "what a hook may need; each uses its part")]
pub struct Answered<'a> {
    /// Consilium's data folder.
    pub data: &'a Path,
    pub store: &'a Arc<Store>,
    pub settings: &'a crate::config::Council,
    pub conversation: &'a str,
    pub workspace: Option<&'a str>,
    pub agent: &'static Agent,
    /// Whether it is a model on this computer.
    pub local: bool,
    /// What the AI wrote. `event.text` is what was stored: secrets are masked there and not here,
    /// so whatever is kept or shown is taken from the event.
    pub reply: &'a str,
    pub event: &'a Event,
    /// Cancelled when the person presses Stop. Slow work watches it.
    pub stop: &'a CancellationToken,
}

/// Work beside the turn. It gives the notes to post when it is done.
pub type Later = Pin<Box<dyn Future<Output = Vec<String>> + Send>>;

/// What a hook gives back. `After::default()` is nothing.
#[derive(Default)]
pub struct After {
    /// Posted at once as Consilium. Every note is read by all AIs from then on, so keep it short.
    pub notes: Vec<String>,
    pub later: Vec<Later>,
}

pub struct Hook {
    /// The feature that switches it on, or None for one that has another switch of its own.
    pub switch: Option<&'static str>,
    pub run: fn(&Answered) -> After,
}

pub const HOOKS: &[Hook] = &[
    Hook { switch: Some(crate::turn_facts::SWITCH), run: crate::turn_facts::after_answer },
    // lane: safety-exec
    Hook { switch: Some(crate::command_guard::SWITCH), run: crate::command_guard::after_answer },
    Hook { switch: Some(crate::oscillation::SWITCH), run: crate::oscillation::after_answer },
    // lane: deconstruct-agents
    Hook { switch: Some(crate::skill_vault::SWITCH), run: crate::skill_vault::after_answer },
    Hook { switch: Some(crate::agent_shed::SWITCH), run: crate::agent_shed::after_answer },
    // lane: routing-eval
    Hook { switch: Some(crate::preflight::SWITCH), run: crate::preflight::after_answer },
    Hook { switch: Some(crate::mentor::SWITCH), run: crate::mentor::after_answer },
    // lane: retrieval-proofs
    // lane: mesh-storage
    // lane: bridges-vault
    Hook { switch: Some(crate::api_clients::CALLS), run: crate::api_clients::after_answer },
    Hook { switch: Some(crate::vault::release::SWITCH), run: crate::vault::release::after_answer },
    // lane: ui-browser-spatial
    Hook { switch: Some(crate::web_agent::SWITCH), run: crate::web_agent::after_answer },
    Hook { switch: Some(crate::web_agent::pane::SWITCH), run: crate::web_agent::pane::after_answer },
    // lane: security-compliance
    Hook { switch: Some(crate::repair_loop::SWITCH), run: crate::repair_loop::after_answer },
    // lane: self-improvement
    Hook { switch: Some(crate::repair_feedback::SWITCH), run: crate::repair_feedback::after_answer },
    #[cfg(test)]
    crate::test_support::HOOK,
];

/// Whether any hook is switched on, asked before anything is gathered for them.
pub fn any(data: &Path) -> bool {
    HOOKS.iter().any(|hook| crate::features::allows(data, hook.switch))
}

/// Every hook that is switched on, in the order of the table. One that fails is left out: the
/// answer is posted already, and the turn has to go on.
pub fn run(answer: &Answered) -> After {
    let mut all = After::default();
    for hook in HOOKS.iter().filter(|hook| crate::features::allows(answer.data, hook.switch)) {
        let what = format!("what {} does after an answer", hook.switch.unwrap_or("a feature"));
        let Some(After { notes, later }) = crate::features::guarded(&what, || (hook.run)(answer)) else { continue };
        all.notes.extend(notes.into_iter().filter(|note| !note.trim().is_empty()));
        all.later.extend(later);
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{played, SAMPLE};

    #[test]
    fn every_hook_names_a_switch_that_exists() {
        for hook in HOOKS {
            assert!(hook.switch.is_none_or(|id| crate::features::FLAGS.iter().any(|flag| flag.id == id)), "{:?}", hook.switch);
        }
    }

    /// Through a real turn: a reply is posted, then what the hook says at once, then what it found
    /// out later. With the switch off, the same reply is only a reply.
    #[tokio::test]
    async fn a_hook_runs_after_the_stored_reply_and_only_when_switched_on() {
        let bench = played(r#"{"members":["claude"]}"#, |_, _| "SAMPLE: hello".into());
        let conv = bench.engine.store.create("Hooks").unwrap().id;
        bench.engine.send(&conv, "Say hello", vec!["claude".into()], 1).unwrap();
        bench.until(|events| events.iter().any(|event| event.sender == "claude")).await;
        bench.idle(&conv).await;
        assert!(!bench.texts(&conv).iter().any(|text| text.contains("sample hook")));

        crate::features::set(&bench.engine.data, SAMPLE, true).unwrap();
        crate::features::set(&bench.engine.data, "turn_facts", true).unwrap();
        bench.engine.send(&conv, "Again", vec!["claude".into()], 1).unwrap();
        bench.until(|events| events.iter().any(|event| event.text == "The sample hook finished.")).await;
        bench.idle(&conv).await;
        let texts = bench.texts(&conv);
        let place = |text: &str| texts.iter().rposition(|had| had == text).unwrap_or_else(|| panic!("{text} is not in {texts:?}"));
        assert!(place("SAMPLE: hello") < place("The sample hook read claude."));
        assert!(place("The sample hook read claude.") < place("The sample hook finished."));

        let facts = crate::turn_facts::since(&bench.engine.data, 0);
        assert_eq!((facts.len(), facts[0].kind.as_str()), (1, "answer"));
        assert_eq!((facts[0].fields["agent"].as_str(), facts[0].fields["chars"].as_u64()), (Some("claude"), Some(13)));
        assert!(!serde_json::to_string(&facts).unwrap().contains("hello"));
    }

    /// A feature with a mistake in it costs its own note and nothing else: the turn ends, the other
    /// hooks run, and the next message is answered.
    #[tokio::test]
    async fn a_hook_that_fails_does_not_hold_up_the_turn() {
        let bench = played(r#"{"members":["claude"]}"#, |_, _| "SAMPLE: break".into());
        crate::features::set(&bench.engine.data, SAMPLE, true).unwrap();
        crate::features::set(&bench.engine.data, "turn_facts", true).unwrap();
        let conv = bench.engine.store.create("Broken hook").unwrap().id;
        for answers in 1..=2 {
            bench.engine.send(&conv, "Go on", vec!["claude".into()], 1).unwrap();
            bench.until(|events| events.iter().filter(|event| event.sender == "claude" && event.kind == "message").count() == answers).await;
            bench.idle(&conv).await;
        }
        assert!(!bench.texts(&conv).iter().any(|text| text.contains("sample hook")));
        assert_eq!(crate::turn_facts::since(&bench.engine.data, 0).len(), 2, "the other hooks still ran");
    }

    /// The first AI cannot answer, so the second takes its turn, and that is one fact.
    #[tokio::test]
    async fn a_stand_in_is_a_fact_too() {
        let bench = played(r#"{"members":["claude","gpt"]}"#, |who, _| {
            if who == "claude" { crate::test_support::LIMIT.into() } else { "Here.".into() }
        });
        crate::features::set(&bench.engine.data, "turn_facts", true).unwrap();
        let conv = bench.engine.store.create("Stand-in").unwrap().id;
        bench.engine.send(&conv, "Hello", vec!["claude".into()], 1).unwrap();
        bench.until(|events| events.iter().any(|event| event.sender == "gpt" && event.kind == "message")).await;
        bench.idle(&conv).await;
        let facts = crate::turn_facts::since(&bench.engine.data, 0);
        let stand_in = facts.iter().find(|fact| fact.kind == "stand_in").expect("the stand-in was recorded");
        assert_eq!(stand_in.fields, serde_json::json!({ "conversation": conv, "failed": "claude", "agent": "gpt" }));
    }
}
