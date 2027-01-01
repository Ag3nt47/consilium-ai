//! Keeps track of turns in progress so they can carry on after the app quits or crashes.
//!
//! `turns.json` in the app's data folder holds, for each conversation with a turn running, who was
//! asked and how many rounds. How far each AI got is read back from the conversation itself (see
//! `council::progress`), so on the next launch the turn continues without repeating answers. An entry is removed
//! when the turn ends normally or is stopped; anything left over at launch was interrupted.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{Seek, Write};
use std::path::PathBuf;
use std::sync::Mutex;

/// A turn is resumed at most this many times, so one that keeps failing can't loop forever.
pub const MAX_ATTEMPTS: u32 = 2;

/// The turn handing off work after its workers have finished.
#[derive(Clone, Copy)]
pub(crate) struct TurnHandoff<'a> {
    pub turn: &'a str,
    pub stopped: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Dispatch {
    pub id: String,
    pub seq: u64,
    #[serde(default)]
    peer_receipt: bool,
    /// An unanswered request recovered across a stopped turn needs its own reply, even if it
    /// was sent from the desktop and a later desktop request has already arrived.
    #[serde(default)]
    recovered: bool,
    /// The human ran a harness with this request (see `is_harness`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    harness: bool,
    /// A card answer stays with its author, but uses the ordinary chat provider.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    widget_reply: bool,
}

impl From<&crate::store::Event> for Dispatch {
    fn from(event: &crate::store::Event) -> Self {
        let peer_receipt = event.sender == "human" && event.via.is_some()
            && event.source_event.is_some() && event.trigger.is_some()
            && crate::signal_chat::signal_text::command_outcome(event).is_some();
        Self { id: event.id.clone(), seq: event.seq, peer_receipt, recovered: false, harness: event.harness,
            widget_reply: crate::engine::is_widget_reply(event) }
    }
}

impl Dispatch {
    pub(crate) fn is_peer_receipt(&self) -> bool {
        self.peer_receipt
    }

    /// A harness runs with the one AI the human chose for it. It joins a busy council without
    /// waiting for it: a request of its own that no later message replaces and no other AI takes
    /// over, and that gives the other AIs nothing to answer.
    pub(crate) fn is_harness(&self) -> bool {
        self.harness
    }

    /// These requests have one recipient, no stand-in, and their own answer budget.
    pub(crate) fn is_individual(&self) -> bool {
        self.harness || self.widget_reply
    }

    pub(crate) fn requires_exact_reply(&self, events: &[crate::store::Event]) -> bool {
        self.has_scoped_history(events) || self.is_recoverable_approval(events)
    }

    pub(crate) fn is_recoverable_approval(&self, events: &[crate::store::Event]) -> bool {
        !self.is_peer_receipt()
            && events.iter().rev().any(|event| {
                event.seq == self.seq
                    && event.id == self.id
                    && crate::autocontinue::is_recoverable_auto_run_approval(event)
            })
    }

    // Recovery can mark a deferred dispatch as recovered. Its exact
    // identity must survive without hiding newer human instructions.
    pub(crate) fn requires_history_cutoff(&self, events: &[crate::store::Event]) -> bool {
        self.has_scoped_history(events) && !self.is_recoverable_approval(events)
    }

    fn has_scoped_history(&self, events: &[crate::store::Event]) -> bool {
        self.recovered || self.is_individual() || self.comes_from_signal(events) || crate::cloud_review::invitation_for_dispatch(events, &self.id)
    }

    pub(crate) fn comes_from_signal(&self, events: &[crate::store::Event]) -> bool {
        self.signal_origin(events).is_some()
    }

    /// An imported Signal request is still a real request. Only the machine that
    /// received it from Signal should answer command receipts from other computers.
    /// The journal retains that distinction even before peer sync starts on resume.
    pub(crate) fn comes_from_local_signal(&self, events: &[crate::store::Event]) -> bool {
        self.signal_origin(events).is_some_and(|root| root.source_event.is_none())
    }

    /// Follow exact earlier journal links, including the suggestion behind a command receipt.
    fn signal_origin<'a>(&self, events: &'a [crate::store::Event]) -> Option<&'a crate::store::Event> {
        let mut trigger = self.id.as_str();
        for event in events.iter().rev().filter(|event| event.seq <= self.seq) {
            if event.id != trigger && event.source_event.as_deref() != Some(trigger) {
                continue;
            }
            if event.kind == "message" && event.sender == "human" && event.signal_group.is_some() {
                return Some(event);
            }
            trigger = event.trigger.as_deref()?;
        }
        None
    }
}

pub type Dispatches = HashMap<String, VecDeque<Dispatch>>;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Pending {
    pub conversation: String,
    pub targets: Vec<String>,
    pub rounds: u32,
    #[serde(default)]
    pub attempts: u32,
    /// Identifies this run of the turn, so a turn that was interrupted and replaced by a newer one
    /// can't remove the newer one's entry when it finally ends.
    #[serde(default)]
    pub turn: String,
    /// Linked messages start a fresh answer budget at this event boundary. Persist it so a
    /// restart resumes that budget rather than counting answers from earlier linked turns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u64>,
    /// Stop retired this worker, but its cursor must remain durable until the late-message scan
    /// either installs a successor or proves that there is nothing left to recover.
    #[serde(default)]
    pub stopped: bool,
    /// Extra answers and their recipients granted during this turn, including those in flight.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub extra: HashMap<String, u32>,
    #[serde(default)]
    pub pulled_in: usize,
    /// Exact journal events each agent has been dispatched to answer, in dispatch order.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub(crate) dispatches: Dispatches,
    /// An immutable boundary for journal repair. Earlier messages belong to previous turns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) dispatch_start: Option<u64>,
    /// A standby-card activation before normal task ownership/dispatch is recomputed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) fallback_activation: Option<String>,
    /// Written by 0.6.0 and earlier, whose harness runs had a turn of their own, and still kept to
    /// when such a turn resumes. A run is now marked on its own request (`Dispatch::is_harness`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) harness_agent: Option<String>,
    /// Dispatches already admitted in this turn, including ones that have left the queue.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    recorded_dispatches: HashMap<String, HashSet<String>>,
}

