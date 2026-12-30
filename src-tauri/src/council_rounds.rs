//! Rounds in which the council works to a plan, and three ways for a chat to share the work.
//!
//! - IDEAS: every AI writes ideas on its own, then each votes for the best that are not its own,
//!   and Consilium counts. The person starts it for one topic.
//! - CONSENSUS (a preset of a chat): everyone answers, then everyone names the answer that is
//!   right. More than half agreeing is a consensus; anything else is said to be none.
//! - DRAFT AND AUDIT (a preset): a model on this computer writes the draft, one cloud AI checks it.
//! - OFFLINE ONLY (a preset): cloud AIs are not asked in this chat, by anyone, for anything.
//!
//! Consilium counts; no AI is asked who won. A round is two ordinary turns, begun by notes that
//! everyone can read, so Stop, access levels and limits hold as always, and it never takes a third
//! turn. What is under way is saved, so a restart goes on where it was.

use crate::agents::{self, Agent};
use crate::engine::Engine;
use crate::own_files::JsonFile;
use crate::store::{now_ms, Event};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

/// The switches in `features::FLAGS`.
pub const IDEAS: &str = "ideation_rounds";
pub const PRESETS: &str = "swarm_presets";
const CHANGED: &str = "rounds/changed";
/// Ideas that are taken from one AI.
const MOST_EACH: usize = 3;
const IDEA_CHARS: usize = 300;
/// Points for the first, second and third place.
const POINTS: [u32; 3] = [3, 2, 1];
/// Nobody has answered and nobody is at work: the round is over after this long.
const NOBODY_MS: u64 = 30_000;
const KEPT: usize = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    OfflineOnly,
    DraftAudit,
    Consensus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    Ideas,
    Consensus,
    Audit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// Ideas, answers or the draft are being written.
    First,
    /// Votes, or the audit.
    Second,
    Over,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub number: u32,
    pub by: String,
    pub text: String,
    #[serde(default)]
    pub points: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Round {
    pub id: String,
    pub what: What,
    pub conversation: String,
    pub topic: String,
    pub agents: Vec<String>,
    pub phase: Phase,
    /// Only what came after this belongs to the phase.
    pub after: u64,
    pub since: u64,
    #[serde(default)]
    pub items: Vec<Item>,
    /// Who checks the draft.
    #[serde(default)]
    pub auditor: Option<String>,
    /// How it ended, in one sentence.
    #[serde(default)]
    pub ended: String,
    /// Whether the council agreed, or the draft passed as it was.
    #[serde(default)]
    pub agreed: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub presets: BTreeMap<String, Preset>,
    /// At most one in a conversation.
    pub rounds: BTreeMap<String, Round>,
    /// The newest last.
    pub over: Vec<Round>,
}

static FILE: JsonFile<State> = JsonFile::new("council-rounds.json");

pub(crate) fn preset(data: &Path, conversation: &str) -> Option<Preset> {
    if !crate::features::is_on(data, PRESETS) {
        return None;
    }
    FILE.read(data).presets.get(conversation).copied()
}

/// Why `agent` is not asked in this conversation, if its preset says so.
pub(crate) fn keeps_out(data: &Path, conversation: &str, agent: &Agent) -> Option<String> {
    (!agents::is_local(agent) && preset(data, conversation) == Some(Preset::OfflineOnly))
        .then(|| format!("This chat is set to offline only, so {} was not asked.", agent.name))
}

/// Models on this computer that can answer here now: `wanted` of them, or any member.
fn ready_locals(engine: &Engine, conversation: &str, wanted: &[String]) -> Vec<String> {
    let settings = engine.config.regular();
    let ready = |id: &String| agents::is_local_id(id) && !crate::localpower::is_powered_off(id)
        && !crate::switched::is_off(engine.store.dir(), conversation, id) && engine.is_available(id);
    let asked: Vec<String> = wanted.iter().filter(|id| ready(id)).cloned().collect();
    if !asked.is_empty() {
        return asked;
    }
    let priority = settings.auto_local_backup_priority();
    let mut all: Vec<String> = settings.members.iter().filter(|id| ready(id)).cloned().collect();
    all.sort_by_key(|id| crate::task_balance::local_rank(&priority, id));
    all.truncate(1);
    all
}

