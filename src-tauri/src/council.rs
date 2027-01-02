//! One turn of the council: every addressed AI answers as soon as it's ready, with no turn order.
//!
//! Each AI runs in its own task. It answers the human first, then, whenever anyone else posts
//! something new, it may answer again, up to the turn's `rounds` answers each, so nobody waits for
//! anybody else to finish talking. A turn ends when no AI has anything new to react to, when an AI
//! asks the human something (REQUEST:), or on Stop.
//!
//! An AI that fails, or runs out of usage, doesn't end the conversation: one that is out of usage is
//! benched until its limit resets (see `bench`), the others carry on, and if nobody is left answering,
//! another council member takes its place.

use crate::agents::{self, Agent, AgentReply};
use crate::bench::{self, Bench};
use crate::prompt;
use crate::resume::{Dispatch, Dispatches};
use crate::store::{now_ms, Event, Store};
use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

/// An answer that @mentions another council member gives it one more answer in this turn, at most
/// this many times per round of the turn, so AIs can ask each other things without looping.
pub const MAX_PULLED_IN: usize = 2;

/// Sender of notes from Consilium itself that the AIs should see (shown to them as [Consilium]).
pub const CONSILIUM: &str = "consilium";

/// What follows an AI's name in the error posted when its turn failed. The scorecard counts
/// failed turns by these words, so the two must not drift apart.
pub(crate) const COULD_NOT_ANSWER: &str = " couldn't answer: ";

/// An AI's answer, with the token counts its provider reported for it, or why it couldn't answer.
pub type Reply = Pin<Box<dyn Future<Output = Result<CompletedReply, String>> + Send>>;

/// Keeps successful work reserved until council has saved the reply and its task changes.
pub struct CompletedReply {
    pub reply: Result<AgentReply, String>,
    /// Set by the engine from the access used for this call, never from transcript text.
    pub needs_project_folder: bool,
    pub workload: Option<crate::task_reservations::Lease>,
    /// Trusted assignment at check time. Never recover this from model text.
    pub check_handoff: Option<crate::tasks::CheckHandoff>,
    pub maintenance: Option<crate::cli_updates::Lease>,
}

impl From<AgentReply> for CompletedReply {
    fn from(reply: AgentReply) -> Self {
        Self { reply: Ok(reply), needs_project_folder: false, workload: None, check_handoff: None, maintenance: None }
    }
}