impl Pending {
    pub fn new(conversation: &str, targets: Vec<String>, rounds: u32) -> Self {
        Pending {
            conversation: conversation.into(), targets, rounds, attempts: 0,
            turn: uuid::Uuid::new_v4().to_string(), after: None, stopped: false,
            extra: HashMap::new(), pulled_in: 0,
            dispatches: HashMap::new(),
            dispatch_start: None,
            fallback_activation: None,
            harness_agent: None,
            recorded_dispatches: HashMap::new(),
        }
    }

    pub(crate) fn for_event(conversation: &str, targets: Vec<String>, rounds: u32, event: &crate::store::Event) -> Self {
        let mut pending = Self::new(conversation, targets, rounds);
        let dispatch = Dispatch::from(event);
        pending.dispatch_start = Some(event.seq);
        // A standalone card has no earlier discussion to resume. Cards joined
        // to an existing turn leave that turn's original boundary intact.
        if dispatch.widget_reply {
            pending.after = Some(event.seq);
        }
        pending.dispatches.extend(pending.targets.iter().cloned().map(|id| (id, VecDeque::from([dispatch.clone()]))));
        pending
    }

    /// A Stop can be durable even when retiring the pending turn failed. A target still
    /// needed by another queued request keeps its place in the turn.
    pub(crate) fn prune_peer_receipts(&mut self, stopped: &HashSet<String>, events: &[crate::store::Event]) {
        // Older queues can lack the peer flag or trigger. Recheck the saved event by
        // its local ID, using the same receipt and Signal-origin rules as live delivery.
        let queued: HashSet<_> = self.dispatches.values().flatten().map(|d| d.id.as_str()).collect();
        if queued.is_empty() { return; }
        let passive: HashSet<_> = events.iter()
            .filter(|event| event.conversation == self.conversation && queued.contains(event.id.as_str())
                && crate::engine::is_passive_report(event, events))
            .map(|event| event.id.as_str())
            .collect();
        // A flagged receipt can still resolve an imported Signal root through a
        // source alias even if the original journal entry is no longer available.
        self.retain_dispatches(|_, dispatch| !passive.contains(dispatch.id.as_str())
            && (!dispatch.is_peer_receipt() || (!stopped.contains(&dispatch.id)
                && dispatch.signal_origin(events).is_none_or(|root| root.source_event.is_none()))));
    }

    /// The journal can still contain a dispatch that just finished, or have
    /// an empty queue with its original target while the turn is winding down.
    pub(crate) fn prune_finished_approvals(&mut self, cutoff: Option<u64>, events: &[crate::store::Event]) {
        let mut outcomes = HashSet::new();
        let mut retired = HashSet::new();
        for event in events.iter().rev() {
            if self.dispatch_start.is_some_and(|start| event.seq < start) { break; }
            if let Some(outcome) = crate::autocontinue::approval_outcome(event) {
                outcomes.insert(outcome);
            } else if let Some(refs) = crate::autocontinue::approval_refs(event) {
                // An older build could save a receipt after Stop for an earlier
                // request. The interrupted journal must not resurrect it either.
                let cancelled = cutoff.is_some_and(|seq| event.seq <= seq || events.iter()
                    .take_while(|source| source.seq <= seq)
                    .any(|source| refs.iter().any(|(id, _)| source.id == *id)));
                if !cancelled && !crate::autocontinue::is_recoverable_auto_run_approval(event) {
                    continue;
                }
                for agent in &event.to {
                    let key = (agent.as_str(), event.id.as_str());
                    if cancelled || outcomes.contains(&key) {
                        retired.insert(key);
                    }
                }
            }
        }
        if retired.is_empty() { return; }
        self.retain_dispatches(|agent, dispatch| !retired.contains(&(agent, dispatch.id.as_str())));
        self.targets.retain(|agent| {
            self.dispatches.contains_key(agent) || self.extra.contains_key(agent)
                || !self.recorded_dispatches.get(agent).is_some_and(|recorded| {
                    !recorded.is_empty() && recorded.iter().all(|id| retired.contains(&(agent.as_str(), id.as_str())))
                })
        });
    }

    fn retain_dispatches(&mut self, mut keep: impl FnMut(&str, &Dispatch) -> bool) {
        let mut emptied = HashSet::new();
        self.dispatches.retain(|agent, queue| {
            let before = queue.len();
            queue.retain(|dispatch| keep(agent, dispatch));
            if before != 0 && queue.is_empty() {
                emptied.insert(agent.clone());
                return false;
            }
            true
        });
        self.targets.retain(|agent| !emptied.contains(agent));
        self.extra.retain(|agent, _| !emptied.contains(agent));
    }

    fn remember_dispatches(&mut self) {
        for (agent, queue) in &self.dispatches {
            self.recorded_dispatches.entry(agent.clone()).or_default()
                .extend(queue.iter().map(|dispatch| dispatch.id.clone()));
        }
    }

    fn inherit_recovery_scope(&mut self, previous: &Self) {
        if previous.stopped {
            return;
        }
        self.dispatch_start = match (self.dispatch_start, previous.dispatch_start) {
            (Some(next), Some(previous)) => Some(next.min(previous)),
            (next, previous) => next.or(previous),
        };
        for (agent, recorded) in &previous.recorded_dispatches {
            self.recorded_dispatches.entry(agent.clone()).or_default().extend(recorded.iter().cloned());
        }
        for (agent, queue) in &previous.dispatches {
            self.recorded_dispatches.entry(agent.clone()).or_default()
                .extend(queue.iter().map(|dispatch| dispatch.id.clone()));
        }
    }