/// Who a message of the person's goes to under this chat's preset, before Consilium chooses
/// between cloud and local AIs. An error is said to the person, and nothing is sent.
/// `report` is true for the result of a command that has run already: that is kept whoever can
/// answer.
pub(crate) fn before_tiers(engine: &Engine, conversation: &str, targets: Vec<String>, report: bool) -> Result<Vec<String>, String> {
    if targets.is_empty() || preset(&engine.data, conversation) != Some(Preset::OfflineOnly) {
        return Ok(targets);
    }
    let locals = ready_locals(engine, conversation, &targets);
    if locals.is_empty() && !report {
        return Err("This chat is set to offline only, and no model on this computer is ready to answer. Switch one on, or change how this chat shares its work.".into());
    }
    Ok(locals)
}

/// Who it goes to in the end, and the round it opens. `plain` is false for a message that is not a
/// request of the person's own.
pub(crate) fn after_tiers(engine: &Arc<Engine>, conversation: &str, text: &str, targets: Vec<String>, rounds: u32, plain: bool) -> Vec<String> {
    let preset = preset(&engine.data, conversation);
    if !plain || rounds > 1 || !crate::prompt::mentioned_agents(text).is_empty() || engine.busy(conversation)
        || !matches!(preset, Some(Preset::DraftAudit | Preset::Consensus)) {
        return if preset == Some(Preset::OfflineOnly) { targets } else { crate::ballot::route(engine, conversation, text, targets, rounds, plain) };
    }
    let open = |what: What, agents: Vec<String>, auditor: Option<String>| Round {
        id: uuid::Uuid::new_v4().to_string(), what, conversation: conversation.into(), topic: String::new(), agents, phase: Phase::First,
        after: engine.store.last_seq(conversation), since: now_ms(), items: vec![], auditor, ended: String::new(), agreed: None,
    };
    if preset == Some(Preset::Consensus) {
        if targets.len() > 1 {
            begin(engine, open(What::Consensus, targets.clone(), None));
        } else {
            crate::decisions::add(&engine.data, engine.ui.as_ref(), "preset", conversation, &targets, "A vote needs two AIs that answer. Only one was asked, so this message went out as usual.", None);
        }
        return targets;
    }
    let clouds: Vec<String> = targets.iter().filter(|id| !agents::is_local_id(id)).cloned().collect();
    let (Some(local), false) = (ready_locals(engine, conversation, &[]).into_iter().next(), clouds.is_empty()) else {
        crate::decisions::add(&engine.data, engine.ui.as_ref(), "preset", conversation, &targets, "Draft and audit needs a model on this computer that is ready and a cloud AI, so this message went out as usual.", None);
        return targets;
    };
    // The best checker, where that was measured; else the first in the council's order.
    let auditor = crate::ballot::route(engine, conversation, text, clouds, 1, true).into_iter().next();
    crate::decisions::add(&engine.data, engine.ui.as_ref(), "preset", conversation, std::slice::from_ref(&local), "A model on this computer writes the draft; one cloud AI checks it.", None);
    begin(engine, open(What::Audit, vec![local.clone()], auditor));
    vec![local]
}

fn begin(engine: &Engine, round: Round) {
    let saved = FILE.change(&engine.data, |state| { state.rounds.insert(round.conversation.clone(), round); Ok(()) });
    if let Err(error) = saved {
        eprintln!("consilium: a council round was not started: {error}");
    }
    tell(engine);
}

fn tell(engine: &Engine) {
    engine.ui.signal(CHANGED, &serde_json::Value::Null);
}

