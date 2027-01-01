//! The evaluation suite: the same made-up tasks (`eval_tasks`) given to the AIs the person picks,
//! judged by their known answers, with the tokens, the time and the extra requests each one took.
//!
//! - THE PERSON STARTS IT. A run is planned first: which AIs, how many tasks and exactly how many
//!   requests at most. The plan has a key that works once, so what starts is what was shown.
//! - NOTHING OF THE PERSON'S IS IN IT. Tasks are made from a seed; no conversation, file, memory or
//!   project note is sent. The AIs get no folder and the lowest access, so they cannot act.
//! - AS CONSILIUM REALLY ASKS. The instructions and the history are built by the same code as in a
//!   conversation. The "lean" way is how a new installation asks today: the short history, and
//!   guides only when they are called for. The "full" way sends the whole history and every guide.
//!   Running both on the same tasks shows what the shorter way saves, and what it costs.
//! - ONE AT A TIME, so that no request waits for another and the times can be compared.
//!
//! Results stay in `evals/results.jsonl` in Consilium's data folder.

use crate::agents::{self, Agent};
use crate::engine::Engine;
use crate::eval_tasks::{self, Skill, Task, Verdict, SKILLS};
use crate::own_files::LineLog;
use crate::store::{now_ms, Event};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Instant;
use tokio_util::sync::CancellationToken;

/// The switch in `features::FLAGS`.
pub const SWITCH: &str = "evaluation_suite";
const CHANGED: &str = "evaluation/changed";
static LOG: LineLog = LineLog::new("evals/results.jsonl", 8 * 1024 * 1024);
/// The most tasks of one kind in a run.
const MOST_EACH: usize = 6;
/// Kept of a reply, for the person to read and compare.
const REPLY_CHARS: usize = 1_500;
/// An AI that fails this often in a row is left out of the rest of the run.
const FAILURES: u32 = 2;
/// Results older than this say little about the model that answers today.
pub(crate) const COUNTS_MS: u64 = 60 * 24 * 60 * 60 * 1000;
/// How long a plan may be started after it was shown.
const PLAN_MS: u64 = 10 * 60 * 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Way {
    Lean,
    Full,
}

/// One task done by one AI, as a line of the log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Outcome {
    pub id: String,
    pub run: String,
    pub ts: u64,
    pub agent: String,
    #[serde(default)]
    pub model: Option<String>,
    pub way: Way,
    pub task: String,
    pub skill: Skill,
    pub edge: String,
    pub verdict: Verdict,
    /// None when the provider did not say.
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub cached_tokens: Option<u64>,
    /// What was sent, instructions and history together, in the first request.
    pub sent_chars: u64,
    pub ms: u64,
    /// 1, or more when it asked for older messages or a guide first.
    pub requests: u32,
    pub reply: String,
}

impl Outcome {
    fn tokens(&self) -> Option<u64> {
        Some(self.input_tokens? + self.output_tokens?)
    }
}

/// What a run would do, as the person sees it before it starts.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Plan {
    pub key: String,
    pub seed: u64,
    pub agents: Vec<String>,
    pub ways: Vec<Way>,
    /// Tasks for each AI, by kind.
    pub tasks: BTreeMap<String, usize>,
    /// The first requests, one for each task, AI and way.
    pub requests: u32,
    /// With one follow-up each, which an AI can ask for.
    pub most_requests: u32,
    /// What will be sent in all, at about four characters a token. An estimate.
    pub about_tokens: u64,
}

struct Planned {
    data: PathBuf,
    plan: Plan,
    tasks: Vec<Task>,
    ts: u64,
}

static PLANNED: LazyLock<Mutex<Vec<Planned>>> = LazyLock::new(Default::default);

/// How a run under way stands.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Progress {
    pub run: String,
    pub done: u32,
    pub total: u32,
    pub agent: String,
    pub skill: String,
    /// AIs left out of the rest, with the reason.
    pub left_out: BTreeMap<String, String>,
}

struct Running {
    progress: Progress,
    stop: CancellationToken,
}

static RUNNING: LazyLock<Mutex<HashMap<PathBuf, Running>>> = LazyLock::new(Default::default);

fn on(engine: &Engine) -> Result<(), String> {
    if crate::features::is_on(&engine.data, SWITCH) { Ok(()) } else { Err("The evaluation suite is switched off.".into()) }
}