    /// Restores unfinished exact dispatches from a previous live turn and any unanswered human
    /// requests after a stopped cursor. Ordinary live desktop turns still coalesce their work.
    /// Previously admitted requests stay admitted even if their worker finished or passed.
    pub(crate) fn recover_dispatches(
        &mut self,
        events: &[crate::store::Event],
        previous: Option<&Self>,
        accepts: impl Fn(&crate::store::Event, &str, bool) -> bool,
    ) -> bool {
        let recovering_stopped = previous.is_some_and(|pending| pending.stopped);
        if let Some(stopped) = previous.filter(|pending| pending.stopped) {
            // Stop cancels everything through its late-scan cursor, but a new turn still owes
            // scoped requests filed after that cursor. Never inherit the stopped worker's queue.
            let cursor = stopped.after.or(stopped.dispatch_start).unwrap_or(0);
            self.dispatch_start = Some(cursor);
            for dispatch in self.dispatches.values_mut().flatten() {
                if dispatch.seq > cursor {
                    dispatch.recovered = true;
                }
            }
        }
        let previous = previous.filter(|pending| !pending.stopped);
        if let Some(previous) = previous {
            self.inherit_recovery_scope(previous);
        }
        let Some(start) = self.dispatch_start else { return false; };
        self.remember_dispatches();
        let answered: HashSet<_> = events
            .iter()
            .filter(|event| event.seq > start && event.sender != "human" && event.kind == "message")
            .filter_map(|event| Some((event.sender.as_str(), event.trigger.as_deref()?)))
            .collect();
        let mut recovered = false;
        if let Some(previous) = previous {
            // A previous live turn can leave queued exact dispatches and not-yet-admitted Signal work.
            // Restore its unfinished queue while keeping consumed dispatches in the ledger.
            for (agent, queue) in &previous.dispatches {
                for dispatch in queue {
                    let Some(event) = events.iter().find(|event| event.id == dispatch.id) else { continue; };
                    if accepts(event, agent, true) && !answered.contains(&(agent.as_str(), dispatch.id.as_str()))
                        && dispatch.requires_exact_reply(events)
                    {
                        // Only a new external request supersedes a CI wait.
                        // An inherited approval must still respect that wait.
                        recovered |= self.insert_dispatch(agent, dispatch)
                            && !crate::autocontinue::is_recoverable_auto_run_approval(event);
                    }
                }
            }
        }
        for event in events.iter().filter(|event| {
            event.seq > start && event.sender == "human" && event.kind == "message"
                && (recovering_stopped || event.signal_group.is_some() || event.trigger.is_some())
        }) {
            let mut dispatch = Dispatch::from(event);
            if recovering_stopped {
                dispatch.recovered = true;
            } else if !dispatch.comes_from_signal(events) {
                continue;
            }
            for agent in &event.to {
                if !accepts(event, agent, false) || answered.contains(&(agent.as_str(), event.id.as_str())) {
                    continue;
                }
                if !self.recorded_dispatches.entry(agent.clone()).or_default().insert(event.id.clone()) {
                    continue;
                }
                recovered |= self.insert_dispatch(agent, &dispatch);
            }
        }
        // A run can finish just before a restart, on either side of its queue save.
        // A target added solely for that run has no ordinary answer to give on resume.
        if previous.is_none() && !recovering_stopped {
            let runs: HashSet<_> = events.iter().filter(|e| e.seq >= start && (e.harness || crate::engine::is_widget_reply(e)))
                .map(|e| e.id.as_str()).collect();
            if !runs.is_empty() {
                self.dispatches.retain(|agent, queue| {
                    queue.retain(|d| !d.is_individual() || !answered.contains(&(agent.as_str(), d.id.as_str())));
                    !queue.is_empty()
                });
                self.targets.retain(|agent| {
                    self.dispatches.contains_key(agent) || self.extra.contains_key(agent)
                        || !self.recorded_dispatches.get(agent).is_some_and(|recorded| {
                            !recorded.is_empty() && recorded.iter().all(|id| runs.contains(id.as_str()))
                        })
                });
            }
        }
        recovered
    }

    fn insert_dispatch(&mut self, agent: &str, dispatch: &Dispatch) -> bool {
        let queue = self.dispatches.entry(agent.into()).or_default();
        if let Some(queued) = queue.iter_mut().find(|queued| queued.id == dispatch.id) {
            queued.recovered |= dispatch.recovered;
            return false;
        }
        let index = queue.iter().position(|queued| queued.seq > dispatch.seq).unwrap_or(queue.len());
        queue.insert(index, dispatch.clone());
        if !self.targets.iter().any(|target| target == agent) {
            self.targets.push(agent.into());
        }
        true
    }
}

pub struct Journal {
    path: PathBuf,
    /// Serializes this process's changes; a lock file serializes them with the other process (the
    /// app and the terminal command share `turns.json`).
    busy: Mutex<()>,
    #[cfg(test)]
    before_resume_filter: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    #[cfg(test)]
    before_handoff_save: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    #[cfg(test)]
    on_failed_handoff_save: Mutex<Option<Box<dyn FnMut() + Send>>>,
    #[cfg(test)]
    #[allow(clippy::type_complexity)]
    after_pending_read: Mutex<Option<Box<dyn FnMut(bool) + Send>>>,
}

#[derive(Default, Serialize, Deserialize)]
struct JournalState {
    /// Kept after a turn ends so replays can distinguish durable admission from an interrupted
    /// dispatch, and a late owner can tell whether another turn already replaced it.
    #[serde(default, rename = "$peer_receipt_dispatches", skip_serializing_if = "TurnLedger::is_empty")]
    turn_ledger: TurnLedger,
    #[serde(flatten)]
    turns: HashMap<String, Pending>,
}

const PEER_RECEIPT_LEDGER: &str = "$peer_receipt_dispatches";

/// The reserved entry is also readable as an inert legacy Pending. An older app may prune it
/// on rollback, but it can still resume all of the real conversations in the same file.
#[derive(Serialize, Deserialize)]
struct TurnLedger {
    conversation: String,
    targets: Vec<String>,
    rounds: u32,
    admissions: HashMap<String, HashSet<String>>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    latest_turns: HashMap<String, String>,
}

impl Default for TurnLedger {
    fn default() -> Self {
        Self {
            conversation: PEER_RECEIPT_LEDGER.into(), targets: vec![], rounds: 1,
            admissions: HashMap::new(), latest_turns: HashMap::new(),
        }
    }
}

impl TurnLedger {
    fn is_empty(&self) -> bool {
        self.admissions.is_empty() && self.latest_turns.is_empty()
    }
}

