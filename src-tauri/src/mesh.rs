//! Linked computers as one pool of machines: each says how it is doing, and a local AI's answer
//! can be moved to one that is doing better.
//!
//! Three switches, each on the computer it speaks for:
//! - `device_power`: this computer tells the linked ones its battery, heat, power and graphics
//!   memory. Without it they only learn whether it takes work and whether it votes.
//! - `mesh_lend`: linked computers may move answers of local AIs here by themselves. This computer
//!   still refuses while it is strained itself, and takes one moved answer at a time.
//! - `mesh_route`: this computer moves answers away while it is strained or busy.
//!
//! So a move needs the word of both sides. A computer the person chose for a model in Settings
//! always wins over a move: `peer_model::selected_peer` is asked first.
//!
//! The words travel in the heartbeat, under `mesh`: older versions ignore it, nothing is queued for
//! a computer that is away, and what a computer said is forgotten ten seconds after it falls
//! silent. The questions, instructions and answers of a moved turn use the way that already
//! exists for a model on a chosen computer (`peer_model`).

use crate::device_power::{Heat, Reading};
use crate::engine::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

pub const POWER: &str = "device_power";
pub const LEND: &str = "mesh_lend";
pub const ROUTE: &str = "mesh_route";
const FILE: &str = "mesh.json";
/// The heartbeat comes every second and a half. Past this a computer's words are old.
const FRESH: Duration = crate::hivemind_status::PEER_FRESH;
/// How often the sensors are read. Some are small programs.
const READ_EVERY: Duration = Duration::from_secs(30);
/// Moves kept for the window. They are not written to disk.
const MOVES: usize = 40;

/// What a computer says of itself.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Word {
    /// None: that computer keeps it to itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reading: Option<Reading>,
    /// It takes moved work at this moment.
    #[serde(default)]
    pub lends: bool,
    /// It takes part in votes (`fleet_votes`).
    #[serde(default)]
    pub votes: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    Battery,
    Saver,
    Heat,
    /// A local AI is already answering here.
    Busy,
}

impl Why {
    fn id(self) -> &'static str {
        match self { Why::Battery => "battery", Why::Saver => "saver", Why::Heat => "heat", Why::Busy => "busy" }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// On battery, work is moved away from this level down. 100: whenever it runs on battery.
    #[serde(default = "half")]
    pub battery_below: u8,
}

fn half() -> u8 { 50 }

impl Default for Settings {
    fn default() -> Self { Self { battery_below: half() } }
}

/// Why a computer in this state should not take on more work. What is not known is no reason: it
/// is shown as not known instead.
pub fn strain(reading: &Reading, settings: Settings) -> Option<Why> {
    if reading.heat == Heat::Hot { return Some(Why::Heat); }
    if reading.supply.on_battery == Some(true) {
        if reading.supply.saver == Some(true) { return Some(Why::Saver); }
        // A battery whose level nobody knows is treated as a low one.
        if reading.supply.percent.is_none_or(|percent| percent <= settings.battery_below) { return Some(Why::Battery); }
    }
    None
}

/// A linked computer that could take an answer.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub node: String,
    pub word: Word,
    /// From `hivemind_status`: true only when it said so itself.
    pub idle: bool,
    pub free_memory_mb: Option<u64>,
}

/// The computer an answer is moved to: one that takes work now and is not strained. Idle ones come
/// first, then those on mains, then cooler ones, then the one with more free memory. Every
/// computer chooses the same from the same facts.
pub fn choose(candidates: &[Candidate], settings: Settings) -> Option<&Candidate> {
    candidates.iter()
        .filter(|one| one.word.lends && one.word.reading.as_ref().is_none_or(|reading| strain(reading, settings).is_none()))
        .min_by_key(|one| {
            let reading = one.word.reading.as_ref();
            (
                !one.idle,
                reading.and_then(|reading| reading.supply.on_battery) != Some(false),
                match reading.map(|reading| reading.heat) { Some(Heat::Normal) => 0, Some(Heat::Warm) => 1, _ => 2 },
                std::cmp::Reverse(one.free_memory_mb.unwrap_or(0)),
                one.node.clone(),
            )
        })
}

