//! What each AI really did here in the last weeks, counted from the conversations on this
//! computer: answers, tokens and how many of them came from the provider's cache, speed, errors,
//! commands that failed or were run again without a change, checks that failed, and what the person
//! rated. With it, two or three plain findings.
//!
//! An AI is told its own figures, never another's, as a short text in LIVE STATUS, so that it can
//! work on them: not run the same command twice, say, or say "done" before the check passes. It is
//! told nothing before there is enough to go by. The figures are worked out beside the turn and
//! kept in a file; a turn only reads that.

use crate::agents;
use crate::engine::Engine;
use crate::own_files::JsonFile;
use crate::store::{now_ms, Event};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// The switch in `features::FLAGS`.
pub const SWITCH: &str = "self_profile";
const DAYS: u64 = 30;
/// Conversations that are read, the newest first.
const MOST_CHATS: usize = 150;
/// An AI hears nothing about itself before it has given this many answers.
const LEAST: u32 = 10;

/// One AI's record.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Record {
    pub answers: u32,
    /// Turns that ended in an error.
    pub errors: u32,
    /// Answers whose tokens the provider reported.
    pub counted: u32,
    pub read: u64,
    pub written: u64,
    pub cached: u64,
    /// Tokens a second while writing, the middle one of what was reported.
    pub rate: Option<f64>,
    pub commands: u32,
    pub failed_commands: u32,
    /// The same command again in the same conversation, right after it had already worked and with
    /// nothing else run in between.
    pub repeated_commands: u32,
    pub checks_passed: u32,
    pub checks_failed: u32,
}