/// Rewrites a journal that cannot be replaced by a rename. A terminal started by a packaged
/// (MSIX) Windows app sees a merged AppData folder: its new files are stored privately, so
/// renaming one over the shared journal fails with "not the same device" although both paths are
/// in one folder. Writing to the existing file still reaches the shared one. The caller holds the
/// journal locks. The old contents are put back if the write fails; only a crash or power loss
/// during this short write can leave the journal incomplete.
fn overwrite_existing(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    let previous = std::fs::read(path)?;
    // Never created here: a new file would be private to the packaged app and unseen by Consilium.
    let mut file = std::fs::OpenOptions::new().write(true).open(path)?;
    let mut write = |contents: &[u8]| {
        file.seek(std::io::SeekFrom::Start(0))?;
        file.write_all(contents)?;
        file.set_len(contents.len() as u64)?;
        file.sync_all()
    };
    write(bytes).inspect_err(|_| {
        let _ = write(&previous);
    })
}

impl Journal {
    pub fn load(path: PathBuf) -> Self {
        Journal {
            path,
            busy: Mutex::new(()),
            #[cfg(test)]
            before_resume_filter: Mutex::new(None),
            #[cfg(test)]
            before_handoff_save: Mutex::new(None),
            #[cfg(test)]
            on_failed_handoff_save: Mutex::new(None),
            #[cfg(test)]
            after_pending_read: Mutex::new(None),
        }
    }

    fn read(&self) -> JournalState {
        self.read_checked().unwrap_or_default()
    }

    fn read_checked(&self) -> std::io::Result<JournalState> {
        match std::fs::read_to_string(&self.path) {
            Ok(json) => serde_json::from_str(&json)
                .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(JournalState::default()),
            Err(error) => Err(error),
        }
    }

    fn save(&self, items: &JournalState) -> std::io::Result<()> {
        self.save_with(items, crate::store::rename_into_place)
    }

    fn save_with(
        &self, items: &JournalState, rename: impl FnOnce(&std::path::Path, &std::path::Path) -> std::io::Result<()>,
    ) -> std::io::Result<()> {
        let bytes = serde_json::to_vec_pretty(items).map_err(std::io::Error::other)?;
        let name = self.path.file_name().and_then(|name| name.to_str()).unwrap_or("turns.json");
        let tmp = self.path.with_file_name(format!(
            "{name}.{}-{}.tmp", std::process::id(), &uuid::Uuid::new_v4().simple().to_string()[..8],
        ));
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        let saved = (|| {
            file.write_all(&bytes)?;
            file.sync_all()?;
            drop(file);
            // A failed rename must not rewrite the prior turn in place during a handoff. The one
            // exception is a virtualised folder, where no rename can ever succeed.
            match rename(&tmp, &self.path) {
                Err(error) if error.kind() == std::io::ErrorKind::CrossesDevices => {
                    overwrite_existing(&self.path, &bytes)?;
                    let _ = std::fs::remove_file(&tmp);
                    Ok(())
                }
                renamed => renamed,
            }
        })();
        if saved.is_err() {
            let _ = std::fs::remove_file(tmp);
        }
        saved
    }

    fn update<R: Default>(&self, f: impl FnOnce(&mut HashMap<String, Pending>) -> (R, bool)) -> R {
        self.try_update(f).unwrap_or_default()
    }

    fn try_update<R>(
        &self,
        f: impl FnOnce(&mut HashMap<String, Pending>) -> (R, bool),
    ) -> std::io::Result<R> {
        self.with_write_lock(|state| Ok(f(&mut state.turns)))
    }

