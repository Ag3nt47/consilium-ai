//! How much the AIs may use in 24 hours, and what the next message is likely to use.
//!
//! The person sets the most tokens for all cloud AIs together or for one of them, and may add what
//! a million tokens costs on their plan and the most money for 24 hours. Consilium knows no price
//! and invents none. An AI that has reached a limit sits out, wherever the question came from: the
//! person, an automatic round, another AI's mention or the evaluation suite. Models on this
//! computer are never held back: they cost nothing here.
//!
//! The limit is looked at before each answer. An answer under way is not cut off, so the last one
//! can go past the limit. Everything is counted from what the providers reported; an AI whose
//! provider reports nothing cannot be limited, and the window says so.

use crate::engine::Engine;
use crate::own_files::{JsonFile, LineLog};
use crate::store::{now_ms, Event, Store, TokenUsage};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

/// The switch in `features::FLAGS`.
pub const SWITCH: &str = "spend_limits";
const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// Answers a projection goes by.
const RECENT: usize = 10;
/// About as many characters make one token, for text that was not counted yet.
const CHARS_PER_TOKEN: u64 = 4;

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Price {
    /// For a million tokens read, and for a million written, in the person's own currency.
    pub read: f64,
    pub written: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Limits {
    /// Tokens in 24 hours for all cloud AIs together.
    pub all: Option<u64>,
    /// And for one of them.
    pub each: BTreeMap<String, u64>,
    pub prices: BTreeMap<String, Price>,
    /// Money in 24 hours, for the AIs that have a price.
    pub money: Option<f64>,
}

static FILE: JsonFile<Limits> = JsonFile::new("limits.json");

/// What was used outside every conversation, such as by the evaluation suite or a background worker.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Beside {
    ts: u64,
    agent: String,
    usage: TokenUsage,
}
static BESIDE: LineLog = LineLog::new("logs/use-beside-chats.jsonl", 1024 * 1024);

pub(crate) fn used(data: &Path, agent: &str, usage: Option<TokenUsage>) {
    if let Some(usage) = usage {
        let _ = BESIDE.add(data, &Beside { ts: now_ms(), agent: agent.into(), usage });
    }
}

/// The tokens an answer read and the ones it wrote. Providers differ in whether the cached and the
/// thinking tokens are inside the other figures; the total is the one figure that always holds.
pub(crate) fn read_and_written(usage: &TokenUsage) -> (u64, u64) {
    let apart = usage.input_tokens.saturating_add(usage.output_tokens).saturating_add(usage.thinking_tokens) <= usage.total_tokens;
    let written = usage.output_tokens + if apart { usage.thinking_tokens } else { 0 };
    (usage.total_tokens.saturating_sub(written), written)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Used {
    pub answers: u64,
    pub read: u64,
    pub written: u64,
}

impl Used {
    fn add(&mut self, usage: &TokenUsage) {
        let (read, written) = read_and_written(usage);
        self.answers += 1;
        self.read += read;
        self.written += written;
    }

    fn tokens(&self) -> u64 {
        self.read + self.written
    }

    fn money(&self, price: Price) -> f64 {
        (self.read as f64 * price.read + self.written as f64 * price.written) / 1_000_000.0
    }
}

fn cloud(agent: &str) -> bool {
    agent != "human" && agent != crate::council::CONSILIUM && !crate::agents::is_local_id(agent)
}

/// What was used in one conversation, up to its entry `seq`.
struct Counted {
    seq: u64,
    uses: Arc<Vec<(u64, String, TokenUsage)>>,
}

/// A long conversation is read again only when something was added to it: this is asked before
/// every answer.
static COUNTED: LazyLock<Mutex<HashMap<(PathBuf, String), Counted>>> = LazyLock::new(Default::default);

fn uses(store: &Store, conversation: &str) -> Arc<Vec<(u64, String, TokenUsage)>> {
    let seq = store.last_seq(conversation);
    let key = (store.dir().to_path_buf(), conversation.to_string());
    if let Some(counted) = COUNTED.lock().unwrap_or_else(|e| e.into_inner()).get(&key).filter(|counted| counted.seq == seq) {
        return counted.uses.clone();
    }
    // What a linked computer's AI used counts there.
    let uses = Arc::new(store.load(conversation).unwrap_or_default().into_iter().filter(|event| event.source_event.is_none() && cloud(&event.sender))
        .filter_map(|event| Some((event.ts, event.sender, event.usage?))).collect::<Vec<_>>());
    COUNTED.lock().unwrap_or_else(|e| e.into_inner()).insert(key, Counted { seq, uses: uses.clone() });
    uses
}

/// What each cloud AI used since `from`, on this computer.
pub(crate) fn since(store: &Store, data: &Path, from: u64) -> BTreeMap<String, Used> {
    let mut all: BTreeMap<String, Used> = BTreeMap::new();
    for meta in store.list().into_iter().filter(|meta| meta.updated >= from) {
        for (_, agent, usage) in uses(store, &meta.id).iter().filter(|(ts, _, _)| *ts >= from) {
            all.entry(agent.clone()).or_default().add(usage);
        }
    }
    for beside in BESIDE.all::<Beside>(data).into_iter().filter(|beside| beside.ts >= from && cloud(&beside.agent)) {
        all.entry(beside.agent).or_default().add(&beside.usage);
    }
    all
}

fn grouped(number: u64) -> String {
    let digits = number.to_string();
    digits.bytes().enumerate().fold(String::new(), |mut out, (at, digit)| {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit as char);
        out
    })
}

