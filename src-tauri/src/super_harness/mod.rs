//! In-process SwitchBlade. The router, solvers and isolated code interpreters
//! are vendored from Ag3nt47/Local-A.I.-Super-Harness (see THIRD_PARTY_NOTICES.md).
//! Consilium supplies context, tools, permissions, verification and model transport.
mod harness;

use crate::store::Event;
use serde::{Deserialize, Serialize};

/// Version of the reviewed router and solvers pinned in THIRD_PARTY_NOTICES.md.
pub(crate) const fn version() -> &'static str {
    "0.3.0"
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub route: String,
    pub routing_us: u64,
    pub added_chars: usize,
    pub direct: bool,
    pub location: Option<(u32, u32)>,
}

pub struct Assistance {
    pub log: Run,
    pub answer: Option<String>,
    pub hint: String,
}

// Restrict to a fresh human request. A receipt, automated continuation or another
// harness's instructions must never trigger an answer to an older question.
pub fn prepare(
    event: &Event,
    agent: &str,
    enabled: bool,
    harness_turn: bool,
) -> Option<Assistance> {
    if !crate::completion_audit::is_human_request(event)
        || !event.attachments.is_empty()
        || (!event.to.is_empty() && !event.to.iter().any(|id| id == agent))
    {
        return None;
    }
    let text = event.text.trim();
    let task = text
        .strip_prefix('@')
        .and_then(|s| s.strip_prefix(agent))
        .and_then(|s| s.strip_prefix(char::is_whitespace))
        .map(str::trim_start)
        .unwrap_or(text);
    let explicit = task.strip_prefix("/switchblade ");
    if explicit.is_none() && (!enabled || harness_turn) {
        return None;
    }
    let start = std::time::Instant::now();
    let plan = harness::plan(explicit.unwrap_or(task));
    let hint = if plan.hint.is_empty() {
        String::new()
    } else {
        format!("\n\n[SwitchBlade] {}\n", plan.hint)
    };
    Some(Assistance {
        log: Run {
            route: plan.route.into(),
            routing_us: start.elapsed().as_micros() as u64,
            added_chars: hint.chars().count(),
            direct: plan.answer.is_some(),
            location: plan.location,
        },
        answer: plan.answer,
        hint,
    })
}