    /// Read, validate and atomically replace the same state under both journal locks.
    fn with_write_lock<R>(
        &self, update: impl FnOnce(&mut JournalState) -> std::io::Result<(R, bool)>,
    ) -> std::io::Result<R> {
        let _busy = self.busy.lock().unwrap();
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.path.with_extension("json.lock"))?;
        lock.lock()?;
        let mut items = self.read_checked()?;
        let (result, changed) = update(&mut items)?;
        if changed {
            self.save(&items)?;
        }
        Ok(result)
    }

    #[cfg(test)]
    pub fn begin(&self, p: Pending) {
        self.begin_scoped(p, None, None).unwrap();
    }

    /// Installs the next turn and its admissions. Worker handoffs can replace only their own
    /// latest turn, even when Stop already removed its Pending entry.
    pub(crate) fn begin_scoped(
        &self,
        mut p: Pending,
        previous_turn: Option<&str>,
        handoff: Option<TurnHandoff<'_>>,
    ) -> std::io::Result<()> {
        let saved = self.with_write_lock(|state| {
            let previous = state.turns.get(&p.conversation);
            if let Some(handoff) = handoff {
                let latest = state.turn_ledger.latest_turns.get(&p.conversation).map(String::as_str);
                let active = previous.map(|pending| pending.turn.as_str());
                let owns_pending = active == Some(handoff.turn) || (handoff.stopped && active.is_none());
                if latest != Some(handoff.turn) || !owns_pending {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::WouldBlock,
                        "the preceding council turn no longer owns the handoff",
                    ));
                }
            }
            if let Some(previous) = previous.filter(|old| old.turn != p.turn) {
                if previous_turn == Some(previous.turn.as_str()) {
                    p.inherit_recovery_scope(previous);
                } else if previous.stopped || previous.dispatch_start.is_some() {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::WouldBlock,
                        "the saved predecessor must be recovered before replacing its dispatches",
                    ));
                }
            }
            p.remember_dispatches();
            state.remember_peer_receipts(&p.conversation, &p.dispatches);
            state.turn_ledger.latest_turns.insert(p.conversation.clone(), p.turn.clone());
            state.turns.insert(p.conversation.clone(), p);
            #[cfg(test)]
            if previous_turn.is_some() || handoff.is_some() {
                if let Some(hook) = self.before_handoff_save.lock().unwrap().take() {
                    hook();
                }
            }
            Ok(((), true))
        });
        #[cfg(test)]
        if (previous_turn.is_some() || handoff.is_some()) && saved.is_err() {
            self.failed_handoff_save_for_test();
        }
        saved
    }

    pub(crate) fn peer_receipt_dispatched(&self, conversation: &str, receipt: &str) -> bool {
        let state = self.read();
        state.turn_ledger.admissions.get(conversation).is_some_and(|events| events.contains(receipt))
            || state.turns.get(conversation).is_some_and(|pending| {
                pending.recorded_dispatches.values().any(|events| events.contains(receipt))
                    || pending.dispatches.values().any(|queue| queue.iter().any(|dispatch| dispatch.id == receipt))
            })
    }

    #[cfg(test)]
    pub(crate) fn has_pending(&self, conversation: &str) -> bool {
        self.read().turns.contains_key(conversation)
    }

    #[cfg(test)]
    pub(crate) fn pending(&self, conversation: &str) -> Option<Pending> {
        self.pending_checked(conversation).ok().flatten()
    }

    /// Read under the conversation turn lock before a replacement reads its predecessor's
    /// recovery scope. The saved entry can outlive its worker if a handoff write fails.
    pub(crate) fn pending_checked(&self, conversation: &str) -> std::io::Result<Option<Pending>> {
        let result = self.read_checked().map(|mut state| state.turns.remove(conversation));
        #[cfg(test)]
        if let Some(hook) = self.after_pending_read.lock().unwrap().as_mut() {
            hook(result.is_ok());
        }
        result
    }

    /// Conversations with a turn recorded as in progress.
    pub fn pending_conversations(&self) -> Vec<String> {
        self.read().turns.into_keys().collect()
    }

    /// An AI answered in this turn, so it isn't stuck: restarts from here count from zero again.
    /// (The attempt limit is for turns that crash the app, not for ones resumed after updates.)
    pub fn progressed(&self, conversation: &str, turn: &str) {
        self.update(|items| match items.get_mut(conversation).filter(|p| p.turn == turn && p.attempts > 0) {
            Some(p) => {
                p.attempts = 0;
                ((), true)
            }
            None => ((), false),
        })
    }

    /// The human sent another message into the running turn, addressing `targets`: they are part of
    /// the turn if it has to resume.
    pub fn join(&self, conversation: &str, turn: &str, targets: &[String]) {
        self.update(|items| match items.get_mut(conversation).filter(|p| p.turn == turn) {
            Some(p) => {
                for t in targets {
                    if !p.targets.contains(t) {
                        p.targets.push(t.clone());
                    }
                }
                ((), true)
            }
            None => ((), false),
        })
    }

    /// Saves a grant before its worker can start, so a restart keeps both the answer and loop
    /// budgets. An old turn cannot change a newer turn's allowance.
    pub fn extra_answers(&self, conversation: &str, turn: &str, extra: &HashMap<String, u32>, pulled_in: usize) {
        self.update(|items| match items.get_mut(conversation).filter(|p| p.turn == turn) {
            Some(p) if p.extra != *extra || p.pulled_in != pulled_in => {
                p.extra = extra.clone();
                p.pulled_in = pulled_in;
                ((), true)
            }
            _ => ((), false),
        })
    }

    /// Saves the pending request before its worker proceeds. A superseded turn cannot rewrite
    /// the provenance of a later turn in the same conversation.
    pub(crate) fn dispatches(
        &self,
        conversation: &str,
        turn: &str,
        dispatches: &Dispatches,
    ) -> std::io::Result<()> {
        self.save_dispatches(conversation, turn, dispatches, false)
    }

    pub(crate) fn admit_peer_dispatches(
        &self,
        conversation: &str,
        turn: &str,
        dispatches: &Dispatches,
    ) -> std::io::Result<()> {
        self.save_dispatches(conversation, turn, dispatches, true)
    }

    /// Keep a stopped turn's entry with its late-scan cursor, so a crash or a failed successor
    /// save can't lose requests that arrived after Stop. Returns whether the entry was saved.
    pub(crate) fn mark_stopped(
        &self,
        conversation: &str,
        turn: &str,
        cursor: u64,
    ) -> std::io::Result<bool> {
        self.try_update(|items| {
            match items
                .get_mut(conversation)
                .filter(|pending| pending.turn == turn)
            {
                Some(pending) => {
                    pending.stopped = true;
                    pending.after = Some(pending.after.map_or(cursor, |after| after.max(cursor)));
                    (true, true)
                }
                None => (false, false),
            }
        })
    }

    /// Like `finish`, but keeps a stopped entry: its late-scan cursor outlives the worker.
    pub(crate) fn finish_unstopped(&self, conversation: &str, turn: &str) {
        self.update(|items| {
            if items
                .get(conversation)
                .is_some_and(|pending| pending.turn == turn && !pending.stopped)
            {
                items.remove(conversation);
                ((), true)
            } else {
                ((), false)
            }
        })
    }

    fn save_dispatches(
        &self,
        conversation: &str,
        turn: &str,
        dispatches: &Dispatches,
        reset_budget: bool,
    ) -> std::io::Result<()> {
        self.with_write_lock(|state| match state.turns.get_mut(conversation).filter(|p| p.turn == turn) {
            Some(p) if p.dispatches != *dispatches => {
                p.dispatches.clone_from(dispatches);
                p.remember_dispatches();
                if reset_budget {
                    p.extra.clear();
                    p.pulled_in = 0;
                }
                let mut new_targets: Vec<_> = dispatches.keys().filter(|id| !p.targets.contains(id)).cloned().collect();
                new_targets.sort();
                p.targets.extend(new_targets);
                state.remember_peer_receipts(conversation, dispatches);
                Ok(((), true))
            }
            Some(_) => Ok(((), false)),
            None => Err(std::io::Error::new(std::io::ErrorKind::WouldBlock, "the active council turn was replaced")),
        })
    }

    /// Forgets the turn `turn` in `conversation`, if it is still the one recorded there.
    pub fn finish(&self, conversation: &str, turn: &str) {
        let _ = self.finish_checked(conversation, turn);
    }

    pub(crate) fn finish_checked(&self, conversation: &str, turn: &str) -> std::io::Result<()> {
        self.try_update(|items| {
            if items.get(conversation).is_some_and(|p| p.turn == turn) {
                items.remove(conversation);
                ((), true)
            } else {
                ((), false)
            }
        })
    }

    /// Turns that were interrupted by a quit or crash, each with its attempt count raised.
    /// Those that already failed MAX_ATTEMPTS times are returned separately and dropped.
    #[cfg(test)]
    pub fn interrupted(&self) -> (Vec<Pending>, Vec<Pending>) {
        self.interrupted_where(|_| true)
    }

    /// Like `interrupted`, for only the entries `take` accepts; the others are left as they are
    /// (such as a turn the other process is running right now).
    pub fn interrupted_where(&self, take: impl Fn(&Pending) -> bool) -> (Vec<Pending>, Vec<Pending>) {
        self.update(|items| {
            #[cfg(test)]
            {
                let hook = self.before_resume_filter.lock().unwrap().take();
                if let Some(hook) = hook { hook(); }
            }
            let (mut resume, mut give_up) = (Vec::new(), Vec::new());
            let mut changed = false;
            for p in items.values_mut().filter(|p| take(p)) {
                if p.stopped {
                    // This is a late-message scan, not another attempt to run the stopped turn.
                    // Its own capped retry loop keeps trying until storage accepts a successor.
                    resume.push(p.clone());
                } else if p.attempts >= MAX_ATTEMPTS {
                    give_up.push(p.clone());
                    changed = true;
                } else {
                    p.attempts += 1;
                    resume.push(p.clone());
                    changed = true;
                }
            }
            for p in &give_up {
                items.remove(&p.conversation);
            }
            ((resume, give_up), changed)
        })
    }

    /// Coordinates the real startup/send lock ordering without sleeps or a CLI.
    #[cfg(test)]
    pub(crate) fn before_resume_filter_for_test(&self, hook: impl FnOnce() + Send + 'static) {
        *self.before_resume_filter.lock().unwrap() = Some(Box::new(hook));
    }

    #[cfg(test)]
    pub(crate) fn before_handoff_save_for_test(&self, hook: impl FnOnce() + Send + 'static) {
        *self.before_handoff_save.lock().unwrap() = Some(Box::new(hook));
    }

    #[cfg(test)]
    pub(crate) fn on_failed_handoff_save_for_test(&self, hook: impl FnMut() + Send + 'static) {
        *self.on_failed_handoff_save.lock().unwrap() = Some(Box::new(hook));
    }

    #[cfg(test)]
    pub(crate) fn failed_handoff_save_for_test(&self) {
        if let Some(hook) = self.on_failed_handoff_save.lock().unwrap().as_mut() {
            hook();
        }
    }

    #[cfg(test)]
    pub(crate) fn after_pending_read_for_test(&self, hook: impl FnMut(bool) + Send + 'static) {
        *self.after_pending_read.lock().unwrap() = Some(Box::new(hook));
    }
}