#[derive(Debug, Clone, Serialize)]
pub struct Move {
    pub at: u64,
    pub agent: String,
    pub node: String,
    pub why: Why,
    /// None while it runs. False: it did not work there, and this computer answered after all.
    pub worked: Option<bool>,
    pub took_ms: Option<u64>,
}

#[derive(Default)]
struct State {
    /// Set by the watcher, which only the window starts: the terminal command moves nothing.
    data: Option<std::path::PathBuf>,
    said: Option<Word>,
    reading: Option<(Reading, Instant)>,
    route: bool,
    settings: Settings,
    peers: HashMap<String, (Word, Instant)>,
    moves: VecDeque<Move>,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(Mutex::default);
/// Answers of local AIs running on this computer, those for linked ones left out.
static ANSWERING: AtomicUsize = AtomicUsize::new(0);

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

fn settings(data: &Path) -> Settings {
    crate::saved::read_to_show(&data.join(FILE))
}

/// Watches the sensors while any of the switches is on, and decides what the next heartbeat says.
pub fn step(engine: &Arc<Engine>, _first: bool) {
    let on = |id| crate::features::is_on(&engine.data, id);
    let (power, lend, route, votes) = (on(POWER), on(LEND), on(ROUTE), on(crate::fleet_votes::SWITCH));
    if !(power || lend || route || votes) {
        let spoke = {
            let mut state = state();
            let spoke = state.said.take().is_some() || state.route;
            (state.route, state.reading) = (false, None);
            spoke
        };
        if spoke { engine.ui.signal("mesh/changed", &json!({})); }
        return;
    }
    let old = state().reading.clone().filter(|(_, at)| at.elapsed() < READ_EVERY);
    let reading = match old {
        Some((reading, _)) => reading,
        None => crate::device_power::read(),
    };
    let settings = settings(&engine.data);
    let word = Word {
        lends: lend && strain(&reading, settings).is_none() && crate::peer_model::moved_here() == 0,
        votes,
        reading: power.then(|| reading.clone()),
    };
    let mut state = state();
    if state.reading.as_ref().is_none_or(|(_, at)| at.elapsed() >= READ_EVERY) { state.reading = Some((reading, Instant::now())); }
    state.data = Some(engine.data.clone());
    (state.route, state.settings) = (route, settings);
    state.peers.retain(|_, (_, at)| at.elapsed() < FRESH);
    let changed = state.said.as_ref() != Some(&word);
    state.said = Some(word);
    drop(state);
    if changed { engine.ui.signal("mesh/changed", &json!({})); }
}

/// What this computer says in its heartbeat. Null while every switch is off.
pub fn heartbeat() -> Value {
    let state = state();
    let Some((word, data)) = state.said.as_ref().zip(state.data.as_ref()) else { return Value::Null };
    // A switch that was just turned off counts at once, not at the watcher's next look.
    let mut word = word.clone();
    if !crate::features::is_on(data, POWER) { word.reading = None; }
    word.lends &= crate::features::is_on(data, LEND);
    word.votes &= crate::features::is_on(data, crate::fleet_votes::SWITCH);
    serde_json::to_value(word).unwrap_or_default()
}

/// The `mesh` part of a linked computer's heartbeat. The link has already checked who sent it.
pub fn heard(node: &str, said: Option<&Value>) {
    let word = said.filter(|value| value.is_object()).and_then(|value| serde_json::from_value::<Word>(value.clone()).ok());
    let mut state = state();
    match word {
        Some(mut word) => {
            word.reading = word.reading.map(Reading::bounded);
            state.peers.insert(node.to_string(), (word, Instant::now()));
        }
        None => { state.peers.remove(node); }
    }
}

/// What a connected computer last said, while that is fresh.
pub fn word_of(node: &str) -> Option<Word> {
    state().peers.get(node).filter(|(_, at)| at.elapsed() < FRESH).map(|(word, _)| word.clone())
}

/// Whether a moved answer may run here now. Asked again when it arrives: things may have changed
/// since the heartbeat, and a switch that is off now is off.
pub fn takes_work() -> bool {
    let state = state();
    let Some(data) = &state.data else { return false };
    crate::features::is_on(data, LEND)
        && state.reading.as_ref().is_some_and(|(reading, _)| strain(reading, state.settings).is_none())
}

/// Counts a local AI's answer on this computer for as long as it is kept.
pub struct Answering(());

impl Answering {
    pub fn here() -> Self {
        ANSWERING.fetch_add(1, Ordering::SeqCst);
        Answering(())
    }
}

impl Drop for Answering {
    fn drop(&mut self) {
        ANSWERING.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Why an answer that starts now should be moved, and to which computer.
fn wanted(agent: &str, model: &str) -> Option<(String, Why)> {
    // The person's own choice of a computer, this one included, is not second-guessed.
    if crate::customai::model_host(agent).is_some() { return None; }
    let (settings, why) = {
        let state = state();
        let data = state.data.as_ref()?;
        if !state.route || !crate::features::is_on(data, ROUTE) { return None; }
        let strained = state.reading.as_ref().and_then(|(reading, _)| strain(reading, state.settings));
        (state.settings, strained.or_else(|| (ANSWERING.load(Ordering::SeqCst) > 0).then_some(Why::Busy))?)
    };
    let link = crate::link_handle()?;
    let (models, resources) = (crate::peer_sync::peer_model_capabilities(), crate::peer_sync::peer_resources());
    let now = Instant::now();
    let candidates: Vec<Candidate> = link.hivemind_peers().into_iter().filter(|peer| peer.connected).filter_map(|peer| {
        let (idle, node) = (peer.state(now) == crate::hivemind_status::State::Idle, peer.node);
        models.get(&node)?.iter().any(|one| one.agent == agent && one.model == model).then_some(())?;
        Some(Candidate {
            word: word_of(&node)?,
            idle,
            free_memory_mb: resources.get(&node).and_then(|one| one.available_memory_mb),
            node,
        })
    }).collect();
    let chosen = choose(&candidates, settings)?;
    // Moving away from a computer that is only busy makes sense to one that is not.
    (why != Why::Busy || chosen.idle).then(|| (chosen.node.clone(), why))
}

type Answer = (String, Option<crate::store::TokenUsage>, String);

/// Has a linked computer write a local AI's answer, when this one is strained or busy and another
/// takes work, and that computer's name. None: it is to be written here, also when the move did
/// not work out.
pub async fn moved(
    agent: &str, model: &str, system: &str, prompt: &str, cancel: &CancellationToken, timeout: Duration,
) -> Option<(Result<Answer, String>, String)> {
    let (node, why) = wanted(agent, model)?;
    let started = crate::store::now_ms();
    begin(Move { at: started, agent: agent.into(), node: node.clone(), why, worked: None, took_ms: None });
    let result = crate::peer_model::run_moved(&node, agent, model, system, prompt, cancel, timeout).await;
    let worked = result.is_ok();
    let took_ms = crate::store::now_ms().saturating_sub(started);
    let data = {
        let mut state = state();
        if let Some(one) = state.moves.iter_mut().find(|one| one.at == started && one.node == node && one.agent == agent) {
            (one.worked, one.took_ms) = (Some(worked), Some(took_ms));
        }
        state.data.clone()
    };
    if let Some(data) = data {
        crate::turn_facts::record(&data, "mesh_move", json!({ "agent": agent, "node": node, "why": why.id(), "worked": worked, "ms": took_ms }));
    }
    let name = crate::link_handle().map(|link| link.peer_name(&node)).filter(|name| !name.trim().is_empty()).unwrap_or(node);
    match result {
        Ok(answer) => Some((Ok(answer), name)),
        Err(why) if cancel.is_cancelled() => Some((Err(why), name)),
        // The person did not choose that computer, so its trouble is not theirs: it is done here.
        Err(why) => { eprintln!("[consilium] an answer moved to a linked computer did not work there: {why}"); None }
    }
}

fn begin(one: Move) {
    let mut state = state();
    state.moves.push_front(one);
    state.moves.truncate(MOVES);
}

#[derive(Serialize)]
pub struct Computer {
    node: String,
    name: String,
    connected: bool,
    /// None: its version does not say, or every switch there is off.
    word: Option<Word>,
    strain: Option<Why>,
    /// The local models both computers have under the same name.
    models: Vec<String>,
    cores: Option<usize>,
    total_memory_mb: Option<u64>,
    free_memory_mb: Option<u64>,
}

#[derive(Serialize)]
pub struct View {
    name: String,
    here: Reading,
    strain: Option<Why>,
    lends: bool,
    answering: usize,
    settings: Settings,
    computers: Vec<Computer>,
    moves: Vec<Move>,
}

fn view(engine: &Arc<Engine>) -> View {
    let settings = settings(&engine.data);
    let recent = state().reading.clone().filter(|(_, at)| at.elapsed() < READ_EVERY).map(|(reading, _)| reading);
    // Shown on this computer only, so no switch is needed to look.
    let here = recent.unwrap_or_else(crate::device_power::read);
    let own: Vec<_> = crate::customai::local_model_capabilities();
    let (models, resources) = (crate::peer_sync::peer_model_capabilities(), crate::peer_sync::peer_resources());
    let computers = crate::link_handle().map(|link| link.status().peers).unwrap_or_default().into_iter().map(|peer| {
        let word = peer.connected.then(|| word_of(&peer.node_id)).flatten();
        let machine = resources.get(&peer.node_id);
        Computer {
            strain: word.as_ref().and_then(|word| strain(word.reading.as_ref()?, settings)),
            word,
            models: models.get(&peer.node_id).into_iter().flatten()
                .filter(|theirs| own.iter().any(|ours| ours.agent == theirs.agent && ours.model == theirs.model))
                .map(|one| one.model.clone()).collect(),
            cores: machine.map(|one| one.cores),
            total_memory_mb: machine.map(|one| one.total_memory_mb),
            free_memory_mb: machine.and_then(|one| one.available_memory_mb),
            name: peer.name, connected: peer.connected, node: peer.node_id,
        }
    }).collect();
    let state = state();
    View {
        name: crate::prompt::here_slug(), strain: strain(&here, settings), here, settings, computers,
        lends: state.said.as_ref().is_some_and(|word| word.lends),
        answering: ANSWERING.load(Ordering::SeqCst),
        moves: state.moves.iter().cloned().collect(),
    }
}

#[tauri::command]
pub async fn mesh_view(state: tauri::State<'_, crate::AppState>) -> Result<View, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || Ok(view(&engine))).await
}

#[tauri::command]
pub async fn mesh_settings(state: tauri::State<'_, crate::AppState>, settings: Settings) -> Result<(), String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || save_settings(&engine, settings)).await
}

fn save_settings(engine: &Arc<Engine>, settings: Settings) -> Result<(), String> {
    if !(5..=100).contains(&settings.battery_below) {
        return Err("Choose a battery level from 5 to 100 percent.".into());
    }
    let bytes = serde_json::to_vec_pretty(&settings).map_err(|e| e.to_string())?;
    crate::store::write_atomic(&engine.data.join(FILE), &bytes).map_err(|e| format!("The level could not be saved: {e}"))?;
    state().settings = settings;
    engine.ui.signal("mesh/changed", &json!({}));
    Ok(())
}

#[cfg(test)]
#[path = "mesh_tests.rs"]
pub(crate) mod tests;