/// Starts a round of ideas about `topic`.
fn start(engine: &Arc<Engine>, conversation: &str, topic: &str, wanted: &[String]) -> Result<Round, String> {
    if !crate::features::is_on(&engine.data, IDEAS) {
        return Err("Rounds of ideas are switched off.".into());
    }
    let topic = crate::redact::scrub(topic.trim());
    if topic.is_empty() || topic.chars().count() > 600 {
        return Err("Say what the ideas should be about, in at most 600 characters.".into());
    }
    if crate::peer_sync::is_mirror(conversation) {
        return Err("This conversation belongs to another computer. Start the round there.".into());
    }
    engine.store.meta(conversation)?;
    if engine.busy(conversation) || FILE.read(&engine.data).rounds.contains_key(conversation) {
        return Err("The council is at work in this conversation. Wait until it is done.".into());
    }
    if engine.held(conversation) {
        return Err("This conversation is stopped. Send a message first, and it goes on.".into());
    }
    let mut agents: Vec<String> = Vec::new();
    for id in wanted {
        let Some(agent) = agents::by_id(id).filter(|_| engine.config.is_member(id)) else { return Err("Only members of the council can take part.".into()) };
        if !agents.contains(id) && engine.is_available(id) && !crate::switched::is_off(engine.store.dir(), conversation, id)
            && crate::limits::may_answer(&engine.data, &engine.store, conversation, agent) {
            agents.push(id.clone());
        }
    }
    if agents.len() < 2 {
        return Err("A round of ideas needs at least two AIs that can answer now.".into());
    }
    let after = engine.store.last_seq(conversation);
    let round = Round {
        id: uuid::Uuid::new_v4().to_string(), what: What::Ideas, conversation: conversation.into(), topic: topic.clone(), agents: agents.clone(),
        phase: Phase::First, after, since: now_ms(), items: vec![], auditor: None, ended: String::new(), agreed: None,
    };
    // Saved first: an answer can come back before `hand_back` returns.
    begin(engine, round.clone());
    let note = format!(
        "Ideas, step 1 of 2. The person asks the council for ideas about: {topic}\nEach of you on your own, and without a word about the others: up to {MOST_EACH} ideas, each on a line of its own that starts with IDEA: and says in at most 30 words what to do and why it helps. Write nothing else, change nothing and run nothing."
    );
    if let Err(error) = engine.hand_back(conversation, &note, agents) {
        let _ = FILE.change(&engine.data, |state| { state.rounds.remove(conversation); Ok(()) });
        return Err(error);
    }
    Ok(round)
}

/// The text behind `mark` on each line that starts with it, whatever a model put in front.
fn marked<'a>(text: &'a str, mark: &str) -> Vec<&'a str> {
    text.lines().filter_map(|line| {
        let line = line.trim_start_matches(|c: char| c.is_whitespace() || "*-#>•`".contains(c) || c.is_ascii_digit() || c == '.' || c == ')');
        let head = line.get(..mark.len()).filter(|head| head.eq_ignore_ascii_case(mark))?;
        Some(line[head.len()..].trim_matches(|c: char| c.is_whitespace() || c == '*' || c == '`'))
    }).filter(|rest| !rest.is_empty()).collect()
}

/// The numbers after the last `VOTE:`, each once.
fn votes(text: &str) -> Vec<u32> {
    let mut seen = Vec::new();
    for number in marked(text, "VOTE:").last().unwrap_or(&"").split(|c: char| !c.is_ascii_digit()).filter_map(|part| part.parse().ok()) {
        if !seen.contains(&number) {
            seen.push(number);
        }
    }
    seen
}

fn name(id: &str) -> &str {
    agents::by_id(id).map_or(id, |agent| agent.name)
}

/// What the round's AIs have said in this phase, the newest message of each.
fn said<'a>(events: &'a [Event], after: u64, agents: &[String]) -> Vec<&'a Event> {
    agents.iter().filter_map(|id| events.iter().rev()
        .find(|event| event.seq > after && event.sender == *id && event.kind == "message" && event.source_event.is_none())).collect()
}

/// Gathers the ideas and numbers them in an order that says nothing about who wrote them.
fn gather(round: &Round, answers: &[&Event]) -> Vec<Item> {
    let mut seen = BTreeSet::new();
    let mut items: Vec<(String, Item)> = Vec::new();
    for answer in answers {
        for text in marked(&answer.text, "IDEA:").into_iter().take(MOST_EACH) {
            let text: String = text.chars().take(IDEA_CHARS).collect();
            let same: String = text.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
            if seen.insert(same.clone()) {
                use sha2::Digest;
                let order = sha2::Sha256::digest(format!("{}{same}", round.id)).iter().take(8).map(|byte| format!("{byte:02x}")).collect();
                items.push((order, Item { number: 0, by: answer.sender.clone(), text, points: 0 }));
            }
        }
    }
    items.sort_by(|a, b| a.0.cmp(&b.0));
    items.into_iter().zip(1..).map(|((_, item), number)| Item { number, ..item }).collect()
}