/// What a turn needs from the app; tests supply fake AIs.
pub trait Host: Send + Sync + 'static {
    fn resolve_agent(&self, id: &str) -> Option<&'static Agent> {
        agents::by_id(id)
    }

    /// Asks `agent` for its `answer`-th message of `rounds` in this turn, given the conversation.
    fn ask(&self, agent: &'static Agent, answer: u32, rounds: u32, events: Vec<Event>, cancel: CancellationToken) -> Reply;
    /// The exact cloud-review dispatch has a separate, read-only provider call.
    fn ask_review(&self, agent: &'static Agent, answer: u32, rounds: u32, events: Vec<Event>, cancel: CancellationToken) -> Reply {
        self.ask(agent, answer, rounds, events, cancel)
    }
    /// Runs a harness the human started with `agent`, by itself: no other AI takes part in it.
    fn ask_harness(&self, agent: &'static Agent, events: Vec<Event>, cancel: CancellationToken) -> Reply {
        self.ask(agent, 1, 1, events, cancel)
    }
    /// A new event was recorded.
    fn event(&self, e: &Event);
    /// Which AIs are working on an answer now, and the highest answer number among them.
    fn thinking(&self, agents: Vec<String>, round: u32);
    /// Whether this AI is installed, so it can stand in for one that can't answer.
    fn installed(&self, agent: &'static Agent) -> bool;
    fn local_ai_priority(&self) -> Vec<String> { Vec::new() }
    /// Whether a cloud AI is at or below the user's configured backup threshold (when > 0).
    fn cloud_below_threshold(&self, _id: &str, _now: u64) -> bool { false }
    /// Whether cloud AIs get the shorter form of a long conversation.
    fn short_history(&self) -> bool { false }
    /// Whether a local model on this computer is switched off; tests supply their own.
    fn local_powered_off(&self, id: &str) -> bool {
        crate::localpower::is_powered_off(id)
    }
    /// Switches on a local model without stopping anything else to free memory. Newly
    /// activated models are claimed for automatic shutdown; already-on models stay user-owned.
    fn power_on_local(&self, id: &str) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send>> {
        let id = id.to_string();
        Box::pin(async move {
            match crate::localpower::turn_on_for_fallback(&id).await {
                Ok(report) if report.state == "on" => Ok(()),
                Ok(report) => Err(report.detail),
                Err(why) => Err(why),
            }
        })
    }
    /// Switches off a local model that Consilium switched on by itself.
    fn power_off_local(&self, id: &str) -> bool {
        crate::localpower::turn_off_if_auto_idle(id).is_some()
    }
    /// The local models Consilium switched on by itself, and which of them are answering.
    fn auto_power(&self) -> &crate::auto_power::Registry {
        crate::auto_power::global()
    }
    /// Whether a CI wait can be completed by the watcher this process is actually running.
    fn validate_ci_wait(&self, _commit: &str) -> Result<(), String> {
        Ok(())
    }
    /// Saves an answer's REMEMBER: lines to council memory; returns the note to show, if any.
    fn remember(&self, agent: &'static Agent, reply: &str) -> Option<String>;
    /// Apply TASK lines and report the recipient of any committed checked handoff.
    fn tasks(&self, _agent: &'static Agent, _reply: &str, _event: &Event, _check: Option<&crate::tasks::CheckHandoff>) -> crate::tasks::TaskUpdate {
        crate::tasks::TaskUpdate::default()
    }
    /// Carries out an answer's `LOCAL_AI:` lines (check, start, force, stop, clean up). `busy` are
    /// the AIs answering now; once `stop` is cancelled no further line is carried out. The future
    /// gives the notes to show; None when there are no lines.
    fn local_ai(&self, _agent: &'static Agent, _reply: &str, _busy: Vec<String>, _stop: CancellationToken) -> Option<Pin<Box<dyn Future<Output = Vec<String>> + Send>>> {
        None
    }
    /// Carries out an answer's `RULEBOOK:` lines and reports rule books changed on disk while it
    /// was answering; returns the note to show.
    fn rulebooks(&self, _agent: &'static Agent, _reply: &str) -> Option<String> {
        None
    }
    /// Told of every answer that was posted, after its lines were acted on.
    fn answered(&self, _agent: &'static Agent, _reply: &str) {}
    /// Accept the authenticated reply to a specific cloud-review invitation only while its turn lives.
    fn review_reply(&self, _reply: &Event) {}
    fn cloud_review_only(&self) -> bool { false }
    /// Records an answer's `MEMORY:` lines in the project's memory files; returns the note to show.
    fn project_memory(&self, _agent: &'static Agent, _reply: &str) -> Option<String> {
        None
    }
    /// Asks a local model that has just come online the rule-book check, when it is the favourite;
    /// the future gives the note to show.
    fn rulebook_check(&self, _agent: &'static Agent) -> Option<Pin<Box<dyn Future<Output = Option<String>> + Send>>> {
        None
    }
    /// A check-up of a local model that failed to start or to answer, as a note for the council.
    fn local_trouble(&self, _agent: &'static Agent) -> Option<Pin<Box<dyn Future<Output = Option<String>> + Send>>> {
        None
    }
    /// Persists granted answer slots before a worker can consume them.
    fn extra_answers(&self, _extra: &HashMap<String, u32>, _pulled_in: usize) {}
    /// Persists actual dispatch requests while the generation lock still protects them.
    fn dispatches(&self, _dispatches: &Dispatches) {}
    /// What optional features do with an answer that was posted (see `turn_hooks`). `stop` is
    /// cancelled when the person stops the turn.
    fn after_answer(&self, _agent: &'static Agent, _reply: &str, _event: &Event, _stop: &CancellationToken) -> crate::turn_hooks::After {
        crate::turn_hooks::After::default()
    }
    /// Something about this turn that a feature may count (see `turn_facts`). Ids and numbers only.
    fn fact(&self, _kind: &'static str, _fields: serde_json::Value) {}
    /// Why this AI is not asked now, as the note to post, when the person's limits or this chat's
    /// preset say so. `may_answer` asks the same without a note, for choosing who stands in.
    fn sits_out(&self, _agent: &'static Agent) -> Option<String> { None }
    fn may_answer(&self, _agent: &'static Agent) -> bool { true }
}

pub(crate) enum JoinResult {
    Joined,
    Closed,
    Deferred(String),
}

pub struct Turn {
    pub conversation: String,
    /// The AIs the human addressed.
    pub targets: Vec<String>,
    pub rounds: u32,
    /// Council members, in council order (stand-ins are chosen in this order).
    pub members: Vec<String>,
}

#[derive(Default)]
struct State {
    /// AIs taking part in this turn right now (answering or waiting for something new).
    live: HashSet<String>,
    /// Of those, the ones waiting for something new to react to.
    waiting: HashSet<String>,
    /// AIs working on an answer, with its number and the human-message generation it answers.
    thinking: Vec<(String, u32, u64)>,
    /// Every AI that has taken part in this turn, so a stand-in is someone new.
    joined: HashSet<String>,
    answered: HashMap<String, u32>,
    /// Extra answers granted by @mentions.
    extra: HashMap<String, u32>,
    pulled_in: usize,
    passed: HashSet<String>,
    /// Sequence number of the newest message from each sender.
    latest: HashMap<String, u64>,
    /// The exact events each worker was dispatched to answer.
    dispatches: Dispatches,
    /// Native Signal receipts accepted by this turn, including those removed from its queue.
    peer_receipts: HashSet<String>,
    /// AIs in this turn only for an individual request: apart from it they answer nothing until asked.
    only_runs: HashSet<String>,

    /// An AI asked the human something: nobody starts a new answer until they reply.
    paused: bool,
    /// Raised each time the human sends a message into the running turn, so an AI that was about
    /// to leave stays to read it.
    generation: u64,
    /// The turn has ended; a new message needs a new turn.
    closed: bool,
    /// An AI's failure has already alerted the council in this turn, so a failure while the
    /// others work on it doesn't raise another alarm.
    alarmed: bool,
    /// Each AI's own stop switch for this turn, under the turn's: its council-box Stop ends its
    /// answer in progress (and the program or request behind it) without stopping the others.
    own_cancel: HashMap<String, CancellationToken>,
    /// AIs stopped in their council box during this turn: they don't answer again in it.
    stopped: HashSet<String>,
    /// Provider policy blocks for this human message; AI mentions cannot retry them.
    policy_blocked: HashSet<String>,
}

impl State {
    /// During a pause only an individual request can run, even behind a held ordinary request.
    /// finish_dispatch removes the selected request by identity, preserving the others.
    fn next_dispatch(&self, id: &str) -> Option<&Dispatch> {
        let queue = self.dispatches.get(id)?;
        if self.paused {
            queue.iter().find(|request| request.is_individual())
        } else {
            queue.front()
        }
    }

    fn holds(&self, id: &str) -> bool {
        self.paused && self.next_dispatch(id).is_none()
    }

    /// Leaves the AIs that are here only for an individual request no answers for the discussion.
    fn spend_answers_of_runs(&mut self, rounds: u32) {
        for id in &self.only_runs {
            let answered = self.answered.entry(id.clone()).or_default();
            *answered = rounds.max(*answered);
        }
    }

    /// Takes the individual requests waiting for `id` out of its queue and leaves the rest.
    fn take_individual_requests(&mut self, id: &str) -> VecDeque<Dispatch> {
        let Some(queue) = self.dispatches.remove(id) else { return VecDeque::new() };
        let (runs, rest): (VecDeque<_>, VecDeque<_>) = queue.into_iter().partition(Dispatch::is_individual);
        if !rest.is_empty() {
            self.dispatches.insert(id.to_string(), rest);
        }
        runs
    }
}

/// Each conversation's AIs whose failure has alerted the council, with the error: the same AI
/// failing the same way again (a dead endpoint, turn after turn) raises no new alarm until it has
/// answered once.
static ALARMED: std::sync::LazyLock<Mutex<HashMap<(String, String), String>>> = std::sync::LazyLock::new(Default::default);

fn answered_again(conversation: &str, id: &str) {
    ALARMED.lock().unwrap().remove(&(conversation.to_string(), id.to_string()));
}

/// How long the alarm waits for the check-up of the model it is about, so that the AIs it calls
/// in read what was found. Most of a check takes a moment; a test question to a slow model does
/// not, and is reported when it is done.
const CHECK_FIRST: Duration = Duration::from_secs(6);

/// Posts a check-up of a local model that failed to start or answer, so the council can see what
/// is wrong and help. The check runs beside the turn; the receiver is told when it is posted.
fn report_local_trouble(s: &Arc<Shared>, failed: &'static Agent) -> Option<tokio::sync::oneshot::Receiver<()>> {
    if !agents::is_local(failed) || s.cancel.is_cancelled() {
        return None;
    }
    let check = s.host.local_trouble(failed)?;
    let (posted, wait) = tokio::sync::oneshot::channel();
    let shared = s.clone();
    tokio::spawn(async move {
        if let Some(note) = check.await {
            if !shared.cancel.is_cancelled() {
                late_note(&shared, &note);
            }
        }
        let _ = posted.send(());
    });
    Some(wait)
}

/// A local model has just come online: asks it the rule-book check beside the turn
/// and posts how it answered.
fn confirm_rule_books(s: &Arc<Shared>, online: &'static Agent) {
    let Some(check) = s.host.rulebook_check(online) else { return };
    let shared = s.clone();
    tokio::spawn(async move {
        if let Some(note) = check.await {
            late_note(&shared, &note);
        }
    });
}

/// A note from work that ran beside the turn. The conversation may have been deleted meanwhile,
/// and a note must not bring its log back.
fn late_note(s: &Shared, text: &str) {
    if s.store.meta(&s.turn.conversation).is_ok() {
        note_as(s, CONSILIUM, text);
    }
}

/// An AI couldn't answer because of a real error (not usage): tells every other AI that can
/// answer, and brings them into the turn to work out why. At most one alarm a turn, and one per AI
/// and error until that AI answers again, so a failing alarm round can't start another.
fn alarm(s: &Arc<Shared>, failed: &'static Agent, why: &str) {
    let key = (s.turn.conversation.clone(), failed.id.to_string());
    let now = now_ms();
    let mut st = s.state.lock().unwrap();
    if st.alarmed || st.paused || s.cancel.is_cancelled() || ALARMED.lock().unwrap().get(&key).is_some_and(|w| w == why) {
        return;
    }
    let ranked = !s.host.local_ai_priority().is_empty();
    if (ranked && agents::is_local(failed)) || crate::switched::is_off(s.store.dir(), &s.turn.conversation, failed.id) {
        // Let the ordered stand-in take the failed local model's exact queued work.
        return;
    }
    let helpers: Vec<&'static Agent> = s
        .turn
        .members
        .iter()
        .filter(|m| **m != failed.id)
        .filter_map(|m| s.host.resolve_agent(m))
        // The diagnostic alarm can wake cloud peers. When they are unavailable, the normal
        // stand-in path starts one ranked local worker rather than waking the entire lane.
        .filter(|a| !ranked || (!agents::is_local(a) && !s.bench.measured_exhausted(a.id, now)))
        .filter(|a| s.bench.until(a.id, now).is_none() && s.host.installed(a))
        .filter(|a| !st.policy_blocked.contains(a.id))
        .filter(|a| !crate::switched::is_off(s.store.dir(), &s.turn.conversation, a.id))
        .collect();
    if helpers.is_empty() {
        return;
    }
    st.alarmed = true;
    ALARMED.lock().unwrap().insert(key, why.to_string());
    let to: Vec<String> = helpers.iter().map(|a| a.id.to_string()).collect();
    let names = to.iter().map(|id| format!("@{id}")).collect::<Vec<_>>().join(" ");
    let text = format!(
        "{names}: {} couldn't answer: {why}\nPlease work out why together and fix it: one of you takes it with a TASK: line, the others review.",
        failed.name
    );
    let Ok(e) = s.store.append(&s.turn.conversation, CONSILIUM, "system", to.clone(), &text) else {
        return;
    };
    s.host.event(&e);
    // Waiting AIs wake for it; the rest get one more answer and join in.
    st.latest.insert(CONSILIUM.to_string(), e.seq);
    let mut start = Vec::new();
    for id in to {
        *st.extra.entry(id.clone()).or_default() += 1;
        st.passed.remove(&id);
        if st.live.insert(id.clone()) {
            st.joined.insert(id.clone());
            start.push(id);
        }
    }
    s.host.extra_answers(&st.extra, st.pulled_in);
    drop(st);
    for id in start {
        tokio::spawn(worker(s.clone(), id, Some(e.seq - 1)));
    }
    s.wake.notify_waiters();
}

struct Shared {
    turn: Turn,
    store: Arc<Store>,
    bench: Arc<Bench>,
    host: Arc<dyn Host>,
    cancel: CancellationToken,
    state: Mutex<State>,
    stop_record_pending: AtomicBool,
    stop_record_retry: tokio::sync::Mutex<()>,
    wake: Notify,
    /// Held for reading by whoever still has a model to switch off after its last answer. The turn
    /// ends when nobody holds it.
    settling: tokio::sync::RwLock<()>,
    #[cfg(test)]
    before_worker_exit: Mutex<Option<WorkerExitGate>>,
}

#[cfg(test)]
#[derive(Clone)]
struct WorkerExitGate {
    agent: String,
    reached: Arc<Notify>,
    release: Arc<Notify>,
}

/// Where a turn has got to, read from the conversation itself: what each AI has said since the
/// human's last message. A turn resumed after a restart picks up from here.
#[derive(Debug, Default, PartialEq)]
pub struct Progress {
    pub answered: HashMap<String, u32>,
    pub passed: HashSet<String>,
    /// Each AI's newest message since the human's, by sequence number.
    pub last: HashMap<String, u64>,
}

/// Whether `e` asks the council for a fresh round: the human's message, or a Consilium note
/// addressed to the council (auto-continue, failed GitHub checks). Answers before it don't count.
fn starts_turn(e: &Event) -> bool {
    (e.sender == "human" && e.kind == "message" && !e.harness && !crate::engine::is_widget_reply(e))
        || (e.sender == CONSILIUM && e.kind == "system" && !e.to.is_empty() && !crate::prompt::is_handoff_receipt(e))
}

pub fn progress(events: &[Event]) -> Progress {
    progress_after(events, None)
}

fn progress_after(events: &[Event], after: Option<u64>) -> Progress {
    let start = events.iter().rposition(starts_turn).map_or(0, |i| i + 1);
    let individual_ids: HashSet<&str> = events.iter()
        .filter(|e| e.harness || crate::engine::is_widget_reply(e)).map(|e| e.id.as_str()).collect();
    let mut p = Progress::default();
    for e in events[start..].iter().filter(|e| after.is_none_or(|seq| e.seq > seq)) {
        // A namesake on another computer never uses this computer's answers or passes.
        if e.sender == "human" || e.sender == CONSILIUM || e.via.is_some()
            || e.trigger.as_deref().is_some_and(|trigger| individual_ids.contains(trigger)) {
            continue;
        }
        if e.kind == "message" {
            *p.answered.entry(e.sender.clone()).or_default() += 1;
            p.last.insert(e.sender.clone(), e.seq);
        } else if e.kind == "system" && e.text.ends_with("had nothing to add.") {
            *p.answered.entry(e.sender.clone()).or_default() += 1;
            p.passed.insert(e.sender.clone());
        }
    }
    p
}

/// Runs the turn to its end (the app uses `Council` directly, to take messages while it runs).
#[cfg(test)]
pub async fn run(turn: Turn, store: Arc<Store>, bench: Arc<Bench>, host: Arc<dyn Host>, cancel: CancellationToken) {
    Council::new(turn, store, bench, host, cancel).run().await
}

/// Command results do not replace the human request that produced them.
fn policy_context(events: &[Event]) -> Vec<String> {
    let start = crate::autocontinue::since_human_start(events);
    events[..start].last().map(|event| vec![event.id.clone()]).unwrap_or_default()
}

/// Restore only local, structured policy diagnostics for the current human request.
pub(crate) fn policy_blocks(events: &[Event]) -> HashSet<String> {
    let context = policy_context(events);
    events.iter().filter(|event| {
        event.kind == "error" && event.via.is_none() && event.source_event.is_none()
            && event.seen == context
            && agents::by_id(&event.sender).is_some_and(|agent| {
                event.text.strip_prefix(&format!("{}: ", agent.name))
                    .is_some_and(|why| agents::is_provider_policy_block(agent.id, why))
            })
    }).map(|event| event.sender.clone()).collect()
}

/// A turn in progress. The human can keep talking while it runs (see `join`).
pub struct Council {
    shared: Arc<Shared>,
    /// The AIs to start when the turn runs, with the newest message each has already answered.
    first: Mutex<Vec<(String, Option<u64>)>>,
    activation: Mutex<Option<&'static Agent>>,
}

impl Council {
    #[cfg(test)]
    pub fn new(turn: Turn, store: Arc<Store>, bench: Arc<Bench>, host: Arc<dyn Host>, cancel: CancellationToken) -> Self {
        Self::new_after(turn, store, bench, host, cancel, None)
    }

    /// Starts or resumes a turn whose answer accounting begins after `after`. The complete
    /// conversation remains visible; an earlier turn's answers don't consume this turn's budget.
    #[cfg(test)]
    pub fn new_after(
        turn: Turn,
        store: Arc<Store>,
        bench: Arc<Bench>,
        host: Arc<dyn Host>,
        cancel: CancellationToken,
        after: Option<u64>,
    ) -> Self {
        let events = store.load(&turn.conversation).unwrap_or_default();
        let dispatches = events.iter().rev().find(|event| starts_turn(event))
            .filter(|event| after.is_none_or(|after| event.seq >= after))
            .map(|event| turn.targets.iter().cloned().map(|id| (id, VecDeque::from([Dispatch::from(event)]))).collect())
            .unwrap_or_default();
        Self::new_with_allowance(turn, store, bench, host, cancel, after, (HashMap::new(), 0), dispatches, None)
    }

    /// Restores the durable answer grants and the turn's use of its mention cap.
    #[allow(clippy::too_many_arguments)]
    pub fn new_with_allowance(
        turn: Turn,
        store: Arc<Store>,
        bench: Arc<Bench>,
        host: Arc<dyn Host>,
        cancel: CancellationToken,
        after: Option<u64>,
        allowance: (HashMap<String, u32>, usize),
        mut dispatches: Dispatches,
        activation: Option<String>,
    ) -> Self {
        let events = store.load(&turn.conversation).unwrap_or_default();
        let done = match after {
            Some(_) => progress_after(&events, after),
            None => progress(&events),
        };
        // A crash can leave the journal's pending request after its answer has been appended.
        // The response proves that dispatch was completed, even if another message came after it.
        dispatches.retain(|agent, queue| {
            queue.retain(|request| !events.iter().any(|event| {
                event.sender.as_str() == agent.as_str() && event.kind == "message" && event.seq > request.seq
                    && event.trigger.as_deref() == Some(request.id.as_str())
            }));
            !queue.is_empty()
        });
        let mut state = State {
            policy_blocked: policy_blocks(&events),
            peer_receipts: dispatches.values().flatten()
                .filter(|dispatch| dispatch.is_peer_receipt() && dispatch.comes_from_signal(&events))
                .map(|dispatch| dispatch.id.clone()).collect(),
            dispatches,
            ..State::default()
        };
        for e in events.iter().filter(|e| e.kind == "message" || starts_turn(e)) {
            let who = match &e.via {
                Some(via) => format!("{}@{via}", e.sender),
                None => e.sender.clone(),
            };
            state.latest.insert(who, e.seq);
        }
        state.answered = done.answered.clone();
        state.passed = done.passed.clone();
        (state.extra, state.pulled_in) = allowance;
        // An AI here only for one request has no answers of its own to give in the discussion.
        state.only_runs = state.dispatches.iter()
            .filter(|(_, queue)| !queue.is_empty() && queue.iter().all(Dispatch::is_individual))
            .map(|(id, _)| id.clone()).collect();
        state.spend_answers_of_runs(turn.rounds);
        // Everyone addressed, plus anyone who joined in before a restart cut the turn short.
        let mut who: Vec<(String, Option<u64>)> = turn.targets.iter().map(|t| (t.clone(), done.last.get(t).copied())).collect();
        for (a, seq) in &done.last {
            if !turn.targets.contains(a) && turn.members.contains(a) {
                who.push((a.clone(), Some(*seq)));
            }
        }
        for a in state.extra.keys() {
            if turn.members.contains(a) && !who.iter().any(|(id, _)| id == a) {
                who.push((a.clone(), done.last.get(a).copied()));
            }
        }
        for (a, seen) in &mut who {
            if state.extra.get(a).is_some_and(|extra| done.answered.get(a).copied().unwrap_or(0) < turn.rounds + *extra) {
                // A peer can ask during an answer that is persisted after the request.
                // The durable unused grant still needs an answer despite that newer reply.
                *seen = None;
            }
        }
        // An AI switched off in this chat isn't asked, even when a turn recorded before it was
        // switched off resumes after a restart.
        who.retain(|(a, _)| {
            (!done.passed.contains(a) || state.dispatches.contains_key(a))
                && !state.policy_blocked.contains(a)
                && host.resolve_agent(a).is_some()
                && !crate::switched::is_off(store.dir(), &turn.conversation, a)
                && !store.is_waiting(&turn.conversation, a)
        });
        // An activation-only turn reserves a ranked dormant model without spending an answer
        // or assigning tasks before its server is ready. A recovered real dispatch is retained.
        let activation = activation.and_then(|id| {
            who.retain(|(a, _)| a != &id);
            let a = host.resolve_agent(&id)?;
            let now = now_ms();
            if !turn.members.contains(&id) || !host.local_ai_priority().contains(&id)
                || !agents::is_local(a) || !host.installed(a) || state.policy_blocked.contains(&id)
                || bench.until(&id, now).is_some() || bench.local_unavailable_until(&id, now).is_some()
                || crate::switched::is_chat_off(store.dir(), &turn.conversation, &id)
                || store.is_waiting(&turn.conversation, &id) {
                return None;
            }
            state.live.insert(id.clone());
            state.joined.insert(id);
            Some(a)
        });
        for (a, _) in &who {
            state.live.insert(a.clone());
            state.joined.insert(a.clone());
        }
        let shared = Arc::new(Shared {
            turn, store, bench, host, cancel, state: Mutex::new(state),
            stop_record_pending: AtomicBool::new(false),
            stop_record_retry: tokio::sync::Mutex::new(()),
            wake: Notify::new(),
            settling: tokio::sync::RwLock::new(()),
            #[cfg(test)]
            before_worker_exit: Mutex::new(None),
        });
        Council { shared, first: Mutex::new(who), activation: Mutex::new(activation) }
    }

    #[cfg(test)]
    pub fn join(&self, message: &Event, targets: &[String], spawn: &crate::engine::Spawn) -> bool {
        matches!(self.join_with_admission(message, targets, spawn, |_| Ok(())), JoinResult::Joined)
    }

    /// A human message gives the active council a fresh answer budget. Native Signal receipts
    /// enter its queue only after their exact dispatches have been committed.
    pub(crate) fn join_with_admission(
        &self,
        message: &Event,
        targets: &[String],
        spawn: &crate::engine::Spawn,
        admit: impl FnOnce(&Dispatches) -> Result<(), String>,
    ) -> JoinResult {
        if message.harness || crate::engine::is_widget_reply(message) {
            return self.join_individual(message, targets, spawn);
        }
        let s = &self.shared;
        let mut start = Vec::new();
        {
            let mut st = s.state.lock().unwrap();
            if st.closed || s.cancel.is_cancelled() || self.stop_record_pending() {
                return JoinResult::Closed;
            }
            let dispatch = Dispatch::from(message);
            let events = match s.store.load(&s.turn.conversation) {
                Ok(events) => events,
                Err(error) if dispatch.is_peer_receipt() => return JoinResult::Deferred(error),
                Err(_) => Vec::new(),
            };
            let signal = dispatch.comes_from_signal(&events);
            let mut proposed = (signal && dispatch.is_peer_receipt()).then(|| st.dispatches.clone());
            let dispatches = proposed.as_mut().unwrap_or(&mut st.dispatches);
            let mut changed = false;
            for target in targets {
                let queue = dispatches.entry(target.clone()).or_default();
                if queue.iter().any(|waiting| waiting.id == dispatch.id) {
                    continue;
                }
                if signal || queue.iter().any(|waiting| waiting.requires_exact_reply(&events)) {
                    queue.push_back(dispatch.clone());
                    changed = true;
                } else if queue.back().is_none_or(|waiting| waiting.seq < dispatch.seq) {
                    queue.clear();
                    queue.push_back(dispatch.clone());
                    changed = true;
                }
            }
            // Rechecking an approval already queued for every recipient
            // must preserve the active workers and their reply budgets.
            if !changed
                && !targets.is_empty()
                && !dispatch.is_peer_receipt()
                && crate::autocontinue::is_recoverable_auto_run_approval(message)
                && !crate::cloud_review::invitation_for_dispatch(&events, &dispatch.id)
                && targets.iter().all(|target| {
                    dispatches.get(target).is_some_and(|queue| {
                        queue.iter().any(|waiting| waiting.id == dispatch.id)
                    })
                })
            {
                return JoinResult::Joined;
            }
            if let Some(proposed) = proposed {
                if changed {
                    if let Err(error) = admit(&proposed) {
                        return JoinResult::Deferred(error);
                    }
                    st.dispatches = proposed;
                    st.peer_receipts.insert(dispatch.id.clone());
                }
                changed = false;
            }
            st.answered.clear();
            st.extra.clear();
            st.passed.clear();
            st.only_runs.retain(|id| !targets.contains(id));
            st.spend_answers_of_runs(s.turn.rounds);
            st.pulled_in = 0;
            s.host.extra_answers(&st.extra, st.pulled_in);
            st.paused = false;
            st.generation += 1;
            st.policy_blocked = policy_blocks(&events);
            st.latest.insert(message.sender.clone(), message.seq);
            if changed {
                s.host.dispatches(&st.dispatches);
            }
            // A human message always supersedes every external wait in this conversation. Keep
            // this under the generation lock so an old in-flight WAIT cannot race it back in.
            let _ = crate::waiting::clear_conversation(s.store.dir(), &s.turn.conversation);
            for t in targets {
                if agents::by_id(t).is_some()
                    && s.bench.until(t, now_ms()).is_none()
                    && !st.live.contains(t)
                    && !crate::switched::is_off(s.store.dir(), &s.turn.conversation, t)
                {
                    st.live.insert(t.clone());
                    st.joined.insert(t.clone());
                    start.push(t.clone());
                }
            }
        }
        for t in start {
            // Signal and other synchronous callers need not be inside an async runtime.
            spawn(Box::pin(worker(s.clone(), t, Some(message.seq.saturating_sub(1)))));
        }
        s.wake.notify_waiters();
        JoinResult::Joined
    }

    /// Adds a harness run or card answer to the active council. The AI it is for starts it now, or right after
    /// the answer it is writing. The others keep their work, their answers left and any pause.
    fn join_individual(&self, message: &Event, targets: &[String], spawn: &crate::engine::Spawn) -> JoinResult {
        let s = &self.shared;
        let mut start = Vec::new();
        {
            let mut st = s.state.lock().unwrap();
            if st.closed || s.cancel.is_cancelled() || self.stop_record_pending() {
                return JoinResult::Closed;
            }
            let dispatch = Dispatch::from(message);
            let _ = crate::waiting::clear_agents(s.store.dir(), &s.turn.conversation, targets);
            for target in targets {
                let queue = st.dispatches.entry(target.clone()).or_default();
                if queue.iter().any(|waiting| waiting.id == dispatch.id) {
                    continue;
                }
                queue.push_back(dispatch.clone());
                st.policy_blocked.remove(target);
                if !st.live.contains(target) {
                    // It is here for this run only, so what the others say asks nothing of it.
                    st.extra.remove(target);
                    st.only_runs.insert(target.clone());
                    st.live.insert(target.clone());
                    st.joined.insert(target.clone());
                    start.push(target.clone());
                }
            }
            st.spend_answers_of_runs(s.turn.rounds);
            s.host.dispatches(&st.dispatches);
        }
        for target in start {
            spawn(Box::pin(worker(s.clone(), target, Some(message.seq.saturating_sub(1)))));
        }
        s.wake.notify_waiters();
        JoinResult::Joined
    }

    /// Called with the engine's turn table locked so a replacement cannot overtake Stop.
    pub(crate) fn request_stop_record(&self) {
        let s = &self.shared;
        if !s.cancel.is_cancelled() {
            s.stop_record_pending.store(true, Ordering::Release);
            // A desktop turn usually has no linked receipts. Close it immediately under
            // the same state lock as admission, without waiting on a blocking worker.
            // Contention or any receipt still goes through durable recording.
            if let Ok(state) = s.state.try_lock() {
                if state.peer_receipts.is_empty() {
                    s.cancel.cancel();
                    s.stop_record_pending.store(false, Ordering::Release);
                }
            }
        }
    }

    pub(crate) fn stop_record_pending(&self) -> bool {
        self.shared.stop_record_pending.load(Ordering::Acquire)
    }

    pub(crate) fn stopping(&self) -> bool {
        // Stop clears the pending flag only after cancelling the token.
        self.stop_record_pending() || self.shared.cancel.is_cancelled()
    }

    /// Persist receipt cancellations before the worker token can report a completed Stop.
    fn record_and_cancel_stop(&self) -> Result<(), String> {
        let s = &self.shared;
        let state = s.state.lock().unwrap();
        if !s.cancel.is_cancelled() {
            s.store.record_stopped_peer_receipts(&s.turn.conversation, state.peer_receipts.iter().cloned())?;
            s.cancel.cancel();
        }
        s.stop_record_pending.store(false, Ordering::Release);
        Ok(())
    }

    /// Stop and retirement share this retry. The turn keeps its lease while storage is unavailable.
    pub(crate) async fn complete_stop(self: &Arc<Self>, retry_every: Duration) {
        if !self.stop_record_pending() {
            return;
        }
        let _retry = self.shared.stop_record_retry.lock().await;
        let mut reported = false;
        while self.stop_record_pending() {
            let council = self.clone();
            let error = match tokio::task::spawn_blocking(move || council.record_and_cancel_stop()).await {
                Ok(Ok(())) => break,
                Ok(Err(error)) => error,
                Err(error) => error.to_string(),
            };
            if !reported {
                eprintln!("couldn't record stopped Signal receipts: {error}");
                reported = true;
            }
            tokio::time::sleep(retry_every).await;
        }
    }

    /// Another computer's AI said `message` in this conversation (see `peer_sync`). AIs waiting
    /// for something new read it and may answer, within the answers they have left; unlike `join`
    /// it gives no new answers and brings nobody in, so two computers can't keep each other going.
    /// Returns false if the turn has already ended.
    pub fn heard(&self, message: &Event) -> bool {
        let s = &self.shared;
        {
            let mut st = s.state.lock().unwrap();
            if st.closed || s.cancel.is_cancelled() || self.stop_record_pending() {
                return false;
            }
            // Keyed apart from this computer's own AI of the same name, so "Claude (MacBook)"
            // counts as someone else to this computer's Claude.
            let who = format!("{}@{}", message.sender, message.via.as_deref().unwrap_or("linked"));
            st.latest.insert(who, message.seq);
        }
        s.wake.notify_waiters();
        true
    }

    /// Another computer's AI addressed `ids` (this computer's AIs) by handle in `message`. Like an
    /// @mention between AIs here: each gets one more answer and joins in if it isn't taking part,
    /// within the turn's limit on AIs brought in this way. Returns false if the turn has ended.
    /// The injected executor also lets synchronous PeerLink delivery start a worker.
    pub fn mentioned(&self, message: &Event, ids: &[String], spawn: &crate::engine::Spawn) -> bool {
        let s = &self.shared;
        let rounds = s.turn.rounds;
        let mut start = Vec::new();
        {
            let mut st = s.state.lock().unwrap();
            if st.closed || s.cancel.is_cancelled() || self.stop_record_pending() {
                return false;
            }
            let who = format!("{}@{}", message.sender, message.via.as_deref().unwrap_or("linked"));
            st.latest.insert(who, message.seq);
            let limit = MAX_PULLED_IN * rounds as usize;
            let now = now_ms();
            let mut allowance_changed = false;
            // An explicit mention is a wake event even when this turn is already running.
            let _ = crate::waiting::clear_agents(s.store.dir(), &s.turn.conversation, ids);
            for m in ids {
                if st.pulled_in >= limit {
                    break;
                }
                if agents::by_id(m).is_none()
                    || st.policy_blocked.contains(m)
                    || s.bench.until(m, now).is_some()
                    || crate::switched::is_off(s.store.dir(), &s.turn.conversation, m)
                {
                    continue;
                }
                let used = committed_answers(&st, m);
                let budget = rounds + st.extra.get(m).copied().unwrap_or(0);
                if st.passed.contains(m) || used >= budget || !st.live.contains(m) {
                    let extra = st.extra.entry(m.clone()).or_default();
                    if used >= budget {
                        *extra += 1;
                    }
                    st.passed.remove(m);
                    st.pulled_in += 1;
                    allowance_changed = true;
                    if !st.live.contains(m) {
                        st.live.insert(m.clone());
                        st.joined.insert(m.clone());
                        start.push(m.clone());
                    }
                }
            }
            if allowance_changed {
                s.host.extra_answers(&st.extra, st.pulled_in);
            }
        }
        for m in start {
            spawn(Box::pin(worker(s.clone(), m, Some(message.seq.saturating_sub(1)))));
        }
        s.wake.notify_waiters();
        true
    }

    /// The human stopped `id` in its council box: ends its answer in progress, and the program or
    /// request behind it, and it takes no further part in this turn. The others carry on. Returns
    /// whether it was taking part.
    pub fn stop_agent(&self, id: &str) -> bool {
        let s = &self.shared;
        let mut st = s.state.lock().unwrap();
        if !st.live.contains(id) || st.closed {
            return false;
        }
        st.stopped.insert(id.to_string());
        st.own_cancel.entry(id.to_string()).or_insert_with(|| s.cancel.child_token()).cancel();
        drop(st);
        s.wake.notify_waiters();
        true
    }

    /// The person restarts `id`: what `stop_agent` did for the rest of this turn is undone. The AI
    /// is asked again by the message that follows. False while its stopped answer is still being
    /// put away: a message that joins the turn at that moment would not reach it.
    pub fn take_back(&self, id: &str) -> bool {
        let mut st = self.shared.state.lock().unwrap();
        if st.live.contains(id) { return false; }
        if st.stopped.remove(id) { st.own_cancel.remove(id); }
        true
    }

    /// Runs the turn to its end.
    pub async fn run(&self) {
        let shared = self.shared.clone();
        let who = std::mem::take(&mut *self.first.lock().unwrap());
        for (a, last_seen) in who {
            tokio::spawn(worker(shared.clone(), a, last_seen));
        }
        let activation = self.activation.lock().unwrap().take();
        if let Some(a) = activation {
            tokio::spawn(power_on_stand_in(shared.clone(), None, vec![a]));
        }
        // Workers can start others (stand-ins, @mentioned AIs, AIs the human adds); wait until
        // nobody is taking part.
        loop {
            let n = shared.wake.notified();
            tokio::pin!(n);
            n.as_mut().enable();
            {
                let mut st = shared.state.lock().unwrap();
                if st.live.is_empty() {
                    st.closed = true;
                    break;
                }
            }
            n.await;
        }
        drop(shared.settling.write().await);
        let st = shared.state.lock().unwrap();
        if shared.turn.rounds > 1 && !shared.cancel.is_cancelled() {
            let note = if st.paused {
                Some("Discussion paused: a question for you is waiting.")
            } else if !st.passed.is_empty() {
                Some("Discussion ended: nobody had more to add.")
            } else {
                None
            };
            drop(st);
            if let Some(note) = note {
                note_as(&shared, "human", note);
            }
        }
    }
}

fn note_as(s: &Shared, sender: &str, text: &str) -> Option<Event> {
    let e = s.store.append(&s.turn.conversation, sender, "system", vec![], text).ok()?;
    s.host.event(&e);
    Some(e)
}

fn emit_thinking(s: &Shared, st: &State) {
    let agents: Vec<String> = st.thinking.iter().map(|(a, _, _)| a.clone()).collect();
    let round = st.thinking.iter().map(|(_, n, _)| *n).max().unwrap_or(0);
    s.host.thinking(agents, round);
}

/// An answer already in flight needs its slot too: a later mention must reserve a follow-up,
/// while several mentions before that follow-up starts can share it.
fn committed_answers(st: &State, id: &str) -> u32 {
    let answered = st.answered.get(id).copied().unwrap_or(0);
    st.thinking
        .iter()
        .filter(|(a, _, generation)| a == id && *generation == st.generation)
        .map(|(_, n, _)| *n)
        .fold(answered, u32::max)
}

fn finish_thinking(s: &Shared, st: &mut State, id: &str) {
    st.thinking.retain(|(a, _, _)| a != id);
    emit_thinking(s, st);
}

fn finish_dispatch(s: &Shared, st: &mut State, id: &str, dispatch: Option<&Dispatch>) {
    let Some(dispatch) = dispatch else { return; };
    if let Some(queue) = st.dispatches.get_mut(id) {
        if let Some(index) = queue.iter().position(|waiting| waiting == dispatch) {
            queue.remove(index);
            if queue.is_empty() {
                st.dispatches.remove(id);
            }
            s.host.dispatches(&st.dispatches);
        }
    }
}

fn about(ms: u64) -> String {
    let mins = ms.div_ceil(60_000);
    match (mins / 60, mins % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

/// One AI's part in the turn. `last_seen` is set when it has already answered (after a restart),
/// so it waits for something new before answering again. (Boxed, because a worker can start others.)
fn worker(s: Arc<Shared>, id: String, last_seen: Option<u64>) -> Pin<Box<dyn Future<Output = ()> + Send>> {
    Box::pin(work(s, id, last_seen))
}

#[derive(PartialEq, Eq)]
enum AnswerOutcome {
    Finished,
    Failed(Option<Dispatch>),
    Unavailable,
    NeedsProjectFolder,
    PolicyBlocked,
    ReviewFailed,
    IndividualFailed,
}

/// A rejected transfer must not clear a wait or wake its proposed recipient. Keep
/// ordinary mentions separate until the board confirms who actually received the task.
fn defer_handoff_mentions(text: &str, to: &mut Vec<String>) -> Vec<String> {
    let mut deferred = Vec::new();
    for target in crate::tasks::handoff_targets(text) {
        for id in prompt::mentioned_agents(&target) {
            if let Some(index) = to.iter().position(|agent| agent == &id) {
                deferred.push(to.remove(index));
            }
        }
    }
    deferred
}

/// Whether `id` still has a question to answer, or an answer left in this turn.
fn owes_an_answer(s: &Shared, id: &str) -> bool {
    let st = s.state.lock().unwrap();
    st.dispatches.contains_key(id) || st.answered.get(id).copied().unwrap_or(0) < s.turn.rounds + st.extra.get(id).copied().unwrap_or(0)
}

/// Answers until there is nothing new to react to; returns its outcome and newest read message.
async fn answer(s: Arc<Shared>, id: String, mut last_seen: Option<u64>) -> (AnswerOutcome, Option<u64>) {
    let agent = s.host.resolve_agent(&id).expect("known agent");
    if crate::switched::is_off(s.store.dir(), &s.turn.conversation, &id) {
        return (AnswerOutcome::Finished, last_seen);
    }
    let rounds = s.turn.rounds;
    let mut outcome = AnswerOutcome::Finished;
    loop {
        {
            let st = s.state.lock().unwrap();
            if st.policy_blocked.contains(&id) {
                return (AnswerOutcome::PolicyBlocked, last_seen);
            }
            if s.cancel.is_cancelled() || st.holds(&id) || st.stopped.contains(&id) {
                break;
            }
        }
        let now = now_ms();
        if let Some(until) = s.bench.until(&id, now) {
            // A usage reading can arrive just after this AI's last answer. With nothing left to
            // answer it isn't sitting out, and a stand-in would only repeat its work.
            if !owes_an_answer(&s, &id) {
                break;
            }
            note_as(
                &s,
                CONSILIUM,
                &format!(
                    "{} is out of usage (its limit resets in about {}), so it is sitting out; the council carries on without it.",
                    agent.name,
                    about(until - now)
                ),
            );
            outcome = AnswerOutcome::Unavailable;
            break;
        }
        // What the person set about who may answer (see `limits::sits_out`).
        let kept_out = if owes_an_answer(&s, &id) { s.host.sits_out(agent) } else { None };
        if let Some(why) = kept_out {
            note_as(&s, CONSILIUM, &why);
            outcome = AnswerOutcome::Unavailable;
            break;
        }
        // Wait for something new from someone else, unless this is the first answer.
        if let Some(seen) = last_seen {
            let go_on = loop {
                let n = s.wake.notified();
                tokio::pin!(n);
                n.as_mut().enable();
                {
                    let mut st = s.state.lock().unwrap();
                    let budget = rounds + st.extra.get(&id).copied().unwrap_or(0);
                    let dispatched = st.dispatches.contains_key(&id);
                    if st.holds(&id) || st.stopped.contains(&id) || (!dispatched && st.answered.get(&id).copied().unwrap_or(0) >= budget) {
                        break false;
                    }
                    if dispatched || st.latest.iter().any(|(who, seq)| who != &id && *seq > seen) {
                        st.waiting.remove(&id);
                        break true;
                    }
                    st.waiting.insert(id.clone());
                    // Everyone is waiting, so nothing new will come.
                    if st.live.iter().all(|a| st.waiting.contains(a)) {
                        s.wake.notify_waiters();
                        break false;
                    }
                }
                tokio::select! {
                    _ = &mut n => {}
                    _ = s.cancel.cancelled() => break false,
                }
            };
            if !go_on {
                break;
            }
        }
        let (n, asked_in, mine, dispatch, later_runs) = {
            let mut st = s.state.lock().unwrap();
            // A different worker may have paused the turn since the wait above.
            if st.holds(&id) || st.stopped.contains(&id) || s.cancel.is_cancelled() {
                break;
            }
            let dispatch = st.next_dispatch(&id).cloned();
            let budget = rounds + st.extra.get(&id).copied().unwrap_or(0);
            let individual = dispatch.as_ref().is_some_and(Dispatch::is_individual);
            if !individual && st.answered.get(&id).copied().unwrap_or(0) >= budget {
                if dispatch.is_none() {
                    break;
                }
                // Exact dispatches can queue independent requests for the same worker.
                st.answered.remove(&id);
            }
            let n = if individual { 1 } else { st.answered.get(&id).copied().unwrap_or(0) + 1 };
            let generation = st.generation;
            st.thinking.push((id.clone(), n, generation));
            emit_thinking(&s, &st);
            let mine = st.own_cancel.entry(id.clone()).or_insert_with(|| s.cancel.child_token()).clone();
            let later_runs: HashSet<String> = st.dispatches.get(&id).into_iter().flatten()
                .filter(|waiting| waiting.is_individual() && Some(*waiting) != dispatch.as_ref())
                .map(|waiting| waiting.id.clone()).collect();
            (n, st.generation, mine, dispatch, later_runs)
        };
        let mut events = s.store.load(&s.turn.conversation).unwrap_or_default();
        last_seen = Some(events.last().map_or(0, |e| e.seq));
        if let Some(dispatch) = &dispatch {
            if dispatch.requires_history_cutoff(&events) {
                events.retain(|event| event.seq <= dispatch.seq);
            }
        }
        // A run still waiting for this AI has its own turn. Read now, it would be done twice.
        events.retain(|event| !later_runs.contains(&event.id));
        let already_seen: HashSet<&str> = events
            .iter()
            .filter(|event| event.kind == "seen" && event.sender == id)
            .flat_map(|event| event.seen.iter().map(String::as_str))
            .collect();
        let visible = prompt::visible_message_ids(&events, &id, s.host.short_history());
        let newly_seen: Vec<String> = visible.iter()
            .filter(|message| !already_seen.contains(message.as_str()))
            .cloned()
            .collect();
        // Other computers' AIs whose messages this AI is reading now: once it answers, that is
        // its half of the handshake with each (see `link::Link::acknowledge`).
        let mut heard_from: Vec<(String, String)> = Vec::new();
        for e in events.iter().filter(|e| e.kind == "message" && e.sender != "human" && newly_seen.contains(&e.id)) {
            if let Some(via) = &e.via {
                let pair = (via.clone(), e.sender.clone());
                if !heard_from.contains(&pair) {
                    heard_from.push(pair);
                }
            }
        }
        // A receipt means this bounded transcript was handed to the AI. Persist it before waiting
        // for the answer, so a slow, stopped, or failed turn still reports what it received.
        if !newly_seen.is_empty() {
            if let Ok(receipt) = s.store.append_seen(&s.turn.conversation, &id, newly_seen) {
                s.host.event(&receipt);
            }
        }
        let individual = dispatch.as_ref().is_some_and(Dispatch::is_individual);
        let request_context = policy_context(&events);
        // Delivery provenance comes from dispatch, even if the bounded transcript omitted it.
        // The human context used for receipts and deletion remains limited to visible requests.
        let trigger = dispatch.as_ref().map(|cause| cause.id.clone());
        let approval = dispatch.as_ref().is_some_and(|cause| cause.is_recoverable_approval(&events));
        let cloud_review = trigger.as_deref().is_some_and(|id| crate::cloud_review::invitation_for_dispatch(&events, id));
        let human_context: Vec<String> = dispatch.iter()
            .filter(|cause| visible.contains(&cause.id))
            .filter(|cause| events.iter().any(|event| {
                event.id == cause.id && crate::completion_audit::is_human_request(event)
            }))
            .map(|cause| cause.id.clone())
            .collect();
        // Keep the task board's existing delete-message association when this was a later round
        // without a directly dispatched human request.
        let task_context = if human_context.is_empty() {
            events.iter().rev().find(|e| e.sender == "human" && e.kind == "message")
                .map(|e| vec![e.id.clone()]).unwrap_or_default()
        } else {
            human_context.clone()
        };
        let request = if cloud_review {
            s.host.ask_review(agent, n, rounds, events, mine)
        } else if dispatch.as_ref().is_some_and(Dispatch::is_harness) {
            s.host.ask_harness(agent, events, mine)
        } else if individual {
            s.host.ask(agent, 1, 1, events, mine)
        } else {
            s.host.ask(agent, n, rounds, events, mine)
        };
        let (result, needs_project_folder, _workload, _maintenance, check_handoff) = match crate::live_runs::turn(s.store.dir(), &s.turn.conversation, &id, request).await {
            Ok(completed) => (completed.reply, completed.needs_project_folder, completed.workload, completed.maintenance, completed.check_handoff.map(Arc::new)),
            Err(error) => (Err(error), false, None, None, None),
        };
        // A malformed review response must be inert before WAIT/PASS parsing and before the
        // Store extracts REQUEST lines. Valid decisions retain their exact JSON payload.
        let result = result.map(|mut reply| {
            if cloud_review { reply.text = crate::cloud_review::public_review_reply(&reply.text); }
            reply
        });
        if result.is_ok() {
            if let Some(link) = crate::link_handle() {
                for (computer, their_ai) in &heard_from {
                    link.acknowledge(computer, their_ai, &id);
                }
            }
        }
        match result {
            Ok(reply) if matches!(prompt::wait_reply(&reply.text), Some(prompt::WaitReply::Ci(_))) => {
                s.bench.clear(&id);
                answered_again(&s.turn.conversation, &id);
                let Some(prompt::WaitReply::Ci(commit)) = prompt::wait_reply(&reply.text) else { unreachable!() };
                if let Err(why) = s.host.validate_ci_wait(&commit) {
                    if let Ok(e) = s.store.append_error_with_trigger(
                        &s.turn.conversation, &id, &why, reply.usage, vec![], trigger,
                    ) {
                        s.host.event(&e);
                        let mut st = s.state.lock().unwrap();
                        finish_dispatch(&s, &mut st, &id, dispatch.as_ref());
                        if st.generation == asked_in {
                            *st.answered.entry(id.clone()).or_default() += 1;
                        }
                        finish_thinking(&s, &mut st, &id);
                        st.latest.insert(id.clone(), e.seq);
                    } else {
                        finish_thinking(&s, &mut s.state.lock().unwrap(), &id);
                    }
                    break;
                }
                // The WAIT text stays out of the chat and future prompts, but its provider usage
                // remains part of the conversation's accounting. An approval
                // also needs a durable outcome after the CI wait is cleared.
                let receipt = s.store.append_hidden_usage_with_trigger(
                    &s.turn.conversation, &id, reply.usage, trigger.filter(|_| approval),
                );
                if let Ok(e) = receipt {
                    s.host.event(&e);
                }
                let mut st = s.state.lock().unwrap();
                finish_dispatch(&s, &mut st, &id, dispatch.as_ref());
                // A reply begun before the newest human message cannot put the AI back to sleep.
                if st.generation == asked_in {
                    *st.answered.entry(id.clone()).or_default() += 1;
                    if st.dispatches.contains_key(&id) {
                        finish_thinking(&s, &mut st, &id);
                        continue;
                    }
                    if let Err(why) = crate::waiting::set_ci(s.store.dir(), &s.turn.conversation, &id, &commit) {
                        drop(st);
                        note_as(&s, CONSILIUM, &format!("Couldn't save {}'s CI wait: {why}", agent.name));
                        let mut st = s.state.lock().unwrap();
                        finish_thinking(&s, &mut st, &id);
                    } else {
                        finish_thinking(&s, &mut st, &id);
                    }
                } else {
                    finish_thinking(&s, &mut st, &id);
                }
                break;
            }
            Ok(reply) if matches!(prompt::wait_reply(&reply.text), Some(prompt::WaitReply::Invalid(_))) => {
                s.bench.clear(&id);
                answered_again(&s.turn.conversation, &id);
                let Some(prompt::WaitReply::Invalid(why)) = prompt::wait_reply(&reply.text) else { unreachable!() };
                if let Ok(e) = s.store.append_error_with_trigger(
                    &s.turn.conversation, &id, &why, reply.usage, vec![], trigger,
                ) {
                    s.host.event(&e);
                    let mut st = s.state.lock().unwrap();
                    finish_dispatch(&s, &mut st, &id, dispatch.as_ref());
                    if st.generation == asked_in {
                        *st.answered.entry(id.clone()).or_default() += 1;
                    }
                    finish_thinking(&s, &mut st, &id);
                    st.latest.insert(id.clone(), e.seq);
                } else {
                    finish_thinking(&s, &mut s.state.lock().unwrap(), &id);
                }
                break;
            }
            // #4971: a local AI with nothing to do answers IDLE. Like a CI wait, the text stays out
            // of the chat and future prompts while its usage is still counted.
            Ok(reply) if agents::is_local(agent) && prompt::is_idle(&reply.text) => {
                s.bench.clear(&id);
                answered_again(&s.turn.conversation, &id);
                if let Ok(e) = s.store.append_hidden_usage(&s.turn.conversation, &id, reply.usage) {
                    s.host.event(&e);
                }
                let mut st = s.state.lock().unwrap();
                finish_dispatch(&s, &mut st, &id, dispatch.as_ref());
                // Idling on what came before the human's newest message doesn't count.
                if st.generation == asked_in {
                    *st.answered.entry(id.clone()).or_default() += 1;
                    if !st.dispatches.contains_key(&id) {
                        st.passed.insert(id.clone());
                    }
                }
                finish_thinking(&s, &mut st, &id);
                drop(st);
                break;
            }
            Ok(reply) if rounds > 1 && prompt::is_pass(&reply.text) => {
                s.bench.clear(&id);
                answered_again(&s.turn.conversation, &id);
                // A pass still used tokens, so they are recorded on the note.
                let text = format!("{} had nothing to add.", agent.name);
                if let Ok(e) = s.store.append_with_usage(&s.turn.conversation, &id, "system", vec![], &text, reply.usage) {
                    s.host.event(&e);
                }
                let mut st = s.state.lock().unwrap();
                finish_dispatch(&s, &mut st, &id, dispatch.as_ref());
                // A pass on what came before the human's newest message doesn't count.
                if st.generation == asked_in {
                    *st.answered.entry(id.clone()).or_default() += 1;
                    if !st.dispatches.contains_key(&id) {
                        st.passed.insert(id.clone());
                    }
                }
                finish_thinking(&s, &mut st, &id);
                drop(st);
                break;
            }
            Ok(reply) => {
                s.bench.clear(&id);
                answered_again(&s.turn.conversation, &id);
                let public_reply = if cloud_review { reply.text.clone() } else { crate::scoped_memory::strip_directives(&reply.text) };
                // A reviewer can quote handles or task directives from the evidence.
                // Keep them as text instead of starting another provider or changing the board.
                let specialist = crate::red_team::specialist(&id);
                let mut to = if cloud_review || specialist { vec![] } else { prompt::mentioned_agents(&public_reply) };
                let deferred = if check_handoff.is_some() {
                    defer_handoff_mentions(&public_reply, &mut to)
                } else { vec![] };
                let checked = check_handoff.is_some() && crate::tasks::handoff_targets(&public_reply).next().is_some();
                let proposal;
                let displayed = if checked {
                    proposal = format!("{}{public_reply}", prompt::HANDOFF_PROPOSAL);
                    &proposal
                } else if public_reply.trim().is_empty() { "Scoped memory request." } else { &public_reply };
                let Ok(ev) = s.store.append_answer_with_trigger(
                    &s.turn.conversation, &id, to.clone(), displayed, reply.usage, human_context, trigger,
                )
                else {
                    finish_thinking(&s, &mut s.state.lock().unwrap(), &id);
                    break;
                };
                // Share one answer, after the board records its decision. The saved
                // answer stays inert if interrupted before the receipt is written.
                let checked_note = if checked && !s.cancel.is_cancelled() && !cloud_review && !specialist {
                    let update = update_tasks(&s, agent, &public_reply, &ev, &check_handoff).await;
                    let remote = match update.checked_recipient {
                        Some(id) if deferred.contains(&id) => { to.push(id); None }
                        Some(id) if prompt::checked_remote_owner(&public_reply, &id) => Some(id),
                        _ => None,
                    };
                    let note = update.note.as_deref().unwrap_or("[Consilium check] No handoff was saved.");
                    s.store.append_handoff_note(&ev, note, task_context.clone(), remote)
                        .inspect_err(|error| eprintln!("consilium: could not save handoff receipt: {error}")).ok()
                } else { None };
                s.host.event(&ev);
                if let Some(note) = checked_note { s.host.event(&note); }
                // A reply that finished after the turn was stopped (the human pressed Stop or
                // deleted the message it answers) is kept as text, but its memory and TASK
                // lines aren't acted on: a stop must win over work committed afterwards.
                if !s.cancel.is_cancelled() && cloud_review {
                    s.host.review_reply(&ev);
                }
                if !s.cancel.is_cancelled() && !cloud_review && !specialist {
                    if let Some(note) = s.host.remember(agent, &public_reply) {
                        note_as(&s, &id, &note);
                    }
                    if !checked {
                        let update = update_tasks(&s, agent, &public_reply, &ev, &check_handoff).await;
                        if let Some(note) = update.note {
                            if let Ok(e) = s.store.append_note_about(&s.turn.conversation, CONSILIUM, &note, task_context) {
                                s.host.event(&e);
                            }
                        }
                    }
                    if let Some(note) = s.host.rulebooks(agent, &public_reply) {
                        note_as(&s, CONSILIUM, &note);
                    }
                    if let Some(note) = s.host.project_memory(agent, &reply.text) {
                        note_as(&s, CONSILIUM, &note);
                    }
                    s.host.answered(agent, &public_reply);
                    let after = s.host.after_answer(agent, &public_reply, &ev, &s.cancel);
                    for note in after.notes {
                        note_as(&s, CONSILIUM, &note);
                    }
                    for work in after.later {
                        let shared = s.clone();
                        tokio::spawn(async move {
                            for note in work.await {
                                late_note(&shared, &note);
                            }
                        });
                    }
                    // Starting a model can take a minute; the turn goes on meanwhile.
                    let busy = s.state.lock().unwrap().live.iter().filter(|live| **live != id).cloned().collect();
                    if let Some(work) = s.host.local_ai(agent, &public_reply, busy, s.cancel.clone()) {
                        let shared = s.clone();
                        tokio::spawn(async move {
                            // What was done before a Stop is still reported.
                            for note in work.await {
                                late_note(&shared, &note);
                            }
                        });
                    }
                }
                let mut start = Vec::new();
                {
                    let mut st = s.state.lock().unwrap();
                    finish_dispatch(&s, &mut st, &id, dispatch.as_ref());
                    // A local AI's explicit @mention wakes that participant in this conversation.
                    let _ = crate::waiting::clear_agents(s.store.dir(), &s.turn.conversation, &to);
                    // An answer begun before the human's newest message doesn't use up the
                    // answers that message gave. Nor does an individual request, which is no part of the
                    // discussion and gives the others nothing to react to.
                    if st.generation == asked_in && !individual {
                        *st.answered.entry(id.clone()).or_default() += 1;
                    }
                    finish_thinking(&s, &mut st, &id);
                    if !individual {
                        st.latest.insert(id.clone(), ev.seq);
                    }
                    // A question for one Signal group can't suspend a separate request queued
                    // for the same worker by another group.
                    let separate_request = st.dispatches.get(&id).into_iter().flatten()
                        .any(|waiting| !waiting.is_individual());
                    if !individual && !ev.requests.is_empty() && !separate_request {
                        st.paused = true;
                    }
                    // @mentioned members get another answer, and join in if they aren't taking part.
                    let limit = MAX_PULLED_IN * rounds as usize;
                    let now = now_ms();
                    let mut allowance_changed = false;
                    for m in to.iter().filter(|m| {
                        **m != id
                            && !individual
                            && s.turn.members.contains(m)
                            && agents::by_id(m).is_some()
                            && s.bench.until(m, now).is_none()
                            && !crate::switched::is_off(s.store.dir(), &s.turn.conversation, m)
                    }) {
                        if st.policy_blocked.contains(m) {
                            continue;
                        }
                        if st.pulled_in >= limit {
                            break;
                        }
                        let used = committed_answers(&st, m);
                        let budget = rounds + st.extra.get(m).copied().unwrap_or(0);
                        if st.passed.contains(m) || used >= budget || !st.live.contains(m) {
                            let extra = st.extra.entry(m.clone()).or_default();
                            if used >= budget {
                                *extra += 1;
                            }
                            st.passed.remove(m);
                            st.pulled_in += 1;
                            allowance_changed = true;
                            if !st.live.contains(m) {
                                st.live.insert(m.clone());
                                st.joined.insert(m.clone());
                                start.push(m.clone());
                            }
                        }
                    }
                    if allowance_changed {
                        s.host.extra_answers(&st.extra, st.pulled_in);
                    }
                }
                for m in start {
                    tokio::spawn(worker(s.clone(), m, Some(ev.seq - 1)));
                }
                s.wake.notify_waiters();
            }
            Err(why) if why == "stopped" => {
                finish_thinking(&s, &mut s.state.lock().unwrap(), &id);
                note_as(&s, &id, &format!("Stopped {}.", agent.name));
                break;
            }
            Err(why) if needs_project_folder => {
                // Only the human can choose the folder. A repair task or a stand-in would
                // repeat the same request without changing what this conversation can access.
                if !crate::switched::is_off(s.store.dir(), &s.turn.conversation, &id) {
                    if let Ok(event) = s.store.append_error_with_trigger(
                        &s.turn.conversation, &id, &format!("{}: {why}", agent.name), None, human_context, trigger,
                    ) {
                        s.host.event(&event);
                    }
                }
                let mut st = s.state.lock().unwrap();
                finish_dispatch(&s, &mut st, &id, dispatch.as_ref());
                finish_thinking(&s, &mut st, &id);
                outcome = AnswerOutcome::NeedsProjectFolder;
                break;
            }
            Err(why) if agents::is_provider_policy_block(agent.id, &why) => {
                let diagnostic = {
                    let mut st = s.state.lock().unwrap();
                    if st.generation == asked_in || s.store.load(&s.turn.conversation)
                        .is_ok_and(|events| policy_context(&events) == request_context)
                    {
                        st.policy_blocked.insert(id.clone());
                    }
                    if individual {
                        finish_dispatch(&s, &mut st, &id, dispatch.as_ref());
                    }
                    finish_thinking(&s, &mut st, &id);
                    // Persist under join's lock: command output cannot clear an unrecorded block.
                    if crate::switched::is_off(s.store.dir(), &s.turn.conversation, &id) {
                        None
                    } else {
                        s.store.append_error_with_trigger(
                            &s.turn.conversation, &id, &format!("{}: {why}", agent.name), None, request_context, trigger,
                        ).ok()
                    }
                };
                if let Some(event) = diagnostic {
                    s.host.event(&event);
                }
                outcome = AnswerOutcome::PolicyBlocked;
                break;
            }
            Err(why) => {
                {
                    let mut st = s.state.lock().unwrap();
                    // A failed run is over. Left in the queue, another AI would take it.
                    if individual {
                        finish_dispatch(&s, &mut st, &id, dispatch.as_ref());
                    }
                    finish_thinking(&s, &mut st, &id);
                }
                let now = now_ms();
                if let Some(until) = bench::usage_limit(&why, now) {
                    let when = match s.bench.bench(&id, until, bench::reset_reported(&why, now)) {
                        Some(t) => format!("its limit resets in about {}", about(t.saturating_sub(now))),
                        None => "it hasn't said when its limit resets".to_string(),
                    };
                    note_as(
                        &s,
                        CONSILIUM,
                        &format!("{} ran out of usage ({when}); the council carries on without it.", agent.name),
                    );
                } else {
                    if agents::is_local(agent)
                        && !s.host.local_ai_priority().is_empty()
                        && crate::apiagent::is_unreachable(&why)
                    {
                        s.bench.defer_local(&id, now);
                    }
                    let off_here = crate::switched::is_off(s.store.dir(), &s.turn.conversation, &id);
                    if !off_here {
                        if let Ok(e) = s.store.append_error_with_trigger(
                            &s.turn.conversation, &id, &format!("{}{COULD_NOT_ANSWER}{why}", agent.name), None, human_context, trigger,
                        ) {
                            s.host.event(&e);
                        }
                        if !cloud_review && !crate::red_team::specialist(&id) {
                            if let Some(posted) = report_local_trouble(&s, agent) {
                                tokio::select! {
                                    _ = tokio::time::timeout(CHECK_FIRST, posted) => {}
                                    _ = s.cancel.cancelled() => {}
                                }
                            }
                            if !individual {
                                alarm(&s, agent, &why);
                            }
                        }
                    }
                }
                outcome = if cloud_review {
                    AnswerOutcome::ReviewFailed
                } else if individual {
                    AnswerOutcome::IndividualFailed
                } else {
                    AnswerOutcome::Failed(dispatch)
                };
                break;
            }
        }
    }
    (outcome, last_seen)
}

async fn work(s: Arc<Shared>, id: String, mut last_seen: Option<u64>) {
    let agent = s.host.resolve_agent(&id).expect("known agent");
    let mut generation = s.state.lock().unwrap().generation;
    // While a local model takes part in this turn, nothing switches it off. The guard drops when
    // the worker returns, before power_on_stand_in decides whether to switch the model back off.
    let power = s.clone();
    let _busy = power.host.auto_power().busy(&id);
    loop {
        let (outcome, seen) = answer(s.clone(), id.clone(), last_seen).await;
        last_seen = seen;
        if outcome == AnswerOutcome::Finished && !s.host.cloud_review_only()
            && s.host.resolve_agent(&id).is_some_and(|a| !agents::is_local(a))
            && !s.host.cloud_below_threshold(&id, now_ms()) {
            let by = id.clone();
            aside(&s, move |s| switch_off_idle_locals(s, &by)).await;
        }
        #[cfg(test)]
        {
            let gate = {
                let mut gate = s.before_worker_exit.lock().unwrap();
                if gate.as_ref().is_some_and(|gate| gate.agent == id) { gate.take() } else { None }
            };
            if let Some(gate) = gate {
                gate.reached.notify_one();
                gate.release.notified().await;
            }
        }
        let mut power_on: Vec<&'static Agent> = Vec::new();
        let (mut carry_on, mut not_run, mut card_waiting) = (false, false, false);
        let stand_in = {
            let mut st = s.state.lock().unwrap();
            // The human said something new while this AI was finishing: stay and read it.
            if (matches!(outcome, AnswerOutcome::Finished | AnswerOutcome::NeedsProjectFolder)
                || (outcome == AnswerOutcome::PolicyBlocked && !st.policy_blocked.contains(&id)))
                && !s.cancel.is_cancelled() && st.generation != generation
            {
                generation = st.generation;
                continue;
            }
            // A mention can grant an answer after answer() decides to leave but before this
            // worker leaves `live`. Check under the same lock used to grant or start workers.
            let budget = s.turn.rounds + st.extra.get(&id).copied().unwrap_or(0);
            let dispatched = st.dispatches.contains_key(&id);
            let unread = dispatched
                || last_seen.is_some_and(|seen| st.latest.iter().any(|(who, seq)| who != &id && *seq > seen));
            // The failed individual request was already removed. Preserve the order of every request
            // behind it, including a lone ordinary message with no further harness.
            let more_queued = dispatched && matches!(outcome, AnswerOutcome::NeedsProjectFolder | AnswerOutcome::IndividualFailed);
            if (outcome == AnswerOutcome::Finished || more_queued)
                && !s.cancel.is_cancelled()
                && !st.holds(&id)
                && !st.stopped.contains(&id)
                && (dispatched || st.answered.get(&id).copied().unwrap_or(0) < budget)
                && unread
                && !crate::switched::is_off(s.store.dir(), &s.turn.conversation, &id)
            {
                continue;
            }
            st.live.remove(&id);
            st.waiting.remove(&id);
            // What another AI may take over never includes a request reserved for this AI.
            let runs = if s.cancel.is_cancelled() { VecDeque::new() } else { st.take_individual_requests(&id) };
            let tried = matches!(outcome, AnswerOutcome::Failed(_) | AnswerOutcome::IndividualFailed);
            let owes = st.dispatches.contains_key(&id) || st.answered.get(&id).copied().unwrap_or(0) < budget;
            let stand_in = if matches!(outcome, AnswerOutcome::Failed(_) | AnswerOutcome::Unavailable)
                && (runs.is_empty() || owes) && !s.host.cloud_review_only() && !crate::red_team::specialist(&id)
                && st.live.is_empty() && !st.paused && !s.cancel.is_cancelled() {
                let now = now_ms();
                // An AI switched off in this chat never stands in for one that couldn't answer.
                let policy_blocked = st.policy_blocked.clone();
                let local_priority = s.host.local_ai_priority();
                let available = |a: &'static agents::Agent| {
                    if agents::is_local(a) && !crate::localpower::automatic_start_allowed(a.id) {
                        return false;
                    }
                    let ready_for_fallback = local_priority.is_empty() || if agents::is_local(a) {
                        !s.host.local_powered_off(a.id) && s.bench.local_unavailable_until(a.id, now).is_none()
                    } else {
                        !s.bench.measured_exhausted(a.id, now) && !s.host.cloud_below_threshold(a.id, now)
                    };
                    ready_for_fallback && !policy_blocked.contains(a.id) && s.bench.until(a.id, now).is_none()
                        && s.host.installed(a)
                        && !crate::switched::is_off(s.store.dir(), &s.turn.conversation, a.id)
                        && s.host.may_answer(a)
                };
                let unjoined: Vec<&'static agents::Agent> = s
                    .turn
                    .members
                    .iter()
                    .filter(|m| !st.joined.contains(*m))
                    .filter_map(|m| s.host.resolve_agent(m))
                    .collect();
                let pick = pick_stand_in(&unjoined, &local_priority, available);
                if let Some(a) = pick {
                    if let Some(remaining) = st.dispatches.remove(&id) {
                        let queue = st.dispatches.entry(a.id.to_string()).or_default();
                        for dispatch in remaining {
                            if !queue.iter().any(|waiting| waiting.id == dispatch.id) {
                                queue.push_back(dispatch);
                            }
                        }
                        s.host.dispatches(&st.dispatches);
                    }
                    st.live.insert(a.id.to_string());
                    st.joined.insert(a.id.to_string());
                    Some(Some(a))
                } else if s
                    .turn
                    .members
                    .iter()
                    .filter(|m| **m != id)
                    .filter_map(|m| s.host.resolve_agent(m))
                    .any(available)
                {
                    // Others could answer; they have already taken part in this turn.
                    None
                } else {
                    let candidates = power_on_candidates(&s, &unjoined, &local_priority, &policy_blocked, now);
                    if let Some(first) = candidates.first().copied() {
                        // Reserve the turn for it now, so the turn stays open while it starts.
                        move_dispatches(&mut st, &s, &id, first.id);
                        st.live.insert(first.id.to_string());
                        st.joined.insert(first.id.to_string());
                        power_on = candidates;
                        None
                    } else {
                        Some(None)
                    }
                }
            } else {
                None
            };
            if !runs.is_empty() {
                // The answer before a waiting run failed, or the run before it: this one still
                // gets its try, unless the AI can't answer at all.
                let here = !st.stopped.contains(&id) && !crate::switched::is_off(s.store.dir(), &s.turn.conversation, &id);
                carry_on = here && tried && !st.policy_blocked.contains(&id) && s.bench.until(&id, now_ms()).is_none();
                not_run = here && !carry_on;
                card_waiting = runs.iter().any(|request| !request.is_harness());
                if carry_on {
                    // A stand-in has already taken any work it can. Do not retry the
                    // failed question here or lose later messages mixed with the runs.
                    let queue = st.dispatches.entry(id.clone()).or_default();
                    if let AnswerOutcome::Failed(Some(failed)) = outcome {
                        queue.retain(|waiting| waiting != &failed);
                    }
                    queue.extend(runs);
                    queue.make_contiguous().sort_by_key(|waiting| waiting.seq);
                    st.live.insert(id.clone());
                }
                s.host.dispatches(&st.dispatches);
            }
            stand_in
        };
        if not_run && card_waiting {
            note_as(&s, CONSILIUM, &format!("{} can't answer now. Its queued card answer was not sent to another AI.", agent.name));
        } else if not_run {
            note_as(&s, CONSILIUM, &format!("{} can't answer now, so the harness waiting for it did not run. Run it again later or choose another AI.", agent.name));
        }
        match stand_in {
            Some(Some(a)) => {
                note_as(&s, CONSILIUM, &format!("{} is taking {}'s turn.", a.name, agent.name));
                s.host.fact("stand_in", serde_json::json!({ "failed": id, "agent": a.id }));
                tokio::spawn(worker(s.clone(), a.id.to_string(), None));
            }
            Some(None) => {
                note_as(&s, CONSILIUM, "No other AI in the council can answer right now, so this turn ends here. Send your message again once one is back.");
            }
            None => {}
        }
        if !power_on.is_empty() {
            tokio::spawn(power_on_stand_in(s.clone(), Some(id.clone()), power_on));
        }
        s.wake.notify_waiters();
        if carry_on {
            continue;
        }
        break;
    }
}

/// Local models Consilium may switch on for a turn nobody else can answer, best first. Only
/// models ranked in `local_ai_priority` qualify, under the same checks as any other stand-in.
fn power_on_candidates(
    s: &Shared,
    unjoined: &[&'static Agent],
    priority: &[String],
    policy_blocked: &HashSet<String>,
    now: u64,
) -> Vec<&'static Agent> {
    priority
        .iter()
        .filter_map(|want| unjoined.iter().copied().find(|a| a.id == want.as_str()))
        .filter(|&a| {
            agents::is_local(a)
                && s.host.local_powered_off(a.id)
                && crate::localpower::automatic_start_allowed(a.id)
                && s.bench.local_unavailable_until(a.id, now).is_none()
                && s.bench.until(a.id, now).is_none()
                && !policy_blocked.contains(a.id)
                && s.host.installed(a)
                && !crate::switched::is_chat_off(s.store.dir(), &s.turn.conversation, a.id)
                && !s.store.is_waiting(&s.turn.conversation, a.id)
        })
        .collect()
}

/// Whether a cloud AI in this chat could answer now.
fn cloud_ready(s: &Shared, policy_blocked: &HashSet<String>, a: &'static Agent, now: u64) -> bool {
    !agents::is_local(a)
        && !s.bench.measured_exhausted(a.id, now)
        && !s.host.cloud_below_threshold(a.id, now)
        && s.bench.until(a.id, now).is_none()
        && !policy_blocked.contains(a.id)
        && s.host.installed(a)
        && !crate::switched::is_off(s.store.dir(), &s.turn.conversation, a.id)
        && s.host.may_answer(a)
}

fn move_dispatches(st: &mut State, s: &Shared, from: &str, to: &str) {
    if let Some(remaining) = st.dispatches.remove(from) {
        let queue = st.dispatches.entry(to.to_string()).or_default();
        for dispatch in remaining {
            if !queue.iter().any(|waiting| waiting.id == dispatch.id) {
                queue.push_back(dispatch);
            }
        }
        s.host.dispatches(&st.dispatches);
    }
}

/// Runs a step that waits for a lock, a disk or a process where waiting holds up nobody else. On
/// the threads that carry the answers it would stop every other conversation as well.
async fn aside<T: Send + 'static>(s: &Arc<Shared>, step: impl FnOnce(&Shared) -> T + Send + 'static) -> T {
    let shared = s.clone();
    match tokio::task::spawn_blocking(move || step(&shared)).await {
        Ok(done) => done,
        // A failure in the step is one of this turn, as when it ran here.
        Err(error) if error.is_panic() => std::panic::resume_unwind(error.into_panic()),
        // The app is ending, and this turn with it.
        Err(_) => std::future::pending().await,
    }
}

async fn update_tasks(
    s: &Arc<Shared>, agent: &'static Agent, reply: &str, event: &Event, check: &Option<Arc<crate::tasks::CheckHandoff>>,
) -> crate::tasks::TaskUpdate {
    let (reply, event, check) = (reply.to_string(), event.clone(), check.clone());
    aside(s, move |s| s.host.tasks(agent, &reply, &event, check.as_deref())).await
}

fn power_name(s: &Shared, id: &str) -> String {
    s.host.resolve_agent(id).map_or_else(|| id.to_string(), |a| a.name.to_string())
}

/// A cloud AI just answered, so local models Consilium switched on by itself, and that no answer
/// is using, go back off. Models the person switched on are never on the list.
fn switch_off_idle_locals(s: &Shared, by: &str) {
    let idle = s.host.auto_power().owned_ids();
    if idle.is_empty() {
        return;
    }
    let cloud = power_name(s, by);
    for local in idle {
        if s.host.power_off_local(&local) {
            note_as(s, CONSILIUM, &format!("{cloud} can answer again, so Consilium switched {} back off.", power_name(s, &local)));
        }
    }
}

/// Switches on ranked local models in turn until one starts, then hands it the failed AI's turn.
/// The first candidate is already in `live`, so the turn stays open while it starts.
async fn power_on_stand_in(s: Arc<Shared>, failed: Option<String>, candidates: Vec<&'static Agent>) {
    let mut holder = candidates[0].id.to_string();
    for (i, a) in candidates.iter().copied().enumerate() {
        if s.cancel.is_cancelled() {
            break;
        }
        let stop = {
            let mut st = s.state.lock().unwrap();
            if i > 0 {
                move_dispatches(&mut st, &s, &holder, a.id);
                st.live.remove(&holder);
                st.live.insert(a.id.to_string());
                st.joined.insert(a.id.to_string());
                holder = a.id.to_string();
            }
            if failed.is_none() && !st.dispatches.contains_key(a.id)
                && s.turn.members.iter().filter_map(|m| s.host.resolve_agent(m))
                    .any(|c| cloud_ready(&s, &st.policy_blocked, c, now_ms())) {
                break;
            }
            if st.stopped.contains(a.id) || st.policy_blocked.contains(a.id)
                || crate::switched::is_chat_off(s.store.dir(), &s.turn.conversation, a.id)
                || s.store.is_waiting(&s.turn.conversation, a.id)
                || s.bench.until(a.id, now_ms()).is_some() || s.bench.local_unavailable_until(a.id, now_ms()).is_some()
            {
                continue;
            }
            st.own_cancel.entry(a.id.to_string()).or_insert_with(|| s.cancel.child_token()).clone()
        };
        // Keep the automatic ownership busy until the start and any direct answer are finished.
        let starting = s.host.auto_power().busy(a.id);
        if s.host.local_powered_off(a.id) {
            note_as(&s, CONSILIUM, &format!("No cloud AI in this chat can answer right now, so Consilium is switching on {}.", a.name));
            let result = tokio::select! {
                biased;
                _ = stop.cancelled() => break,
                result = s.host.power_on_local(a.id) => result,
            };
            if let Err(why) = result {
                if stop.is_cancelled() { break; }
                s.bench.defer_local(a.id, now_ms());
                note_as(&s, CONSILIUM, &format!("{} couldn't be switched on: {why}", a.name));
                report_local_trouble(&s, a);
                continue;
            }
        }
        if stop.is_cancelled() || s.host.local_powered_off(a.id)
            || crate::switched::is_chat_off(s.store.dir(), &s.turn.conversation, a.id) {
            drop(starting);
            aside(&s, |s| s.host.power_off_local(a.id)).await;
            break;
        }
        confirm_rule_books(&s, a);
        // The idle preparation turn only starts the card. Normal auto-continue will now
        // reassign tasks and dispatch to a ready owner. A human can still join while it starts.
        let (direct, recovered) = {
            let mut st = s.state.lock().unwrap();
            let direct = failed.is_some() || st.dispatches.contains_key(a.id);
            let now = now_ms();
            let found = s.turn.members.iter()
                .filter(|m| !st.joined.contains(*m))
                .filter_map(|m| s.host.resolve_agent(m))
                .find(|&c| cloud_ready(&s, &st.policy_blocked, c, now));
            if direct {
                if let Some(c) = found {
                    move_dispatches(&mut st, &s, &holder, c.id);
                    st.live.remove(&holder);
                    st.live.insert(c.id.to_string());
                    st.joined.insert(c.id.to_string());
                }
            } else {
                st.live.remove(&holder);
            }
            (direct, found)
        };
        if let Some(c) = recovered {
            drop(starting);
            if aside(&s, |s| s.host.power_off_local(a.id)).await {
                note_as(&s, CONSILIUM, &format!("{} can answer again, so Consilium switched {} back off.", c.name, a.name));
            }
            if direct {
                tokio::spawn(worker(s.clone(), c.id.to_string(), None));
                return;
            }
            break;
        }
        if direct {
            let note = failed.as_ref().map_or_else(
                || format!("{} is on and ready to answer.", a.name),
                |failed| format!("{} is on and is taking {}'s turn.", a.name, power_name(&s, failed)),
            );
            note_as(&s, CONSILIUM, &note);
            let _settling = s.settling.read().await;
            worker(s.clone(), a.id.to_string(), None).await;
            drop(starting);
            let cloud_back = {
                let st = s.state.lock().unwrap();
                let now = now_ms();
                s.turn.members.iter().filter_map(|m| s.host.resolve_agent(m)).any(|c| cloud_ready(&s, &st.policy_blocked, c, now))
            };
            if cloud_back && aside(&s, |s| s.host.power_off_local(a.id)).await {
                note_as(&s, CONSILIUM, &format!("A cloud AI can answer again, so Consilium switched {} back off.", a.name));
            }
            return;
        }
        note_as(&s, CONSILIUM, &format!("{} is on and ready to continue pending tasks.", a.name));
        break;
    }
    {
        let mut st = s.state.lock().unwrap();
        st.live.remove(&holder);
    }
    if failed.is_some() && !s.cancel.is_cancelled() {
        note_as(&s, CONSILIUM, "No other AI in the council can answer right now, so this turn ends here. Send your message again once one is back.");
    }
    s.wake.notify_waiters();
}

/// Cloud council members get one chance before an available local model takes over.
fn pick_stand_in(
    unjoined: &[&'static agents::Agent],
    local_priority: &[String],
    available: impl Fn(&'static agents::Agent) -> bool,
) -> Option<&'static agents::Agent> {
    unjoined
        .iter()
        .copied()
        .filter(|a| !agents::is_local(a))
        .find(|a| available(a))
        .or_else(|| unjoined.iter().copied().filter(|a| agents::is_local(a) && available(a))
            .min_by_key(|agent| crate::task_balance::local_rank(local_priority, agent.id)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    type Script = dyn Fn(&str, u32, &[Event]) -> Result<String, String> + Send + Sync;

    fn spawn_here(task: crate::engine::Task) {
        tokio::spawn(task);
    }

    #[derive(Clone)]
    struct AnswerGate {
        agent: &'static str,
        answer: u32,
        started: Arc<Notify>,
        release: Arc<Notify>,
    }

    impl AnswerGate {
        fn new(agent: &'static str, answer: u32) -> Self {
            Self { agent, answer, started: Arc::new(Notify::new()), release: Arc::new(Notify::new()) }
        }

        async fn wait_started(&self) {
            tokio::time::timeout(HANG_LIMIT, self.started.notified()).await.expect("the answer starts");
        }
    }

    fn hold_worker_exit(council: &Council, agent: &str) -> WorkerExitGate {
        let gate = WorkerExitGate { agent: agent.into(), reached: Arc::new(Notify::new()), release: Arc::new(Notify::new()) };
        *council.shared.before_worker_exit.lock().unwrap() = Some(gate.clone());
        gate
    }

    struct Fake {
        script: Box<Script>,
        usage: Option<crate::store::TokenUsage>,
        /// How long each AI takes to answer, in ms.
        delay: HashMap<&'static str, u64>,
        wait_for_gpt: Option<Arc<tokio::sync::Notify>>,
        answer_gates: Vec<AnswerGate>,
        allowance_updates: Mutex<Vec<(HashMap<String, u32>, usize)>>,
        asked: Mutex<Vec<(String, u32)>>,
        installed: HashSet<&'static str>,
        locals: Vec<&'static Agent>,
        local_priority: Vec<String>,
        cloud_below: HashSet<&'static str>,
        ci_wait_error: Option<String>,
        needs_project_folder: bool,
        off_locals: Arc<Mutex<HashSet<String>>>,
        power_results: HashMap<String, Result<(), String>>,
        #[allow(clippy::type_complexity)]
        power_hook: Option<Box<dyn Fn(&str) + Send + Sync>>,
        power_gate: Option<(Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>)>,
        power_log: Mutex<Vec<String>>,
        auto_power: Arc<crate::auto_power::Registry>,
        /// Runs once a reply is saved, before its author looks for more to do.
        #[allow(clippy::type_complexity)]
        on_message: Option<Box<dyn Fn(&Event) + Send + Sync>>,
        /// Answer `LOCAL_AI:` lines and local failures with notes, as the app does.
        care: bool,
    }

    impl Host for Fake {
        fn local_ai(&self, agent: &'static Agent, reply: &str, busy: Vec<String>, _stop: CancellationToken) -> Option<Pin<Box<dyn Future<Output = Vec<String>> + Send>>> {
            let lines: Vec<String> = reply.lines().filter(|line| line.starts_with("LOCAL_AI:")).map(str::to_string).collect();
            if !self.care || lines.is_empty() {
                return None;
            }
            let by = agent.name.to_string();
            Some(Box::pin(async move { lines.into_iter().map(|line| format!("{by} asked: {line} (busy: {})", busy.join(","))).collect() }))
        }

        fn local_trouble(&self, agent: &'static Agent) -> Option<Pin<Box<dyn Future<Output = Option<String>> + Send>>> {
            let name = agent.name.to_string();
            self.care.then(|| Box::pin(async move { Some(format!("Local AI check: {name}")) }) as Pin<Box<dyn Future<Output = Option<String>> + Send>>)
        }

        fn resolve_agent(&self, id: &str) -> Option<&'static Agent> {
            self.locals.iter().copied().find(|agent| agent.id == id).or_else(|| agents::by_id(id))
        }

        fn ask(&self, agent: &'static Agent, answer: u32, _rounds: u32, events: Vec<Event>, cancel: CancellationToken) -> Reply {
            self.asked.lock().unwrap().push((agent.id.to_string(), answer));
            let usage = self.usage;
            let r = (self.script)(agent.id, answer, &events).map(|text| AgentReply { text, usage, model: None }).map(CompletedReply::from);
            let r = match r {
                Err(error) if self.needs_project_folder => Ok(CompletedReply {
                    reply: Err(error), needs_project_folder: true, workload: None, check_handoff: None, maintenance: None,
                }),
                other => other,
            };
            let d = self.delay.get(agent.id).copied().unwrap_or(10);
            let gate = self.wait_for_gpt.clone().filter(|_| agent.id == "claude");
            let answer_gate = self.answer_gates.iter().find(|gate| gate.agent == agent.id && gate.answer == answer).cloned();
            Box::pin(async move {
                let ready = async {
                    if let Some(gate) = answer_gate {
                        gate.started.notify_one();
                        gate.release.notified().await;
                    }
                    if let Some(gate) = gate {
                        gate.notified().await;
                    }
                    tokio::time::sleep(Duration::from_millis(d)).await;
                };
                tokio::select! {
                    _ = ready => r,
                    _ = cancel.cancelled() => Err("stopped".into()),
                }
            })
        }
        fn event(&self, e: &Event) {
            if let Some(hook) = self.on_message.as_ref().filter(|_| e.kind == "message") {
                hook(e);
            }
            if e.kind == "message" && e.sender == "gpt" {
                if let Some(gate) = &self.wait_for_gpt {
                    gate.notify_one();
                }
            }
        }
        fn thinking(&self, _agents: Vec<String>, _round: u32) {}
        fn installed(&self, agent: &'static Agent) -> bool {
            self.installed.contains(agent.id)
        }
        fn local_ai_priority(&self) -> Vec<String> {
            self.local_priority.clone()
        }
        fn cloud_below_threshold(&self, id: &str, _now: u64) -> bool {
            self.cloud_below.contains(id)
        }
        fn local_powered_off(&self, id: &str) -> bool {
            self.off_locals.lock().unwrap().contains(id)
        }
        fn power_on_local(&self, id: &str) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send>> {
            self.power_log.lock().unwrap().push(format!("on {id}"));
            if let Some(hook) = &self.power_hook {
                hook(id);
            }
            let result = self.power_results.get(id).cloned().unwrap_or(Ok(()));
            let off_locals = self.off_locals.clone();
            let registry = self.auto_power.clone();
            let id = id.to_string();
            let gate = self.power_gate.clone();
            Box::pin(async move {
                if let Some((started, release)) = gate {
                    started.notify_one();
                    release.notified().await;
                }
                if result.is_ok() && off_locals.lock().unwrap().remove(&id) { registry.claim(&id); }
                result
            })
        }
        fn power_off_local(&self, id: &str) -> bool {
            if !self.auto_power.release_if_idle(id) { return false; }
            self.power_log.lock().unwrap().push(format!("off {id}"));
            self.off_locals.lock().unwrap().insert(id.to_string());
            true
        }
        fn auto_power(&self) -> &crate::auto_power::Registry {
            &self.auto_power
        }
        fn validate_ci_wait(&self, _commit: &str) -> Result<(), String> {
            self.ci_wait_error.clone().map_or(Ok(()), Err)
        }
        fn remember(&self, _agent: &'static Agent, _reply: &str) -> Option<String> {
            None
        }
        fn extra_answers(&self, extra: &HashMap<String, u32>, pulled_in: usize) {
            self.allowance_updates.lock().unwrap().push((extra.clone(), pulled_in));
        }
    }

    /// Only catches a turn that never ends. A busy CI machine can stall for over ten seconds, and
    /// these tests check what a turn does, not how fast the machine is.
    const HANG_LIMIT: Duration = Duration::from_secs(60);
    /// For turns that must end without waiting for a slow AI: shorter than that AI's delay (30 s or more).
    const STOP_LIMIT: Duration = Duration::from_secs(20);

    fn fake(script: impl Fn(&str, u32, &[Event]) -> Result<String, String> + Send + Sync + 'static) -> Fake {
        Fake {
            script: Box::new(script),
            usage: None,
            delay: HashMap::new(),
            wait_for_gpt: None,
            answer_gates: vec![],
            allowance_updates: Mutex::new(vec![]),
            asked: Mutex::new(vec![]),
            installed: ["gpt", "claude", "gemini"].into_iter().collect(),
            care: false,
            locals: vec![],
            local_priority: vec![],
            cloud_below: Default::default(),
            ci_wait_error: None,
            needs_project_folder: false,
            off_locals: Default::default(),
            power_results: HashMap::new(),
            power_hook: None,
            power_gate: None,
            power_log: Mutex::new(vec![]),
            auto_power: Default::default(),
            on_message: None,
        }
    }

    fn setup() -> (Arc<Store>, String) {
        let dir = std::env::temp_dir().join(format!("consilium-council-{}", uuid::Uuid::new_v4()));
        let store = Arc::new(Store::new(dir).unwrap());
        let c = store.create("t").unwrap().id;
        store.append(&c, "human", "message", vec![], "hello").unwrap();
        (store, c)
    }

    #[tokio::test]
    async fn checked_handoff_wakes_only_the_saved_local_recipient() {
        use crate::tasks::{self, handoff, CheckHandoff};
        use Offer::*;
        #[derive(Clone, Copy, Debug)]
        enum Offer { Explicit(&'static str), Automatic, Ambiguous, AmbiguousRemote, Reassigned }
        struct Trial {
            inner: Fake,
            store: Arc<Store>,
            binding: String,
            offer: Offer,
        }

        impl Host for Trial {
            fn resolve_agent(&self, id: &str) -> Option<&'static Agent> { self.inner.resolve_agent(id) }
            fn ask(&self, agent: &'static Agent, n: u32, rounds: u32, events: Vec<Event>, cancel: CancellationToken) -> Reply {
                let board = tasks::load(self.store.dir(), &events[0].conversation);
                let reply = self.inner.ask(agent, n, rounds, events, cancel);
                let guard = agents::is_local(agent).then(|| match self.offer {
                    Ambiguous | AmbiguousRemote => CheckHandoff::Unresolved,
                    _ => CheckHandoff::Reserved { id: 2, binding: self.binding.clone() },
                });
                Box::pin(async move {
                    let mut done = reply.await?;
                    if let (Some(check), Ok(answer)) = (&guard, &mut done.reply) {
                        if let Some(text) = crate::local_focus::hand_over(
                            &answer.text, agent.id, &board, Some("gpt"), true, Some(check),
                        ) {
                            answer.text = text;
                        }
                    }
                    done.check_handoff = guard;
                    Ok(done)
                })
            }
            fn tasks(&self, agent: &'static Agent, text: &str, event: &Event, check: Option<&CheckHandoff>) -> tasks::TaskUpdate {
                tasks::apply_reply(self.store.dir(), &event.conversation, agent.id, &tasks::task_lines(text),
                    tasks::additions::Additions::Hold, check).unwrap().0
            }
            fn event(&self, _: &Event) {}
            fn thinking(&self, _: Vec<String>, _: u32) {}
            fn installed(&self, agent: &'static Agent) -> bool { self.inner.installed(agent) }
            fn remember(&self, _: &'static Agent, _: &str) -> Option<String> { None }
        }

        let local = power_fixture("hostlocal");
        for (offer, stale, expected) in [
            (Explicit("@ChatGPT"), false, Some("gpt")),
            (Explicit("@gpt"), false, Some("gpt")),
            (Explicit("@ChatGPT"), true, None),
            (Explicit("@ChatGPT-other-host"), false, Some("gpt-other-host")),
            (Explicit("@ChatGPT-other-host"), true, None),
            (Automatic, false, Some("gpt")),
            (Automatic, true, None),
            (Ambiguous, false, None),
            (AmbiguousRemote, false, None),
            (Reassigned, false, Some("gemini")),
        ] {
            let (store, c) = setup();
            tasks::apply(store.dir(), &c, local.id, &tasks::task_lines("TASK: take First\nTASK: take Second")).unwrap();
            let snapshot = handoff::load_dispatch(store.dir()).unwrap();
            let binding = handoff::issued_binding(&snapshot.bindings[&2], 2);
            if matches!(offer, Reassigned) {
                tasks::apply(store.dir(), &c, "human", &tasks::task_lines("TASK: hand #2 to @gemini")).unwrap();
            }
            if stale {
                for owner in ["gemini", local.id] {
                    tasks::apply(store.dir(), &c, "human", &tasks::task_lines(&format!("TASK: hand #2 to @{owner}"))).unwrap();
                }
            }
            for waiter in ["gpt", "claude"] {
                crate::waiting::set_ci(store.dir(), &c, waiter, "abc1234").unwrap();
            }
            let inner = powered_fake(move |id, _, _| Ok(if id == local.id {
                match offer {
                    Explicit(recipient) => format!("TASK: hand #1 to @claude\nTASK: hand #2 to {recipient}"),
                    AmbiguousRemote => "TASK: hand #2 to @ChatGPT-other-host\n@gpt-other-host please take it".into(),
                    _ => "BEYOND: the check still fails".into(),
                }
            } else { "acknowledged".into() }), &[local], &[]);
            let host = Arc::new(Trial { inner, store: store.clone(), binding, offer });
            let turn = Turn { conversation: c.clone(), targets: ids(&[local.id]), rounds: 1,
                members: ids(&[local.id, "gpt", "claude"]) };
            tokio::time::timeout(HANG_LIMIT, run(turn, store.clone(), Arc::new(Bench::new()), host.clone(),
                CancellationToken::new())).await.unwrap();
            let board = tasks::load(store.dir(), &c);
            assert_eq!(board.tasks[0], snapshot.board.tasks[0]);
            assert_eq!(board.tasks[1].owner.as_deref(), Some(expected.unwrap_or(local.id)));
            let wake = expected == Some("gpt");
            assert!(store.is_waiting(&c, "claude"));
            assert_eq!(store.is_waiting(&c, "gpt"), !wake, "{offer:?}");
            let events = store.load(&c).unwrap();
            let saved = events.iter().find(|e| e.sender == local.id && e.kind == "message").unwrap();
            assert!(saved.to.is_empty(), "{offer:?}: {:?}", saved.to);
            if !matches!(offer, Explicit(_) | AmbiguousRemote) {
                assert!(!saved.text.lines().any(|line| line.starts_with('@')), "{}", saved.text);
            }
            assert_eq!(events.iter().filter(|e| e.sender == local.id && e.kind == "message").count(), 1);
            assert_eq!(progress(&events).answered.get(local.id), Some(&1), "a receipt must not reset the turn");
            let owner = prompt::handoff_receipt(saved, &events).unwrap_or_default();
            let remote = prompt::mentioned_on(&saved.text, "other-host", &owner);
            assert_eq!(remote, if expected == Some("gpt-other-host") { ids(&["gpt"]) } else { vec![] },
                "linked dispatch for {offer:?}, stale={stale}");
            let calls = host.inner.asked.lock().unwrap().iter().map(|(id, _)| id.clone()).collect::<Vec<_>>();
            assert_eq!(calls, if wake { ids(&[local.id, "gpt"]) } else { ids(&[local.id]) });
            std::fs::remove_dir_all(store.dir()).unwrap();
        }
    }

    #[test]
    fn failed_check_defers_handoff_mentions_but_keeps_independent_questions() {
        let text = "@gemini check the log\nTASK: hand #1 to @claude\nTASK: hand #2 to @gpt\n@gpt please take it";
        let mut to = prompt::mentioned_agents(text);
        let deferred = defer_handoff_mentions(text, &mut to);
        assert_eq!(to, ["gemini"]);
        assert_eq!(deferred, ["claude", "gpt"]);
    }

    fn ids(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    async fn go(store: &Arc<Store>, c: &str, host: Arc<Fake>, targets: &[&str], rounds: u32, bench: Arc<Bench>) -> Vec<Event> {
        go_with_members(store, c, host, targets, &["gpt", "claude", "gemini"], rounds, bench).await
    }

    async fn go_with_members(
        store: &Arc<Store>,
        c: &str,
        host: Arc<Fake>,
        targets: &[&str],
        members: &[&str],
        rounds: u32,
        bench: Arc<Bench>,
    ) -> Vec<Event> {
        let turn = Turn { conversation: c.into(), targets: ids(targets), rounds, members: ids(members) };
        tokio::time::timeout(HANG_LIMIT, run(turn, store.clone(), bench, host, CancellationToken::new()))
            .await
            .expect("the turn ends");
        store.load(c).unwrap()
    }

    fn said(events: &[Event]) -> Vec<(String, String)> {
        events.iter().filter(|e| e.kind == "message" && e.sender != "human").map(|e| (e.sender.clone(), e.text.clone())).collect()
    }

    #[tokio::test]
    async fn malformed_exact_cloud_review_reply_cannot_create_a_new_request_or_command() {
        use crate::cloud_review::{Invitation, Item, Kind};
        let (store, c) = setup();
        let source = store.append(&c, "local-fixture", "message", vec![], "REQUEST: Continue the real task?").unwrap();
        let invite = Invitation {
            item: Item { event_id: source.id.clone(), index: 0, kind: Kind::Request,
                digest: crate::cloud_review::source_digest(&source), sender: source.sender.clone() },
            reviewer: "gpt".into(), workspace: None, deny_only: false,
        };
        let invitation = store.append(&c, CONSILIUM, "system", ids(&["gpt"]),
            &crate::cloud_review::invitation_note(&invite, "Continue the real task?")).unwrap();
        let later = store.append(&c, "human", "message", vec![], "A later request is not this review").unwrap();
        let latest = invitation.id.clone();
        let host = Arc::new(fake(move |_, _, events| {
            assert_eq!(events.last().unwrap().id, latest);
            assert!(events.iter().all(|event| event.id != later.id));
            Ok("REQUEST: Approve a different task?\nTASK: done #1\n@claude\n```powershell\nWrite-Output 'bad'\n```".into())
        }));
        let turn = Turn { conversation: c.clone(), targets: ids(&["gpt"]), rounds: 1, members: ids(&["gpt", "claude"]) };
        let council = Council::new_with_allowance(turn, store.clone(), Arc::new(Bench::new()), host.clone(),
            CancellationToken::new(), None, (HashMap::new(), 0), HashMap::from([("gpt".into(), VecDeque::from([Dispatch::from(&invitation)]))]), None);
        tokio::time::timeout(HANG_LIMIT, council.run()).await.unwrap();
        let events = store.load(&c).unwrap();
        let reply = events.iter().find(|event| event.trigger.as_deref() == Some(invitation.id.as_str()) && event.sender == "gpt" && event.kind == "message").unwrap();
        assert!(reply.text.starts_with("Cloud review returned no valid decision."));
        assert!(reply.requests.is_empty() && reply.to.is_empty());
        assert!(crate::runcmd::fenced_blocks(&reply.text).is_empty());
        assert!(crate::tasks::task_lines(&reply.text).is_empty());
        assert!(host.asked.lock().unwrap().iter().all(|(id, _)| id == "gpt"));
    }


    #[tokio::test]
    async fn workload_stays_reserved_until_reply_tasks_are_saved() {
        struct LeasedHost {
            inner: Fake,
            store: Arc<Store>,
            conversation: String,
            dir: std::path::PathBuf,
            key: String,
            checked: Mutex<Vec<&'static str>>,
        }

        impl LeasedHost {
            fn claim(&self) -> crate::task_reservations::Claim {
                crate::task_reservations::Claim {
                    task: Some(self.key.clone()), provider: "gpt".into(), effort: 2,
                }
            }

            fn assert_reserved(&self) {
                let error = crate::task_reservations::reserve(&self.dir, |_| Ok(vec![self.claim()]))
                    .expect_err("a competing request must not claim this task");
                assert_eq!(error.kind(), std::io::ErrorKind::WouldBlock);
            }
        }

        impl Host for LeasedHost {
            fn ask(&self, agent: &'static Agent, answer: u32, rounds: u32, events: Vec<Event>, cancel: CancellationToken) -> Reply {
                let workload = crate::task_reservations::reserve(&self.dir, |_| Ok(vec![self.claim()]))
                    .unwrap().unwrap();
                let reply = self.inner.ask(agent, answer, rounds, events, cancel);
                Box::pin(async move {
                    let mut completed = reply.await?;
                    completed.workload = Some(workload);
                    Ok(completed)
                })
            }

            fn event(&self, event: &Event) {
                if event.sender == "gpt" && event.kind == "message" {
                    assert!(self.store.load(&self.conversation).unwrap()
                        .iter().any(|saved| saved.id == event.id));
                    assert_eq!(
                        crate::tasks::load(self.store.dir(), &self.conversation).tasks[0].status,
                        crate::tasks::Status::Doing,
                    );
                    self.assert_reserved();
                    self.checked.lock().unwrap().push("persisted");
                }
                self.inner.event(event);
            }

            fn tasks(&self, agent: &'static Agent, text: &str, _event: &Event, _check: Option<&crate::tasks::CheckHandoff>) -> crate::tasks::TaskUpdate {
                self.assert_reserved();
                let note = crate::tasks::apply(
                    self.store.dir(), &self.conversation, agent.id,
                    &crate::tasks::task_lines(text),
                ).unwrap();
                assert_eq!(
                    crate::tasks::load(self.store.dir(), &self.conversation).tasks[0].status,
                    crate::tasks::Status::Done,
                );
                self.assert_reserved();
                self.checked.lock().unwrap().push("tasks saved");
                crate::tasks::TaskUpdate { note, checked_recipient: None }
            }

            fn thinking(&self, agents: Vec<String>, round: u32) {
                self.inner.thinking(agents, round);
            }
            fn installed(&self, agent: &'static Agent) -> bool {
                self.inner.installed(agent)
            }
            fn remember(&self, agent: &'static Agent, text: &str) -> Option<String> {
                self.inner.remember(agent, text)
            }
        }

        let (store, conversation) = setup();
        crate::tasks::apply(
            store.dir(), &conversation, "gpt",
            &crate::tasks::task_lines("TASK: take Persist leased answer"),
        ).unwrap();
        let (_, keys) = crate::tasks::load_dispatch_snapshot(store.dir()).unwrap();
        let host = Arc::new(LeasedHost {
            inner: fake(|_, _, _| Ok("TASK: done #1".into())),
            store: store.clone(),
            conversation: conversation.clone(),
            dir: store.dir().join("task-reservations"),
            key: keys[&1].clone(),
            checked: Mutex::new(Vec::new()),
        });
        let turn = Turn {
            conversation, targets: ids(&["gpt"]), rounds: 1, members: ids(&["gpt"]),
        };
        tokio::time::timeout(
            HANG_LIMIT,
            run(turn, store.clone(), Arc::new(Bench::new()), host.clone(), CancellationToken::new()),
        ).await.expect("the turn ends and drops its lease");

        assert_eq!(*host.checked.lock().unwrap(), vec!["persisted", "tasks saved"]);
        let next = crate::task_reservations::reserve(&host.dir, |_| Ok(vec![host.claim()]))
            .unwrap().expect("processed reply released its lease");
        drop(next);
        std::fs::remove_dir_all(store.dir()).unwrap();
    }

    /// Updating the board and switching a model off wait for locks and processes. One thread carries
    /// every answer here, so a step that waited on it would find that nothing else moves meanwhile.
    #[tokio::test]
    async fn waiting_for_the_board_or_a_model_holds_up_no_other_answer() {
        struct Waits {
            inner: Fake,
            beats: Arc<std::sync::atomic::AtomicUsize>,
            moved: Mutex<Vec<(&'static str, bool)>>,
        }
        impl Waits {
            fn wait(&self, what: &'static str) {
                let before = self.beats.load(std::sync::atomic::Ordering::SeqCst);
                let until = std::time::Instant::now() + Duration::from_secs(5);
                let moved = loop {
                    if self.beats.load(std::sync::atomic::Ordering::SeqCst) > before + 2 { break true; }
                    if std::time::Instant::now() > until { break false; }
                    std::thread::sleep(Duration::from_millis(2));
                };
                self.moved.lock().unwrap().push((what, moved));
            }
        }
        impl Host for Waits {
            fn ask(&self, agent: &'static Agent, n: u32, rounds: u32, events: Vec<Event>, cancel: CancellationToken) -> Reply {
                self.inner.ask(agent, n, rounds, events, cancel)
            }
            fn event(&self, _: &Event) {}
            fn thinking(&self, _: Vec<String>, _: u32) {}
            fn installed(&self, _: &'static Agent) -> bool { true }
            fn remember(&self, _: &'static Agent, _: &str) -> Option<String> { None }
            fn auto_power(&self) -> &crate::auto_power::Registry { self.inner.auto_power() }
            fn tasks(&self, _: &'static Agent, _: &str, _: &Event, _: Option<&crate::tasks::CheckHandoff>) -> crate::tasks::TaskUpdate {
                self.wait("board");
                crate::tasks::TaskUpdate::default()
            }
            fn power_off_local(&self, id: &str) -> bool {
                self.wait("model");
                self.inner.auto_power.release_if_idle(id)
            }
        }
        let (store, conversation) = setup();
        let beats = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let beating = beats.clone();
        let heart = tokio::spawn(async move {
            loop {
                beating.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        });
        let host = Arc::new(Waits { inner: fake(|_, _, _| Ok("Done.".into())), beats, moved: Mutex::default() });
        host.inner.auto_power.claim("qwen");
        let turn = Turn { conversation, targets: ids(&["gpt"]), rounds: 1, members: ids(&["gpt"]) };
        tokio::time::timeout(HANG_LIMIT, run(turn, store.clone(), Arc::new(Bench::new()), host.clone(), CancellationToken::new())).await.unwrap();
        heart.abort();
        assert_eq!(*host.moved.lock().unwrap(), [("board", true), ("model", true)]);
        std::fs::remove_dir_all(store.dir()).unwrap();
    }

    #[tokio::test]
    async fn a_local_ai_known_only_to_the_host_is_asked_when_addressed() {
        let local = crate::customai::test_agent(crate::customai::CustomAi {
            id: "hostlocal".into(),
            name: "Host Local".into(),
            base_url: "http://127.0.0.1:18080/v1".into(),
            model: "test-local".into(),
            local: true,
            host: None,
            launcher: None,
        });
        let (store, c) = setup();
        let mut host = fake(|_, _, _| Ok("ready".into()));
        host.locals = vec![local];
        host.installed.insert(local.id);
        let events = go_with_members(&store, &c, Arc::new(host), &["hostlocal"], &["hostlocal"], 1, Arc::new(Bench::new())).await;
        assert_eq!(said(&events), [("hostlocal".to_string(), "ready".to_string())]);
    }

    #[tokio::test]
    async fn running_out_of_usage_after_answering_needs_no_stand_in() {
        let (store, c) = setup();
        let bench = Arc::new(Bench::new());
        let mut host = fake(|id, _, _| Ok(format!("{id} answered")));
        // A usage reading can arrive between the saved answer and the AI's check for more work.
        let reading = bench.clone();
        host.on_message = Some(Box::new(move |e| {
            if e.sender == "gpt" {
                reading.bench("gpt", now_ms() + 3_600_000, true);
            }
        }));
        let events = go(&store, &c, Arc::new(host), &["gpt"], 1, bench).await;
        assert_eq!(said(&events), [("gpt".to_string(), "gpt answered".to_string())]);
        assert!(!events.iter().any(|e| e.text.contains("sitting out")), "an AI that finished its part isn't sitting out");
    }

    #[tokio::test]
    async fn a_ci_wait_is_hidden_accounted_and_survives_a_restart() {
        let (store, c) = setup();
        let usage = crate::store::TokenUsage { input_tokens: 100, output_tokens: 4, total_tokens: 104, ..Default::default() };
        let mut first = fake(|_, _, _| Ok("WAIT: ci AbC1234".into()));
        first.usage = Some(usage);
        let events = go(&store, &c, Arc::new(first), &["gpt"], 1, Arc::new(Bench::new())).await;
        assert!(store.is_waiting(&c, "gpt"));
        assert!(!events.iter().any(|e| e.sender == "gpt" && (e.kind == "message" || e.kind == "system" || e.kind == "error")));
        assert!(events.iter().any(|e| e.sender == "gpt" && e.kind == "seen" && e.seen.is_empty() && e.usage == Some(usage)));

        let host = Arc::new(fake(|_, _, _| Ok("must not run".into())));
        let turn = Turn { conversation: c.clone(), targets: ids(&["gpt"]), rounds: 1, members: ids(&["gpt"]) };
        let resumed = Council::new(turn, store.clone(), Arc::new(Bench::new()), host.clone(), CancellationToken::new());
        tokio::time::timeout(HANG_LIMIT, resumed.run()).await.expect("the filtered restart ends");
        assert!(host.asked.lock().unwrap().is_empty(), "a restart must not invoke a waiting AI");
    }

    #[tokio::test]
    async fn only_a_local_ais_bare_idle_is_hidden_and_its_usage_is_counted() {
        let local = crate::customai::test_agent(crate::customai::CustomAi {
            id: "localidle".into(),
            name: "Local Idle".into(),
            base_url: "http://127.0.0.1:18080/v1".into(),
            model: "test-local".into(),
            local: true,
            host: None,
            launcher: None,
        });
        let usage = crate::store::TokenUsage { input_tokens: 100, output_tokens: 1, total_tokens: 101, ..Default::default() };

        let (store, c) = setup();
        let mut host = fake(|_, _, _| Ok("IDLE".into()));
        host.locals = vec![local];
        host.installed.extend([local.id]);
        host.usage = Some(usage);
        let events = go_with_members(&store, &c, Arc::new(host), &["localidle"], &["localidle"], 1, Arc::new(Bench::new())).await;
        assert!(!events.iter().any(|e| e.sender == "localidle" && (e.kind == "message" || e.kind == "system" || e.kind == "error")));
        assert!(events.iter().any(|e| e.sender == "localidle" && e.kind == "seen" && e.usage == Some(usage)));

        let (store, c) = setup();
        let mut host = fake(|_, _, _| Ok("IDLE until #12 is unblocked".into()));
        host.locals = vec![local];
        host.installed.extend([local.id]);
        let events = go_with_members(&store, &c, Arc::new(host), &["localidle"], &["localidle"], 1, Arc::new(Bench::new())).await;
        assert_eq!(said(&events), vec![("localidle".into(), "IDLE until #12 is unblocked".into())]);

        let (store, c) = setup();
        let events = go(&store, &c, Arc::new(fake(|_, _, _| Ok("IDLE".into()))), &["gpt"], 1, Arc::new(Bench::new())).await;
        assert_eq!(said(&events), vec![("gpt".into(), "IDLE".into())]);
    }

    #[tokio::test]
    async fn an_unsupported_wait_is_visible_and_never_persisted() {
        let (store, c) = setup();
        let events = go(
            &store,
            &c,
            Arc::new(fake(|_, _, _| Ok("WAIT: release v0.3.68".into()))),
            &["gpt"],
            1,
            Arc::new(Bench::new()),
        )
        .await;
        assert!(!store.is_waiting(&c, "gpt"));
        assert!(events.iter().any(|e| {
            e.sender == "gpt" && e.kind == "error" && e.text.contains("release and PR waits are not supported")
        }));
    }

    #[tokio::test]
    async fn an_untracked_commit_wait_is_visible_and_never_persisted() {
        let (store, c) = setup();
        let usage = crate::store::TokenUsage { input_tokens: 10, output_tokens: 4, total_tokens: 14, ..Default::default() };
        let mut host = fake(|_, _, _| Ok("WAIT: ci deadbee".into()));
        host.usage = Some(usage);
        host.ci_wait_error = Some(
            "CI wait rejected: deadbee is not the default-branch commit Consilium is tracking.".into(),
        );
        let events = go(&store, &c, Arc::new(host), &["gpt"], 1, Arc::new(Bench::new())).await;

        assert!(!store.is_waiting(&c, "gpt"));
        assert!(events.iter().any(|e| {
            e.sender == "gpt"
                && e.kind == "error"
                && e.text.contains("not the default-branch commit")
                && e.usage == Some(usage)
        }));
    }

    #[tokio::test]
    async fn a_new_human_message_clears_wait_and_a_stale_reply_cannot_restore_it() {
        let (store, c) = setup();
        let gate = AnswerGate::new("gpt", 1);
        let mut host = fake(|_, _, events| {
            let latest = events.iter().rev().find(|e| e.sender == "human").map(|e| e.text.as_str()).unwrap_or("");
            Ok(if latest == "hello" { "WAIT: ci abc1234" } else { "answered the follow-up" }.into())
        });
        host.answer_gates.push(gate.clone());
        let host = Arc::new(host);
        let turn = Turn { conversation: c.clone(), targets: ids(&["gpt"]), rounds: 1, members: ids(&["gpt"]) };
        let council = Arc::new(Council::new(turn, store.clone(), Arc::new(Bench::new()), host.clone(), CancellationToken::new()));
        let runner = council.clone();
        let done = tokio::spawn(async move { runner.run().await });

        gate.wait_started().await;
        crate::waiting::set_ci(store.dir(), &c, "gpt", "deadbee").unwrap();
        let human = store.append(&c, "human", "message", vec!["gpt".into()], "follow-up").unwrap();
        assert!(council.join(&human, &["gpt".into()], &spawn_here));
        assert!(!store.is_waiting(&c, "gpt"), "the human wakes every waiter in the conversation");
        gate.release.notify_one();
        gate.wait_started().await;
        gate.release.notify_one();
        tokio::time::timeout(HANG_LIMIT, done).await.expect("the fresh message is answered").unwrap();

        assert!(!store.is_waiting(&c, "gpt"), "the stale WAIT cannot race the human message back in");
        let events = store.load(&c).unwrap();
        let reply = events.iter().find(|e| e.text == "answered the follow-up").unwrap();
        assert_eq!(reply.seen, vec![human.id.clone()]);
        assert_eq!(reply.trigger.as_deref(), Some(human.id.as_str()));
    }

    #[tokio::test]
    async fn a_queued_command_follow_up_keeps_its_trigger_after_an_unrelated_message_is_already_filed() {
        use crate::store::DeliveryContext;

        let (store, c) = setup();
        let request = store.append_human_with_context(
            &c, ids(&["gpt"]), "Group A request", vec![], Some("Signal"), None,
            DeliveryContext { trigger: None, signal_group: Some("group-a".into()) },
        ).unwrap();
        let suggestion = store.append_answer_with_trigger(
            &c, "gpt", vec![], "A command suggestion", None, vec![request.id.clone()], Some(request.id),
        ).unwrap();
        let receipt = store.append_human_with_context(
            &c, ids(&["gpt"]), "Ran command from ChatGPT's message", vec![], None, None,
            DeliveryContext { trigger: Some(suggestion.id.clone()), signal_group: None },
        ).unwrap();
        let unrelated = store.append_human_with_context(
            &c, ids(&["claude"]), "Group B request", vec![], Some("Signal"), None,
            DeliveryContext { trigger: None, signal_group: Some("group-b".into()) },
        ).unwrap();
        let turn = Turn { conversation: c.clone(), targets: ids(&["gpt"]), rounds: 1, members: ids(&["gpt", "claude"]) };
        let expected_last = receipt.id.clone();
        let host = Arc::new(fake(move |_, _, events| {
            assert_eq!(events.last().unwrap().id, expected_last);
            assert!(events.iter().all(|event| event.id != unrelated.id));
            Ok("follow-up to the command receipt".into())
        }));
        let council = Council::new_with_allowance(
            turn, store.clone(), Arc::new(Bench::new()), host, CancellationToken::new(), None,
            (HashMap::new(), 0), HashMap::from([("gpt".into(), VecDeque::from([Dispatch::from(&receipt)]))]), None,
        );
        council.run().await;
        let events = store.load(&c).unwrap();
        let reply = events.iter().find(|event| event.text == "follow-up to the command receipt").unwrap();
        assert!(reply.seen.is_empty(), "command receipts are not ordinary human requests");
        assert_eq!(reply.trigger.as_deref(), Some(receipt.id.as_str()));
    }

    #[tokio::test]
    async fn an_explicit_ai_mention_clears_and_wakes_that_waiter() {
        let (store, c) = setup();
        let question = store.load(&c).unwrap()[0].id.clone();
        crate::waiting::set_ci(store.dir(), &c, "claude", "abc1234").unwrap();
        let host = Arc::new(fake(|id, _, _| {
            Ok(if id == "gpt" { "@claude check the result" } else { "checked" }.into())
        }));
        let turn = Turn { conversation: c.clone(), targets: ids(&["gpt"]), rounds: 1, members: ids(&["gpt", "claude"]) };
        let council = Council::new(turn, store.clone(), Arc::new(Bench::new()), host.clone(), CancellationToken::new());
        tokio::time::timeout(HANG_LIMIT, council.run()).await.expect("the mention is answered");
        assert!(!store.is_waiting(&c, "claude"));
        assert!(host.asked.lock().unwrap().iter().any(|(id, _)| id == "claude"));
        let messages = store.load(&c).unwrap();
        let gpt = messages.iter().find(|e| e.kind == "message" && e.sender == "gpt").unwrap();
        let claude = messages.iter().find(|e| e.kind == "message" && e.sender == "claude").unwrap();
        assert_eq!(gpt.seen, vec![question]);
        assert!(claude.seen.is_empty(), "a peer mention does not answer the human's message");
    }

    #[tokio::test]
    async fn everyone_answers_at_once_without_waiting_for_each_other() {
        let (store, c) = setup();
        let mut f = fake(|id, _, _| Ok(format!("hi from {id}")));
        // Claude is asked first and can finish only after the GPT reply is published.
        // A sequential council would time out in go() while waiting for Claude.
        f.wait_for_gpt = Some(Arc::new(tokio::sync::Notify::new()));
        let ev = go(&store, &c, Arc::new(f), &["claude", "gpt"], 1, Arc::new(Bench::new())).await;
        assert_eq!(said(&ev), vec![("gpt".into(), "hi from gpt".into()), ("claude".into(), "hi from claude".into())]);
    }

    #[tokio::test]
    async fn stopping_one_ai_in_its_council_box_ends_its_answer_and_the_others_carry_on() {
        let (store, c) = setup();
        let mut f = fake(|id, _, _| Ok(format!("hi from {id}")));
        // Claude would take a minute (a slow local model, say); ChatGPT is quick.
        f.delay.insert("claude", 60_000);
        f.delay.insert("gpt", 300);
        let turn = Turn { conversation: c.clone(), targets: ids(&["claude", "gpt"]), rounds: 1, members: ids(&["gpt", "claude", "gemini"]) };
        let council = Arc::new(Council::new(turn, store.clone(), Arc::new(Bench::new()), Arc::new(f), CancellationToken::new()));
        let running = tokio::spawn({
            let council = council.clone();
            async move { council.run().await }
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(council.stop_agent("claude"));
        tokio::time::timeout(STOP_LIMIT, running).await.expect("the turn ends without waiting for Claude").unwrap();
        let ev = store.load(&c).unwrap();
        assert_eq!(said(&ev), vec![("gpt".into(), "hi from gpt".into())]);
        assert!(ev.iter().any(|e| e.sender == "claude" && e.text == "Stopped Claude."), "its stop is noted");
        assert!(!council.stop_agent("claude"), "the turn is over");
    }

    #[tokio::test]
    async fn a_harness_run_joins_a_discussion_and_changes_nothing_in_it() {
        // The run mentions an AI and asks something itself; neither reaches the discussion.
        let start = |paused: bool| {
            let (store, c) = setup();
            store.append(&c, "human", "message", vec!["gpt".into()], "Talk it over").unwrap();
            let mut host = fake(|id, _, _| Ok(match id {
                "claude" => "Done. @gemini look too\nREQUEST: Ship it?",
                _ => "My view",
            }.into()));
            host.delay.insert("claude", 50);
            let host = Arc::new(host);
            let turn = Turn { conversation: c.clone(), targets: ids(&["gpt"]), rounds: 2, members: ids(&["gpt", "claude", "gemini"]) };
            let council = Council::new(turn, store.clone(), Arc::new(Bench::new()), host.clone(), CancellationToken::new());
            council.shared.state.lock().unwrap().paused = paused;
            let run = store.append_harness_run(&c, "claude", "@claude Check the save flow").unwrap();
            assert!(council.join(&run, &ids(&["claude"]), &|task| { tokio::spawn(task); }));
            (store, c, host, council, run)
        };
        let times = |host: &Fake, id: &str| host.asked.lock().unwrap().iter().filter(|(asked, _)| asked == id).count();
        let answered = |store: &Store, c: &str, run: &Event| store.load(c).unwrap().iter()
            .any(|e| e.sender == "claude" && e.trigger.as_deref() == Some(run.id.as_str()));

        // An AI's question to the human holds the discussion, and the run goes ahead.
        let (store, c, host, council, run) = start(true);
        council.run().await;
        assert!(answered(&store, &c, &run));
        assert_eq!((times(&host, "claude"), times(&host, "gpt"), times(&host, "gemini")), (1, 0, 0));
        assert!(council.shared.state.lock().unwrap().paused, "the question still waits for the human");

        // A message for somebody else, while Claude is at it, asks nothing of Claude.
        let (store, c, host, council, run) = start(false);
        let other = store.append(&c, "human", "message", vec!["gpt".into()], "@gpt and the docs").unwrap();
        assert!(council.join(&other, &ids(&["gpt"]), &|task| { tokio::spawn(task); }));
        council.run().await;
        assert!(answered(&store, &c, &run));
        assert_eq!((times(&host, "claude"), times(&host, "gemini")), (1, 0));
        assert!(times(&host, "gpt") >= 1);
        assert!(!council.shared.state.lock().unwrap().paused, "the run's own question pauses nobody");
    }

    const CARD_ANSWER: &str = r#"WIDGET-ACTION: {"widget_id":"trip","version":1,"action":"submit","payload":{},"recipient":{"agent":"claude","event":"e1","handle":"@claude","node":""}}"#;

    #[test]
    fn widget_reply_does_not_restart_a_discussion_on_resume() {
        let (store, c) = setup();
        let answer = store.append(&c, "gpt", "message", vec![], "Already answered").unwrap();
        let card = store.append(&c, "human", "message", ids(&["claude"]), CARD_ANSWER).unwrap();
        let pending = crate::resume::Pending::for_event(&c, card.to.clone(), 1, &card);
        store.append_answer_with_trigger(&c, "claude", vec![], "Thanks", None, vec![], Some(card.id)).unwrap();
        let events = store.load(&c).unwrap();
        let saved = progress(&events);
        assert_eq!(saved.answered, HashMap::from([("gpt".into(), 1)]));
        assert_eq!(saved.last, HashMap::from([("gpt".into(), answer.seq)]));
        assert_eq!(progress_after(&events, pending.after), Progress::default());
    }

    #[tokio::test]
    async fn widget_reply_errors_and_quota_cannot_summon_a_stand_in() {
        for error in ["the program crashed", "Claude AI usage limit reached|9999999999"] {
            let (store, c) = setup();
            let request = store.append(&c, "human", "message", ids(&["claude"]), CARD_ANSWER).unwrap();
            let dispatch = Dispatch::from(&request);
            assert!(dispatch.is_individual() && !dispatch.is_harness());
            let host = Arc::new(fake(move |_, _, _| Err(error.into())));
            let turn = Turn { conversation: c.clone(), targets: ids(&["claude"]), rounds: 1, members: ids(&["claude", "gpt"]) };
            let council = Council::new_with_allowance(turn, store.clone(), Arc::new(Bench::new()), host.clone(), CancellationToken::new(),
                None, (HashMap::new(), 0), HashMap::from([("claude".into(), VecDeque::from([dispatch]))]), None);
            tokio::time::timeout(HANG_LIMIT, council.run()).await.unwrap();
            assert_eq!(*host.asked.lock().unwrap(), [("claude".to_string(), 1)]);
        }
    }

    #[tokio::test]
    async fn widget_reply_keeps_the_discussion_paused_and_other_budgets_intact() {
        let (store, c) = setup();
        let host = Arc::new(fake(|_, _, _| Ok("Thanks. @gemini take a look".into())));
        let turn = Turn { conversation: c.clone(), targets: ids(&["gpt"]), rounds: 2, members: ids(&["claude", "gpt", "gemini"]) };
        let council = Council::new(turn, store.clone(), Arc::new(Bench::new()), host.clone(), CancellationToken::new());
        {
            let mut st = council.shared.state.lock().unwrap();
            st.paused = true;
            st.answered.insert("gpt".into(), 1);
            st.extra.insert("gpt".into(), 2);
        }
        let request = store.append(&c, "human", "message", ids(&["claude"]), CARD_ANSWER).unwrap();
        assert!(council.join(&request, &request.to, &spawn_here));
        tokio::time::timeout(HANG_LIMIT, council.run()).await.unwrap();
        assert_eq!(*host.asked.lock().unwrap(), [("claude".to_string(), 1)]);
        let st = council.shared.state.lock().unwrap();
        assert!(st.paused);
        assert_eq!((st.answered["gpt"], st.extra["gpt"]), (1, 2));
    }

    #[tokio::test]
    async fn a_failed_harness_run_goes_to_no_other_ai_and_a_failed_answer_keeps_the_run_behind_it() {
        // Alone in the turn, the run fails: no stand-in, no alarm, one try.
        let (store, c) = setup();
        let run = store.append_harness_run(&c, "claude", "@claude Check the save flow").unwrap();
        let host = Arc::new(fake(|_, _, _| Err("the program crashed".into())));
        let turn = Turn { conversation: c.clone(), targets: ids(&["claude"]), rounds: 1, members: ids(&["gpt", "claude", "gemini"]) };
        let council = Council::new_with_allowance(turn, store.clone(), Arc::new(Bench::new()), host.clone(), CancellationToken::new(),
            None, (HashMap::new(), 0), HashMap::from([("claude".into(), VecDeque::from([Dispatch::from(&run)]))]), None);
        council.run().await;
        assert_eq!(*host.asked.lock().unwrap(), [("claude".to_string(), 1)]);

        // An ordinary answer fails with a run queued behind it: another AI takes the question,
        // and Claude still runs the harness.
        let (store, c) = setup();
        let ask = store.append(&c, "human", "message", vec!["claude".into()], "Explain this").unwrap();
        let run = store.append_harness_run(&c, "claude", "@claude Check the save flow").unwrap();
        let host = Arc::new(fake(|id, _, events| match (id, events.last().is_some_and(|e| e.harness)) {
            ("claude", false) => Err("a plain failure".into()),
            (id, harness) => Ok(format!("{id} {harness}")),
        }));
        let turn = Turn { conversation: c.clone(), targets: ids(&["claude"]), rounds: 1, members: ids(&["gpt", "claude"]) };
        let queue = VecDeque::from([Dispatch::from(&ask), Dispatch::from(&run)]);
        let council = Council::new_with_allowance(turn, store.clone(), Arc::new(Bench::new()), host.clone(), CancellationToken::new(),
            None, (HashMap::new(), 0), HashMap::from([("claude".into(), queue)]), None);
        council.run().await;
        let answers: Vec<_> = store.load(&c).unwrap().into_iter().filter(|e| e.sender != "human" && e.kind == "message").collect();
        let by = |id: &str| answers.iter().filter(|e| e.trigger.as_deref() == Some(id)).map(|e| e.sender.as_str()).collect::<Vec<_>>();
        assert_eq!(by(&run.id), ["claude"]);
        assert!(!by(&ask.id).contains(&"claude"));
    }

    #[tokio::test]
    async fn a_queued_harness_keeps_an_ordinary_human_approval_pending() {
        let (store, c) = setup();
        let ask = store.append(&c, "human", "message", ids(&["claude"]), "Check the invoice").unwrap();
        let run = store.append_harness_run(&c, "claude", "Review the formatting").unwrap();
        let host = Arc::new(fake(|_, _, events| {
            Ok(if events.last().is_some_and(|event| event.harness) {
                "The formatting is consistent".into()
            } else {
                "REQUEST: Approve the invoice?".into()
            })
        }));
        let turn = Turn { conversation: c.clone(), targets: ids(&["claude"]), rounds: 1, members: ids(&["claude"]) };
        let queue = VecDeque::from([Dispatch::from(&ask), Dispatch::from(&run)]);
        let council = Council::new_with_allowance(turn, store.clone(), Arc::new(Bench::new()), host, CancellationToken::new(),
            None, (HashMap::new(), 0), HashMap::from([("claude".into(), queue)]), None);
        council.run().await;
        assert!(council.shared.state.lock().unwrap().paused);
    }

    #[tokio::test]
    async fn a_failed_harness_still_services_a_single_ordinary_dispatch() {
        let (store, c) = setup();
        let run = store.append_harness_run(&c, "claude", "Review the formatting").unwrap();
        let ask = store.append(&c, "human", "message", ids(&["claude"]), "Check the invoice").unwrap();
        let host = Arc::new(fake(|_, _, events| {
            if events.last().is_some_and(|event| event.harness) {
                Err("formatter unavailable".into())
            } else {
                Ok("Checked".into())
            }
        }));
        let turn = Turn { conversation: c.clone(), targets: ids(&["claude"]), rounds: 1, members: ids(&["claude"]) };
        let queue = VecDeque::from([Dispatch::from(&run), Dispatch::from(&ask)]);
        let council = Council::new_with_allowance(turn, store.clone(), Arc::new(Bench::new()), host.clone(), CancellationToken::new(),
            None, (HashMap::new(), 0), HashMap::from([("claude".into(), queue)]), None);
        tokio::time::timeout(Duration::from_secs(5), council.run()).await.unwrap();
        assert_eq!(host.asked.lock().unwrap().len(), 2);
        let events = store.load(&c).unwrap();
        assert!(events.iter().any(|e| e.kind == "error" && e.trigger.as_deref() == Some(run.id.as_str())));
        assert!(events.iter().any(|e| e.kind == "message" && e.trigger.as_deref() == Some(ask.id.as_str())));
    }

    #[tokio::test]
    async fn a_harness_usage_limit_leaves_only_the_ordinary_message_for_a_stand_in() {
        let (store, c) = setup();
        let run = store.append_harness_run(&c, "claude", "Review the formatting").unwrap();
        let ask = store.append(&c, "human", "message", ids(&["claude"]), "Check the invoice").unwrap();
        let host = Arc::new(fake(|id, _, _| match id {
            "claude" => Err("Claude AI usage limit reached|9999999999".into()),
            _ => Ok("Checked".into()),
        }));
        let turn = Turn { conversation: c.clone(), targets: ids(&["claude"]), rounds: 1, members: ids(&["claude", "gpt"]) };
        let queue = VecDeque::from([Dispatch::from(&run), Dispatch::from(&ask)]);
        let council = Council::new_with_allowance(turn, store.clone(), Arc::new(Bench::new()), host.clone(), CancellationToken::new(),
            None, (HashMap::new(), 0), HashMap::from([("claude".into(), queue)]), None);
        tokio::time::timeout(Duration::from_secs(5), council.run()).await.unwrap();
        assert_eq!(*host.asked.lock().unwrap(), [("claude".into(), 1), ("gpt".into(), 1)]);
        let events = store.load(&c).unwrap();
        let replies: Vec<_> = events.iter().filter(|e| e.kind == "message" && e.sender == "gpt")
            .map(|e| e.trigger.as_deref()).collect();
        assert_eq!(replies, [Some(ask.id.as_str())]);
    }

    #[tokio::test]
    async fn a_failed_question_does_not_suppress_the_next_question_after_a_harness() {
        let (store, c) = setup();
        let first = store.append(&c, "human", "message", ids(&["claude"]), "Check the invoice").unwrap();
        let run = store.append_harness_run(&c, "claude", "Review the formatting").unwrap();
        let last = store.append(&c, "human", "message", ids(&["claude"]), "Check the receipt").unwrap();
        let fail_once = std::sync::atomic::AtomicBool::new(true);
        let host = Arc::new(fake(move |_, _, _| {
            if fail_once.swap(false, std::sync::atomic::Ordering::SeqCst) {
                Err("invoice unavailable".into())
            } else {
                Ok("Checked".into())
            }
        }));
        let turn = Turn { conversation: c.clone(), targets: ids(&["claude"]), rounds: 1, members: ids(&["claude"]) };
        let queue = VecDeque::from([Dispatch::from(&first), Dispatch::from(&run), Dispatch::from(&last)]);
        let council = Council::new_with_allowance(turn, store.clone(), Arc::new(Bench::new()), host.clone(), CancellationToken::new(),
            None, (HashMap::new(), 0), HashMap::from([("claude".into(), queue)]), None);
        tokio::time::timeout(Duration::from_secs(5), council.run()).await.unwrap();
        assert_eq!(host.asked.lock().unwrap().len(), 3);
        let events = store.load(&c).unwrap();
        let replies: Vec<_> = events.iter().filter(|e| e.kind == "message" && e.sender == "claude")
            .map(|e| e.trigger.as_deref()).collect();
        assert_eq!(replies, [Some(run.id.as_str()), Some(last.id.as_str())]);
    }

    #[tokio::test]
    async fn a_harness_behind_a_paused_or_failed_question_runs_once_without_retrying_the_question() {
        for paused in [true, false] {
            let (store, c) = setup();
            let ask = store.append(&c, "human", "message", ids(&["claude"]), "Check the invoice").unwrap();
            let run = store.append_harness_run(&c, "claude", "Review the formatting").unwrap();
            let host = Arc::new(fake(|_, _, events| {
                if events.last().is_some_and(|event| event.harness) {
                    Ok("Formatted".into())
                } else {
                    Err("invoice unavailable".into())
                }
            }));
            let turn = Turn { conversation: c.clone(), targets: ids(&["claude"]), rounds: 1, members: ids(&["claude"]) };
            let queue = VecDeque::from([Dispatch::from(&ask), Dispatch::from(&run)]);
            let council = Council::new_with_allowance(turn, store.clone(), Arc::new(Bench::new()), host.clone(), CancellationToken::new(),
                None, (HashMap::new(), 0), HashMap::from([("claude".into(), queue)]), None);
            council.shared.state.lock().unwrap().paused = paused;
            tokio::time::timeout(Duration::from_secs(5), council.run()).await.unwrap();
            assert_eq!(host.asked.lock().unwrap().len(), if paused { 1 } else { 2 });
            let events = store.load(&c).unwrap();
            assert_eq!(events.iter().filter(|e| e.kind == "message" && e.trigger.as_deref() == Some(run.id.as_str())).count(), 1);
            let st = council.shared.state.lock().unwrap();
            assert_eq!(st.paused, paused);
            if paused {
                assert_eq!(st.dispatches["claude"], VecDeque::from([Dispatch::from(&ask)]));
            } else {
                assert!(!st.dispatches.contains_key("claude"));
            }
        }
    }

    #[tokio::test]
    async fn a_failed_harness_preserves_the_ordinary_message_waiting_behind_it() {
        let (store, c) = setup();
        let first = store.append_harness_run(&c, "claude", "Review the formatting").unwrap();
        let second = store.append_harness_run(&c, "claude", "Review the margins").unwrap();
        let ask = store.append(&c, "human", "message", ids(&["claude"]), "Check the invoice").unwrap();
        let first_id = first.id.clone();
        let host = Arc::new(fake(move |_, _, events| {
            if events.last().is_some_and(|e| e.id == first_id) {
                Err("formatter unavailable".into())
            } else {
                Ok("Checked".into())
            }
        }));
        let turn = Turn { conversation: c.clone(), targets: ids(&["claude"]), rounds: 1, members: ids(&["claude"]) };
        let queue = VecDeque::from([Dispatch::from(&first), Dispatch::from(&second), Dispatch::from(&ask)]);
        let council = Council::new_with_allowance(turn, store.clone(), Arc::new(Bench::new()), host, CancellationToken::new(),
            None, (HashMap::new(), 0), HashMap::from([("claude".into(), queue)]), None);
        council.run().await;
        let events = store.load(&c).unwrap();
        for request in [ask, second] {
            assert_eq!(events.iter().filter(|e| e.sender == "claude" && e.kind == "message"
                && e.trigger.as_deref() == Some(request.id.as_str())).count(), 1);
        }
    }

    #[test]
    fn discussion_progress_survives_a_harness_request_and_reply() {
        let (store, c) = setup();
        let answer = store.append(&c, "claude", "message", vec![], "The invoice matches").unwrap();
        let run = store.append_harness_run(&c, "claude", "Review the formatting").unwrap();
        store.append_answer_with_trigger(&c, "claude", vec![], "Formatting checked", None,
            vec![run.id.clone()], Some(run.id)).unwrap();

        let saved = progress(&store.load(&c).unwrap());
        assert_eq!(saved.answered, HashMap::from([("claude".into(), 1)]));
        assert_eq!(saved.last, HashMap::from([("claude".into(), answer.seq)]));
    }

    #[tokio::test]
    async fn seen_receipts_are_compact_and_not_repeated_on_the_next_turn() {
        let (store, c) = setup();
        let first_message = store.load(&c).unwrap()[0].id.clone();
        let first = go(
            &store,
            &c,
            Arc::new(fake(|_, _, _| Ok("first answer".into()))),
            &["gpt"],
            1,
            Arc::new(Bench::new()),
        )
        .await;
        let receipts: Vec<&Event> = first.iter().filter(|event| event.kind == "seen").collect();
        assert_eq!(receipts.len(), 1);
        assert_eq!(receipts[0].sender, "gpt");
        assert_eq!(receipts[0].seen, vec![first_message.clone()]);

        let second_message = store.append(&c, "human", "message", vec![], "second").unwrap().id;
        let second = go(
            &store,
            &c,
            Arc::new(fake(|_, _, _| Ok("second answer".into()))),
            &["gpt"],
            1,
            Arc::new(Bench::new()),
        )
        .await;
        let seen: Vec<String> = second
            .iter()
            .filter(|event| event.kind == "seen" && event.sender == "gpt")
            .flat_map(|event| event.seen.clone())
            .collect();
        assert_eq!(seen, vec![first_message, second_message]);
    }

    #[tokio::test]
    async fn in_a_discussion_each_reacts_to_new_messages_until_they_pass() {
        let (store, c) = setup();
        let f = Arc::new(fake(|id, n, _| if n >= 3 { Ok("PASS".into()) } else { Ok(format!("{id} #{n}")) }));
        let ev = go(&store, &c, f.clone(), &["gpt", "claude"], 5, Arc::new(Bench::new())).await;
        let s = said(&ev);
        assert_eq!(s.iter().filter(|(a, _)| a == "gpt").count(), 2);
        assert_eq!(s.iter().filter(|(a, _)| a == "claude").count(), 2);
        assert!(ev.iter().any(|e| e.text == "Discussion ended: nobody had more to add."));
    }

    #[tokio::test]
    async fn failed_direct_specialist_review_does_not_wake_the_regular_council() {
        let (store, c) = setup();
        let blue = "fixture-blue-failure";
        crate::customai::test_member(crate::customai::CustomAi {
            id: blue.into(), name: "Reviewer".into(), model: "blueteam-gguf:latest".into(),
            local: true, base_url: "http://localhost:11434/v1".into(), host: None, launcher: None,
        });
        crate::localpower::test_power(blue, true);
        let host = Arc::new(fake(move |id, _, _| {
            assert_eq!(id, blue, "a failed specialist must not hand the review to another provider");
            Err("reviewer unavailable".into())
        }));
        let events = go_with_members(&store, &c, host.clone(), &[blue], &[blue, "gpt", "claude"], 1, Arc::new(Bench::new())).await;
        crate::localpower::test_power(blue, false);
        assert_eq!(*host.asked.lock().unwrap(), vec![(blue.to_string(), 1)]);
        assert!(events.iter().any(|event| event.sender == blue && event.kind == "error"));
        assert!(!events.iter().any(|event| event.sender == CONSILIUM && !event.to.is_empty()));
    }

    #[tokio::test]
    async fn a_real_error_alerts_the_others_once_and_not_again_until_it_answers() {
        let (store, c) = setup();
        let f = Arc::new(fake(|id, _, _| match id {
            "claude" => Err("error sending request".into()),
            _ => Ok(format!("{id} looking into it")),
        }));
        let ev = go(&store, &c, f.clone(), &["claude", "gpt"], 1, Arc::new(Bench::new())).await;
        let alarms: Vec<&Event> = ev.iter().filter(|e| e.sender == CONSILIUM && e.text.contains("couldn't answer: error sending request")).collect();
        assert_eq!(alarms.len(), 1, "one alarm: {alarms:?}");
        assert_eq!(alarms[0].to, ids(&["gpt", "gemini"]));
        assert!(said(&ev).iter().any(|(a, _)| a == "gemini"), "gemini was brought in");
        assert_eq!(f.asked.lock().unwrap().iter().filter(|(a, _)| a == "claude").count(), 1, "the failing AI isn't asked again");

        // The same failure next turn raises no new alarm.
        store.append(&c, "human", "message", vec![], "again").unwrap();
        let ev = go(&store, &c, f.clone(), &["claude"], 1, Arc::new(Bench::new())).await;
        assert_eq!(ev.iter().filter(|e| e.sender == CONSILIUM && e.text.contains("couldn't answer")).count(), 1);
    }

    #[tokio::test]
    async fn an_alerted_ai_failing_too_raises_no_second_alarm() {
        let (store, c) = setup();
        let f = Arc::new(fake(|id, _, _| match id {
            "gpt" => Ok("gpt here".into()),
            _ => Err(format!("{id} crashed")),
        }));
        let ev = go(&store, &c, f, &["claude"], 1, Arc::new(Bench::new())).await;
        assert_eq!(ev.iter().filter(|e| e.sender == CONSILIUM && e.text.contains("couldn't answer")).count(), 1);
        assert_eq!(ev.iter().filter(|e| e.kind == "error").count(), 2, "both failures are still shown");
    }

    #[tokio::test]
    async fn missing_folder_shows_one_error_without_repair_task_or_stand_in_and_allows_a_new_request() {
        let (store, c) = setup();
        let mut host = fake(|id, _, _| {
            assert_eq!(id, "gemini");
            Err("Antigravity denied a tool call. Denied actions include read_file. Choose + Add project folder.".into())
        });
        host.needs_project_folder = true;
        let host = Arc::new(host);
        let bench = Arc::new(Bench::new());
        let events = go(&store, &c, host.clone(), &["gemini"], 3, bench.clone()).await;
        assert_eq!(*host.asked.lock().unwrap(), vec![("gemini".into(), 1)]);
        let errors: Vec<_> = events.iter().filter(|e| e.kind == "error").collect();
        assert_eq!(errors.len(), 1);
        assert!(errors[0].text.contains("+ Add project folder"));
        assert!(!events.iter().any(|e| e.sender == CONSILIUM && (!e.to.is_empty() || e.text.contains("TASK:"))));
        assert!(said(&events).is_empty() && policy_blocks(&events).is_empty());
        assert!(bench.until("gemini", now_ms()).is_none());

        store.append(&c, "human", "message", vec![], "try again").unwrap();
        let host = Arc::new(fake(|_, _, _| Ok("fresh answer".into())));
        let events = go(&store, &c, host, &["gemini"], 1, bench).await;
        assert_eq!(said(&events), vec![("gemini".into(), "fresh answer".into())]);
    }

    #[tokio::test]
    async fn unclassified_provider_text_cannot_suppress_the_council_alarm() {
        let (store, c) = setup();
        let host = Arc::new(fake(|id, _, _| match id {
            "gemini" => Err("Antigravity denied a tool call. Denied actions include read_file. Choose + Add project folder.".into()),
            _ => Ok("checking".into()),
        }));
        let events = go(&store, &c, host, &["gemini"], 1, Arc::new(Bench::new())).await;
        assert!(events.iter().any(|e| e.sender == CONSILIUM && e.text.contains("TASK:")));
    }

    #[tokio::test]
    async fn a_codex_policy_block_records_one_diagnostic_without_retry_or_replacement() {
        let (store, c) = setup();
        let why = "Codex policy block: content_policy_violation: Request rejected; quota is unaffected.";
        let host = Arc::new(fake(move |id, _, _| match id {
            "gpt" => Err(why.into()),
            _ => panic!("policy rejection must not select another provider: {id}"),
        }));
        let bench = Arc::new(Bench::new());
        let events = go(&store, &c, host.clone(), &["gpt"], 3, bench.clone()).await;
        assert_eq!(*host.asked.lock().unwrap(), vec![("gpt".into(), 1)]);
        let errors: Vec<_> = events.iter().filter(|event| event.kind == "error").collect();
        assert_eq!(errors.len(), 1);
        assert!(errors[0].text.contains(why));
        assert!(!events.iter().any(|event| event.sender == CONSILIUM &&
            (event.text.contains("couldn't answer") || event.text.contains("taking") ||
             event.text.contains("ran out of usage") || event.text.contains("No other AI"))));
        assert!(bench.until("gpt", now_ms()).is_none());
    }

    #[tokio::test]
    async fn ai_mentions_cannot_restart_a_policy_blocked_provider_in_the_same_generation() {
        let (store, c) = setup();
        let peer = AnswerGate::new("claude", 1);
        let mut host = fake(|id, _, _| match id {
            "gpt" => Err("Codex policy block: content_policy_violation: Request rejected".into()),
            "claude" => Ok("@gpt review the status".into()),
            _ => panic!("unexpected provider: {id}"),
        });
        host.answer_gates.push(peer.clone());
        let host = Arc::new(host);
        let turn = Turn {
            conversation: c.clone(), targets: ids(&["gpt", "claude"]),
            rounds: 1, members: ids(&["gpt", "claude", "gemini"]),
        };
        let council = Arc::new(Council::new(turn, store.clone(), Arc::new(Bench::new()),
            host.clone(), CancellationToken::new()));
        let exit = hold_worker_exit(&council, "gpt");
        let runner = council.clone();
        let done = tokio::spawn(async move { runner.run().await });
        peer.wait_started().await;
        tokio::time::timeout(HANG_LIMIT, exit.reached.notified()).await.unwrap();
        exit.release.notify_one();
        tokio::time::timeout(HANG_LIMIT, async {
            loop {
                if !council.shared.state.lock().unwrap().live.contains("gpt") { break; }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }).await.unwrap();
        let mention = store.append_imported(&c, "claude", "message", vec![], "peer follow-up",
            Some("MacBook".into()), None).unwrap();
        assert!(council.mentioned(&mention, &ids(&["gpt"]), &spawn_here));
        {
            let st = council.shared.state.lock().unwrap();
            assert!(!st.live.contains("gpt"));
            assert!(!st.extra.contains_key("gpt"));
        }
        peer.release.notify_one();
        tokio::time::timeout(HANG_LIMIT, done).await.unwrap().unwrap();
        assert_eq!(host.asked.lock().unwrap().iter().filter(|(id, _)| id == "gpt").count(), 1);
        let events = store.load(&c).unwrap();
        assert_eq!(events.iter().filter(|event| event.kind == "error").count(), 1);
    }

    #[tokio::test]
    async fn codex_policy_blocks_follow_human_context_during_requests_and_worker_exit() {
        for at_exit in [false, true] {
            for command_report in [false, true] {
                let (store, c) = setup();
                let gate = AnswerGate::new("gpt", 1);
                let mut host = fake(|_, _, events| {
                    if events.iter().any(|e| e.sender == "human" && e.text == "follow-up") {
                        Ok("fresh answer".into())
                    } else {
                        Err("Codex policy block: content_policy_violation: Request rejected".into())
                    }
                });
                host.answer_gates.push(gate.clone());
                let host = Arc::new(host);
                let turn = Turn { conversation: c.clone(), targets: ids(&["gpt"]), rounds: 1, members: ids(&["gpt"]) };
                let council = Arc::new(Council::new(turn, store.clone(), Arc::new(Bench::new()), host.clone(), CancellationToken::new()));
                let exit = at_exit.then(|| hold_worker_exit(&council, "gpt"));
                let runner = council.clone();
                let done = tokio::spawn(async move { runner.run().await });
                gate.wait_started().await;
                if let Some(exit) = &exit {
                    gate.release.notify_one();
                    tokio::time::timeout(HANG_LIMIT, exit.reached.notified()).await.unwrap();
                }
                let text = if command_report { "Ran command from Claude's message (exit 0)" } else { "follow-up" };
                let human = store.append(&c, "human", "message", ids(&["gpt"]), text).unwrap();
                assert!(council.join(&human, &ids(&["gpt"]), &spawn_here));
                if let Some(exit) = &exit { exit.release.notify_one(); } else { gate.release.notify_one(); }
                if !command_report {
                    gate.wait_started().await;
                    gate.release.notify_one();
                }
                tokio::time::timeout(HANG_LIMIT, done).await.unwrap().unwrap();
                assert_eq!(host.asked.lock().unwrap().len(), if command_report { 1 } else { 2 });
                let events = store.load(&c).unwrap();
                assert_eq!(events.iter().filter(|e| e.kind == "error").count(), 1);
                assert_eq!(policy_blocks(&events).contains("gpt"), command_report);
                assert_eq!(said(&events).iter().any(|(_, text)| text == "fresh answer"), !command_report);
            }
        }
    }

    #[tokio::test]
    async fn claude_policy_blocks_do_not_bench_repair_or_replace_the_provider() {
        let (store, c) = setup();
        let host = Arc::new(fake(|_, _, _| Err("Claude declined this request under its cyber safety policy.".into())));
        let bench = Arc::new(Bench::new());
        let events = go(&store, &c, host.clone(), &["claude"], 1, bench.clone()).await;
        assert!(policy_blocks(&events).contains("claude"));
        assert_eq!(host.asked.lock().unwrap().len(), 1);
        assert!(!events.iter().any(|e| e.text.contains("TASK:") || e.text.contains("taking over")));
        assert!(bench.until("claude", now_ms()).is_none());
        store.append(&c, "human", "message", vec![], "different question").unwrap();
        assert!(policy_blocks(&store.load(&c).unwrap()).is_empty());
    }

    #[tokio::test]
    async fn codex_policy_blocks_survive_restart_and_command_results_until_a_human_writes() {
        let (store, c) = setup();
        let host = Arc::new(fake(|_, _, _| Err("Codex policy block: content_policy_violation: Request rejected".into())));
        go(&store, &c, host, &["gpt"], 1, Arc::new(Bench::new())).await;
        for prefix in [crate::autocontinue::RAN, crate::autocontinue::DENIED] {
            store.append(&c, "human", "message", vec![], &format!("{prefix}Claude's message")).unwrap();
            let host = Arc::new(fake(|_, _, _| panic!("a reconstructed council must preserve the block")));
            let events = go(&store, &c, host.clone(), &["gpt"], 1, Arc::new(Bench::new())).await;
            assert!(host.asked.lock().unwrap().is_empty());
            assert_eq!(events.iter().filter(|e| e.kind == "error").count(), 1);
        }
        store.append(&c, "human", "message", vec![], "follow-up").unwrap();
        let host = Arc::new(fake(|_, _, _| Ok("fresh answer".into())));
        let events = go(&store, &c, host.clone(), &["gpt"], 1, Arc::new(Bench::new())).await;
        assert_eq!(host.asked.lock().unwrap().len(), 1);
        assert!(policy_blocks(&events).is_empty());
    }

    #[test]
    fn codex_policy_restoration_rejects_foreign_unscoped_and_stale_diagnostics() {
        let (store, c) = setup();
        let human = store.load(&c).unwrap().remove(0);
        let text = "ChatGPT: Codex policy block: content_policy_violation: Request rejected";
        let scoped = store.append_request_error(&c, "gpt", text, vec![human.id.clone()]).unwrap();
        assert!(policy_blocks(&store.load(&c).unwrap()).contains("gpt"));
        for mode in ["via", "source", "message", "unscoped"] {
            let mut other = scoped.clone();
            match mode {
                "via" => other.via = Some("MacBook".into()),
                "source" => other.source_event = Some("remote-event".into()),
                "message" => other.kind = "message".into(),
                _ => other.seen.clear(),
            }
            assert!(policy_blocks(&[human.clone(), other]).is_empty(), "{mode}");
        }
        store.append(&c, "human", "message", vec![], "new human request").unwrap();
        store.append_request_error(&c, "gpt", text, vec![human.id]).unwrap();
        assert!(policy_blocks(&store.load(&c).unwrap()).is_empty());
    }

    #[tokio::test]
    async fn running_out_of_usage_raises_no_alarm() {
        let (store, c) = setup();
        let f = Arc::new(fake(|id, _, _| match id {
            "claude" => Err("Claude AI usage limit reached|9999999999".into()),
            _ => Ok(format!("{id} here")),
        }));
        let ev = go(&store, &c, f, &["claude", "gpt"], 1, Arc::new(Bench::new())).await;
        assert!(!ev.iter().any(|e| e.sender == CONSILIUM && e.text.contains("couldn't answer")));
    }

    #[tokio::test]
    async fn switched_off_ai_is_not_asked_and_raises_no_alarm_or_error() {
        let (store, c) = setup();
        crate::switched::set(store.dir(), &c, "claude", false).unwrap();
        let f = Arc::new(fake(|id, _, _| match id {
            "claude" => Err("Claude crashed".into()),
            _ => Ok(format!("{id} here")),
        }));
        let ev = go(&store, &c, f.clone(), &["claude", "gpt"], 1, Arc::new(Bench::new())).await;
        assert!(!ev.iter().any(|e| e.sender == CONSILIUM && e.text.contains("couldn't answer")));
        assert!(!ev.iter().any(|e| e.sender == "claude" && e.kind == "error"));
        assert_eq!(f.asked.lock().unwrap().iter().filter(|(a, _)| a == "claude").count(), 0);
    }

    #[tokio::test]
    async fn an_ai_switched_off_in_the_chat_never_stands_in() {
        let (store, c) = setup();
        crate::switched::set(store.dir(), &c, "gpt", false).unwrap();
        let f = Arc::new(fake(|id, _, _| match id {
            "claude" => Err("rate limit exceeded".into()),
            _ => Ok(format!("{id} here")),
        }));
        let ev = go(&store, &c, f.clone(), &["claude"], 1, Arc::new(Bench::new())).await;
        assert!(f.asked.lock().unwrap().iter().all(|(a, _)| a != "gpt"), "a switched-off AI was asked");
        assert!(!ev.iter().any(|e| e.text.contains("ChatGPT is taking")));
    }

    #[tokio::test]
    async fn switched_off_ai_is_not_started_by_mention() {
        let (store, c) = setup();
        crate::switched::set(store.dir(), &c, "claude", false).unwrap();
        let f = Arc::new(fake(|id, _, _| match id {
            "gpt" => Ok("Hey @claude check this out".into()),
            _ => Ok(format!("{id} here")),
        }));
        let ev = go(&store, &c, f.clone(), &["gpt"], 2, Arc::new(Bench::new())).await;
        assert_eq!(f.asked.lock().unwrap().iter().filter(|(a, _)| a == "claude").count(), 0);
        assert!(!ev.iter().any(|e| e.sender == "claude"));
    }

    #[tokio::test]
    async fn an_ai_out_of_usage_is_benched_and_the_others_carry_on() {
        let (store, c) = setup();
        let bench = Arc::new(Bench::new());
        let f = Arc::new(fake(|id, n, _| match id {
            "claude" => Err("Claude AI usage limit reached|9999999999".into()),
            _ if n >= 3 => Ok("PASS".into()),
            _ => Ok(format!("{id} #{n}")),
        }));
        let ev = go(&store, &c, f.clone(), &["gpt", "claude"], 3, bench.clone()).await;
        assert!(bench.until("claude", now_ms()).is_some(), "claude is benched");
        assert!(ev.iter().any(|e| e.sender == CONSILIUM && e.text.contains("Claude ran out of usage")));
        assert!(said(&ev).iter().any(|(a, _)| a == "gpt"));
        assert_eq!(f.asked.lock().unwrap().iter().filter(|(a, _)| a == "claude").count(), 1, "not asked again");
        assert!(!ev.iter().any(|e| e.kind == "error"));
    }

    #[tokio::test]
    async fn when_the_only_ai_asked_runs_out_another_takes_its_turn() {
        let (store, c) = setup();
        let f = Arc::new(fake(|id, _, _| match id {
            "claude" => Err("rate limit exceeded".into()),
            _ => Ok(format!("{id} here")),
        }));
        let ev = go(&store, &c, f, &["claude"], 1, Arc::new(Bench::new())).await;
        assert_eq!(said(&ev), vec![("gpt".into(), "gpt here".into())]);
        assert!(ev.iter().any(|e| e.text == "ChatGPT is taking Claude's turn."));
    }

    #[test]
    fn exhausted_clouds_are_tried_once_before_one_local_stand_in_takes_over() {
        let local = crate::customai::test_agent(crate::customai::CustomAi {
            id: "localstandin".into(),
            name: "Local Stand-in".into(),
            base_url: "http://127.0.0.1:18080/v1".into(),
            model: "test-local".into(),
            local: true,
            host: None,
            launcher: None,
        });
        let candidates = [agents::by_id("gpt").unwrap(), agents::by_id("claude").unwrap(), local];
        let mut exhausted = HashSet::new();

        let first = pick_stand_in(&candidates, &[], |a| !exhausted.contains(a.id)).unwrap();
        assert_eq!(first.id, "gpt");
        exhausted.insert(first.id);
        let second = pick_stand_in(&candidates, &[], |a| !exhausted.contains(a.id)).unwrap();
        assert_eq!(second.id, "claude");
        exhausted.insert(second.id);
        let third = pick_stand_in(&candidates, &[], |a| !exhausted.contains(a.id)).unwrap();
        assert_eq!(third.id, "localstandin", "each cloud is tried once before the custom local provider");
        assert!(agents::is_local(third));
    }

    #[tokio::test]
    async fn ranked_local_stand_ins_run_in_order_after_cloud_exhaustion() {
        let (store, conversation) = setup();
        let local = |id: &str| crate::customai::test_agent(crate::customai::CustomAi {
            id: id.into(),
            name: id.into(),
            base_url: "http://127.0.0.1:18080/v1".into(),
            model: "test-local".into(),
            local: true,
            host: None,
            launcher: None,
        });
        let missing = local("rankfixturemissing");
        let preferred = local("rankfixturepreferred");
        let fallback = local("rankfixturefallback");
        let spare = local("rankfixturespare");
        let mut host = fake(move |id, _, events| match id {
            "gpt" => Err("quota exceeded".into()),
            id if id == preferred.id => Err(format!("Local: {}", crate::apiagent::UNREACHABLE)),
            id if id == fallback.id => {
                assert!(events.iter().any(|event| event.sender == "human" && event.text == "hello"));
                Ok("Continued on the next local model".into())
            }
            _ => panic!("unexpected stand-in: {id}"),
        });
        host.locals = vec![spare, fallback, preferred, missing];
        host.local_priority = ids(&[missing.id, preferred.id, fallback.id]);
        host.installed.extend([spare.id, fallback.id, preferred.id]);
        let host = Arc::new(host);
        let bench = Arc::new(Bench::new());
        let events = go_with_members(
            &store, &conversation, host.clone(), &["gpt"], &[spare.id, fallback.id, preferred.id, missing.id, "gpt"],
            1, bench.clone(),
        ).await;
        let asked = host.asked.lock().unwrap();
        assert_eq!(asked.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ["gpt", preferred.id, fallback.id]);
        assert_eq!(said(&events), [(fallback.id.to_string(), "Continued on the next local model".to_string())]);
        assert!(bench.local_unavailable_until(preferred.id, now_ms()).is_some());
        assert!(bench.until(preferred.id, now_ms()).is_none(), "an endpoint failure is not quota exhaustion");
    }

    #[tokio::test]
    async fn local_stand_in_continues_the_same_turn_with_chat_context() {
        let (store, conversation) = setup();
        let question = store.load(&conversation).unwrap()[0].id.clone();
        let local = crate::customai::test_agent(crate::customai::CustomAi {
            id: "localcontext".into(),
            name: "Local Context".into(),
            base_url: "http://127.0.0.1:18080/v1".into(),
            model: "test-local".into(),
            local: true,
            host: None,
            launcher: None,
        });
        let mut host = fake(|id, _, events| match id {
            "claude" | "gpt" => Err("quota exceeded".into()),
            "localcontext" => {
                assert!(events.iter().any(|e| e.sender == "human" && e.text == "hello"));
                Ok("Continued locally".into())
            }
            _ => panic!("unexpected stand-in: {id}"),
        });
        host.installed.insert(local.id);
        host.locals.push(local);
        let host = Arc::new(host);
        let events = go_with_members(
            &store, &conversation, host.clone(), &["claude"], &["claude", "gpt", local.id],
            1, Arc::new(Bench::new()),
        ).await;
        assert_eq!(said(&events), vec![(local.id.into(), "Continued locally".into())]);
        let reply = events.iter().find(|e| e.sender == local.id && e.kind == "message").unwrap();
        assert_eq!(reply.seen, vec![question]);
        let asked = host.asked.lock().unwrap();
        assert_eq!(asked.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ["claude", "gpt", local.id]);
    }

    #[tokio::test]
    async fn switched_off_last_stand_in_reports_that_nobody_can_answer() {
        let (store, c) = setup();
        crate::switched::set(store.dir(), &c, "gpt", false).unwrap();
        crate::switched::set(store.dir(), &c, "gemini", false).unwrap();
        let host = Arc::new(fake(|id, _, _| match id {
            "claude" => Err("quota exceeded".into()),
            _ => panic!("switched-off stand-in was asked: {id}"),
        }));
        let ev = go(&store, &c, host, &["claude"], 1, Arc::new(Bench::new())).await;
        assert!(ev.iter().any(|e| e.text.starts_with("No other AI in the council can answer")));
    }

    #[tokio::test]
    async fn a_benched_ai_is_skipped_at_the_start_and_says_so() {
        let (store, c) = setup();
        let bench = Arc::new(Bench::new());
        bench.bench("claude", now_ms() + 3_600_000, true);
        let f = Arc::new(fake(|id, _, _| Ok(format!("{id} here"))));
        let ev = go(&store, &c, f.clone(), &["claude", "gpt"], 1, bench).await;
        assert_eq!(said(&ev), vec![("gpt".into(), "gpt here".into())]);
        assert!(ev.iter().any(|e| e.text.contains("Claude is out of usage")));
        assert!(f.asked.lock().unwrap().iter().all(|(a, _)| a != "claude"));
    }

    fn power_fixture(id: &str) -> &'static Agent {
        crate::customai::test_agent(crate::customai::CustomAi {
            id: id.into(),
            name: id.into(),
            base_url: "http://127.0.0.1:18080/v1".into(),
            model: "test-local".into(),
            local: true,
            host: None,
            launcher: None,
        })
    }

    fn powered_fake(
        script: impl Fn(&str, u32, &[Event]) -> Result<String, String> + Send + Sync + 'static,
        locals: &[&'static Agent],
        off: &[&'static Agent],
    ) -> Fake {
        let mut host = fake(script);
        host.locals = locals.to_vec();
        host.local_priority = locals.iter().map(|a| a.id.to_string()).collect();
        host.installed.extend(locals.iter().map(|a| a.id));
        *host.off_locals.lock().unwrap() = off.iter().map(|a| a.id.to_string()).collect();
        host
    }

    #[tokio::test]
    async fn an_exhausted_council_powers_on_the_top_ranked_local_model() {
        let (store, c) = setup();
        let top = power_fixture("powerfixturetop");
        let spare = power_fixture("powerfixturespare");
        let host = Arc::new(powered_fake(move |id, _, _| match id {
            "gpt" => Err("quota exceeded".into()),
            id if id == top.id => Ok("local here".into()),
            _ => panic!("unexpected stand-in: {id}"),
        }, &[top, spare], &[top, spare]));
        let ev = go_with_members(&store, &c, host.clone(), &["gpt"], &[top.id, spare.id, "gpt"], 1, Arc::new(Bench::new())).await;
        assert_eq!(*host.power_log.lock().unwrap(), vec![format!("on {}", top.id)]);
        assert_eq!(said(&ev), [(top.id.to_string(), "local here".to_string())]);
        assert!(host.auto_power.owns(top.id), "every cloud AI is still out, so the model stays on");
        assert!(!ev.iter().any(|e| e.text.starts_with("No other AI")));
    }

    #[tokio::test]
    async fn cloud_below_threshold_activates_local_backup_even_when_cloud_could_answer() {
        let (store, c) = setup();
        let top = power_fixture("thresholdbackup");
        let mut fake_host = powered_fake(move |id, _, _| match id {
            "gpt" => Err("quota exceeded".into()),
            id if id == top.id => Ok("backup took over".into()),
            _ => panic!("cloud below threshold should not be asked as stand-in: {id}"),
        }, &[top], &[top]);
        fake_host.cloud_below.insert("claude");
        fake_host.cloud_below.insert("gemini");
        let host = Arc::new(fake_host);
        let ev = go_with_members(&store, &c, host.clone(), &["gpt"], &[top.id, "gpt", "claude", "gemini"], 1, Arc::new(Bench::new())).await;
        assert_eq!(*host.power_log.lock().unwrap(), vec![format!("on {}", top.id)]);
        assert_eq!(said(&ev), [(top.id.to_string(), "backup took over".to_string())]);
        assert!(host.auto_power.owns(top.id));
    }

    #[tokio::test]
    async fn the_council_is_told_what_ails_a_local_model_and_its_local_ai_lines_are_acted_on() {
        // Notes written beside the turn: wait until `wanted` of them are there.
        async fn notes(store: &Arc<Store>, c: &str, wanted: usize) -> Vec<String> {
            let matching = || -> Vec<String> {
                store.load(c).unwrap().into_iter().filter(|e| e.sender == CONSILIUM).map(|e| e.text)
                    .filter(|note| note.starts_with("Local AI check") || note.contains("asked: LOCAL_AI")).collect()
            };
            for _ in 0..100 {
                if matching().len() >= wanted {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            matching()
        }

        // A council member's LOCAL_AI line is carried out, and it is not itself counted as busy.
        let (store, c) = setup();
        let mut host = fake(|_, _, _| Ok("I'll get it going.\nLOCAL_AI: force @qwen".into()));
        host.care = true;
        go_with_members(&store, &c, Arc::new(host), &["gpt"], &["gpt"], 1, Arc::new(Bench::new())).await;
        assert_eq!(notes(&store, &c, 1).await, ["ChatGPT asked: LOCAL_AI: force @qwen (busy: )"]);
        std::fs::remove_dir_all(store.dir()).unwrap();

        // A local model that will not start is checked, and the council is told what was found.
        let (store, c) = setup();
        let top = power_fixture("carefixturetop");
        let spare = power_fixture("carefixturespare");
        let mut host = powered_fake(move |id, _, _| match id {
            "gpt" => Err("quota exceeded".into()),
            id if id == spare.id => Ok("spare here".into()),
            _ => panic!("unexpected stand-in: {id}"),
        }, &[top, spare], &[top, spare]);
        host.care = true;
        host.power_results.insert(top.id.to_string(), Err("its server didn't answer".into()));
        let ev = go_with_members(&store, &c, Arc::new(host), &["gpt"], &[top.id, spare.id, "gpt"], 1, Arc::new(Bench::new())).await;
        assert!(ev.iter().any(|e| e.text == format!("{} couldn't be switched on: its server didn't answer", top.name)));
        assert_eq!(notes(&store, &c, 1).await, [format!("Local AI check: {}", top.name)], "only the one that failed");
        std::fs::remove_dir_all(store.dir()).unwrap();

        // One that fails to answer: the AIs called in to help are asked once the findings are posted.
        let (store, c) = setup();
        let failing = power_fixture("carefixturefailing");
        let mut host = fake(move |id, _, _| if id == failing.id { Err("the reply broke off".into()) } else { Ok("Looking into it.".into()) });
        host.care = true;
        let locals = [failing];
        host.locals = locals.to_vec();
        let ev = go_with_members(&store, &c, Arc::new(host), &[failing.id], &[failing.id, "gpt"], 1, Arc::new(Bench::new())).await;
        let at = |starts: &str| ev.iter().position(|e| e.sender == CONSILIUM && e.text.starts_with(starts)).unwrap_or_else(|| panic!("no {starts}: {ev:?}"));
        assert!(at("Local AI check") < at("@gpt: "));
        assert!(said(&ev).iter().any(|(id, _)| id == "gpt"));
        std::fs::remove_dir_all(store.dir()).unwrap();

        // Without the app behind it (the default host), nothing extra is said.
        let (store, c) = setup();
        go_with_members(&store, &c, Arc::new(fake(|_, _, _| Ok("LOCAL_AI: cleanup".into()))), &["gpt"], &["gpt"], 1, Arc::new(Bench::new())).await;
        assert!(notes(&store, &c, 1).await.is_empty());
        std::fs::remove_dir_all(store.dir()).unwrap();
    }

    #[tokio::test]
    async fn explicit_chat_stop_prevents_dormant_ranked_fallback() {
        let (store, c) = setup();
        let stopped = power_fixture("powerfixturechatstop");
        let spare = power_fixture("powerfixturechatspare");
        crate::switched::set(store.dir(), &c, stopped.id, false).unwrap();
        let host = Arc::new(powered_fake(move |id, _, _| match id {
            "gpt" => Err("quota exceeded".into()),
            id if id == spare.id => Ok("spare here".into()),
            _ => panic!("stopped model was dispatched: {id}"),
        }, &[stopped, spare], &[stopped, spare]));
        let ev = go_with_members(&store, &c, host.clone(), &["gpt"], &[stopped.id, spare.id, "gpt"], 1, Arc::new(Bench::new())).await;
        assert_eq!(*host.power_log.lock().unwrap(), vec![format!("on {}", spare.id)]);
        assert!(host.local_powered_off(stopped.id));
        assert_eq!(said(&ev), [(spare.id.to_string(), "spare here".to_string())]);
    }

    #[tokio::test]
    async fn a_durable_idle_fallback_turn_only_prepares_the_ranked_model() {
        let (store, c) = setup();
        let top = power_fixture("powerfixtureidleprepare");
        let host = Arc::new(powered_fake(|id, _, _| panic!("activation must not spend an answer: {id}"), &[top], &[top]));
        let bench = Arc::new(Bench::new());
        bench.bench("gpt", now_ms() + 3_600_000, true);
        let mut pending = crate::resume::Pending::new(&c, ids(&[top.id]), 1);
        pending.fallback_activation = Some(top.id.to_string());
        let restored: crate::resume::Pending = serde_json::from_slice(&serde_json::to_vec(&pending).unwrap()).unwrap();
        let turn = Turn { conversation: c.clone(), targets: restored.targets, rounds: 1, members: ids(&[top.id, "gpt"]) };
        let council = Council::new_with_allowance(turn, store.clone(), bench, host.clone(), CancellationToken::new(),
            Some(store.last_seq(&c)), (HashMap::new(), 0), restored.dispatches, restored.fallback_activation);
        tokio::time::timeout(HANG_LIMIT, council.run()).await.unwrap();
        assert_eq!(*host.power_log.lock().unwrap(), vec![format!("on {}", top.id)]);
        assert!(!host.local_powered_off(top.id));
        assert!(host.auto_power.owns(top.id));
        assert!(host.asked.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn stop_during_idle_fallback_start_cancels_the_activation() {
        let (store, c) = setup();
        let top = power_fixture("powerfixtureidlestop");
        let started = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        let mut host = powered_fake(|id, _, _| panic!("stopped model was dispatched: {id}"), &[top], &[top]);
        host.power_gate = Some((started.clone(), release));
        let host = Arc::new(host);
        let bench = Arc::new(Bench::new());
        bench.bench("gpt", now_ms() + 3_600_000, true);
        let turn = Turn { conversation: c.clone(), targets: ids(&[top.id]), rounds: 1, members: ids(&[top.id, "gpt"]) };
        let council = Arc::new(Council::new_with_allowance(turn, store.clone(), bench, host.clone(), CancellationToken::new(),
            Some(store.last_seq(&c)), (HashMap::new(), 0), HashMap::new(), Some(top.id.to_string())));
        let runner = council.clone();
        let done = tokio::spawn(async move { runner.run().await });
        tokio::time::timeout(HANG_LIMIT, started.notified()).await.unwrap();
        crate::switched::set(store.dir(), &c, top.id, false).unwrap();
        assert!(council.stop_agent(top.id));
        tokio::time::timeout(HANG_LIMIT, done).await.unwrap().unwrap();
        assert!(host.local_powered_off(top.id));
        assert!(!host.auto_power.owns(top.id));
        assert!(host.asked.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_local_model_short_of_memory_powers_on_the_next() {
        let (store, c) = setup();
        let top = power_fixture("powerfixturebigtop");
        let spare = power_fixture("powerfixturesmallspare");
        let mut host = powered_fake(move |id, _, _| match id {
            "gpt" => Err("quota exceeded".into()),
            id if id == spare.id => Ok("spare here".into()),
            _ => panic!("unexpected stand-in: {id}"),
        }, &[top, spare], &[top, spare]);
        host.power_results.insert(top.id.to_string(), Err("not enough free memory".into()));
        let host = Arc::new(host);
        let bench = Arc::new(Bench::new());
        let ev = go_with_members(&store, &c, host.clone(), &["gpt"], &[top.id, spare.id, "gpt"], 1, bench.clone()).await;
        assert_eq!(*host.power_log.lock().unwrap(), vec![format!("on {}", top.id), format!("on {}", spare.id)]);
        assert_eq!(said(&ev), [(spare.id.to_string(), "spare here".to_string())]);
        assert!(bench.local_unavailable_until(top.id, now_ms()).is_some(), "a failed start is not retried at once");
    }

    #[tokio::test]
    async fn a_cloud_ai_that_recovers_during_power_on_takes_the_turn() {
        let (store, c) = setup();
        let top = power_fixture("powerfixturerecover");
        let bench = Arc::new(Bench::new());
        bench.bench("gemini", now_ms() + 3_600_000, true);
        let mut host = powered_fake(move |id, _, _| match id {
            "gpt" => Err("quota exceeded".into()),
            "gemini" => Ok("gemini is back".into()),
            _ => panic!("unexpected stand-in: {id}"),
        }, &[top], &[top]);
        let clear = bench.clone();
        host.power_hook = Some(Box::new(move |_| clear.clear("gemini")));
        let host = Arc::new(host);
        let ev = go_with_members(&store, &c, host.clone(), &["gpt"], &[top.id, "gpt", "gemini"], 1, bench).await;
        assert_eq!(*host.power_log.lock().unwrap(), vec![format!("on {}", top.id), format!("off {}", top.id)]);
        assert_eq!(said(&ev), [("gemini".to_string(), "gemini is back".to_string())]);
        assert!(!host.auto_power.owns(top.id));
    }

    #[tokio::test]
    async fn the_turn_stays_open_while_a_local_model_powers_on() {
        let (store, c) = setup();
        let top = power_fixture("powerfixtureslow");
        let started = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        let mut host = powered_fake(move |id, _, _| match id {
            "gpt" => Err("quota exceeded".into()),
            _ => Ok("local here".into()),
        }, &[top], &[top]);
        host.power_gate = Some((started.clone(), release.clone()));
        let host = Arc::new(host);
        let turn = Turn { conversation: c.clone(), targets: ids(&["gpt"]), rounds: 1, members: ids(&[top.id, "gpt"]) };
        let running = tokio::spawn(run(turn, store.clone(), Arc::new(Bench::new()), host.clone(), CancellationToken::new()));
        tokio::time::timeout(HANG_LIMIT, started.notified()).await.expect("power-on starts");
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!running.is_finished(), "the turn closed while its stand-in was starting");
        release.notify_one();
        tokio::time::timeout(HANG_LIMIT, running).await.expect("the turn ends").expect("the turn task");
        assert_eq!(said(&store.load(&c).unwrap()), [(top.id.to_string(), "local here".to_string())]);
    }

    #[tokio::test]
    async fn an_empty_priority_list_never_powers_on_a_local_model() {
        let (store, c) = setup();
        let top = power_fixture("powerfixtureunranked");
        let mut host = powered_fake(|id, _, _| match id {
            "gpt" => Err("quota exceeded".into()),
            _ => Err(format!("Local: {}", crate::apiagent::UNREACHABLE)),
        }, &[top], &[top]);
        host.local_priority.clear();
        let host = Arc::new(host);
        go_with_members(&store, &c, host.clone(), &["gpt"], &[top.id, "gpt"], 1, Arc::new(Bench::new())).await;
        assert!(host.power_log.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_cloud_answer_powers_off_only_an_idle_auto_started_model() {
        let (store, c) = setup();
        let auto = power_fixture("powerfixtureauto");
        let mine = power_fixture("powerfixturemine");
        let host = Arc::new(powered_fake(|id, _, _| Ok(format!("{id} here")), &[auto, mine], &[]));
        host.auto_power.claim(auto.id);
        go_with_members(&store, &c, host.clone(), &["gpt"], &["gpt"], 1, Arc::new(Bench::new())).await;
        assert_eq!(*host.power_log.lock().unwrap(), vec![format!("off {}", auto.id)], "a model the person switched on stays on");
        assert!(!host.auto_power.owns(auto.id));
    }

    #[tokio::test]
    async fn a_cloud_answer_in_another_chat_keeps_a_busy_powered_on_model_on() {
        let (store, c) = setup();
        let other = store.create("other").unwrap().id;
        store.append(&other, "human", "message", vec![], "hello").unwrap();
        let top = power_fixture("powerfixturecrosschat");
        let host = Arc::new(powered_fake(move |id, _, _| match id {
            "gpt" => Err("quota exceeded".into()),
            "gemini" => Ok("gemini here".into()),
            id if id == top.id => Ok("local here".into()),
            _ => panic!("unexpected provider: {id}"),
        }, &[top], &[top]));
        let bench = Arc::new(Bench::new());
        let turn = Turn { conversation: c.clone(), targets: ids(&["gpt"]), rounds: 1, members: ids(&[top.id, "gpt"]) };
        let council = Arc::new(Council::new(turn, store.clone(), bench.clone(), host.clone(), CancellationToken::new()));
        let exit = hold_worker_exit(&council, top.id);
        let runner = council.clone();
        let done = tokio::spawn(async move { runner.run().await });
        tokio::time::timeout(HANG_LIMIT, exit.reached.notified()).await.expect("the local model answers");
        go_with_members(&store, &other, host.clone(), &["gemini"], &["gemini"], 1, Arc::new(Bench::new())).await;
        assert_eq!(*host.power_log.lock().unwrap(), vec![format!("on {}", top.id)], "a model still in its turn stays on");
        assert!(host.auto_power.owns(top.id));
        bench.clear("gpt");
        exit.release.notify_one();
        tokio::time::timeout(HANG_LIMIT, done).await.expect("the turn ends").expect("the turn task");
        assert_eq!(*host.power_log.lock().unwrap(), vec![format!("on {}", top.id), format!("off {}", top.id)], "the switch-off was deferred, not lost");
        assert!(!host.auto_power.owns(top.id));
    }

    #[tokio::test]
    async fn when_every_ai_is_out_the_turn_ends_with_a_note() {
        let (store, c) = setup();
        let f = Arc::new(fake(|_, _, _| Err("quota exceeded".into())));
        let ev = go(&store, &c, f, &["gpt"], 1, Arc::new(Bench::new())).await;
        assert!(said(&ev).is_empty());
        assert!(ev.iter().any(|e| e.text.starts_with("No other AI in the council can answer")));
    }

    #[tokio::test]
    async fn a_mention_brings_another_member_in() {
        let (store, c) = setup();
        let f = Arc::new(fake(|id, _, _| Ok(if id == "gpt" { "@gemini what do you think?".into() } else { format!("{id} agrees") })));
        let ev = go(&store, &c, f, &["gpt"], 1, Arc::new(Bench::new())).await;
        assert!(said(&ev).iter().any(|(a, _)| a == "gemini"));
    }

    #[tokio::test]
    async fn a_request_for_the_human_pauses_the_discussion() {
        let (store, c) = setup();
        let mut f = fake(|id, _, _| Ok(if id == "gpt" { "REQUEST: which database?".into() } else { format!("{id} talks") }));
        f.delay.insert("claude", 200);
        let ev = go(&store, &c, Arc::new(f), &["gpt", "claude"], 5, Arc::new(Bench::new())).await;
        assert!(ev.iter().any(|e| e.text == "Discussion paused: a question for you is waiting."));
        assert!(said(&ev).iter().filter(|(a, _)| a == "claude").count() <= 1, "no new answers after the request");
    }

    #[tokio::test]
    async fn stop_ends_every_answer_at_once() {
        let (store, c) = setup();
        let mut f = fake(|id, _, _| Ok(id.to_string()));
        f.delay.insert("gpt", 30_000);
        f.delay.insert("claude", 30_000);
        let cancel = CancellationToken::new();
        let c2 = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            c2.cancel();
        });
        let turn = Turn { conversation: c.clone(), targets: ids(&["gpt", "claude"]), rounds: 3, members: ids(&["gpt", "claude"]) };
        tokio::time::timeout(STOP_LIMIT, run(turn, store.clone(), Arc::new(Bench::new()), Arc::new(f), cancel))
            .await
            .expect("stopped promptly");
        let ev = store.load(&c).unwrap();
        assert_eq!(ev.iter().filter(|e| e.text.starts_with("Stopped ")).count(), 2);
    }

    #[tokio::test]
    async fn a_resumed_turn_carries_on_without_repeating_answers() {
        let (store, c) = setup();
        store.append(&c, "gpt", "message", vec![], "gpt #1").unwrap();
        let f = Arc::new(fake(|id, n, _| if n >= 2 { Ok("PASS".into()) } else { Ok(format!("{id} #{n}")) }));
        let ev = go(&store, &c, f.clone(), &["gpt", "claude"], 3, Arc::new(Bench::new())).await;
        let asked = f.asked.lock().unwrap().clone();
        assert!(asked.contains(&("claude".into(), 1)), "claude answers for the first time");
        assert!(!asked.contains(&("gpt".into(), 1)), "gpt's first answer isn't repeated");
        assert_eq!(said(&ev).iter().filter(|(_, t)| t == "gpt #1").count(), 1);
    }

    #[tokio::test]
    async fn a_fresh_bounded_turn_has_new_answers_and_keeps_the_full_transcript() {
        let (store, c) = setup();
        store.append(&c, "gpt", "message", vec![], "earlier local answer").unwrap();
        store.append(&c, "claude", "system", vec![], "Claude had nothing to add.").unwrap();
        let ask = store.append_imported(
            &c, "gpt", "message", vec![], "new peer request", Some("MacBook".into()), None,
        ).unwrap();
        let boundary = store.append(&c, "gpt", "message", vec![], "late answer from the previous turn").unwrap();
        assert!(boundary.seq > ask.seq);
        let host = Arc::new(fake(|id, n, events| {
            assert!(events.iter().any(|e| e.text == "earlier local answer"));
            assert!(events.iter().any(|e| e.text == "new peer request"));
            assert!(events.iter().any(|e| e.text == "late answer from the previous turn"));
            Ok(format!("{id} fresh #{n}"))
        }));
        let turn = Turn { conversation: c.clone(), targets: ids(&["gpt", "claude"]), rounds: 1, members: ids(&["gpt", "claude"]) };
        let council = Council::new_after(
            turn, store.clone(), Arc::new(Bench::new()), host.clone(), CancellationToken::new(), Some(boundary.seq),
        );
        tokio::time::timeout(HANG_LIMIT, council.run()).await.expect("the fresh turn ends");
        let mut asked = host.asked.lock().unwrap().clone();
        asked.sort();
        assert_eq!(asked, vec![("claude".into(), 1), ("gpt".into(), 1)]);
    }

    #[tokio::test]
    async fn a_resumed_bounded_turn_keeps_only_its_own_completed_answers() {
        let (store, c) = setup();
        store.append(&c, "gpt", "message", vec![], "earlier turn").unwrap();
        let boundary = store.append_imported(
            &c, "gpt", "message", vec![], "start this turn", Some("MacBook".into()), None,
        ).unwrap();
        store.append(&c, "gpt", "message", vec![], "completed in this turn").unwrap();
        store.append(&c, "claude", "system", vec![], "Claude had nothing to add.").unwrap();
        store.append_imported(&c, "gpt", "message", vec![], "peer follow-up", Some("MacBook".into()), None).unwrap();
        let host = Arc::new(fake(|id, n, _| Ok(format!("{id} resumed #{n}"))));
        let turn = Turn { conversation: c.clone(), targets: ids(&["gpt", "claude"]), rounds: 2, members: ids(&["gpt", "claude"]) };
        let council = Council::new_after(
            turn, store.clone(), Arc::new(Bench::new()), host.clone(), CancellationToken::new(), Some(boundary.seq),
        );
        tokio::time::timeout(HANG_LIMIT, council.run()).await.expect("the resumed turn ends");
        assert_eq!(*host.asked.lock().unwrap(), vec![("gpt".into(), 2)]);
        let events = store.load(&c).unwrap();
        assert_eq!(events.iter().filter(|e| e.text == "completed in this turn").count(), 1);
        assert!(events.iter().any(|e| e.text == "gpt resumed #2"));
    }

    #[tokio::test]
    async fn a_resumed_one_round_turn_restores_extra_answers_and_unstarted_recipients() {
        // First run alone: another AI's reply must not mask a lost pending request by waking GPT.
        for include_unstarted in [false, true] {
            let (store, c) = setup();
            let boundary = store.load(&c).unwrap().last().unwrap().seq;
            store.append_imported(&c, "claude", "message", vec![], "peer follow-up", Some("MacBook".into()), None).unwrap();
            store.append(&c, "gpt", "message", vec![], "completed answer").unwrap();
            let mut extra = HashMap::from([("gpt".to_string(), 1)]);
            if include_unstarted {
                extra.insert("gemini".to_string(), 0);
            }
            let host = Arc::new(fake(|id, n, events| {
                assert!(events.iter().any(|e| e.text == "peer follow-up"));
                Ok(format!("{id} restored #{n}"))
            }));
            let members = if include_unstarted { ids(&["gpt", "gemini"]) } else { ids(&["gpt"]) };
            let turn = Turn { conversation: c.clone(), targets: ids(&["gpt"]), rounds: 1, members };
            let pulled_in = if include_unstarted { 2 } else { 1 };
            let council = Council::new_with_allowance(
                turn, store.clone(), Arc::new(Bench::new()), host.clone(), CancellationToken::new(), Some(boundary), (extra.clone(), pulled_in), HashMap::new(), None,
            );
            tokio::time::timeout(HANG_LIMIT, council.run()).await.expect("the restored turn ends");
            let mut asked = host.asked.lock().unwrap().clone();
            asked.sort();
            let expected = if include_unstarted { vec![("gemini".into(), 1), ("gpt".into(), 2)] } else { vec![("gpt".into(), 2)] };
            assert_eq!(asked, expected);
            let state = council.shared.state.lock().unwrap();
            assert_eq!(state.extra, extra);
            assert_eq!(state.pulled_in, pulled_in);
        }
    }

    #[tokio::test]
    async fn a_peer_mention_after_the_answer_loop_exits_is_persisted_and_read() {
        let (store, c) = setup();
        let host = Arc::new(fake(|_, n, events| {
            if n == 2 {
                assert!(events.iter().any(|e| e.text == "arrived at exit"));
            }
            Ok(format!("answer #{n}"))
        }));
        let turn = Turn { conversation: c.clone(), targets: ids(&["gpt"]), rounds: 1, members: ids(&["gpt"]) };
        let council = Arc::new(Council::new(turn, store.clone(), Arc::new(Bench::new()), host.clone(), CancellationToken::new()));
        let exit = hold_worker_exit(&council, "gpt");
        let runner = council.clone();
        let done = tokio::spawn(async move { runner.run().await });
        tokio::time::timeout(HANG_LIMIT, exit.reached.notified()).await.expect("the worker reaches its exit");
        let ask = store.append_imported(&c, "claude", "message", vec![], "arrived at exit", Some("MacBook".into()), None).unwrap();
        assert!(council.mentioned(&ask, &ids(&["gpt"]), &spawn_here));
        assert_eq!(*host.allowance_updates.lock().unwrap(), vec![(HashMap::from([("gpt".to_string(), 1)]), 1)]);
        exit.release.notify_one();
        tokio::time::timeout(HANG_LIMIT, done).await.expect("the follow-up is answered").unwrap();
        assert_eq!(*host.asked.lock().unwrap(), vec![("gpt".into(), 1), ("gpt".into(), 2)]);
    }

    #[tokio::test]
    async fn a_peer_mention_at_worker_exit_does_not_resume_a_stop_pause_or_failure() {
        for outcome in ["stop", "pause", "failure", "policy"] {
            let (store, c) = setup();
            let host = Arc::new(fake(move |_, _, _| match outcome {
                "pause" => Ok("REQUEST: choose a database".into()),
                "failure" => Err("provider unavailable".into()),
                "policy" => Err("Codex policy block: content_policy_violation: Request rejected".into()),
                _ => Ok("completed answer".into()),
            }));
            let turn = Turn { conversation: c.clone(), targets: ids(&["gpt"]), rounds: 1, members: ids(&["gpt"]) };
            let council = Arc::new(Council::new(turn, store.clone(), Arc::new(Bench::new()), host.clone(), CancellationToken::new()));
            let exit = hold_worker_exit(&council, "gpt");
            let runner = council.clone();
            let done = tokio::spawn(async move { runner.run().await });
            tokio::time::timeout(HANG_LIMIT, exit.reached.notified()).await.expect("the worker reaches its exit");
            if outcome == "stop" {
                assert!(council.stop_agent("gpt"));
            }
            let ask = store.append_imported(&c, "claude", "message", vec![], "peer follow-up", Some("MacBook".into()), None).unwrap();
            assert!(council.mentioned(&ask, &ids(&["gpt"]), &spawn_here));
            exit.release.notify_one();
            tokio::time::timeout(HANG_LIMIT, done).await.expect("the halted turn ends").unwrap();
            assert_eq!(*host.asked.lock().unwrap(), vec![("gpt".into(), 1)], "{outcome} must remain stopped");
        }
    }

    #[tokio::test]
    async fn peer_mentions_during_the_final_answer_reserve_one_follow_up_and_obey_the_cap() {
        let (store, c) = setup();
        let snapshots = Arc::new(Mutex::new(Vec::new()));
        let recorded = snapshots.clone();
        let mut host = fake(move |_, n, events| {
            let peer_texts: Vec<String> = events.iter().filter(|e| e.via.is_some()).map(|e| e.text.clone()).collect();
            recorded.lock().unwrap().push((n, peer_texts));
            Ok(format!("answer #{n}"))
        });
        let gates = [AnswerGate::new("gpt", 1), AnswerGate::new("gpt", 2), AnswerGate::new("gpt", 3)];
        host.answer_gates = gates.to_vec();
        let host = Arc::new(host);
        let turn = Turn { conversation: c.clone(), targets: ids(&["gpt"]), rounds: 1, members: ids(&["gpt"]) };
        let council = Arc::new(Council::new(turn, store.clone(), Arc::new(Bench::new()), host.clone(), CancellationToken::new()));
        let runner = council.clone();
        let done = tokio::spawn(async move { runner.run().await });
        gates[0].wait_started().await;
        for text in ["first request", "second request"] {
            let ask = store.append_imported(&c, "claude", "message", vec![], text, Some("MacBook".into()), None).unwrap();
            assert!(council.mentioned(&ask, &ids(&["gpt"]), &spawn_here));
        }
        {
            let state = council.shared.state.lock().unwrap();
            assert_eq!(state.extra.get("gpt"), Some(&1), "requests share the pending follow-up");
            assert_eq!(state.pulled_in, 1);
        }
        gates[0].release.notify_one();
        gates[1].wait_started().await;
        let ask = store.append_imported(&c, "claude", "message", vec![], "third request", Some("MacBook".into()), None).unwrap();
        assert!(council.mentioned(&ask, &ids(&["gpt"]), &spawn_here));
        gates[1].release.notify_one();
        gates[2].wait_started().await;
        let ask = store.append_imported(&c, "claude", "message", vec![], "past the cap", Some("MacBook".into()), None).unwrap();
        assert!(council.mentioned(&ask, &ids(&["gpt"]), &spawn_here));
        gates[2].release.notify_one();
        tokio::time::timeout(HANG_LIMIT, done).await.expect("the bounded turn ends").unwrap();
        assert_eq!(*host.asked.lock().unwrap(), vec![("gpt".into(), 1), ("gpt".into(), 2), ("gpt".into(), 3)]);
        assert_eq!(*snapshots.lock().unwrap(), vec![
            (1, vec![]),
            (2, vec!["first request".to_string(), "second request".to_string()]),
            (3, vec!["first request".to_string(), "second request".to_string(), "third request".to_string()]),
        ]);
        assert_eq!(council.shared.state.lock().unwrap().pulled_in, MAX_PULLED_IN);
    }

    #[tokio::test]
    async fn a_peer_mention_after_the_human_joins_uses_the_fresh_answer_already_available() {
        let (store, c) = setup();
        let gate = AnswerGate::new("gpt", 1);
        let mut host = fake(|_, _, _| Ok("answer".into()));
        host.answer_gates.push(gate.clone());
        let host = Arc::new(host);
        let turn = Turn { conversation: c.clone(), targets: ids(&["gpt"]), rounds: 1, members: ids(&["gpt"]) };
        let council = Arc::new(Council::new(turn, store.clone(), Arc::new(Bench::new()), host.clone(), CancellationToken::new()));
        let runner = council.clone();
        let done = tokio::spawn(async move { runner.run().await });
        gate.wait_started().await;
        let human = store.append(&c, "human", "message", vec![], "follow-up").unwrap();
        assert!(council.join(&human, &ids(&["gpt"]), &|task| { tokio::spawn(task); }));
        let ask = store.append_imported(&c, "claude", "message", vec![], "peer detail", Some("MacBook".into()), None).unwrap();
        assert!(council.mentioned(&ask, &ids(&["gpt"]), &spawn_here));
        {
            let state = council.shared.state.lock().unwrap();
            assert!(state.extra.is_empty(), "the old in-flight answer does not consume a fresh slot");
            assert_eq!(state.pulled_in, 0);
        }
        gate.release.notify_one();
        gate.wait_started().await;
        gate.release.notify_one();
        tokio::time::timeout(HANG_LIMIT, done).await.expect("the turn ends after the fresh answer").unwrap();
        assert_eq!(*host.asked.lock().unwrap(), vec![("gpt".into(), 1), ("gpt".into(), 1)]);
    }

    #[tokio::test]
    async fn an_ai_addressed_by_handle_from_another_computer_joins_and_answers_once() {
        let (store, c) = setup();
        let mut f = fake(|id, _, _| Ok(format!("{id} here")));
        f.delay.insert("gpt", 400);
        let turn = Turn { conversation: c.clone(), targets: ids(&["gpt"]), rounds: 1, members: ids(&["gpt", "gemini"]) };
        let council = Arc::new(Council::new(turn, store.clone(), Arc::new(Bench::new()), Arc::new(f), CancellationToken::new()));
        let runner = council.clone();
        let done = tokio::spawn(async move { runner.run().await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let ask = store.append_imported(&c, "claude", "message", vec![], "@gemini-pc can you check?", Some("MacBook".into()), None).unwrap();
        assert!(council.mentioned(&ask, &ids(&["gemini"]), &spawn_here));
        tokio::time::timeout(HANG_LIMIT, done).await.expect("the turn ends").unwrap();
        let s = said(&store.load(&c).unwrap());
        assert_eq!(s.iter().filter(|(a, _)| a == "gemini").count(), 1, "gemini was brought in once: {s:?}");
        assert_eq!(s.iter().filter(|(a, _)| a == "gpt").count(), 1);
    }

    #[tokio::test]
    async fn a_plain_thread_can_deliver_a_peer_mention_and_start_the_addressed_ai() {
        let (store, conversation) = setup();
        let gate = AnswerGate::new("gpt", 1);
        let mut host = fake(|id, _, events| {
            let heard = events.iter().any(|event| event.via.as_deref() == Some("MacBook")
                && event.text == "@gemini-pc check the peer details");
            Ok(format!("{id} {} the peer details", if heard { "heard" } else { "missed" }))
        });
        host.answer_gates.push(gate.clone());
        let cancel = CancellationToken::new();
        let _cancel_on_drop = cancel.clone().drop_guard();
        let turn = Turn {
            conversation: conversation.clone(),
            targets: ids(&["gpt"]),
            rounds: 1,
            members: ids(&["gpt", "gemini"]),
        };
        let council = Arc::new(Council::new(turn, store.clone(), Arc::new(Bench::new()), Arc::new(host), cancel));
        let runner = council.clone();
        let done = tokio::spawn(async move { runner.run().await });
        gate.wait_started().await;

        let mention = store.append_imported(
            &conversation, "claude", "message", vec![], "@gemini-pc check the peer details", Some("MacBook".into()), None,
        ).unwrap();
        let runtime = tokio::runtime::Handle::current();
        let delivery = std::thread::spawn(move || {
            assert!(tokio::runtime::Handle::try_current().is_err(), "PeerLink delivery is a plain thread");
            let spawn = move |task| { runtime.spawn(task); };
            council.mentioned(&mention, &ids(&["gemini"]), &spawn)
        });
        let delivered = delivery.join();
        gate.release.notify_one();
        assert!(delivered.expect("Delivering a peer mention from a plain thread must not panic"));
        tokio::time::timeout(HANG_LIMIT, done).await.expect("the turn ends").unwrap();

        let events = said(&store.load(&conversation).unwrap());
        assert_eq!(
            events.iter().filter(|(id, _)| id == "gemini").map(|(_, text)| text.as_str()).collect::<Vec<_>>(),
            vec!["gemini heard the peer details"],
        );
    }

    #[tokio::test]
    async fn another_computers_answer_is_read_by_the_running_turn() {
        let (store, c) = setup();
        let mut f = fake(|id, _, ev| {
            let remote = ev.iter().any(|e| e.via.as_deref() == Some("MacBook"));
            Ok(format!("{id} {}", if remote { "read MacBook" } else { "alone" }))
        });
        f.delay.insert("gpt", 400);
        let turn = Turn { conversation: c.clone(), targets: ids(&["gpt"]), rounds: 2, members: ids(&["gpt"]) };
        let council = Arc::new(Council::new(turn, store.clone(), Arc::new(Bench::new()), Arc::new(f), CancellationToken::new()));
        let runner = council.clone();
        let done = tokio::spawn(async move { runner.run().await });
        // While ChatGPT is answering, the MacBook's Claude answers; ChatGPT reads it next.
        tokio::time::sleep(Duration::from_millis(100)).await;
        let remote = store.append_imported(&c, "claude", "message", vec![], "from the Mac", Some("MacBook".into()), None).unwrap();
        assert!(council.heard(&remote));
        tokio::time::timeout(HANG_LIMIT, done).await.expect("the turn ends").unwrap();
        let s = said(&store.load(&c).unwrap());
        assert_eq!(
            s.iter().filter(|(a, _)| a == "gpt").map(|(_, t)| t.as_str()).collect::<Vec<_>>(),
            vec!["gpt alone", "gpt read MacBook"],
            "no extra answers beyond the turn's two: {s:?}"
        );
        assert!(!council.heard(&remote), "an ended turn starts nothing");
    }

    #[tokio::test]
    async fn a_plain_thread_can_join_a_live_council_and_start_an_addressed_ai() {
        let (store, c) = setup();
        let mut f = fake(|id, _, events| {
            let text = events.iter().rev().find(|event| event.sender == "human").unwrap().text.as_str();
            Ok(format!("{id} heard: {text}"))
        });
        f.delay.insert("gpt", 30_000);
        let host = Arc::new(f);
        let cancel = CancellationToken::new();
        let _cancel_on_drop = cancel.clone().drop_guard();
        let turn = Turn { conversation: c.clone(), targets: ids(&["gpt"]), rounds: 1, members: ids(&["gpt", "claude"]) };
        let council = Arc::new(Council::new(turn, store.clone(), Arc::new(Bench::new()), host.clone(), cancel.clone()));
        let runner = council.clone();
        let done = tokio::spawn(async move { runner.run().await });
        tokio::time::timeout(STOP_LIMIT, async {
            while !host.asked.lock().unwrap().iter().any(|(id, _)| id == "gpt") {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }).await.expect("The first AI must be active before the phone message arrives");

        let message = store.append(&c, "human", "message", ids(&["claude"]), "phone follow-up").unwrap();
        let runtime = tokio::runtime::Handle::current();
        // This is the same injected executor the engine supplies, callable outside its runtime.
        let spawn: Box<crate::engine::Spawn> = Box::new(move |task| { runtime.spawn(task); });
        let intake = std::thread::spawn(move || {
            assert!(tokio::runtime::Handle::try_current().is_err(), "Signal's intake thread has no runtime context");
            council.join(&message, &ids(&["claude"]), spawn.as_ref())
        });
        assert!(intake.join().expect("Joining from Signal's plain thread must not panic"));

        let reply = tokio::time::timeout(STOP_LIMIT, async {
            loop {
                if let Some(reply) = store.load(&c).unwrap().into_iter().find(|event| event.sender == "claude" && event.kind == "message") {
                    break reply;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }).await;
        cancel.cancel();
        tokio::time::timeout(STOP_LIMIT, done).await.expect("The fake council must stop promptly").unwrap();
        assert_eq!(reply.expect("The newly addressed AI must record a real reply").text, "claude heard: phone follow-up");
        assert_eq!(store.load(&c).unwrap().iter().filter(|event| event.sender == "claude" && event.kind == "message").count(), 1);
    }

    #[tokio::test]
    async fn a_message_sent_mid_turn_is_read_without_interrupting_anyone() {
        let (store, c) = setup();
        // Each AI answers whatever the human said last.
        let mut f = fake(|id, _, ev| {
            let last = ev
                .iter()
                .rev()
                .find(|e| e.sender == "human")
                .map(|e| e.text.clone())
                .unwrap_or_default();
            Ok(format!("{id} read: {last}"))
        });
        f.delay.insert("claude", 600);
        let host = Arc::new(f);
        let turn = Turn {
            conversation: c.clone(),
            targets: ids(&["gpt", "claude"]),
            rounds: 1,
            members: ids(&["gpt", "claude", "gemini"]),
        };
        let council = Arc::new(Council::new(
            turn,
            store.clone(),
            Arc::new(Bench::new()),
            host.clone(),
            CancellationToken::new(),
        ));
        let runner = council.clone();
        let done = tokio::spawn(async move { runner.run().await });
        // GPT has answered and Claude is still busy when the human adds something and brings Gemini in.
        tokio::time::sleep(Duration::from_millis(200)).await;
        let msg = store
            .append(&c, "human", "message", ids(&["gemini"]), "also this")
            .unwrap();
        assert!(council.join(&msg, &ids(&["gpt", "claude", "gemini"]), &|task| { tokio::spawn(task); }));
        tokio::time::timeout(HANG_LIMIT, done)
            .await
            .expect("the turn ends")
            .unwrap();
        let s = said(&store.load(&c).unwrap());
        assert!(
            s.contains(&("claude".into(), "claude read: hello".into())),
            "claude wasn't interrupted: {s:?}"
        );
        for a in ["gpt", "claude", "gemini"] {
            assert!(
                s.contains(&(a.into(), format!("{a} read: also this"))),
                "{a} read the new message: {s:?}"
            );
        }
        assert!(!store
            .load(&c)
            .unwrap()
            .iter()
            .any(|e| e.text.starts_with("Stopped")));
        let late = store
            .append(&c, "human", "message", vec![], "after")
            .unwrap();
        assert!(
            !council.join(&late, &ids(&["gpt"]), &|task| { tokio::spawn(task); }),
            "an ended turn takes no more messages"
        );
    }

    #[test]
    fn progress_counts_answers_since_the_humans_last_message() {
        let (store, c) = setup();
        store.append(&c, "gpt", "message", vec![], "a").unwrap();
        store.append(&c, "claude", "system", vec![], "Claude had nothing to add.").unwrap();
        store.append(&c, CONSILIUM, "system", vec![], "update").unwrap();
        let p = progress(&store.load(&c).unwrap());
        assert_eq!(p.answered.get("gpt"), Some(&1));
        assert!(p.passed.contains("claude"));
        assert!(!p.answered.contains_key(CONSILIUM));
        store.append(&c, "human", "message", vec![], "next").unwrap();
        assert_eq!(progress(&store.load(&c).unwrap()), Progress::default());
        // A Consilium note addressed to the council (auto-continue) starts a fresh round too.
        store.append(&c, "gpt", "message", vec![], "b").unwrap();
        store.append(&c, CONSILIUM, "system", vec!["gpt".into()], "Auto-continue").unwrap();
        assert_eq!(progress(&store.load(&c).unwrap()), Progress::default());
    }

    #[test]
    fn progress_ignores_imported_answers_and_passes_after_a_signal_human_message() {
        let (store, c) = setup();
        store.append(&c, "gpt", "message", vec![], "before the human follow-up").unwrap();
        store.append_imported(&c, "human", "message", vec![], "from the phone", Some("Signal".into()), None).unwrap();
        let local = store.append(&c, "claude", "message", vec![], "local answer").unwrap();
        store.append_imported(&c, "gpt", "message", vec![], "remote answer", Some("MacBook".into()), None).unwrap();
        store.append_imported(&c, "gemini", "system", vec![], "Gemini had nothing to add.", Some("MacBook".into()), None).unwrap();
        let p = progress(&store.load(&c).unwrap());
        assert_eq!(p.answered, HashMap::from([("claude".to_string(), 1)]));
        assert_eq!(p.last, HashMap::from([("claude".to_string(), local.seq)]));
        assert!(p.passed.is_empty());
    }
}