/// Which limit `agent` has reached, in words that follow its name.
fn over(limits: &Limits, used: &BTreeMap<String, Used>, agent: &str) -> Option<String> {
    let mine = used.get(agent).copied().unwrap_or_default().tokens();
    if let Some(most) = limits.each.get(agent).filter(|most| mine >= **most) {
        return Some(format!("has used {} tokens in 24 hours, and its limit is {}", grouped(mine), grouped(*most)));
    }
    let all: u64 = used.values().map(Used::tokens).sum();
    if let Some(most) = limits.all.filter(|most| all >= *most) {
        return Some(format!("sits out because the cloud AIs have used {} tokens in 24 hours, and the limit for all is {}", grouped(all), grouped(most)));
    }
    let spent: f64 = used.iter().filter_map(|(id, used)| Some(used.money(*limits.prices.get(id)?))).sum();
    // An AI without a price cannot use up money anyone counted.
    limits.money.filter(|most| spent >= *most && limits.prices.contains_key(agent))
        .map(|most| format!("sits out because {spent:.2} was spent in 24 hours at your prices, and the limit is {most:.2}"))
}

fn reached_in(store: &Store, data: &Path, agent: &str) -> Option<String> {
    if !crate::features::is_on(data, SWITCH) || !cloud(agent) {
        return None;
    }
    let limits = FILE.read(data);
    if limits.all.is_none() && limits.each.is_empty() && limits.money.is_none() {
        return None;
    }
    over(&limits, &since(store, data, now_ms().saturating_sub(DAY_MS)), agent)
}

/// What the person said a million tokens cost, for the AIs that have a price.
pub(crate) fn prices(data: &Path) -> BTreeMap<String, Price> {
    if crate::features::is_on(data, SWITCH) { FILE.read(data).prices } else { BTreeMap::new() }
}

/// Why `agent` may not be asked now, if a limit says so.
pub(crate) fn reached(engine: &Engine, agent: &str) -> Option<String> {
    reached_in(&engine.store, &engine.data, agent)
}

/// Asked by the council before every answer: why this AI does not answer in this conversation, as
/// the note that is posted. It is the one gate for everything the person set about who may answer.
pub(crate) fn sits_out(data: &Path, store: &Store, ui: &dyn crate::engine::Ui, conversation: &str, agent: &'static crate::agents::Agent) -> Option<String> {
    if let Some(why) = crate::council_rounds::keeps_out(data, conversation, agent) {
        return Some(why);
    }
    let why = reached_in(store, data, agent.id)?;
    crate::decisions::add(data, ui, "limit", conversation, &[agent.id.to_string()], &format!("{} {why}.", agent.name), None);
    Some(format!("{} {why}. You can change the limit in Spending limits.", agent.name))
}

/// Whether `agent` could answer here at all, for choosing a stand-in. Says nothing and keeps no trace.
pub(crate) fn may_answer(data: &Path, store: &Store, conversation: &str, agent: &'static crate::agents::Agent) -> bool {
    crate::council_rounds::keeps_out(data, conversation, agent).is_none() && reached_in(store, data, agent.id).is_none()
}