/// Counts the votes. A vote for one's own idea is left out, and the places behind it move up.
fn count(items: &mut [Item], ballots: &[(String, Vec<u32>)]) -> usize {
    let mut counted = 0;
    for (voter, ballot) in ballots {
        let valid: Vec<u32> = ballot.iter().copied().filter(|number| items.iter().any(|item| item.number == *number && item.by != *voter)).collect();
        counted += usize::from(!valid.is_empty());
        for (number, points) in valid.iter().zip(POINTS) {
            if let Some(item) = items.iter_mut().find(|item| item.number == *number) {
                item.points += points;
            }
        }
    }
    items.sort_by(|a, b| b.points.cmp(&a.points).then(a.number.cmp(&b.number)));
    counted
}

/// What to do next in a round whose AIs are silent.
#[derive(Debug, PartialEq)]
enum Next {
    Wait,
    /// Ask these, with this note, for the second phase.
    Ask(String, Vec<String>),
    /// It is over. The note for the chat, if the chat does not know yet.
    End(Option<String>),
}

fn first_done(round: &mut Round, answers: &[&Event]) -> Next {
    match round.what {
        What::Ideas => {
            round.items = gather(round, answers);
            let writers: BTreeSet<&str> = round.items.iter().map(|item| item.by.as_str()).collect();
            if writers.len() < 2 {
                round.ended = "Fewer than two AIs wrote an idea in the asked form, so there was nothing to vote on.".into();
                return Next::End(Some(format!("Ideas: {}", round.ended)));
            }
            let list: Vec<String> = round.items.iter().map(|item| format!("{}. {}", item.number, item.text)).collect();
            Next::Ask(format!(
                "Ideas, step 2 of 2. These are the ideas about: {}\n{}\nEach of you: judge them by how much they would help and how sure it is that they work. Then write one line that starts with VOTE: and holds the numbers of up to three of them, the best first, such as VOTE: 4, 1, 7. A vote for your own idea is not counted. Write nothing else.",
                round.topic, list.join("\n")
            ), round.agents.clone())
        }
        What::Consensus => {
            if answers.len() < 2 {
                round.ended = "Fewer than two AIs answered, so there was nothing to agree on.".into();
                return Next::End(None);
            }
            round.items = answers.iter().zip(1..).map(|(answer, number)| Item { number, by: answer.sender.clone(), text: String::new(), points: 0 }).collect();
            let list: Vec<String> = round.items.iter().map(|item| format!("{}. the answer of {}", item.number, name(&item.by))).collect();
            Next::Ask(format!(
                "Consensus, step 2 of 2. You have all answered the person's last message:\n{}\nEach of you: read all of them and say which one is right, or the closest. Your own counts too, but only name it if you would still defend it. Write one line that starts with VOTE: and holds one number, or VOTE: 0 if none is acceptable, and one line that starts with WHY: with at most 25 words. Write nothing else.",
                list.join("\n")
            ), round.items.iter().map(|item| item.by.clone()).collect())
        }
        What::Audit => {
            let (Some(draft), Some(auditor)) = (answers.first(), round.auditor.clone()) else {
                round.ended = "No draft was written.".into();
                return Next::End(None);
            };
            Next::Ask(format!(
                "Audit. {} wrote the draft above for the person's last message. Check it against what was asked: is it right, is anything missing? If it can stand as it is, reply with the one line AUDIT: OK. If not, begin with the line AUDIT: CORRECTED and then write the corrected answer for the person. Do not repeat what was right already.",
                name(&draft.sender)
            ), vec![auditor])
        }
    }
}

