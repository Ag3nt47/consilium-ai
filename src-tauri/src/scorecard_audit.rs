//! An optional last tie-break for the automatic completion check. Only the selected ID leaves
//! here for the turn. No timing logs, prices, ratings or other projects' messages are needed.

use super::{project_key, AgentFacts, Line, Scope, CONSILIUM, MAX_LOG_BYTES};
use crate::{engine::Engine, store::Store};
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Mutex;

const SWITCH: &str = "measured_completion";
const WINDOW: u64 = 30 * 86_400_000;
const MIN_TASKS: u32 = 5;
const INCOMPLETE: &str = "The project history was incomplete or too large to compare. Council order broke the tie.";
const OVERLAP: &str = "The completion ranges overlapped. Council order broke the tie.";
const SPARSE: &str = "At least one tied AI had fewer than five tasks in this project. Council order broke the tie.";
const LEAD: &str = "This AI’s 90% completion range was above every other tied AI’s range in this project over the past 30 days.";

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Decision {
    pub agent: String,
    pub reason: &'static str,
    pub at: u64,
}

// Only the most recent explanation for each of at most 64 chats in this process. No prompt,
// score or task text. The conversation journal and the timing logs are left untouched.
struct Recent { store: PathBuf, conversation: String, decision: Decision }
static LAST: Mutex<VecDeque<Recent>> = Mutex::new(VecDeque::new());

impl Decision {
    /// The optional routing log can name the winning rule without saving the explanation.
    pub(crate) fn broke_tie(&self) -> bool {
        self.reason == LEAD
    }

    pub(crate) fn remember(self, store: &Store, conversation: &str) {
        let mut recent = LAST.lock().unwrap_or_else(|e| e.into_inner());
        recent.retain(|entry| entry.store != store.dir() || entry.conversation != conversation);
        recent.push_front(Recent { store: store.dir().into(), conversation: conversation.into(), decision: self });
        recent.truncate(64);
    }
}

pub(super) fn last(store: &Store, conversation: &str) -> Option<Decision> {
    LAST.lock().unwrap_or_else(|e| e.into_inner()).iter()
        .find(|entry| entry.store == store.dir() && entry.conversation == conversation)
        .map(|entry| entry.decision.clone())
}

/// Same Wilson interval as plausibleRange in scorecard-figures.mjs.
fn interval(row: &AgentFacts) -> Option<(f64, f64)> {
    if row.tasks_taken < MIN_TASKS || row.tasks_finished > row.tasks_taken { return None; }
    let n = f64::from(row.tasks_taken);
    let p = f64::from(row.tasks_finished) / n;
    let z = 1.645;
    let scale = 1.0 + z * z / n;
    let center = (p + z * z / (2.0 * n)) / scale;
    let half = z * (p * (1.0 - p) / n + z * z / (4.0 * n * n)).sqrt() / scale;
    Some(((center - half).max(0.0), (center + half).min(1.0)))
}

fn choose<'a>(
    fallback: &'a str, members: &'a [String], priority: impl Fn(&str) -> (bool, Option<u8>),
    ranked_local: bool, read: impl FnOnce() -> Result<Vec<AgentFacts>, &'static str>,
) -> (&'a str, &'static str) {
    let best = priority(fallback);
    if best.0 && ranked_local { return (fallback, "Your local model preferences take priority over the scorecard."); }
    let tied: Vec<_> = members.iter().map(String::as_str).filter(|id| priority(id) == best).collect();
    if tied.len() < 2 || best.1 == Some(0) {
        return (fallback, "The usual provider and allowance rules left no eligible tie to break.");
    }
    let rows = match read() { Ok(rows) => rows, Err(reason) => return (fallback, reason) };
    let mut ranges = Vec::new();
    for id in tied {
        let Some((low, high)) = rows.iter().find(|row| row.agent == id).and_then(interval) else { return (fallback, SPARSE) };
        ranges.push((id, low, high));
    }
    for &(id, low, _) in &ranges {
        if ranges.iter().all(|&(other, _, high)| other == id || low > high) { return (id, LEAD); }
    }
    (fallback, OVERLAP)
}