fn checked(limits: &Limits) -> Result<(), String> {
    let money = |amount: f64| amount.is_finite() && (0.0..=1_000_000.0).contains(&amount);
    if limits.all == Some(0) || limits.each.values().any(|most| *most == 0) || limits.money.is_some_and(|most| most <= 0.0) {
        return Err("A limit has to be more than zero. Leave it empty for no limit.".into());
    }
    if limits.money.is_some_and(|most| !money(most)) || limits.prices.values().any(|price| !money(price.read) || !money(price.written)) {
        return Err("A price or an amount is not a usable number.".into());
    }
    if limits.money.is_some() && limits.prices.is_empty() {
        return Err("A limit in money needs a price for at least one AI.".into());
    }
    Ok(())
}

/// What one AI is likely to use for the next message.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Projection {
    pub agent: String,
    pub local: bool,
    /// Answers it is worked out from; 0 when this AI has none with a count.
    pub from_answers: usize,
    /// For one answer. None when nothing is known.
    pub read: Option<u64>,
    pub written: Option<u64>,
    /// For all rounds, at the person's price.
    pub money: Option<f64>,
    /// The limit it has reached already.
    pub over: Option<String>,
}

/// Goes by this AI's newest answers in the conversation, which carry the conversation's length with
/// them; without any there, by its newest answers anywhere.
fn project(here: &[Event], elsewhere: &[Event], agent: &str, chars: u64) -> (usize, Option<(u64, u64)>) {
    let counted = |events: &[Event]| -> Vec<(u64, u64)> {
        events.iter().rev().filter(|event| event.sender == agent && event.kind == "message")
            .filter_map(|event| event.usage.as_ref().map(read_and_written)).take(RECENT).collect()
    };
    let (mine, known) = match counted(here) {
        mine if !mine.is_empty() => (mine, true),
        _ => (counted(elsewhere), false),
    };
    if mine.is_empty() {
        return (0, None);
    }
    // A conversation grows, so its newest answer read the most like the next one will.
    let read = if known { mine[0].0 + mine[0].1 } else { mine.iter().map(|(read, _)| read).sum::<u64>() / mine.len() as u64 };
    let written = mine.iter().map(|(_, written)| written).sum::<u64>() / mine.len() as u64;
    (mine.len(), Some((read + chars / CHARS_PER_TOKEN, written)))
}

#[derive(Debug, Clone, Serialize)]
pub struct View {
    pub limits: Limits,
    pub used: BTreeMap<String, Used>,
    pub money: Option<f64>,
    pub next: Vec<Projection>,
}

fn view(engine: &Engine, conversation: Option<&str>, targets: &[String], rounds: u32, chars: u64) -> View {
    let limits = FILE.read(&engine.data);
    let used = since(&engine.store, &engine.data, now_ms().saturating_sub(DAY_MS));
    let here = conversation.and_then(|id| engine.store.load(id).ok()).unwrap_or_default();
    let mut elsewhere: Vec<Event> = Vec::new();
    let counted = |events: &[Event], id: &String| events.iter().any(|event| event.sender == *id && event.usage.is_some());
    // The newest conversations first, and only as many as are needed to know every AI.
    for meta in engine.store.list().into_iter().take(12) {
        if targets.iter().all(|id| counted(&here, id) || counted(&elsewhere, id)) {
            break;
        }
        elsewhere.extend(engine.store.load(&meta.id).unwrap_or_default());
    }
    let next = targets.iter().map(|id| {
        let (from_answers, tokens) = project(&here, &elsewhere, id, chars);
        let once = tokens.map(|(read, written)| Used { answers: 1, read, written });
        Projection {
            agent: id.clone(), local: crate::agents::is_local_id(id), from_answers,
            read: tokens.map(|(read, _)| read), written: tokens.map(|(_, written)| written),
            money: once.and_then(|once| Some(once.money(*limits.prices.get(id)?) * f64::from(rounds.max(1)))),
            over: cloud(id).then(|| over(&limits, &used, id)).flatten(),
        }
    }).collect();
    let money = (!limits.prices.is_empty()).then(|| used.iter().filter_map(|(id, used)| Some(used.money(*limits.prices.get(id)?))).sum());
    View { limits, used, money, next }
}