fn second_done(round: &mut Round, answers: &[&Event]) -> Next {
    let ballots: Vec<(String, Vec<u32>)> = answers.iter().map(|answer| (answer.sender.clone(), votes(&answer.text))).collect();
    match round.what {
        What::Ideas => {
            let voters = count(&mut round.items, &ballots);
            if voters == 0 {
                round.ended = "Nobody gave a vote that counts. The ideas are listed as they came.".into();
            } else {
                round.ended = format!("{voters} of {} voted.", round.agents.len());
            }
            let list: Vec<String> = round.items.iter().zip(1..).map(|(item, place)| format!("{place}. {} ({}, {} points)", item.text, name(&item.by), item.points)).collect();
            Next::End(Some(format!("Ideas: the council's order for: {}\n{}\n{}", round.topic, list.join("\n"), round.ended)))
        }
        What::Consensus => {
            for (_, ballot) in &ballots {
                if let Some(item) = ballot.first().and_then(|number| round.items.iter_mut().find(|item| item.number == *number)) {
                    item.points += 1;
                }
            }
            let asked = round.items.len() as u32;
            let best = round.items.iter().max_by_key(|item| item.points).cloned();
            let agreed = best.filter(|best| best.points * 2 > asked);
            round.agreed = Some(agreed.is_some());
            round.ended = match agreed {
                Some(best) if best.points == asked => format!("Consensus: all {asked} name {}'s answer.", name(&best.by)),
                Some(best) => format!("Consensus: {} of {asked} name {}'s answer. Read why the rest do not.", best.points, name(&best.by)),
                None => "No consensus: no answer has more than half of the votes. The choice is yours.".into(),
            };
            Next::End(Some(round.ended.clone()))
        }
        What::Audit => {
            let Some(answer) = answers.first() else {
                round.ended = "The draft was not checked: the auditor did not answer.".into();
                return Next::End(Some(round.ended.clone()));
            };
            let verdict = marked(&answer.text, "AUDIT:").first().map(|word| word.to_ascii_uppercase());
            round.agreed = match verdict {
                Some(word) if word.starts_with("OK") => Some(true),
                Some(word) if word.starts_with("CORRECTED") => Some(false),
                _ => None,
            };
            round.ended = match round.agreed {
                Some(true) => format!("{} checked the draft and found it right.", name(&answer.sender)),
                Some(false) => format!("{} corrected the draft.", name(&answer.sender)),
                None => format!("{} answered without a clear verdict.", name(&answer.sender)),
            };
            // The audit itself stands in the chat; another note would only repeat it.
            Next::End(None)
        }
    }
}

/// Moves one round on, given what was said and that nobody is at work.
fn advance(round: &mut Round, events: &[Event], now: u64) -> Next {
    let asked: Vec<String> = match (round.what, round.phase) {
        (What::Audit, Phase::Second) => round.auditor.iter().cloned().collect(),
        (What::Consensus, Phase::Second) => round.items.iter().map(|item| item.by.clone()).collect(),
        _ => round.agents.clone(),
    };
    let answers = said(events, round.after, &asked);
    // Nobody at all may just mean that the turn has not begun.
    if answers.is_empty() && now.saturating_sub(round.since) < NOBODY_MS {
        return Next::Wait;
    }
    match round.phase {
        Phase::First => first_done(round, &answers),
        _ => second_done(round, &answers),
    }
}