/// Use the scorecard's board counter and project matching, with a stricter read budget on
/// the automatic path. Reading part of a log could miss a reopened task, so decline the tie.
fn tasks(store: &Store, project: &str, default: Option<&str>, at: u64) -> Result<Vec<AgentFacts>, &'static str> {
    let from = at.saturating_sub(WINDOW);
    let mut left = 16 * 1024 * 1024;
    let mut count = 0;
    let mut board = Vec::new();
    for meta in store.list() {
        if meta.updated < from || meta.workspace.as_deref().or(default).map(project_key).as_deref() != Some(project) { continue; }
        count += 1;
        if count > 32 || left == 0 { return Err(INCOMPLETE); }
        let (log, shortened) = store.raw_log_tail(&meta.id, MAX_LOG_BYTES.min(left)).ok_or(INCOMPLETE)?;
        if shortened || log.len() as u64 > left { return Err(INCOMPLETE); }
        left -= log.len() as u64;
        for line in log.lines() {
            let event: Line = serde_json::from_str(line).map_err(|_| INCOMPLETE)?;
            if event.ts < from || event.ts > at || event.sender != CONSILIUM || event.kind != "system"
                || event.via.is_some() || event.source_event.is_some() { continue; }
            if let Some((who, changes)) = crate::tasks::noted_changes(&event.text) {
                board.push((event.ts, who.to_owned(), changes));
            }
        }
    }
    let mut names = HashMap::new();
    for agent in crate::agents::all() {
        let name = crate::tasks::noted_name(agent.id);
        if names.insert(name, agent.id.to_owned()).is_some() { return Err(INCOMPLETE); }
    }
    board.sort_by_key(|(ts, ..)| *ts);
    let mut scope = Scope::default();
    for (_, who, changes) in board {
        for change in changes { scope.board(names.get(&who).map(String::as_str), &change, &names); }
    }
    // The automatic rule uses all tasks. Never read board titles or the window's kind filter.
    Ok(scope.rows(&super::TaskKinds::new()))
}

