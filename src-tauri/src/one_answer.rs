//! Asks one AI one question in a conversation and waits for its answer.
//!
//! For work that Consilium leads itself, step by step: two readers of a change, a repair loop. The
//! question stands in the conversation as Consilium's own message, so the person can read along and
//! press Stop. What comes back is text. Nothing it says is carried out here.

use crate::engine::Engine;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

/// How long a round may take to begin.
const BEGINS: Duration = Duration::from_secs(12);
const LOOK: Duration = Duration::from_millis(400);

#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    /// Who really answered: another AI stands in when the one that was asked has no allowance left.
    pub who: String,
    pub text: String,
}

/// The AIs that can answer in `conversation` now, cloud first, then the models here, best first.
pub fn ready(engine: &Engine, conversation: &str) -> Vec<String> {
    let config = engine.config.get();
    let priority = config.local_ai_priority();
    let mut ready = engine.automatic_members(conversation, &config.members);
    // Whom the chat's preset or a spending limit keeps out would only post that it sits out.
    ready.retain(|id| crate::agents::by_id(id).is_some_and(|agent| crate::limits::may_answer(&engine.data, &engine.store, conversation, agent)));
    ready.sort_by_key(|id| crate::agents::is_local_id(id).then(|| crate::task_balance::local_rank(&priority, id)));
    ready
}

/// A new conversation for such work. Nothing in it runs by itself.
pub fn conversation(engine: &Engine, title: &str, workspace: Option<&str>) -> Result<String, String> {
    let id = engine.store.create(title)?.id;
    if let Some(folder) = workspace {
        engine.store.set_workspace(&id, Some(folder))?;
    }
    crate::auto_run::set(engine.store.dir(), &id, false)?;
    Ok(id)
}

pub async fn ask(engine: &Arc<Engine>, conversation: &str, agent: &str, text: &str, limit: Duration, stop: &CancellationToken) -> Result<Answer, String> {
    let since = Instant::now();
    let asked = engine.hand_back(conversation, text, vec![agent.to_string()])?;
    loop {
        tokio::select! {
            _ = stop.cancelled() => { engine.stop(conversation); return Err("You stopped it.".into()); }
            _ = tokio::time::sleep(LOOK) => {}
        }
        if engine.held(conversation) {
            return Err("You pressed Stop.".into());
        }
        if engine.busy(conversation) {
            if since.elapsed() > limit {
                engine.stop(conversation);
                return Err(format!("No answer came within {} minutes.", limit.as_secs().div_ceil(60)));
            }
            continue;
        }
        let events = engine.store.load(conversation)?;
        let ours = |event: &&crate::store::Event| event.seq > asked.seq && event.sender != "human" && event.sender != crate::council::CONSILIUM;
        if let Some(answer) = events.iter().rev().filter(ours).find(|event| event.kind == "message") {
            return Ok(Answer { who: answer.sender.clone(), text: answer.text.clone() });
        }
        if let Some(error) = events.iter().rev().filter(ours).find(|event| event.kind == "error") {
            return Err(format!("{} could not answer: {}", error.sender, error.text.lines().next().unwrap_or_default().chars().take(200).collect::<String>()));
        }
        if since.elapsed() > BEGINS {
            return Err("The AI did not begin to answer.".into());
        }
    }
}