/// One look at every round under way (see `background`).
pub(crate) fn step(engine: &Arc<Engine>, _first: bool) {
    let now = now_ms();
    for (conversation, mut round) in FILE.read(&engine.data).rounds {
        if !crate::features::is_on(&engine.data, if round.what == What::Ideas { IDEAS } else { PRESETS }) {
            let _ = FILE.change(&engine.data, |state| { state.rounds.remove(&conversation); Ok(()) });
            continue;
        }
        let Ok(events) = engine.store.load(&conversation) else {
            // The conversation was deleted.
            let _ = FILE.change(&engine.data, |state| { state.rounds.remove(&conversation); Ok(()) });
            continue;
        };
        let stopped = engine.held(&conversation);
        if !stopped && (engine.busy(&conversation) || !crate::autocontinue::waiting_requests(&events, round.since).is_empty()) {
            continue;
        }
        let next = if stopped {
            round.ended = "Stopped.".into();
            Next::End(None)
        } else {
            advance(&mut round, &events, now)
        };
        match next {
            Next::Wait => {}
            Next::Ask(note, agents) => {
                round.phase = Phase::Second;
                round.after = events.last().map_or(round.after, |event| event.seq);
                round.since = now;
                // Saved before anyone is asked: after a crash in between the round ends quietly
                // instead of asking, and paying, twice.
                if FILE.change(&engine.data, |state| { state.rounds.insert(conversation.clone(), round.clone()); Ok(()) }).is_err() {
                    continue;
                }
                if let Err(error) = engine.hand_back(&conversation, &note, agents) {
                    eprintln!("consilium: the second step of a round was not started: {error}");
                }
                tell(engine);
            }
            Next::End(note) => {
                round.phase = Phase::Over;
                let saved = FILE.change(&engine.data, |state| {
                    state.rounds.remove(&conversation);
                    state.over.push(round.clone());
                    let extra = state.over.len().saturating_sub(KEPT);
                    state.over.drain(..extra);
                    Ok(())
                });
                if let (Ok(()), Some(note)) = (saved, note) {
                    let _ = engine.note(&conversation, &note);
                }
                tell(engine);
            }
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct View {
    pub preset: Option<Preset>,
    pub round: Option<Round>,
    /// Finished rounds of this conversation, the newest first.
    pub over: Vec<Round>,
    /// Over all conversations: drafts that were checked, and those that passed as they were.
    pub audited: u32,
    pub passed: u32,
}

fn view(engine: &Engine, conversation: Option<&str>) -> View {
    let state = FILE.read(&engine.data);
    let checked = |agreed: bool| state.over.iter().filter(|round| round.what == What::Audit && round.agreed == Some(agreed)).count() as u32;
    View {
        preset: conversation.and_then(|id| state.presets.get(id).copied()),
        round: conversation.and_then(|id| state.rounds.get(id).cloned()),
        over: state.over.iter().rev().filter(|round| Some(round.conversation.as_str()) == conversation).cloned().collect(),
        audited: checked(true) + checked(false), passed: checked(true),
    }
}

#[tauri::command]
pub async fn council_rounds_view(state: tauri::State<'_, crate::AppState>, conversation: Option<String>) -> Result<View, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || Ok(view(&engine, conversation.as_deref()))).await
}

#[tauri::command]
pub async fn council_rounds_ideas(state: tauri::State<'_, crate::AppState>, conversation: String, topic: String, agents: Vec<String>) -> Result<Round, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || start(&engine, &conversation, &topic, &agents)).await
}

/// Gives up the round under way. An answer that is being written is not stopped by it.
#[tauri::command]
pub async fn council_rounds_stop(state: tauri::State<'_, crate::AppState>, conversation: String) -> Result<(), String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        FILE.change(&engine.data, |state| { state.rounds.remove(&conversation); Ok(()) })?;
        tell(&engine);
        Ok(())
    }).await
}

/// Sets how this chat shares its work; None is the ordinary way.
#[tauri::command]
pub async fn council_rounds_preset(state: tauri::State<'_, crate::AppState>, conversation: String, preset: Option<Preset>) -> Result<(), String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || set_preset(&engine, &conversation, preset)).await
}

/// In the copy of a linked computer's chat only this computer's own cloud AIs can be kept out. A
/// round is run by the computer the chat belongs to.
fn settable(copy: bool, preset: Option<Preset>) -> Result<(), String> {
    if copy && matches!(preset, Some(Preset::DraftAudit | Preset::Consensus)) {
        return Err("This conversation belongs to another computer. Here it can only be set to offline only.".into());
    }
    Ok(())
}

fn set_preset(engine: &Engine, conversation: &str, preset: Option<Preset>) -> Result<(), String> {
    if !crate::features::is_on(&engine.data, PRESETS) {
        return Err("Ways to share the work are switched off.".into());
    }
    settable(crate::peer_sync::is_mirror(conversation), preset)?;
    engine.store.meta(conversation)?;
    FILE.change(&engine.data, |state| {
        match preset {
            Some(preset) => state.presets.insert(conversation.into(), preset),
            None => state.presets.remove(conversation),
        };
        Ok(())
    })?;
    tell(engine);
    Ok(())
}

/// A deleted conversation takes its topics, ideas and preset along.
pub(crate) fn forget_conversation(data: &Path, conversation: &str) {
    let state = FILE.read(data);
    if state.presets.contains_key(conversation) || state.rounds.contains_key(conversation) || state.over.iter().any(|round| round.conversation == conversation) {
        let _ = FILE.change(data, |state| {
            state.presets.remove(conversation);
            state.rounds.remove(conversation);
            state.over.retain(|round| round.conversation != conversation);
            Ok(())
        });
    }
}

#[cfg(test)]
#[path = "council_rounds_tests.rs"]
mod tests;