pub(crate) fn select(engine: &Engine, conversation: &str, members: &[String], usage: &crate::usage::Snapshot, fallback: &str) -> Option<Decision> {
    if !crate::features::is_on(&engine.data, SWITCH) { return None; }
    let settings = engine.config.get();
    let at = crate::store::now_ms();
    let priority = |id: &str| (crate::agents::is_local_id(id), usage.agents.get(id).map(|u| u.remaining_percent));
    let workspace = || engine.store.saved_workspace(conversation).ok()
        .and_then(|saved| saved.or_else(|| settings.default_workspace.clone()))
        .map(|folder| project_key(&folder)).filter(|key| !key.is_empty());
    let mut project = None;
    let (agent, reason) = choose(fallback, members, priority, !settings.local_ai_priority().is_empty(), || {
        project = workspace();
        let folder = project.as_deref().ok_or("This chat has no project to compare. Council order broke the tie.")?;
        tasks(&engine.store, folder, settings.default_workspace.as_deref(), at)
    });
    // A scan might have taken time. Never add back a member who has since been switched off,
    // become unavailable or left the council, or use a choice from the old project.
    if agent != fallback && (!crate::features::is_on(&engine.data, SWITCH) || workspace() != project
        || engine.config.get() != settings || !engine.automatic_members(conversation, members).iter().any(|id| id == agent)) {
        return None;
    }
    Some(Decision { agent: agent.into(), reason, at })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(agent: &str, done: u32, taken: u32) -> AgentFacts {
        AgentFacts { agent: agent.into(), tasks_finished: done, tasks_taken: taken, ..AgentFacts::default() }
    }

    #[test]
    fn only_a_clear_lead_over_every_tied_eligible_ai_changes_the_order() {
        let members = ["first".into(), "second".into(), "third".into()];
        let tied = |_: &str| (false, None);
        let pick = |third: AgentFacts| choose("first", &members, tied, false, || Ok(vec![
            row("first", 0, 5), row("second", 5, 5), third, row("off", 40, 40),
        ]));
        assert_eq!(pick(row("third", 0, 5)), ("second", LEAD));
        assert_eq!(pick(row("third", 0, 4)), ("first", SPARSE));
        assert_eq!(pick(row("third", 4, 5)), ("first", OVERLAP));
        assert_eq!(pick(row("third", 5, 5)), ("first", OVERLAP));
        assert_eq!(pick(row("third", 6, 5)), ("first", SPARSE));
        assert_eq!(choose("first", &members, tied, false, || Err(INCOMPLETE)), ("first", INCOMPLETE));
    }

    #[test]
    fn plan_allowance_provider_priority_and_local_preferences_come_first() {
        let members = ["first".into(), "second".into()];
        let never = || panic!("the board must not be read");
        assert_eq!(choose("first", &members, |id| (false, Some(if id == "first" { 95 } else { 90 })), false, never).0, "first");
        assert_eq!(choose("first", &members, |id| (id == "second", None), false, never).0, "first");
        assert_eq!(choose("first", &members, |_| (true, None), true, never).0, "first");
        assert_eq!(choose("first", &members, |_| (false, Some(0)), false, never).0, "first");
        assert_eq!(choose("first", &members, |id| (false, (id == "second").then_some(0)), false, never).0, "first");
    }

    #[tokio::test]
    async fn opt_in_reads_only_this_project_and_keeps_the_explanation_out_of_chat() {
        let bench = crate::test_support::played(r#"{"members":["claude","gpt"]}"#, |_, _| "PASS".into());
        let engine = &bench.engine;
        let store = &engine.store;
        let here = store.create("Project").unwrap().id;
        let other = store.create("Other").unwrap().id;
        let folder = crate::test_support::temp("auditor");
        store.set_workspace(&here, Some(&folder.0.to_string_lossy())).unwrap();
        let members = ["claude".into(), "gpt".into()];
        let usage = crate::usage::Snapshot::default();
        let select_here = || select(engine, &here, &members, &usage, "claude");
        let note = |id: &str, text: &str| {
            store.append(id, CONSILIUM, "system", vec![], &format!("Tasks: {text}. Progress: 5 of 10 done (50%).")).unwrap();
        };
        note(&here, "Claude took #1 One; took #2 Two; took #3 Three; took #4 Four; took #5 Five");
        note(&here, "ChatGPT finished #6 Six; finished #7 Seven; finished #8 Eight; finished #9 Nine; finished #10 Ten");
        note(&other, "Claude finished #1 One; finished #2 Two; finished #3 Three; finished #4 Four; finished #5 Five");
        store.append(&here, "gpt", "message", vec![], "Tasks: Claude finished #1 One. Progress: 1 of 10 done (10%).").unwrap();
        assert!(select_here().is_none());
        crate::features::set(&engine.data, SWITCH, true).unwrap();
        let events = store.load(&here).unwrap();
        let decision = select_here().unwrap();
        assert_eq!(decision.agent, "gpt");
        assert_eq!(decision.reason, LEAD);
        assert!(decision.broke_tie());
        decision.remember(store, &here);
        assert!(last(store, &other).is_none());
        assert_eq!(last(store, &here).unwrap().agent, "gpt");
        assert_eq!(store.load(&here).unwrap(), events);
        assert_eq!(select(engine, &other, &members, &usage, "claude").unwrap().agent, "claude");
        crate::switched::set(store.dir(), &here, "gpt", false).unwrap();
        assert!(select_here().is_none(), "a stale eligibility list must not restore an AI");
        crate::switched::set(store.dir(), &here, "gpt", true).unwrap();
        note(&here, "The human reopened #6 Six; reopened #7 Seven; reopened #8 Eight; reopened #9 Nine");
        let usual = select_here().unwrap();
        assert_eq!(usual.reason, OVERLAP);
        assert!(!usual.broke_tie());
        crate::features::set(&engine.data, SWITCH, false).unwrap();
        assert!(select_here().is_none());
    }
}