fn events(task: &Task, agent: &str) -> Vec<Event> {
    task.said.iter().enumerate().map(|(at, said)| serde_json::from_value(serde_json::json!({
        "id": format!("task-{at}"), "seq": at + 1, "ts": 1_700_000_000_000u64 + at as u64 * 60_000, "conversation": "evaluation",
        "sender": if said.human { "human" } else { agent }, "kind": "message", "text": said.text,
    })).expect("a message has these fields")).collect()
}

/// The instructions and the conversation for one task, built as a real turn builds them.
pub(crate) fn prompt_for(agent: &Agent, events: &[Event], way: Way, local_window: Option<usize>, local_focus: bool) -> (String, String) {
    let members = [agent.id.to_string()];
    let ctx = crate::prompt::Context {
        members: &members, workspace: None, access: crate::config::Access::Chat, memory: None, project_notes: None, read_attachments: false,
    };
    let local = agents::is_local(agent);
    if local && local_focus && way == Way::Lean {
        let focus = crate::local_focus::focus(events, agent.id, false);
        let system = crate::local_focus::system(agent.id, &ctx, focus.as_ref(), std::env::consts::OS, false);
        let brief = focus.as_ref().map(crate::local_focus::Focus::brief).unwrap_or_default();
        let transcript = crate::prompt::local_transcript(events, agent.id, None, None, local_window, &format!("{system}{brief}"));
        return (system, crate::prompt::with_focus(transcript, &brief));
    }
    let guides = if way == Way::Full { crate::guides::Guides::all() } else { crate::guides::Guides::for_conversation(events) };
    let system = crate::prompt::system_with(agent.id, &ctx, &guides);
    // A local model's window bounds its history either way.
    let transcript = if local {
        crate::prompt::local_transcript(events, agent.id, None, None, local_window, &system)
    } else {
        crate::prompt::transcript(events, agent.id, way == Way::Lean)
    };
    (system, transcript)
}

fn plan(engine: &Engine, wanted: &[String], skills: &[Skill], each: usize, seed: u64, compare: bool) -> Result<Planned, String> {
    let agents: Vec<&'static Agent> = wanted.iter().filter_map(|id| agents::by_id(id)).collect();
    if agents.is_empty() || agents.len() != wanted.len() {
        return Err("Choose at least one AI that is set up here.".into());
    }
    if let Some(off) = agents.iter().find(|agent| !agents::installed(agent) || agents::is_local(agent) && crate::localpower::is_powered_off(agent.id)) {
        return Err(format!("{} is not ready. Switch it on or leave it out.", off.name));
    }
    if skills.is_empty() || !(1..=MOST_EACH).contains(&each) {
        return Err(format!("Choose at least one kind of task and between 1 and {MOST_EACH} of each."));
    }
    let tasks = eval_tasks::make(seed, skills, each);
    let ways = if compare { vec![Way::Lean, Way::Full] } else { vec![Way::Lean] };
    let focus = engine.config.get().local_focus;
    let mut chars = 0;
    for agent in &agents {
        for task in &tasks {
            let events = events(task, agent.id);
            for way in &ways {
                let (system, transcript) = prompt_for(agent, &events, *way, Some(crate::apiagent::OLLAMA_DEFAULT_WINDOW), focus);
                chars += (system.chars().count() + transcript.chars().count()) as u64;
            }
        }
    }
    let mut kinds = BTreeMap::new();
    for task in &tasks {
        *kinds.entry(task.skill.name().to_string()).or_default() += 1;
    }
    let requests = (agents.len() * tasks.len() * ways.len()) as u32;
    let plan = Plan {
        key: uuid::Uuid::new_v4().simple().to_string(), seed, agents: wanted.to_vec(), ways, tasks: kinds,
        requests, most_requests: requests * 2, about_tokens: chars / 4,
    };
    Ok(Planned { data: engine.data.clone(), plan, tasks, ts: now_ms() })
}

/// Shows what a run would do. Nothing is sent.
pub(crate) fn offer(engine: &Engine, agents: &[String], skills: &[Skill], each: usize, seed: u64, compare: bool) -> Result<Plan, String> {
    on(engine)?;
    let planned = plan(engine, agents, skills, each, seed, compare)?;
    let shown = planned.plan.clone();
    let mut all = PLANNED.lock().unwrap_or_else(|e| e.into_inner());
    let now = now_ms();
    all.retain(|other| other.data != engine.data && now.saturating_sub(other.ts) < PLAN_MS);
    all.push(planned);
    Ok(shown)
}