impl Record {
    fn share(part: u64, of: u64) -> Option<u32> {
        (of > 0).then(|| (part * 100 / of) as u32)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    ts: u64,
    records: BTreeMap<String, Record>,
}

static FILE: JsonFile<Kept> = JsonFile::new("self-profile.json");

/// The event and the box a command's result belongs to, and whether it ended well.
fn receipt(text: &str) -> Option<(&str, usize, bool)> {
    if !text.starts_with(crate::autocontinue::RAN) {
        return None;
    }
    let reference = text.rsplit_once("(command ref ")?.1.split_once(')')?.0;
    let (event, index) = reference.rsplit_once('#')?;
    let head = text.lines().next().unwrap_or_default();
    Some((event, index.parse().ok()?, head.contains("succeeded")))
}

/// Adds what happened in one conversation.
fn add(records: &mut BTreeMap<String, Record>, rates: &mut HashMap<String, Vec<u64>>, events: &[Event], from: u64) {
    let by_id: HashMap<&str, &Event> = events.iter().map(|event| (event.id.as_str(), event)).collect();
    // The last command anyone ran here and whether it worked.
    let mut before: Option<(String, bool)> = None;
    for event in events.iter().filter(|event| event.ts >= from && event.source_event.is_none()) {
        if event.sender == "human" {
            let Some((asked, index, worked)) = receipt(&event.text) else {
                if event.kind == "message" {
                    before = None;
                }
                continue;
            };
            let Some(asked) = by_id.get(asked) else { continue };
            let Some(code) = crate::runcmd::fenced_blocks(&asked.text).get(index).map(|block| block.code.trim().to_string()) else { continue };
            let record = records.entry(asked.sender.clone()).or_default();
            record.commands += 1;
            record.failed_commands += u32::from(!worked);
            record.repeated_commands += u32::from(before.as_ref().is_some_and(|(same, fine)| *fine && *same == code));
            before = Some((code, worked));
            continue;
        }
        if event.sender == crate::council::CONSILIUM {
            continue;
        }
        let record = records.entry(event.sender.clone()).or_default();
        match event.kind.as_str() {
            "message" => record.answers += 1,
            "error" => record.errors += 1,
            _ => {}
        }
        if let Some(usage) = &event.usage {
            let (read, written) = crate::limits::read_and_written(usage);
            record.counted += u32::from(event.kind == "message");
            record.read += read;
            record.written += written;
            record.cached += usage.cache_read_tokens;
            rates.entry(event.sender.clone()).or_default().extend(usage.output_rate_milli);
        }
    }
    let recent: Vec<Event> = events.iter().filter(|event| event.ts >= from && event.source_event.is_none()).cloned().collect();
    for (agent, (passed, failed)) in crate::mentor::checks_of(&recent) {
        let record = records.entry(agent).or_default();
        record.checks_passed += passed;
        record.checks_failed += failed;
    }
}

fn work_out(engine: &Engine, now: u64) -> BTreeMap<String, Record> {
    let from = now.saturating_sub(DAYS * 24 * 60 * 60 * 1000);
    let (mut records, mut rates) = (BTreeMap::new(), HashMap::new());
    for meta in engine.store.list().into_iter().filter(|meta| meta.updated >= from).take(MOST_CHATS) {
        add(&mut records, &mut rates, &engine.store.load(&meta.id).unwrap_or_default(), from);
    }
    for (agent, mut rates) in rates {
        rates.sort_unstable();
        if let Some(record) = records.get_mut(&agent) {
            record.rate = rates.get(rates.len() / 2).map(|rate| *rate as f64 / 1_000.0);
        }
    }
    records
}

/// Works the records out again (see `background`).
pub(crate) fn step(engine: &Arc<Engine>, _first: bool) {
    let now = now_ms();
    let records = work_out(engine, now);
    if records == FILE.read(&engine.data).records {
        return;
    }
    if let Err(error) = FILE.change(&engine.data, |kept| { *kept = Kept { ts: now, records }; Ok(()) }) {
        eprintln!("consilium: the AIs' records were not kept: {error}");
    }
    engine.ui.signal("self-profile/changed", &serde_json::Value::Null);
}

/// What stands out in a record, said to the AI itself. The worst first.
pub(crate) fn findings(record: &Record) -> Vec<String> {
    let mut found = Vec::new();
    if record.answers < LEAST {
        return found;
    }
    if let Some(share) = Record::share(record.failed_commands.into(), record.commands.into()).filter(|share| record.commands >= 5 && *share >= 30) {
        found.push(format!("{share}% of your commands failed. Check paths, names and the system's own syntax before you offer one."));
    }
    if record.repeated_commands >= 3 {
        found.push(format!("{} times you ran a command again that had just worked. Read its result first.", record.repeated_commands));
    }
    let checks = record.checks_passed + record.checks_failed;
    if let Some(share) = Record::share(record.checks_failed.into(), checks.into()).filter(|share| checks >= 5 && *share >= 40) {
        found.push(format!("{share}% of the checks after your work failed. Run the project's check yourself before you say it is done."));
    }
    if record.counted > 0 && record.written / u64::from(record.counted) > 1_500 {
        found.push(format!("Your answers take {} tokens on average. Say it shorter where nothing is lost.", record.written / u64::from(record.counted)));
    }
    found.truncate(3);
    found
}

pub(crate) fn for_prompt(ask: &crate::prompt_sections::Ask) -> String {
    let Some(record) = FILE.read(ask.data).records.remove(ask.agent.id) else { return String::new() };
    let found = findings(&record);
    if found.is_empty() {
        return String::new();
    }
    format!("\n\nYOUR MEASURED RECORD (your last {DAYS} days here, counted by Consilium)\n- {}", found.join("\n- "))
}

#[derive(Debug, Clone, Serialize)]
pub struct Shown {
    pub agent: String,
    pub local: bool,
    pub record: Record,
    pub findings: Vec<String>,
    /// How often the person liked its answers.
    pub ratings: crate::ratings::Tally,
    /// Characters of instructions and of history sent for one answer on average, where facts about
    /// each turn are kept (`turn_facts`).
    pub sent: Option<(u64, u64)>,
}

/// What one answer's request held on average, for each AI.
fn sent(data: &std::path::Path, from: u64) -> HashMap<String, (u64, u64)> {
    let mut sums: HashMap<String, (u64, u64, u64)> = HashMap::new();
    for fact in crate::turn_facts::since(data, from).into_iter().filter(|fact| fact.kind == "prompt") {
        let number = |name: &str| fact.fields.get(name).and_then(serde_json::Value::as_u64).unwrap_or(0);
        let sum = sums.entry(fact.fields.get("agent").and_then(serde_json::Value::as_str).unwrap_or_default().to_string()).or_default();
        *sum = (sum.0 + number("system_chars"), sum.1 + number("history_chars"), sum.2 + 1);
    }
    sums.into_iter().map(|(agent, (system, history, times))| (agent, (system / times, history / times))).collect()
}

#[derive(Debug, Clone, Serialize)]
pub struct View {
    pub ts: u64,
    pub days: u64,
    /// Answers an AI needs before it is told anything.
    pub least: u32,
    pub agents: Vec<Shown>,
}

fn view(engine: &Engine) -> View {
    let kept = FILE.read(&engine.data);
    let ratings = crate::ratings::tallies(&engine.data, crate::request_kind::Kind::General);
    let sent = sent(&engine.data, now_ms().saturating_sub(DAYS * 24 * 60 * 60 * 1000));
    let agents = kept.records.into_iter().filter(|(id, _)| agents::by_id(id).is_some()).map(|(agent, record)| Shown {
        local: agents::is_local_id(&agent), findings: findings(&record), ratings: ratings.get(&agent).copied().unwrap_or_default(), record, sent: sent.get(&agent).copied(), agent,
    }).collect();
    View { ts: kept.ts, days: DAYS, least: LEAST, agents }
}

#[tauri::command]
pub async fn self_profile_view(state: tauri::State<'_, crate::AppState>) -> Result<View, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || Ok(view(&engine))).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::TokenUsage;
    use crate::test_support::{played, temp_engine};

    #[test]
    fn a_record_counts_commands_that_failed_and_those_run_again_for_nothing() {
        let bench = temp_engine("");
        let store = &bench.engine.store;
        let conv = store.create("Record").unwrap().id;
        let run = |code: &str, worked: bool| {
            let asked = store.append(&conv, "claude", "message", vec![], &format!("Run this:\n```bash\n{code}\n```")).unwrap();
            let end = if worked { "exit 0, succeeded" } else { "exit 1, failed" };
            store.append(&conv, "human", "message", vec![], &format!("Ran command from Claude's message ({end}, 0.1 s):\n```text\nx\n```\n{}", crate::runcmd::reference(&asked.id, 0))).unwrap();
        };
        for (code, worked) in [("ls", true), ("ls", true), ("cat a", false), ("cat a", false), ("ls", true)] {
            run(code, worked);
        }
        store.append_with_usage(&conv, "claude", "message", vec![], "Done.", Some(TokenUsage { input_tokens: 100, output_tokens: 20, cache_read_tokens: 60, total_tokens: 120, output_rate_milli: Some(12_500), ..Default::default() })).unwrap();
        store.append(&conv, "claude", "error", vec![], "no").unwrap();
        let record = work_out(&bench.engine, now_ms()).remove("claude").unwrap();
        assert_eq!((record.commands, record.failed_commands, record.repeated_commands), (5, 2, 1), "a second try after a failure is no repetition");
        assert_eq!((record.answers, record.errors, record.counted, record.read, record.written, record.cached, record.rate), (6, 1, 1, 100, 20, 60, Some(12.5)));
        assert!(work_out(&bench.engine, now_ms() + 40 * 24 * 60 * 60 * 1000).is_empty(), "older than the days it covers");
    }

    #[test]
    fn an_ai_with_few_answers_or_nothing_wrong_hears_nothing() {
        let bad = Record { answers: 12, commands: 10, failed_commands: 4, repeated_commands: 3, ..Default::default() };
        assert_eq!(findings(&bad).len(), 2);
        assert!(findings(&bad)[0].starts_with("40% of your commands failed"));
        assert!(findings(&Record { answers: 9, ..bad.clone() }).is_empty());
        assert!(findings(&Record { answers: 50, commands: 40, failed_commands: 2, ..Default::default() }).is_empty());
    }

    /// Through the real instructions: an AI sees its own figures, and only with the switch on.
    #[tokio::test]
    async fn an_ai_is_told_its_own_figures_and_no_other() {
        let bench = temp_engine("");
        let engine = &bench.engine;
        FILE.change(&engine.data, |kept| {
            kept.records.insert("claude".into(), Record { answers: 20, repeated_commands: 7, ..Default::default() });
            kept.records.insert("gpt".into(), Record { answers: 20, repeated_commands: 9, ..Default::default() });
            Ok(())
        }).unwrap();
        let settings = engine.config.get();
        let ask = crate::prompt_sections::Ask {
            data: &engine.data, conversation: "c", agent: agents::by_id("claude").unwrap(), local: false, reviewing: false, workspace: None,
            access: crate::config::Access::Chat, settings: &settings, events: &[], topic: None,
        };
        assert!(!crate::prompt_sections::live(&ask).contains("MEASURED RECORD"));
        crate::features::set(&engine.data, SWITCH, true).unwrap();
        let text = crate::prompt_sections::live(&ask);
        assert!(text.contains("YOUR MEASURED RECORD") && text.contains("7 times") && !text.contains("9 times"), "{text}");
    }

    /// The figures of real turns arrive without anybody asking for them.
    #[tokio::test]
    async fn the_watcher_keeps_the_records_up_to_date() {
        let bench = played(r#"{"members":["claude"]}"#, |_, _| "Hello.".into());
        let conv = bench.engine.store.create("Watch").unwrap().id;
        bench.engine.send(&conv, "Hi", vec!["claude".into()], 1).unwrap();
        bench.idle(&conv).await;
        step(&bench.engine, true);
        assert_eq!(view(&bench.engine).agents[0].record.answers, 1);
        assert!(bench.ui.signals().iter().any(|(topic, _)| topic == "self-profile/changed"));
    }
}
