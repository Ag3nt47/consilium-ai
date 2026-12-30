//! In-process SwitchBlade. The router and its tools come from
//! Ag3nt47/Local-A.I.-Super-Harness, pinned to a commit in Cargo.toml (see THIRD_PARTY_NOTICES.md).
//! Consilium supplies context, tools, permissions, verification and model transport.
pub mod updates;

use lash::harness;

use crate::store::Event;
use serde::{Deserialize, Serialize};

/// Version of the engine pinned in Cargo.toml, which is built in. A test keeps the two in step.
/// A newer release that this computer installed shows in `updates::status`.
pub(crate) const fn version() -> &'static str {
    "0.6.1"
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub route: String,
    pub routing_us: u64,
    pub added_chars: usize,
    pub direct: bool,
    pub location: Option<(u32, u32)>,
}

/// What an engine makes of a question.
#[derive(Clone, Debug, PartialEq)]
struct Answer {
    route: String,
    answer: Option<String>,
    hint: String,
    location: Option<(u32, u32)>,
}

fn built_in(task: &str) -> Answer {
    let harness::Plan { route, answer, hint, location } = harness::plan(task);
    Answer { route: route.into(), answer, hint, location }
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
    let plan = updates::plan(explicit.unwrap_or(task));
    let hint = if plan.hint.is_empty() {
        String::new()
    } else {
        format!("\n\n[SwitchBlade] {}\n", plan.hint)
    };
    Some(Assistance {
        log: Run {
            route: plan.route,
            routing_us: start.elapsed().as_micros() as u64,
            added_chars: hint.chars().count(),
            direct: plan.answer.is_some(),
            location: plan.location,
        },
        answer: plan.answer,
        hint,
    })
}

/// `prepare` off the async executor: a tool may run a short program in its sandbox.
pub async fn prepare_off_thread(
    event: Option<Event>,
    agent: String,
    enabled: bool,
    harness_turn: bool,
) -> Option<Assistance> {
    let event = event?;
    tokio::task::spawn_blocking(move || prepare(&event, &agent, enabled, harness_turn))
        .await
        .ok()
        .flatten()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_shown_version_is_the_pinned_engine() {
        let lock = include_str!("../../Cargo.lock");
        let entry = lock.split("[[package]]").find(|p| p.contains("name = \"lash\"")).unwrap();
        assert!(entry.contains(&format!("version = \"{}\"", super::version())), "{entry}");
    }

    #[test]
    fn programs_run_in_the_sandbox_without_files_or_network() {
        let run = |code: &str| {
            let task = format!("What does this Python code print? Output only.\n```python\n{code}\n```");
            super::harness::plan(&task).answer
        };
        let code = "def collatz(n):\n    steps = 0\n    while n != 1:\n        n = n // 2 if n % 2 == 0 else 3 * n + 1\n        steps += 1\n    return steps\nprint(collatz(27))";
        assert_eq!(run(code).as_deref(), Some("111"));
        assert_eq!(run("print(open('/etc/hosts').read())"), None);
        assert_eq!(run("while True:\n    pass"), None);
    }
}