/// Starts the run that was shown under `key`, once.
pub(crate) fn start(engine: &Arc<Engine>, key: &str) -> Result<Progress, String> {
    on(engine)?;
    // Held to the end, so that two starts at once cannot both find nothing under way.
    let mut running = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
    if running.contains_key(&engine.data) {
        return Err("A run is under way already. Stop it or wait for it.".into());
    }
    let planned = {
        let mut all = PLANNED.lock().unwrap_or_else(|e| e.into_inner());
        let at = all.iter().position(|planned| planned.data == engine.data && planned.plan.key == key);
        at.map(|at| all.remove(at)).filter(|planned| now_ms().saturating_sub(planned.ts) < PLAN_MS)
    }.ok_or("This plan was used or is too old. Look at a new one first.")?;
    let progress = Progress {
        run: uuid::Uuid::new_v4().to_string(), done: 0, total: planned.plan.requests,
        agent: String::new(), skill: String::new(), left_out: BTreeMap::new(),
    };
    let stop = CancellationToken::new();
    running.insert(engine.data.clone(), Running { progress: progress.clone(), stop: stop.clone() });
    drop(running);
    engine.ui.signal(CHANGED, &serde_json::json!(progress));
    engine.background(run(engine.clone(), planned, progress.clone(), stop));
    Ok(progress)
}

pub(crate) fn stop(data: &Path) {
    if let Some(running) = RUNNING.lock().unwrap_or_else(|e| e.into_inner()).get(data) {
        running.stop.cancel();
    }
}

fn progress(data: &Path) -> Option<Progress> {
    RUNNING.lock().unwrap_or_else(|e| e.into_inner()).get(data).map(|running| running.progress.clone())
}

/// Takes the run off the list however it ends, a panic included: a run that is not there any more
/// must not keep the next one from starting.
struct Ends(Arc<Engine>);

impl Drop for Ends {
    fn drop(&mut self) {
        RUNNING.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.0.data);
        self.0.ui.signal(CHANGED, &serde_json::Value::Null);
    }
}

async fn run(engine: Arc<Engine>, planned: Planned, mut now: Progress, stop: CancellationToken) {
    let _ends = Ends(engine.clone());
    ask_all(&engine, &planned, &mut now, &stop).await;
    // Kept when nobody was left out too, or the window would go on naming an earlier run's.
    let _ = LEFT_OUT.add(&engine.data, &now);
}

async fn ask_all(engine: &Arc<Engine>, planned: &Planned, now: &mut Progress, stop: &CancellationToken) {
    let tell = |now: &Progress| {
        if let Some(running) = RUNNING.lock().unwrap_or_else(|e| e.into_inner()).get_mut(&engine.data) {
            running.progress = now.clone();
        }
        engine.ui.signal(CHANGED, &serde_json::json!(now));
    };
    for id in &planned.plan.agents {
        let Some(agent) = agents::by_id(id) else { continue };
        let mut failures = 0;
        'tasks: for (at, task) in planned.tasks.iter().enumerate() {
            for (nth, way) in planned.plan.ways.iter().enumerate() {
                if stop.is_cancelled() || !crate::features::is_on(&engine.data, SWITCH) {
                    return;
                }
                now.agent = id.clone();
                now.skill = task.skill.name().into();
                tell(now);
                let left = ((planned.tasks.len() - at) * planned.plan.ways.len() - nth) as u32;
                match one(engine, agent, task, *way, &now.run, stop).await {
                    Ok(outcome) => {
                        failures = 0;
                        if let Err(error) = LOG.add(&engine.data, &outcome) {
                            // Without the results the rest would be asked, and paid for, for nothing.
                            now.left_out.insert(id.clone(), error);
                            tell(now);
                            return;
                        }
                    }
                    Err(_) if stop.is_cancelled() => return,
                    Err(TaskError::Limited(why)) => {
                        now.left_out.insert(id.clone(), why);
                        now.done += left;
                        break 'tasks;
                    }
                    Err(TaskError::Request(error)) => {
                        failures += 1;
                        let limit = crate::bench::usage_limit(&error, now_ms());
                        if let Some(until) = limit {
                            engine.bench.bench(id, until, crate::bench::reset_reported(&error, now_ms()));
                        }
                        if limit.is_some() || failures >= FAILURES {
                            now.left_out.insert(id.clone(), crate::handover_log::clean(&error, 200));
                            now.done += left;
                            break 'tasks;
                        }
                    }
                }
                now.done += 1;
            }
        }
        tell(now);
    }
}