/// What was used in the last 24 hours, and what a message of `chars` characters to `targets` is
/// likely to use.
#[tauri::command]
pub async fn limits_view(state: tauri::State<'_, crate::AppState>, conversation: Option<String>, targets: Vec<String>, rounds: u32, chars: u64) -> Result<View, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || Ok(view(&engine, conversation.as_deref(), &targets, rounds, chars))).await
}

#[tauri::command]
pub async fn limits_save(state: tauri::State<'_, crate::AppState>, limits: Limits) -> Result<Limits, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || save(&engine, limits)).await
}

fn save(engine: &Engine, limits: Limits) -> Result<Limits, String> {
    checked(&limits)?;
    FILE.change(&engine.data, |saved| { *saved = limits.clone(); Ok(()) })?;
    engine.ui.signal("limits/changed", &serde_json::Value::Null);
    Ok(limits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{played, temp_engine};

    fn usage(read: u64, written: u64) -> Option<TokenUsage> {
        Some(TokenUsage { input_tokens: read, output_tokens: written, total_tokens: read + written, ..Default::default() })
    }

    #[test]
    fn cached_and_thinking_tokens_are_counted_once_whatever_the_provider_includes() {
        // Cache apart from the input, as one command-line tool reports it.
        let apart = TokenUsage { input_tokens: 10, output_tokens: 5, cache_read_tokens: 80, cache_creation_tokens: 5, total_tokens: 100, ..Default::default() };
        assert_eq!(read_and_written(&apart), (95, 5));
        // Thinking apart from the output, and the cache inside the input.
        let thinking = TokenUsage { input_tokens: 12, output_tokens: 5, thinking_tokens: 7, cache_read_tokens: 3, total_tokens: 24, ..Default::default() };
        assert_eq!(read_and_written(&thinking), (12, 12));
        // Both inside, as the chat API reports it.
        let inside = TokenUsage { input_tokens: 100, output_tokens: 50, thinking_tokens: 30, cache_read_tokens: 90, total_tokens: 150, ..Default::default() };
        assert_eq!(read_and_written(&inside), (100, 50));
    }

    #[test]
    fn use_is_counted_for_24_hours_and_a_local_or_linked_answer_is_not() {
        let bench = temp_engine("");
        let (store, data) = (&bench.engine.store, &bench.engine.data);
        let conv = store.create("Use").unwrap().id;
        store.append_with_usage(&conv, "claude", "message", vec![], "one", usage(1_000, 200)).unwrap();
        store.append_hidden_usage(&conv, "claude", usage(300, 0)).unwrap();
        store.append_with_usage(&conv, "human", "message", vec![], "two", None).unwrap();
        used(data, "gpt", usage(40, 2));
        let found = since(store, data, 0);
        assert_eq!(found["claude"], Used { answers: 2, read: 1_300, written: 200 });
        assert_eq!(found["gpt"], Used { answers: 1, read: 40, written: 2 });
        assert!(since(store, data, now_ms() + 1_000).is_empty());
    }

    #[test]
    fn each_kind_of_limit_holds_back_the_ais_it_is_about() {
        let used = BTreeMap::from([("claude".to_string(), Used { answers: 1, read: 900_000, written: 100_000 }), ("gpt".into(), Used { answers: 1, read: 10, written: 0 })]);
        let none = Limits::default();
        assert_eq!(over(&none, &used, "claude"), None);
        let each = Limits { each: BTreeMap::from([("claude".into(), 1_000_000)]), ..none.clone() };
        assert_eq!(over(&each, &used, "claude").unwrap(), "has used 1,000,000 tokens in 24 hours, and its limit is 1,000,000");
        assert_eq!(over(&each, &used, "gpt"), None);
        let all = Limits { all: Some(1_000_010), ..none.clone() };
        assert!(over(&all, &used, "gpt").unwrap().contains("limit for all is 1,000,010"));
        let price = BTreeMap::from([("claude".to_string(), Price { read: 3.0, written: 15.0 })]);
        let money = Limits { prices: price.clone(), money: Some(4.2), ..none.clone() };
        assert!(over(&money, &used, "claude").unwrap().contains("4.20 was spent"));
        assert_eq!(over(&money, &used, "gpt"), None, "nothing is known about what it costs");
        assert_eq!(over(&Limits { money: Some(4.3), ..money }, &used, "claude"), None);
    }

    #[test]
    fn a_limit_that_makes_no_sense_is_not_saved() {
        let bench = temp_engine("");
        for wrong in [
            Limits { all: Some(0), ..Default::default() },
            Limits { money: Some(5.0), ..Default::default() },
            Limits { prices: BTreeMap::from([("claude".into(), Price { read: f64::NAN, written: 1.0 })]), ..Default::default() },
        ] {
            assert!(save(&bench.engine, wrong).is_err());
        }
        assert_eq!(FILE.read(&bench.engine.data), Limits::default());
    }

    #[test]
    fn the_next_message_is_projected_from_the_newest_answer_here() {
        let bench = temp_engine("");
        let store = &bench.engine.store;
        let (here, other) = (store.create("Here").unwrap().id, store.create("Other").unwrap().id);
        for (read, written) in [(1_000, 100), (2_000, 300)] {
            store.append_with_usage(&here, "claude", "message", vec![], "x", usage(read, written)).unwrap();
        }
        store.append_with_usage(&other, "gpt", "message", vec![], "x", usage(500, 50)).unwrap();
        let next = view(&bench.engine, Some(&here), &["claude".into(), "gpt".into(), "gemini".into()], 1, 400).next;
        assert_eq!((next[0].read, next[0].written, next[0].from_answers), (Some(2_400), Some(200), 2));
        assert_eq!((next[1].read, next[1].written, next[1].from_answers), (Some(600), Some(50), 1));
        assert_eq!((next[2].read, next[2].from_answers), (None, 0), "an AI nobody measured gets no figure");
    }

    /// Through a real turn: over its limit an AI is not asked, another takes its turn, and with the
    /// switch off nothing is held back.
    #[tokio::test]
    async fn an_ai_over_its_limit_sits_out_and_another_takes_its_turn() {
        let bench = played(r#"{"members":["claude","gpt"]}"#, |ai, _| format!("{ai} answers"));
        let engine = &bench.engine;
        let conv = engine.store.create("Limits").unwrap().id;
        engine.store.append_with_usage(&conv, "claude", "message", vec![], "Earlier.", usage(900, 200)).unwrap();
        save(engine, Limits { each: BTreeMap::from([("claude".into(), 1_000)]), ..Default::default() }).unwrap();

        engine.send(&conv, "Off", vec!["claude".into()], 1).unwrap();
        bench.until(|events| events.iter().any(|event| event.text == "claude answers")).await;
        bench.idle(&conv).await;

        assert_eq!(crate::one_answer::ready(engine, &conv), ["claude", "gpt"]);
        crate::features::set(&engine.data, SWITCH, true).unwrap();
        assert_eq!(crate::one_answer::ready(engine, &conv), ["gpt"], "work that Consilium leads does not pick it either");
        assert_eq!(crate::candidate::ready(engine, &conv), ["gpt"], "nor does a trial in a copy");
        engine.send(&conv, "On", vec!["claude".into()], 1).unwrap();
        bench.until(|events| events.iter().any(|event| event.text == "gpt answers")).await;
        bench.idle(&conv).await;
        let texts = bench.texts(&conv);
        assert_eq!(texts.iter().filter(|text| *text == "claude answers").count(), 1, "{texts:?}");
        assert!(texts.iter().any(|text| text.contains("has used 1,100 tokens in 24 hours, and its limit is 1,000")), "{texts:?}");
        let traces = crate::decisions::all(&engine.data);
        assert_eq!((traces.len(), traces[0].what.as_str(), traces[0].agents.as_slice()), (1, "limit", &["claude".to_string()][..]));
        let stop = tokio_util::sync::CancellationToken::new();
        let council = crate::candidate::Council { engine: engine.clone(), conversation: conv.clone() };
        let refused = crate::candidate::Mind::ask(&council, "claude", String::new(), "Off".into(), stop).await.err().unwrap();
        assert!(refused.contains("Spending limits"), "a run begun before the limit was reached stops asking it: {refused}");
    }
}