impl JournalState {
    fn remember_peer_receipts(&mut self, conversation: &str, dispatches: &Dispatches) {
        let mut receipts = dispatches.values().flatten().filter(|dispatch| dispatch.is_peer_receipt()).peekable();
        if receipts.peek().is_some() {
            self.turn_ledger.admissions.entry(conversation.into()).or_default()
                .extend(receipts.map(|dispatch| dispatch.id.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> PathBuf {
        std::env::temp_dir().join(format!("consilium-turns-{}.json", uuid::Uuid::new_v4()))
    }

    #[test]
    fn restart_keeps_the_discussion_and_unfinished_runs_but_retires_a_finished_harness_guest() {
        let dir = std::env::temp_dir().join(format!("consilium-harness-resume-{}", uuid::Uuid::new_v4()));
        let store = crate::store::Store::new(dir.clone()).unwrap();
        let conversation = store.create("Harness recovery").unwrap().id;
        let ask = store.append(&conversation, "human", "message", vec!["gpt".into()], "Review the invoice").unwrap();
        let done = store.append_harness_run(&conversation, "claude", "Check the margins").unwrap();
        let waiting = store.append_harness_run(&conversation, "gemini", "Check the totals").unwrap();
        let path = dir.join("turns.json");
        let journal = Journal::load(path.clone());
        let mut pending = Pending::for_event(&conversation, vec!["gpt".into()], 2, &ask);
        journal.begin(pending.clone());
        pending.insert_dispatch("claude", &Dispatch::from(&done));
        pending.insert_dispatch("gemini", &Dispatch::from(&waiting));
        journal.dispatches(&conversation, &pending.turn, &pending.dispatches).unwrap();
        store.append_answer_with_trigger(&conversation, "claude", vec![], "Margins checked", None,
            vec![done.id.clone()], Some(done.id)).unwrap();
        let events = store.load(&conversation).unwrap();
        for saved in [false, true] {
            if saved {
                pending.dispatches.remove("claude");
                journal.dispatches(&conversation, &pending.turn, &pending.dispatches).unwrap();
            }
            let mut resumed = Journal::load(path.clone()).pending(&conversation).unwrap();
            resumed.recover_dispatches(&events, None, |_, _, _| true);
            assert_eq!(resumed.targets, ["gpt", "gemini"]);
            assert!(!resumed.dispatches.contains_key("claude"));
            assert_eq!(resumed.dispatches["gemini"].front(), Some(&Dispatch::from(&waiting)));
            assert_eq!(resumed.dispatches["gpt"].front(), Some(&Dispatch::from(&ask)));
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn position_survives_a_restart_and_finished_turns_are_forgotten() {
        let path = temp();
        let j = Journal::load(path.clone());
        j.begin(Pending::new("c1", vec!["gpt".into(), "claude".into()], 3));
        let c2 = Pending::new("c2", vec!["gpt".into()], 1);
        j.begin(c2.clone());
        j.finish("c2", &c2.turn);

        let after_restart = Journal::load(path.clone());
        let (resume, give_up) = after_restart.interrupted();
        assert_eq!(resume.len(), 1);
        assert!(give_up.is_empty());
        assert_eq!((resume[0].conversation.as_str(), resume[0].rounds, resume[0].attempts), ("c1", 3, 1));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_failed_stopped_cursor_write_leaves_the_previous_entry_intact() {
        let path = temp();
        let backup = path.with_extension("before-stopped-cursor");
        let journal = Journal::load(path.clone());
        let mut pending = Pending::new("c", vec!["gpt".into()], 1);
        pending.after = Some(42);
        journal.begin(pending.clone());

        std::fs::rename(&path, &backup).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert!(journal.mark_stopped("c", &pending.turn, 99).is_err());
        std::fs::remove_dir(&path).unwrap();
        std::fs::rename(&backup, &path).unwrap();
        assert_eq!(journal.pending("c"), Some(pending.clone()));

        assert!(journal.mark_stopped("c", &pending.turn, 99).unwrap());
        let stopped = journal.pending("c").unwrap();
        assert!(stopped.stopped);
        assert_eq!(stopped.after, Some(99));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn only_a_virtualised_folder_lets_the_journal_be_rewritten_in_place() {
        let dir = std::env::temp_dir().join(format!("consilium-virtual-journal-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let journal = Journal::load(dir.join("turns.json"));
        let refuse = |kind: std::io::ErrorKind| move |_: &std::path::Path, _: &std::path::Path| Err(std::io::Error::from(kind));
        let state = |ids: &[&str]| JournalState {
            turns: ids.iter().map(|id| (id.to_string(), Pending::new(id, vec!["gpt".into()], 1))).collect(),
            ..Default::default()
        };
        let saved = || {
            let mut ids: Vec<_> = journal.read_checked().unwrap().turns.into_keys().collect();
            ids.sort();
            ids
        };

        // With no shared journal to write to, a private one must not be reported as saved.
        assert!(journal.save_with(&state(&["a"]), refuse(std::io::ErrorKind::CrossesDevices)).is_err());
        assert!(!journal.path.exists());

        journal.save(&state(&["a", "b"])).unwrap();
        assert!(journal.save_with(&state(&["c"]), refuse(std::io::ErrorKind::PermissionDenied)).is_err());
        assert_eq!(saved(), ["a", "b"], "any other refusal keeps the prior turns");

        journal.save_with(&state(&["c"]), refuse(std::io::ErrorKind::CrossesDevices)).unwrap();
        assert_eq!(saved(), ["c"], "a shorter journal leaves no old bytes behind");

        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        assert_eq!(left, ["turns.json"], "no temporary files are left");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn stopped_recovery_never_scans_before_the_cursor_for_an_older_explicit_dispatch() {
        let dir = std::env::temp_dir().join(format!("consilium-stopped-floor-{}", uuid::Uuid::new_v4()));
        let store = crate::store::Store::new(dir.clone()).unwrap();
        let conversation = store.create("Stopped recovery floor").unwrap().id;
        let targets = vec!["gpt".into()];
        let signal = |text: &str| {
            store.append_human_with_context(
                &conversation, targets.clone(), text, vec![], Some("Signal"), None,
                crate::store::DeliveryContext { trigger: None, signal_group: Some("A=".into()) },
            ).unwrap()
        };
        let explicit = signal("Explicit older dispatch");
        let canceled = signal("Canceled request");
        let at_stop = signal("Last request before Stop");
        let late = signal("Late request");
        let mut stopped = Pending::for_event(&conversation, targets.clone(), 1, &canceled);
        stopped.stopped = true;
        stopped.after = Some(at_stop.seq);
        let mut successor = Pending::for_event(&conversation, targets, 1, &explicit);
        let events = store.load(&conversation).unwrap();

        // An explicitly authorized older dispatch, such as a verified deferred receipt, stays
        // queued. It must not lower the stopped cursor and revive unrelated canceled requests.
        assert!(successor.recover_dispatches(&events, Some(&stopped), |_, _, _| true));
        assert_eq!(successor.dispatch_start, Some(at_stop.seq));
        assert!(!successor.recover_dispatches(&events, None, |_, _, _| true));
        let queued: Vec<_> = successor.dispatches["gpt"].iter().map(|dispatch| dispatch.id.as_str()).collect();
        assert_eq!(queued, vec![explicit.id.as_str(), late.id.as_str()]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_old_turn_ending_late_leaves_the_newer_turn_recorded() {
        let path = temp();
        let j = Journal::load(path.clone());
        let old = Pending::new("c", vec!["gpt".into()], 1);
        j.begin(old.clone());
        let new = Pending::new("c", vec!["claude".into()], 1);
        j.begin(new.clone());
        j.finish("c", &old.turn);
        assert_eq!(Journal::load(path.clone()).interrupted().0[0].turn, new.turn);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_scoped_predecessor_cannot_be_replaced_without_its_turn_id() {
        let path = temp();
        let journal = Journal::load(path.clone());
        let mut old = Pending::new("c", vec!["gpt".into()], 1);
        old.dispatch_start = Some(1);
        journal.begin(old.clone());
        let mut next = Pending::new("c", vec!["gpt".into()], 1);
        next.dispatch_start = Some(2);

        let failure = journal.begin_scoped(next.clone(), Some("stale-turn"), None).unwrap_err();
        assert_eq!(failure.kind(), std::io::ErrorKind::WouldBlock);
        assert_eq!(journal.pending("c"), Some(old.clone()));

        journal.begin_scoped(next.clone(), Some(&old.turn), None).unwrap();
        let saved = journal.pending("c").unwrap();
        assert_eq!(saved.turn, next.turn);
        assert_eq!(saved.dispatch_start, Some(1));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn failed_admission_leaves_late_ownership_and_the_previous_turn_intact() {
        let path = temp();
        let backup = path.with_extension("previous");
        let journal = Journal::load(path.clone());
        let previous = Pending::new("c", vec!["gpt".into()], 1);
        journal.begin(previous.clone());
        let next = Pending::new("c", vec!["gpt".into()], 1);
        journal.before_handoff_save_for_test({
            let path = path.clone();
            let backup = backup.clone();
            move || {
                std::fs::rename(&path, &backup).unwrap();
                std::fs::create_dir(&path).unwrap();
            }
        });
        let handoff = TurnHandoff { turn: &previous.turn, stopped: false };
        assert!(journal.begin_scoped(next.clone(), Some(&previous.turn), Some(handoff)).is_err());
        std::fs::remove_dir(&path).unwrap();
        std::fs::rename(&backup, &path).unwrap();

        assert_eq!(journal.pending("c"), Some(previous.clone()));
        journal.begin_scoped(next.clone(), Some(&previous.turn), Some(handoff)).unwrap();
        journal.finish("c", &next.turn);

        let late = Pending::new("c", vec!["gpt".into()], 1);
        let stale = TurnHandoff { turn: &previous.turn, stopped: true };
        let error = journal.begin_scoped(late.clone(), None, Some(stale)).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::WouldBlock);
        assert!(!journal.has_pending("c"));
        let no_pending = TurnHandoff { turn: &next.turn, stopped: false };
        let error = journal.begin_scoped(late.clone(), None, Some(no_pending)).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::WouldBlock);
        let current = TurnHandoff { turn: &next.turn, stopped: true };
        journal.begin_scoped(late.clone(), None, Some(current)).unwrap();
        assert_eq!(journal.pending("c"), Some(late));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_transient_read_failure_cannot_let_a_stopped_turn_replace_a_retired_successor() {
        let path = temp();
        let journal = Journal::load(path.clone());
        let original = Pending::new("c", vec!["gpt".into()], 1);
        journal.begin(original.clone());
        journal.finish("c", &original.turn);
        let replacement = Pending::new("c", vec!["gpt".into()], 1);
        journal.begin(replacement.clone());
        journal.finish("c", &replacement.turn);
        let retired_state = std::fs::read(&path).unwrap();

        // Even a writable file cannot be replaced if its current state could not be read.
        let unreadable = b"{partial";
        std::fs::write(&path, unreadable).unwrap();
        let next = Pending::new("c", vec!["gpt".into()], 1);
        let failure = journal.begin_scoped(next.clone(), None, None).unwrap_err();
        assert_eq!(failure.kind(), std::io::ErrorKind::InvalidData);
        assert_eq!(std::fs::read(&path).unwrap().as_slice(), unreadable);

        // The journal becomes readable again as the attempted handoff fails. Its latest owner
        // is still the retired replacement rather than the stale stopped predecessor.
        journal.on_failed_handoff_save_for_test({
            let path = path.clone();
            let retired_state = retired_state.clone();
            move || std::fs::write(&path, &retired_state).unwrap()
        });
        let handoff = TurnHandoff { turn: &original.turn, stopped: true };
        let failure = journal.begin_scoped(next.clone(), None, Some(handoff)).unwrap_err();
        assert_eq!(failure.kind(), std::io::ErrorKind::InvalidData);
        let failure = journal.begin_scoped(next, None, Some(handoff)).unwrap_err();
        assert_eq!(failure.kind(), std::io::ErrorKind::WouldBlock);
        assert_eq!(std::fs::read(&path).unwrap(), retired_state);
        assert!(!journal.has_pending("c"));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn entries_from_before_this_version_still_resume() {
        let path = temp();
        std::fs::write(&path, r#"{"c":{"conversation":"c","targets":["gpt"],"rounds":3,"round":2,"index":0,"attempts":0}}"#).unwrap();
        let (resume, _) = Journal::load(path.clone()).interrupted();
        assert_eq!(resume.len(), 1);
        assert_eq!(resume[0].targets, vec!["gpt".to_string()]);
        assert_eq!(resume[0].after, None);
        assert!(resume[0].extra.is_empty());
        assert_eq!(resume[0].pulled_in, 0);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_linked_turn_keeps_its_answer_boundary_after_restart() {
        let path = temp();
        let mut pending = Pending::new("c", vec!["gpt".into()], 1);
        pending.after = Some(42);
        Journal::load(path.clone()).begin(pending.clone());
        let extra = HashMap::from([("gpt".to_string(), 1), ("claude".to_string(), 0)]);
        Journal::load(path.clone()).extra_answers("c", &pending.turn, &extra, 2);
        Journal::load(path.clone()).extra_answers("c", "old-turn", &HashMap::new(), 0);
        let (resumed, _) = Journal::load(path.clone()).interrupted();
        assert_eq!(resumed[0].after, Some(42));
        assert_eq!(resumed[0].turn, pending.turn);
        assert_eq!(resumed[0].extra, extra, "both extra answers and new recipients survive");
        assert_eq!(resumed[0].pulled_in, 2, "restart cannot reset the loop cap");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn an_admitted_peer_receipt_survives_stop_and_the_legacy_reader_can_still_resume_real_turns() {
        let path = temp();
        let journal = Journal::load(path.clone());
        let mut pending = Pending::new("active", vec!["gpt".into()], 1);
        let receipt = Dispatch { id: "receipt".into(), seq: 21, peer_receipt: true, recovered: false, harness: false, widget_reply: false };
        pending.dispatches.insert("gpt".into(), VecDeque::from([receipt]));
        journal.begin(pending.clone());
        let legacy = serde_json::from_str::<HashMap<String, Pending>>(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(legacy["active"].turn, pending.turn);
        let reserved = &legacy[PEER_RECEIPT_LEDGER];
        assert!(uuid::Uuid::parse_str(&reserved.conversation).is_err());
        assert!(reserved.targets.is_empty());

        journal.finish("active", &pending.turn);
        let reopened = Journal::load(path.clone());
        assert!(!reopened.has_pending("active"));
        assert!(reopened.peer_receipt_dispatched("active", "receipt"));
        assert!(!reopened.peer_receipt_dispatched("active", "another-receipt"));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_turn_that_keeps_failing_is_given_up_after_two_tries() {
        let path = temp();
        Journal::load(path.clone()).begin(Pending::new("c", vec!["gpt".into()], 1));
        assert_eq!(Journal::load(path.clone()).interrupted().0.len(), 1);
        assert_eq!(Journal::load(path.clone()).interrupted().0.len(), 1);
        let (resume, give_up) = Journal::load(path.clone()).interrupted();
        assert!(resume.is_empty());
        assert_eq!(give_up.len(), 1);
        assert!(Journal::load(path.clone()).interrupted().1.is_empty(), "dropped after giving up");
        let _ = std::fs::remove_file(path);
    }

}