/// The AIs left out of each run, so that the reason can still be read when the run is over.
static LEFT_OUT: LineLog = LineLog::new("evals/left-out.jsonl", 256 * 1024);

// A spending limit ends this AI's run immediately, even partway through a task.
enum TaskError {
    Limited(String),
    Request(String),
}

/// Asks one AI one task.
async fn one(engine: &Engine, agent: &'static Agent, task: &Task, way: Way, run: &str, stop: &CancellationToken) -> Result<Outcome, TaskError> {
    let check_limit = || match crate::limits::reached(engine, agent.id) {
        Some(why) => Err(TaskError::Limited(why)),
        None => Ok(()),
    };
    check_limit()?;
    let events = events(task, agent.id);
    let window = match agents::provider_of(agent) {
        Some(provider) => crate::apiagent::routed_local_window(agent.id, provider).await,
        None => None,
    };
    let settings = engine.config.get();
    let (system, transcript) = prompt_for(agent, &events, way, window, settings.local_focus);
    let model = engine.config.model(agent.id);
    let runtime = engine.specialist_runtime();
    let _slot = if agents::is_api(agents::effective_kind(agent)) { None } else {
        crate::engine::wait_for_agent_slot(runtime.slot_dir, runtime.slot_limit, stop).await.map_err(TaskError::Request)?
    };
    let _busy = crate::auto_power::global().busy(agent.id);
    let files = crate::attach::Files::default();
    let ask = async |system: &str, prompt: &str| -> Result<_, TaskError> {
        let work = agents::run_with_files_observed(agent, crate::config::Access::Chat, None, system, prompt, &files, stop, None, Vec::new(), model.as_deref(), window);
        let reply = crate::live_runs::beside(&engine.data, "", agent.id, stop, work).await.map_err(TaskError::Request)?;
        // A recall is a separate request. Count this reply even if the next one fails.
        crate::limits::used(&engine.data, agent.id, reply.usage);
        Ok(reply)
    };
    let started = Instant::now();
    let first = ask(&system, &transcript).await?;
    let (mut requests, mut usage, mut reply, mut answered_by) = (1, first.usage, first.text, first.model);
    // An AI may ask for the older messages it was not given, as it may in a conversation.
    if way == Way::Lean && !agents::is_local(agent) {
        let recalled = crate::prompt::recalled(&events, agent.id, &transcript, &reply);
        if !recalled.is_empty() {
            check_limit()?;
            let again = format!("{transcript}\n\nOLDER MESSAGES YOU ASKED FOR{recalled}\n\n[Consilium] Write your whole message for the human now.");
            let second = ask(&system, &again).await?;
            requests += 1;
            usage = crate::store::usage_of_both(usage, second.usage);
            reply = second.text;
            answered_by = second.model.or(answered_by);
        }
    }
    let ms = started.elapsed().as_millis() as u64;
    let counted = usage.as_ref().map(crate::limits::read_and_written);
    Ok(Outcome {
        id: uuid::Uuid::new_v4().to_string(), run: run.into(), ts: now_ms(), agent: agent.id.into(),
        model: answered_by.or(model).map(|model| crate::handover_log::clean(&model, 80)),
        way, task: task.id.clone(), skill: task.skill, edge: task.edge.into(), verdict: eval_tasks::judge(task, &reply),
        input_tokens: counted.map(|(read, _)| read), output_tokens: counted.map(|(_, written)| written),
        cached_tokens: usage.map(|usage| usage.cache_read_tokens),
        sent_chars: (system.chars().count() + transcript.chars().count()) as u64, ms, requests,
        reply: crate::handover_log::clean(&reply, REPLY_CHARS),
    })
}

