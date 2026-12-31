//! What the person thought of an answer, kept on this computer.
//!
//! A rating is a yes or a no, at most one reason from a fixed list, the AI, and the kind of request
//! it answered. Not one word of the question or the answer is kept, so the file can be shown to
//! anyone. No AI is told about it, and it is never sent to a linked computer. It counts in two
//! places the person switches on themselves: who gets a message (`ballot`), and an AI's own record
//! (`self_profile`), where it appears as a count.

use crate::engine::Engine;
use crate::own_files::LineLog;
use crate::request_kind::{self, Kind};
use crate::store::{now_ms, Event};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

/// The switch in `features::FLAGS`.
pub const SWITCH: &str = "private_ratings";
static LOG: LineLog = LineLog::new("ratings.jsonl", 2 * 1024 * 1024);
/// Reasons for a no.
pub const REASONS: [&str; 5] = ["wrong", "incomplete", "unclear", "too_long", "ignored_request"];
const SHOWN: usize = 12;
const PREVIEW: usize = 140;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Line {
    /// An answer in a conversation. `good` is None when the person took the rating back.
    Answer { ts: u64, event: String, agent: String, request: Kind, good: Option<bool>, #[serde(default)] reason: Option<String> },
    /// Two answers of the evaluation suite, judged without knowing whose they were. `better` is
    /// None when neither was.
    Pair { ts: u64, pair: String, agents: [String; 2], request: Kind, better: Option<String> },
}

fn lines(data: &Path) -> Vec<Line> {
    // Newest last, and the newest word on an answer is the one that counts.
    let mut all: BTreeMap<String, Line> = BTreeMap::new();
    for line in LOG.all::<Line>(data) {
        let key = match &line {
            Line::Answer { event, .. } => event.clone(),
            Line::Pair { pair, .. } => pair.clone(),
        };
        all.insert(key, line);
    }
    all.into_values().collect()
}

/// How often an AI's work was found good, and out of how many.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Tally {
    pub good: u32,
    pub of: u32,
}

/// The tallies for one kind of request, or for all of them with `Kind::General`.
pub(crate) fn tallies(data: &Path, kind: Kind) -> BTreeMap<String, Tally> {
    let mut all: BTreeMap<String, Tally> = BTreeMap::new();
    let mut add = |agent: String, good: bool| {
        let tally = all.entry(agent).or_default();
        tally.of += 1;
        tally.good += u32::from(good);
    };
    for line in lines(data) {
        match line {
            Line::Answer { agent, request, good: Some(good), .. } if kind == Kind::General || request == kind => add(agent, good),
            Line::Pair { agents, request, better: Some(better), .. } if kind == Kind::General || request == kind => {
                for agent in agents {
                    let good = agent == better;
                    add(agent, good);
                }
            }
            _ => {}
        }
    }
    all
}

pub(crate) fn pairs_judged(data: &Path) -> HashSet<String> {
    lines(data).into_iter().filter_map(|line| match line {
        Line::Pair { pair, .. } => Some(pair),
        Line::Answer { .. } => None,
    }).collect()
}

fn on(engine: &Engine) -> Result<(), String> {
    if crate::features::is_on(&engine.data, SWITCH) { Ok(()) } else { Err("Private ratings are switched off.".into()) }
}

fn is_answer(event: &Event) -> bool {
    event.kind == "message" && event.sender != "human" && event.sender != crate::council::CONSILIUM
}

/// The kind of the request that the answer at `at` was given to.
fn asked(events: &[Event], at: usize) -> Kind {
    events[..at].iter().rev().find(|event| event.sender == "human" && event.kind == "message")
        .map_or(Kind::General, |event| request_kind::read(&event.text).0)
}

fn rate(engine: &Engine, conversation: &str, event: &str, good: Option<bool>, reason: Option<String>) -> Result<(), String> {
    on(engine)?;
    if reason.as_deref().is_some_and(|reason| good != Some(false) || !REASONS.contains(&reason)) {
        return Err("That is not one of the reasons.".into());
    }
    let events = engine.store.load(conversation)?;
    let at = events.iter().position(|had| had.id == event && is_answer(had)).ok_or("That answer is not in this conversation any more.")?;
    LOG.add(&engine.data, &Line::Answer { ts: now_ms(), event: event.into(), agent: events[at].sender.clone(), request: asked(&events, at), good, reason })?;
    engine.ui.signal("ratings/changed", &serde_json::Value::Null);
    Ok(())
}

/// Who wrote the two answers of a pair, told once the choice is saved.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Unveiled {
    pub first: String,
    pub second: String,
}

fn judge(engine: &Engine, key: &str, choice: &str) -> Result<Unveiled, String> {
    on(engine)?;
    let (first, second) = crate::evals::pair(&engine.data, key).ok_or("Those answers are gone. Take the next pair.")?;
    if pairs_judged(&engine.data).contains(key) {
        return Err("You have judged this pair already.".into());
    }
    let better = match choice {
        "first" => Some(first.agent.clone()),
        "second" => Some(second.agent.clone()),
        "same" => None,
        _ => return Err("Choose the first, the second or neither.".into()),
    };
    let request = [Kind::Code, Kind::Data, Kind::Reason, Kind::Writing].into_iter().find(|kind| kind.skills()[0] == first.skill)
        .unwrap_or(if first.skill == crate::eval_tasks::Skill::Write { Kind::Writing } else { Kind::General });
    LOG.add(&engine.data, &Line::Pair { ts: now_ms(), pair: key.into(), agents: [first.agent.clone(), second.agent.clone()], request, better })?;
    engine.ui.signal("ratings/changed", &serde_json::Value::Null);
    Ok(Unveiled { first: first.agent, second: second.agent })
}