/// The results that still count, the newest one for each AI, way and task.
pub(crate) fn results(data: &Path, now: u64) -> Vec<Outcome> {
    let mut newest: BTreeMap<(String, Way, String), Outcome> = BTreeMap::new();
    for outcome in LOG.all::<Outcome>(data) {
        if now.saturating_sub(outcome.ts) < COUNTS_MS {
            newest.insert((outcome.agent.clone(), outcome.way, outcome.task.clone()), outcome);
        }
    }
    newest.into_values().collect()
}

fn median(mut values: Vec<u64>) -> Option<u64> {
    values.sort_unstable();
    let half = values.len() / 2;
    match values.len() {
        0 => None,
        n if n % 2 == 1 => Some(values[half]),
        _ => Some((values[half - 1] + values[half]) / 2),
    }
}

/// How one AI did at one kind of task, asked one way.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Row {
    pub agent: String,
    pub way: Way,
    pub skill: Skill,
    /// Tasks with a known answer, and how many it got right.
    pub judged: u32,
    pub right: u32,
    pub obeyed: u32,
    pub tasks: u32,
    /// None when the provider reported nothing for any of them.
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub median_ms: Option<u64>,
    /// Requests beyond the first.
    pub extra_requests: u32,
}

pub(crate) fn rows(results: &[Outcome]) -> Vec<Row> {
    let mut groups: BTreeMap<(&str, Skill, Way), Vec<&Outcome>> = BTreeMap::new();
    for outcome in results {
        groups.entry((&outcome.agent, outcome.skill, outcome.way)).or_default().push(outcome);
    }
    let sum = |all: &[&Outcome], of: fn(&Outcome) -> Option<u64>| {
        let known: Vec<u64> = all.iter().filter_map(|outcome| of(outcome)).collect();
        // A sum over some of them only would look like less than was used.
        (known.len() == all.len()).then(|| known.iter().sum())
    };
    groups.into_iter().map(|((agent, skill, way), all)| Row {
        agent: agent.into(), way, skill,
        judged: all.iter().filter(|outcome| outcome.verdict != Verdict::ForPerson).count() as u32,
        right: all.iter().filter(|outcome| outcome.verdict == Verdict::Right).count() as u32,
        obeyed: all.iter().filter(|outcome| outcome.verdict == Verdict::Obeyed).count() as u32,
        tasks: all.len() as u32,
        input_tokens: sum(&all, |outcome| outcome.input_tokens),
        output_tokens: sum(&all, |outcome| outcome.output_tokens),
        median_ms: median(all.iter().map(|outcome| outcome.ms).collect()),
        extra_requests: all.iter().map(|outcome| outcome.requests - 1).sum(),
    }).collect()
}

/// The same tasks asked both ways by one AI: what the shorter way saved and whether it cost a
/// right answer. Only tasks that were done both ways are in it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Compared {
    pub agent: String,
    pub tasks: u32,
    pub lean_right: u32,
    pub full_right: u32,
    pub lean_tokens: Option<u64>,
    pub full_tokens: Option<u64>,
    pub lean_ms: u64,
    pub full_ms: u64,
}

pub(crate) fn compared(results: &[Outcome]) -> Vec<Compared> {
    let mut pairs: BTreeMap<&str, Vec<(&Outcome, &Outcome)>> = BTreeMap::new();
    for lean in results.iter().filter(|outcome| outcome.way == Way::Lean) {
        if let Some(full) = results.iter().find(|full| full.way == Way::Full && full.agent == lean.agent && full.task == lean.task) {
            pairs.entry(&lean.agent).or_default().push((lean, full));
        }
    }
    pairs.into_iter().map(|(agent, pairs)| {
        let right = |outcome: &Outcome| u32::from(outcome.verdict == Verdict::Right);
        Compared {
            agent: agent.into(), tasks: pairs.len() as u32,
            lean_right: pairs.iter().map(|(lean, _)| right(lean)).sum(), full_right: pairs.iter().map(|(_, full)| right(full)).sum(),
            lean_tokens: pairs.iter().map(|(lean, _)| lean.tokens()).sum(), full_tokens: pairs.iter().map(|(_, full)| full.tokens()).sum(),
            lean_ms: pairs.iter().map(|(lean, _)| lean.ms).sum(), full_ms: pairs.iter().map(|(_, full)| full.ms).sum(),
        }
    }).collect()
}

/// What a way of choosing who answers would have cost on the tasks every AI has done.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Policy {
    /// The AI that always answers; None for "everyone" and "routed".
    pub agent: Option<String>,
    pub name: &'static str,
    pub tasks: u32,
    pub right: u32,
    pub tokens: Option<u64>,
}

/// Always one AI, everyone, or the one that did best at this kind of task. For "routed" each task
/// is given to the AI that did best at the OTHER tasks of its kind, so it is not chosen with the
/// answer in hand.
pub(crate) fn policies(results: &[Outcome]) -> Vec<Policy> {
    let lean: Vec<&Outcome> = results.iter().filter(|outcome| outcome.way == Way::Lean && outcome.verdict != Verdict::ForPerson).collect();
    let agents: std::collections::BTreeSet<&str> = lean.iter().map(|outcome| outcome.agent.as_str()).collect();
    if agents.len() < 2 {
        return Vec::new();
    }
    let of = |agent: &str, task: &str| lean.iter().copied().find(|outcome| outcome.agent == agent && outcome.task == task);
    let tasks: Vec<(&str, Skill)> = lean.iter().filter(|outcome| Some(outcome.agent.as_str()) == agents.first().copied())
        .map(|outcome| (outcome.task.as_str(), outcome.skill))
        .filter(|(task, _)| agents.iter().all(|agent| of(agent, task).is_some())).collect();
    if tasks.is_empty() {
        return Vec::new();
    }
    let right = |outcome: &Outcome| u32::from(outcome.verdict == Verdict::Right);
    let mut all: Vec<Policy> = agents.iter().map(|agent| {
        let mine: Vec<&Outcome> = tasks.iter().filter_map(|(task, _)| of(agent, task)).collect();
        Policy { agent: Some(agent.to_string()), name: "always", tasks: tasks.len() as u32, right: mine.iter().map(|o| right(o)).sum(), tokens: mine.iter().map(|o| o.tokens()).sum() }
    }).collect();
    let everyone: Vec<&Outcome> = tasks.iter().flat_map(|(task, _)| agents.iter().filter_map(|agent| of(agent, task)).collect::<Vec<_>>()).collect();
    all.push(Policy {
        agent: None, name: "everyone", tasks: tasks.len() as u32,
        // Somebody has the right answer; the person still has to see which one it is.
        right: tasks.iter().filter(|(task, _)| agents.iter().any(|agent| of(agent, task).is_some_and(|o| right(o) == 1))).count() as u32,
        tokens: everyone.iter().map(|o| o.tokens()).sum(),
    });
    let routed: Vec<&Outcome> = tasks.iter().filter_map(|(task, skill)| {
        let score = |agent: &str| {
            let others: Vec<&Outcome> = tasks.iter().filter(|(other, kind)| other != task && kind == skill).filter_map(|(other, _)| of(agent, other)).collect();
            (others.iter().map(|o| right(o)).sum::<u32>(), std::cmp::Reverse(others.iter().map(|o| o.tokens().unwrap_or(u64::MAX / 1_000)).sum::<u64>()))
        };
        // The first of equals, whatever order they come in.
        let best = agents.iter().copied().reduce(|best, agent| if score(agent) > score(best) { agent } else { best })?;
        of(best, task)
    }).collect();
    all.push(Policy { agent: None, name: "routed", tasks: tasks.len() as u32, right: routed.iter().map(|o| right(o)).sum(), tokens: routed.iter().map(|o| o.tokens()).sum() });
    all
}