/// An answer in the open conversation, for the list to rate.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Shown {
    pub event: String,
    pub ts: u64,
    pub agent: String,
    /// The start of the answer, read from the conversation for the window. It is not kept.
    pub preview: String,
    pub good: Option<bool>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct View {
    pub answers: Vec<Shown>,
    pub tallies: BTreeMap<String, BTreeMap<String, Tally>>,
}

fn view(engine: &Engine, conversation: Option<&str>) -> View {
    let rated: BTreeMap<String, (Option<bool>, Option<String>)> = lines(&engine.data).into_iter().filter_map(|line| match line {
        Line::Answer { event, good, reason, .. } => Some((event, (good, reason))),
        Line::Pair { .. } => None,
    }).collect();
    let events = conversation.and_then(|id| engine.store.load(id).ok()).unwrap_or_default();
    let answers = events.iter().rev().filter(|event| is_answer(event)).take(SHOWN).map(|event| {
        let (good, reason) = rated.get(&event.id).cloned().unwrap_or_default();
        let line = event.text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default();
        Shown { event: event.id.clone(), ts: event.ts, agent: event.sender.clone(), preview: line.chars().take(PREVIEW).collect(), good, reason }
    }).collect();
    let tallies = [Kind::Code, Kind::Data, Kind::Reason, Kind::Writing, Kind::General].into_iter()
        .map(|kind| (kind.name().to_string(), tallies(&engine.data, kind))).filter(|(_, all)| !all.is_empty()).collect();
    View { answers, tallies }
}

#[tauri::command]
pub async fn ratings_view(state: tauri::State<'_, crate::AppState>, conversation: Option<String>) -> Result<View, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || Ok(view(&engine, conversation.as_deref()))).await
}

/// Rates one answer; without `good` the rating is taken back.
#[tauri::command]
pub async fn ratings_rate(state: tauri::State<'_, crate::AppState>, conversation: String, event: String, good: Option<bool>, reason: Option<String>) -> Result<(), String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || rate(&engine, &conversation, &event, good, reason)).await
}

#[tauri::command]
pub async fn ratings_judge(state: tauri::State<'_, crate::AppState>, key: String, choice: String) -> Result<Unveiled, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || judge(&engine, &key, &choice)).await
}

#[tauri::command]
pub async fn ratings_clear(state: tauri::State<'_, crate::AppState>) -> Result<(), String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        LOG.clear(&engine.data)?;
        engine.ui.signal("ratings/changed", &serde_json::Value::Null);
        Ok(())
    }).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::evals::tests::outcome;
    use crate::eval_tasks::{Skill, Verdict};
    use crate::test_support::temp_engine;

    #[test]
    fn a_rating_keeps_no_words_and_the_newest_one_counts() {
        let bench = temp_engine("");
        let engine = &bench.engine;
        let conv = engine.store.create("Rate").unwrap().id;
        engine.store.append(&conv, "human", "message", vec![], "Fix the crash in my secret plan function").unwrap();
        let answer = engine.store.append(&conv, "claude", "message", vec![], "The zebra is fixed.").unwrap();
        let human = engine.store.append(&conv, "human", "message", vec![], "Thanks").unwrap();
        assert!(rate(engine, &conv, &answer.id, Some(true), None).is_err(), "nothing is kept while it is off");
        crate::features::set(&engine.data, SWITCH, true).unwrap();
        assert!(rate(engine, &conv, &human.id, Some(true), None).is_err(), "only an answer is rated");
        assert!(rate(engine, &conv, &answer.id, Some(false), Some("it told my secret".into())).is_err(), "a reason in own words is refused");
        rate(engine, &conv, &answer.id, Some(true), None).unwrap();
        rate(engine, &conv, &answer.id, Some(false), Some("wrong".into())).unwrap();
        assert_eq!(tallies(&engine.data, Kind::Code)["claude"], Tally { good: 0, of: 1 });
        assert!(tallies(&engine.data, Kind::Writing).is_empty());
        let shown = view(engine, Some(&conv)).answers;
        assert_eq!((shown.len(), shown[0].good, shown[0].reason.as_deref()), (1, Some(false), Some("wrong")));
        let file = std::fs::read_to_string(engine.data.join("ratings.jsonl")).unwrap();
        assert!(!file.contains("zebra") && !file.contains("secret") && !file.contains(&conv), "{file}");
        rate(engine, &conv, &answer.id, None, None).unwrap();
        assert!(tallies(&engine.data, Kind::Code).is_empty(), "a rating can be taken back");
    }

    #[test]
    fn a_blind_pair_is_judged_once_and_names_its_writers_only_then() {
        let bench = temp_engine("");
        let engine = &bench.engine;
        crate::features::set(&engine.data, SWITCH, true).unwrap();
        for agent in ["claude", "gpt"] {
            crate::evals::keep(&engine.data, &crate::evals::Outcome { reply: format!("From {agent}'s hand"), ..outcome(agent, Skill::Write, 0, Verdict::ForPerson) });
        }
        let blind = crate::evals::tests::pair(&engine.data).unwrap();
        assert!(!serde_json::to_string(&blind.key).unwrap().contains("claude"));
        let names = judge(engine, &blind.key, "first").unwrap();
        assert!(blind.first.contains(&names.first) && blind.second.contains(&names.second));
        let all = tallies(&engine.data, Kind::Writing);
        assert_eq!((all[&names.first], all[&names.second]), (Tally { good: 1, of: 1 }, Tally { good: 0, of: 1 }));
        assert!(judge(engine, &blind.key, "second").is_err());
        assert!(crate::evals::tests::pair(&engine.data).is_none());
    }
}