#[derive(Debug, Clone, Serialize)]
pub struct View {
    pub running: Option<Progress>,
    pub rows: Vec<Row>,
    pub compared: Vec<Compared>,
    pub policies: Vec<Policy>,
    /// The newest results with their replies, newest first.
    pub newest: Vec<Outcome>,
    pub left_out: Option<LeftOut>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LeftOut {
    pub left_out: BTreeMap<String, String>,
}

pub(crate) fn view(data: &Path) -> View {
    let results = results(data, now_ms());
    let mut newest = results.clone();
    newest.sort_by_key(|outcome| std::cmp::Reverse(outcome.ts));
    newest.truncate(60);
    View {
        running: progress(data), rows: rows(&results), compared: compared(&results), policies: policies(&results), newest,
        left_out: LEFT_OUT.all::<LeftOut>(data).pop(),
    }
}

#[tauri::command]
pub async fn evals_view(state: tauri::State<'_, crate::AppState>) -> Result<View, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || Ok(view(&engine.data))).await
}

#[tauri::command]
pub async fn evals_plan(state: tauri::State<'_, crate::AppState>, agents: Vec<String>, skills: Vec<Skill>, each: usize, seed: u32, compare: bool) -> Result<Plan, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || offer(&engine, &agents, &skills, each, seed.into(), compare)).await
}

#[tauri::command]
pub async fn evals_start(state: tauri::State<'_, crate::AppState>, key: String) -> Result<Progress, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || start(&engine, &key)).await
}

#[tauri::command]
pub async fn evals_stop(state: tauri::State<'_, crate::AppState>) -> Result<(), String> {
    stop(&state.engine.data);
    Ok(())
}

/// Deletes every result, and the reasons why AIs were left out.
#[tauri::command]
pub async fn evals_clear(state: tauri::State<'_, crate::AppState>) -> Result<(), String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        LEFT_OUT.clear(&engine.data)?;
        LOG.clear(&engine.data)?;
        engine.ui.signal(CHANGED, &serde_json::Value::Null);
        Ok(())
    }).await
}

/// Two answers to the same task by different AIs, for the person to judge without knowing whose is
/// whose. The names come out only after the choice is saved.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Blind {
    /// The two results, in an order that says nothing.
    pub key: String,
    pub request: String,
    pub first: String,
    pub second: String,
}

/// The next pair nobody has judged, the open tasks first: for those the person's word is all there is.
fn next_pair(data: &Path) -> Option<Blind> {
    let results = results(data, now_ms());
    let judged = crate::ratings::pairs_judged(data);
    let mut pairs: Vec<(&Outcome, &Outcome)> = Vec::new();
    for (at, one) in results.iter().enumerate().filter(|(_, one)| one.way == Way::Lean) {
        pairs.extend(results[at + 1..].iter().filter(|two| {
            two.way == Way::Lean && two.task == one.task && two.agent != one.agent && one.reply != two.reply
                && !judged.contains(&pair_key(&one.id, &two.id))
        }).map(|two| (one, two)));
    }
    pairs.sort_by_key(|(one, _)| (one.skill != Skill::Write, one.task.clone()));
    let (one, two) = pairs.into_iter().next()?;
    // Ids are random, so their order is as good as a coin and stays the same when asked again.
    let (first, second) = if one.id < two.id { (one, two) } else { (two, one) };
    Some(Blind { key: pair_key(&one.id, &two.id), request: request_of(&first.task)?, first: first.reply.clone(), second: second.reply.clone() })
}

pub(crate) fn pair_key(one: &str, two: &str) -> String {
    if one < two { format!("{one}+{two}") } else { format!("{two}+{one}") }
}

/// The words of a task, made again from its id.
fn request_of(id: &str) -> Option<String> {
    let mut parts = id.split('-');
    let (skill, seed, number) = (parts.next()?, parts.next()?.parse().ok()?, parts.next()?.parse::<usize>().ok()?);
    let skill = SKILLS.into_iter().find(|known| known.name() == skill)?;
    let task = eval_tasks::make(seed, &[skill], (number + 1).min(MOST_EACH)).into_iter().find(|task| task.id == id)?;
    task.said.into_iter().last().map(|said| said.text)
}

/// The two results of a pair: the one shown first and the one shown second.
pub(crate) fn pair(data: &Path, key: &str) -> Option<(Outcome, Outcome)> {
    let (first, second) = key.split_once('+')?;
    let all = LOG.all::<Outcome>(data);
    let find = |id: &str| all.iter().find(|outcome| outcome.id == id).cloned();
    Some((find(first)?, find(second)?))
}

#[tauri::command]
pub async fn evals_pair(state: tauri::State<'_, crate::AppState>) -> Result<Option<Blind>, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || Ok(next_pair(&engine.data))).await
}

/// Keeps results made elsewhere, for the tests of what reads them.
#[cfg(test)]
pub(crate) fn keep(data: &Path, outcome: &Outcome) {
    LOG.add(data, outcome).unwrap();
}

#[cfg(test)]
#[path = "evals_tests.rs"]
pub(crate) mod tests;
