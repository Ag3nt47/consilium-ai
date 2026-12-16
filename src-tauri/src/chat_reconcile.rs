//! Bounded, resumable owner-to-mirror repair. Transport ACKs alone do not prove chat agreement.
use super::*;
use crate::store::{SourceOrder, TitleVersion};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::time::{Duration, Instant};

const PAGE_EVENTS: usize = 32;
const PAGE_BYTES: usize = 512 * 1024;
const ATTACHMENT_VERSION: u32 = 1;
const RECEIPT_LIFETIME: Duration = Duration::from_secs(90);
/// Deletions carried in one probe or request (the newest ones when there are more).
const MAX_RETRACTED: usize = 256;
static NOTIFIER: OnceLock<Box<dyn Fn() + Send + std::marker::Sync>> = OnceLock::new();
static HISTORY_NOTIFIER: OnceLock<Box<dyn Fn(Vec<Event>) + Send + std::marker::Sync>> = OnceLock::new();

pub fn set_history_notifier(notify: Box<dyn Fn(Vec<Event>) + Send + std::marker::Sync>) {
    let _ = HISTORY_NOTIFIER.set(notify);
}

pub(super) fn publish_history(events: Vec<Event>) {
    if let Some(notify) = HISTORY_NOTIFIER.get() { notify(events); }
}

// Publish committed appends even when a later page check or network response fails.
// This guard is created before receiving locks, so those locks drop before notification.
pub(super) struct HistoryBatch<F: FnMut(Vec<Event>)> {
    events: Vec<Event>,
    notify: F,
}

impl<F: FnMut(Vec<Event>)> HistoryBatch<F> {
    pub(super) fn new(notify: F) -> Self { Self { events: vec![], notify } }
    pub(super) fn push(&mut self, event: Event) { self.events.push(event); }
}

impl<F: FnMut(Vec<Event>)> Drop for HistoryBatch<F> {
    fn drop(&mut self) {
        if !self.events.is_empty() { (self.notify)(std::mem::take(&mut self.events)); }
    }
}
static FOCUS_NOTIFIER: OnceLock<Box<dyn Fn(ReconnectFocus) + Send + std::marker::Sync>> = OnceLock::new();
static RECONNECT_NOTIFIER: OnceLock<Box<dyn Fn(ReconnectSyncStatus) + Send + std::marker::Sync>> = OnceLock::new();

pub fn set_sync_notifier(notify: Box<dyn Fn() + Send + std::marker::Sync>) {
    let _ = NOTIFIER.set(notify);
}

pub fn set_focus_notifier(notify: Box<dyn Fn(ReconnectFocus) + Send + std::marker::Sync>) {
    let _ = FOCUS_NOTIFIER.set(notify);
}

pub fn set_reconnect_notifier(
    notify: Box<dyn Fn(ReconnectSyncStatus) + Send + std::marker::Sync>,
) {
    let _ = RECONNECT_NOTIFIER.set(notify);
}

fn changed() {
    if let Some(notify) = NOTIFIER.get() { notify(); }
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct Cursor {
    through: u64,
    /// Detect a restored/truncated mirror rather than trusting its old checkpoint.
    local_seq: u64,
    #[serde(default)]
    high_water: u64,
    #[serde(default)]
    attachment_version: u32,
    #[serde(default)]
    has_attachments: bool,
    #[serde(default)]
    ordering_revision: Option<u64>,
    #[serde(default)]
    ordering_through: u64,
}

impl Cursor {
    fn checkpoint(&self, revision: Option<u64>) -> u64 {
        if revision.is_some() { self.ordering_through } else { self.through }
    }
}

#[derive(Clone)]
struct Progress {
    request: String,
    through: u64,
    ordering_revision: Option<u64>,
    /// A single probe can read past a deferred hint without advancing the durable checkpoint.
    deferred_order_through: Option<u64>,
    title: String,
    title_version: Option<TitleVersion>,
    session: u64,
    epoch: u64,
    verified: bool,
    at: Instant,
}

#[derive(Clone, Default)]
struct LocalScan {
    offset: u64,
    last_seq: u64,
}

#[derive(Default)]
pub(super) struct Reconciliation {
    progress: Mutex<HashMap<(String, String), Progress>>,
    epochs: Mutex<HashMap<String, u64>>,
    /// Page writes serialize without holding the mirrors/status mutex during disk reads.
    pub(super) receiving: Mutex<()>,
    /// Each peer starts a new transport session at the newest chat, independently of other peers.
    rotations: Mutex<HashMap<String, (u64, usize)>>,
    /// The newest verified owner chat learned from each peer in its current transport session.
    focus_heads: Mutex<HashMap<String, FocusHead>>,
    offsets: Mutex<HashMap<(String, u64), u64>>,
    /// A restart scans a mirror once; later probes read only newly appended complete lines.
    local_scans: Mutex<HashMap<String, LocalScan>>,
    /// One visible reconnect lifecycle per authenticated transport generation.
    reconnect_sessions: Mutex<HashMap<String, ReconnectSession>>,
    task_changes: Mutex<HashMap<String, TaskChanges>>,
    /// When each peer's last reconnect board was posted, so a flapping link that changed nothing
    /// doesn't repeat the same waiting-task list.
    board_posted: Mutex<HashMap<String, Instant>>,
}

impl Reconciliation {
    pub(super) fn changed(&self, conversation: &str) {
        self.invalidate(conversation);
        changed();
    }

    fn invalidate(&self, conversation: &str) {
        {
            let mut epochs = self.epochs.lock().unwrap();
            let epoch = epochs.entry(conversation.to_string()).or_default();
            *epoch = epoch.saturating_add(1);
        }
        {
            let mut progress = self.progress.lock().unwrap();
            for ((local, _), state) in progress.iter_mut() {
                if local == conversation { state.verified = false; }
            }
        }
    }

    fn epoch(&self, conversation: &str) -> u64 {
        self.epochs.lock().unwrap().get(conversation).copied().unwrap_or(0)
    }
}

#[derive(Clone, Serialize)]
pub struct ConversationSyncStatus {
    pub shared: bool,
    pub connected: bool,
    pub synced: bool,
}

/// The chat every window should open after a linked-computer reconnect has reconciled its newest
/// conversation. `updated` is the owning computer's journal time, not the time this copy arrived.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct ReconnectFocus {
    pub conversation: String,
    pub updated: u64,
}

/// Visible lifecycle for a linked computer returning after an outage or app restart.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct ReconnectSyncStatus {
    pub node: String,
    pub peer: String,
    /// `syncing`, `waiting`, `complete`, or `failed`.
    pub phase: String,
    pub detail: String,
}

struct ReconnectSession {
    generation: u64,
    peer: String,
    phase: String,
    started: Instant,
}

fn remove_disconnected_reconnects(
    sessions: &mut HashMap<String, ReconnectSession>,
    connected: &HashSet<String>,
) -> Vec<ReconnectSyncStatus> {
    let mut interrupted = Vec::new();
    sessions.retain(|node, session| {
        if connected.contains(node) {
            return true;
        }
        if session.phase == "syncing" {
            interrupted.push(ReconnectSyncStatus {
                node: node.clone(),
                peer: session.peer.clone(),
                phase: "waiting".into(),
                detail: "Sync paused because the linked computer disconnected.".into(),
            });
        }
        false
    });
    interrupted
}

/// A completed reconnect lifecycle is final for its authenticated transport generation. Routine
/// chat traffic after convergence must not turn the badge back into a timeout failure.
fn reconnect_terminal(
    status: &ReconnectSession,
    board_error: Option<&str>,
    synced: bool,
    elapsed: Duration,
) -> Option<(&'static str, String)> {
    if status.phase == "complete" {
        return None;
    }
    if let Some(error) = board_error {
        Some(("failed", format!("Task sync failed: {error}. Consilium will retry.")))
    } else if synced {
        Some(("complete", String::new()))
    } else if elapsed >= Duration::from_secs(180) {
        Some(("failed", "Sync is taking longer than expected. Consilium is still retrying.".into()))
    } else {
        None
    }
}

#[derive(Default)]
struct TaskChanges {
    generation: u64,
    added: usize,
    completed: usize,
    dropped: usize,
    added_titles: Vec<String>,
    completed_titles: Vec<String>,
    dropped_titles: Vec<String>,
}

/// Most task titles one reconnect-board line names before summarising the rest.
const BOARD_LINE_LIMIT: usize = 6;
/// A board with no task changes (only waiting tasks) is posted at most this often per peer.
const WAITING_BOARD_INTERVAL: Duration = Duration::from_secs(30 * 60);

fn merge_titles(into: &mut Vec<String>, more: Vec<String>) {
    for title in more {
        if !into.contains(&title) {
            into.push(title);
        }
    }
}

fn title_list(titles: &[String]) -> String {
    let mut out = titles.iter().take(BOARD_LINE_LIMIT).cloned().collect::<Vec<_>>().join("; ");
    if titles.len() > BOARD_LINE_LIMIT {
        out.push_str(&format!("; and {} more", titles.len() - BOARD_LINE_LIMIT));
    }
    out
}

fn owner_name(owner: &str) -> String {
    crate::tasks::owner_agent(owner)
        .and_then(crate::agents::by_id)
        .map(|agent| agent.name.to_string())
        .unwrap_or_else(|| owner.to_string())
}

/// Open tasks owned by an AI on `peer` (owner "<agent>-<peer slug>") and by an AI on this
/// computer (a bare agent id), so each side sees what the other still has to do.
fn waiting_tasks(board: &crate::tasks::Board, peer: &str) -> (Vec<String>, Vec<String>) {
    let suffix = format!("-{}", crate::prompt::slug(peer));
    let mut there = Vec::new();
    let mut here = Vec::new();
    for task in &board.tasks {
        if task.status == crate::tasks::Status::Done {
            continue;
        }
        let Some(owner) = task.owner.as_deref() else { continue };
        let label = |name: String| format!("#{} {} ({})", task.id, task.title, name);
        if crate::agents::by_id(owner).is_some() {
            here.push(label(owner_name(owner)));
        } else if let Some(agent) = owner.strip_suffix(&suffix) {
            // The peer's own AIs may not be registered here (a Windows-only local model such
            // as "qwen4"), so name them by their bare id instead of dropping the task.
            if agent.is_empty() || agent.eq_ignore_ascii_case("human") {
                continue;
            }
            let name = match crate::tasks::owner_agent(owner) {
                Some(_) => owner_name(owner),
                None => agent.to_string(),
            };
            there.push(label(name));
        }
    }
    (there, here)
}

/// The reconnect board: what changed on the shared task board while the computers were apart
/// and which open tasks each side still owns. None when there is nothing to report.
fn reconnect_board_text(peer: &str, changes: Option<&TaskChanges>, board: &crate::tasks::Board) -> Option<String> {
    let (there, here) = waiting_tasks(board, peer);
    let changed = changes.is_some_and(|c| c.added + c.completed + c.dropped > 0);
    if !changed && there.is_empty() && here.is_empty() {
        return None;
    }
    let mut lines = vec![format!(
        "Reconnect board: {peer} is back. Missed messages were merged in time order."
    )];
    if let Some(c) = changes.filter(|_| changed) {
        lines.push(format!(
            "While apart: {} task(s) added, {} completed, and {} dropped.",
            c.added, c.completed, c.dropped
        ));
        for (label, titles) in [
            ("Added", &c.added_titles),
            ("Completed", &c.completed_titles),
            ("Dropped", &c.dropped_titles),
        ] {
            if !titles.is_empty() {
                lines.push(format!("- {label}: {}", title_list(titles)));
            }
        }
    }
    if !there.is_empty() {
        lines.push(format!("Waiting on {peer}: {}", title_list(&there)));
    }
    if !here.is_empty() {
        lines.push(format!("Waiting on this computer: {}", title_list(&here)));
    }
    Some(lines.join("\n"))
}

pub(super) fn record_task_changes(
    sync: &Sync,
    node: &str,
    generation: u64,
    delta: crate::tasks::BoardDelta,
) {
    let mut changes = sync.reconciliation.task_changes.lock().unwrap();
    let entry = changes.entry(node.to_string()).or_default();
    if entry.generation != generation {
        *entry = TaskChanges {
            generation,
            ..TaskChanges::default()
        };
    }
    entry.added = entry.added.saturating_add(delta.added);
    entry.completed = entry.completed.saturating_add(delta.completed);
    entry.dropped = entry.dropped.saturating_add(delta.dropped);
    merge_titles(&mut entry.added_titles, delta.added_titles);
    merge_titles(&mut entry.completed_titles, delta.completed_titles);
    merge_titles(&mut entry.dropped_titles, delta.dropped_titles);
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct FocusHead {
    session: u64,
    conversation: String,
    canonical: String,
    updated: u64,
    notified: bool,
}

/// UI polling reads small metadata plus in-memory receipts, never whole conversation logs.
pub fn conversation_sync_status() -> HashMap<String, ConversationSyncStatus> {
    let (Some(sync), Some(link)) = (SYNC.get(), crate::link_handle()) else { return HashMap::new() };
    let status = link.status();
    let peers: HashMap<_, _> = status.peers.into_iter().map(|peer| (peer.node_id.clone(), peer)).collect();
    let mut shared: HashMap<String, HashSet<String>> = {
        let mirrors = sync.mirrors.lock().unwrap();
        let mut shared = mirrors.shared_with.clone();
        for (key, local) in &mirrors.map {
            if let Some((owner, _)) = key.split_once('/') {
                shared.entry(local.clone()).or_default().insert(owner.to_string());
            }
        }
        shared
    };
    // Unpairing a computer removes it from an owner's sharing obligations.
    let mirrors: HashSet<_> = sync.mirrors.lock().unwrap().map.values().cloned().collect();
    for (local, nodes) in &mut shared {
        if !mirrors.contains(local) { nodes.retain(|node| peers.contains_key(node)); }
    }
    let receipts = sync.reconciliation.progress.lock().unwrap().clone();
    let unsent = sync.mirrors.lock().unwrap().chat_unsent.clone();
    let pending_events = sync.mirrors.lock().unwrap().chat_pending.clone();
    let uncertain_events = sync.mirrors.lock().unwrap().chat_uncertain.clone();
    let pending_replies = sync.sent.lock().unwrap().clone();
    shared.into_iter().map(|(local, nodes)| {
        let connected = status.enabled && !nodes.is_empty()
            && nodes.iter().all(|node| peers.get(node).is_some_and(|peer| peer.connected));
        let meta = sync.store.meta(&local).ok();
        let synced = connected && unsent.get(&local).is_none_or(HashSet::is_empty)
            && pending_events.get(&local).is_none_or(HashSet::is_empty)
            && uncertain_events.get(&local).is_none_or(HashSet::is_empty)
            && !pending_replies.iter().any(|(conversation, _)| conversation == &local)
            && nodes.iter().all(|node| {
            let Some(receipt) = receipts.get(&(local.clone(), node.clone())) else { return false };
            receipt.verified && receipt.at.elapsed() <= RECEIPT_LIFETIME
                && receipt.epoch == sync.reconciliation.epoch(&local)
                && link.session_generation(node) == Some(receipt.session)
                && peers.get(node).is_some_and(|peer| peer.queued == 0)
                && meta.as_ref().is_some_and(|meta| meta.title == receipt.title && meta.title_version == receipt.title_version)
        });
        (local, ConversationSyncStatus { shared: true, connected, synced })
    }).collect()
}

#[derive(Clone, Serialize, Deserialize)]
struct Item {
    seq: u64,
    id: String,
    /// Legacy journal time. An omitted time is distinct from an explicit zero.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ts: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_order: Option<SourceOrder>,
    sender: String,
    #[serde(default)]
    to: Vec<String>,
    text: String,
    #[serde(default)]
    via: Option<String>,
    /// Immutable original node/event identity, preserved through owner relays.
    #[serde(default)]
    source_event: Option<String>,
    #[serde(default)]
    attachments: Vec<SharedAttachment>,
    #[serde(default)]
    attachments_omitted: usize,
}

#[derive(Serialize, Deserialize)]
struct Frame {
    kind: String,
    conversation: String,
    request: String,
    title: String,
    #[serde(default)]
    title_version: Option<TitleVersion>,
    #[serde(default)]
    after: u64,
    #[serde(default)]
    through: u64,
    #[serde(default)]
    target: u64,
    #[serde(default)]
    complete: bool,
    #[serde(default)]
    events: Vec<Item>,
    #[serde(default)]
    attachment_version: u32,
    /// Present on peers that support durable source-order repair, including revision zero.
    #[serde(default, rename = "ordering_v1_revision", skip_serializing_if = "Option::is_none")]
    ordering_revision: Option<u64>,
    /// Owning computer's last journal activity time. Older builds omit it and do not auto-focus.
    #[serde(default)]
    updated: u64,
    /// Canonical ids (`ev:<node>/<id>`) of the human messages the sender has deleted. Carried by
    /// the owner's probe and the mirror's request, which hold no messages, so a deletion missed
    /// while a computer was offline or the link was off is applied on the next reconnect.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    retracted: Vec<String>,
}

impl Frame {
    fn new(kind: &str, meta: crate::store::ConversationMeta, request: String, target: u64) -> Self {
        let updated = meta.updated;
        Self { kind: kind.into(), conversation: meta.id, request, title: meta.title,
            title_version: meta.title_version, after: 0, through: 0, target, complete: false, events: vec![],
            attachment_version: ATTACHMENT_VERSION, ordering_revision: None, updated, retracted: vec![] }
    }

    fn value(&self) -> Result<Value, String> {
        let value = serde_json::to_value(self).map_err(|error| error.to_string())?;
        if serde_json::to_vec(&value).map_err(|error| error.to_string())?.len() > PAGE_BYTES + 16 * 1024 {
            return Err("chat reconciliation frame exceeds its byte limit".into());
        }
        Ok(value)
    }
}

/// `poll` sends each peer's newest owner chat first in a new transport session. Remember that head
/// when its probe arrives, rather than whichever (possibly shorter) chat happens to finish first.
fn expect_reconnect_focus(
    sync: &Sync,
    node: &str,
    session: u64,
    local: &str,
    remote: &str,
    updated: u64,
) {
    if updated == 0 || updated > crate::store::now_ms().saturating_add(24 * 60 * 60 * 1000) {
        return;
    }
    let mut heads = sync.reconciliation.focus_heads.lock().unwrap();
    if heads.get(node).is_some_and(|head| head.session == session) { return; }
    heads.insert(node.to_string(), FocusHead {
        session,
        conversation: local.to_string(),
        canonical: format!("{node}/{remote}"),
        updated,
        notified: false,
    });
}

/// Once the expected head is fully verified, compare all current peer heads with this computer's
/// owned chats. Every reconnected window then chooses the same canonical newest conversation, and
/// the session-scoped receipt prevents background reconciliation from repeatedly stealing focus.
fn reconnect_focus(
    sync: &Sync,
    node: &str,
    session: u64,
    local: &str,
    remote: &str,
    updated: u64,
) -> Option<ReconnectFocus> {
    let mut heads = sync.reconciliation.focus_heads.lock().unwrap();
    let canonical = format!("{node}/{remote}");
    let head = heads.get_mut(node)?;
    if head.session != session || head.conversation != local || head.canonical != canonical
        || head.updated != updated || head.notified
    { return None; }
    head.notified = true;

    let me = sync.me.lock().unwrap().clone();
    let mut winner = sync.store.list().into_iter()
        .filter(|meta| !sync.is_mirror(&meta.id))
        .map(|meta| (meta.updated, format!("{me}/{}", meta.id), meta.id))
        .max();
    for head in heads.values() {
        let candidate = (head.updated, head.canonical.clone(), head.conversation.clone());
        if winner.as_ref().is_none_or(|current| candidate > *current) {
            winner = Some(candidate);
        }
    }
    let (updated, _, conversation) = winner?;
    Some(ReconnectFocus { conversation, updated })
}

fn notify_reconnect_focus(
    sync: &Sync,
    node: &str,
    session: u64,
    local: &str,
    remote: &str,
    updated: u64,
) {
    let Some(focus) = reconnect_focus(sync, node, session, local, remote, updated) else { return };
    if let Some(notify) = FOCUS_NOTIFIER.get() { notify(focus); }
}

fn peer_conversations(sync: &Sync, node: &str) -> Vec<String> {
    let mut conversations: Vec<String> = sync
        .store
        .list()
        .into_iter()
        .filter(|meta| !sync.is_mirror(&meta.id))
        .map(|meta| meta.id)
        .collect();
    let mirrors = sync.mirrors.lock().unwrap();
    conversations.extend(
        mirrors
            .map
            .iter()
            .filter(|(origin, _)| {
                origin
                    .split_once('/')
                    .is_some_and(|(owner, _)| owner == node)
            })
            .map(|(_, local)| local.clone()),
    );
    conversations.sort();
    conversations.dedup();
    conversations
}

fn peer_chats_synced(sync: &Sync, link: &crate::link::Link, node: &str, session: u64) -> bool {
    if !link.peer_queue_idle(node) {
        return false;
    }
    let conversations = peer_conversations(sync, node);
    let epochs: HashMap<_, _> = conversations
        .iter()
        .map(|local| (local.clone(), sync.reconciliation.epoch(local)))
        .collect();
    let (unsent, pending, uncertain) = {
        let mirrors = sync.mirrors.lock().unwrap();
        (
            mirrors.chat_unsent.clone(),
            mirrors.chat_pending.clone(),
            mirrors.chat_uncertain.clone(),
        )
    };
    let pending_replies = sync.sent.lock().unwrap().clone();
    let progress = sync.reconciliation.progress.lock().unwrap();
    conversations.iter().all(|local| {
        unsent
            .get(local)
            .is_none_or(HashSet::is_empty)
            && pending
                .get(local)
                .is_none_or(HashSet::is_empty)
            && uncertain
                .get(local)
                .is_none_or(HashSet::is_empty)
            && !pending_replies
                .iter()
                .any(|(conversation, _)| conversation == local)
            && progress.get(&(local.clone(), node.to_string())).is_some_and(|receipt| {
                receipt.verified
                    && receipt.session == session
                    && epochs.get(local) == Some(&receipt.epoch)
            })
    })
}

/// Publishes exactly one reconnect notice, a persistent syncing state, and one terminal state for
/// each authenticated transport generation. Completion requires both every known chat and the
/// current universal task-board fingerprint to have drained through the peer's durable queue.
/// The task-change note for a completed reconnect and the chat it belongs in: directly under the
/// peer's newest reconciled chat from this session (the older copy has just received its missed
/// messages there), else the peer chat updated most recently. None when no task changed.
fn reconnect_task_note(sync: &Sync, node: &str, generation: u64, peer: &str) -> Option<(String, String)> {
    let changes = sync
        .reconciliation
        .task_changes
        .lock()
        .unwrap()
        .remove(node)
        .filter(|changes| changes.generation == generation);
    let changed = changes.as_ref().is_some_and(|c| c.added + c.completed + c.dropped > 0);
    if !changed
        && sync.reconciliation.board_posted.lock().unwrap()
            .get(node)
            .is_some_and(|at| at.elapsed() < WAITING_BOARD_INTERVAL)
    {
        return None;
    }
    let board = crate::tasks::load(sync.store.dir(), "");
    let text = reconnect_board_text(peer, changes.as_ref(), &board)?;
    let conversation = {
        sync.reconciliation
            .focus_heads
            .lock()
            .unwrap()
            .get(node)
            .filter(|head| head.session == generation)
            .map(|head| head.conversation.clone())
    }
    .or_else(|| {
        peer_conversations(sync, node)
            .into_iter()
            .filter_map(|conversation| {
                sync.store.meta(&conversation).ok().map(|meta| (meta.updated, conversation))
            })
            .max()
            .map(|(_, conversation)| conversation)
    })?;
    sync.reconciliation.board_posted.lock().unwrap().insert(node.to_string(), Instant::now());
    Some((conversation, text))
}

pub(super) fn poll_reconnect_status(sync: &Sync, link: &crate::link::Link) {
    let peers: Vec<_> = if link.enabled() && link.has_peers() {
        link.status()
            .peers
            .into_iter()
            .filter(|peer| peer.connected)
            .filter_map(|peer| {
                link.session_generation(&peer.node_id)
                    .map(|generation| (peer.node_id, peer.name, generation))
            })
            .collect()
    } else {
        Vec::new()
    };
    let connected: HashSet<_> = peers.iter().map(|(node, _, _)| node.clone()).collect();
    let mut notes = Vec::new();
    let mut sessions = sync.reconciliation.reconnect_sessions.lock().unwrap();
    let mut notices = remove_disconnected_reconnects(&mut sessions, &connected);
    for (node, peer, generation) in peers {
        let fresh = sessions
            .get(&node)
            .is_none_or(|status| status.generation != generation);
        if fresh {
            sessions.insert(
                node.clone(),
                ReconnectSession {
                    generation,
                    peer: peer.clone(),
                    phase: "syncing".into(),
                    started: Instant::now(),
                },
            );
            notices.push(ReconnectSyncStatus {
                node: node.clone(),
                peer: peer.clone(),
                phase: "syncing".into(),
                detail: "Device reconnected. Syncing chats and tasks…".into(),
            });
        }
        let Some(status) = sessions.get_mut(&node) else {
            continue;
        };
        let board_error = sync.board_error.lock().unwrap().clone()
            .or_else(|| sync.board_receive_errors.lock().unwrap().get(&node).cloned())
            .or_else(|| sync.board_peer_errors.lock().unwrap().get(&node).cloned());
        let synced = sync.board_synced_with(link, &node).unwrap_or(false)
            && peer_chats_synced(sync, link, &node, generation);
        let terminal = reconnect_terminal(status, board_error.as_deref(), synced, status.started.elapsed())
            .map(|(phase, detail)| {
                if phase != "complete" { return (phase, detail); }
                let chats = peer_conversations(sync, &node).len();
                let tasks = crate::tasks::load(sync.store.dir(), "").tasks.len();
                ("complete", format!("Sync complete: {chats} chats and {tasks} tasks are current."))
            });
        if let Some((phase, detail)) = terminal {
            if status.phase != phase {
                status.phase = phase.into();
                if phase == "complete" {
                    if let Some(note) = reconnect_task_note(sync, &node, generation, &status.peer) {
                        notes.push(note);
                    }
                }
                notices.push(ReconnectSyncStatus {
                    node: node.clone(),
                    peer: status.peer.clone(),
                    phase: phase.into(),
                    detail,
                });
            }
        }
    }
    drop(sessions);
    if let Some(note) = sync.sync_note.get() {
        for (conversation, text) in notes {
            note(&conversation, &text);
        }
    }
    if let Some(notify) = RECONNECT_NOTIFIER.get() {
        for notice in notices {
            notify(notice);
        }
    }
}

pub(super) fn is_packet(value: &Value) -> bool {
    value.get("kind").and_then(Value::as_str)
        .is_some_and(|kind| matches!(kind, "chat_sync_probe" | "chat_sync_request" | "chat_sync_page" | "chat_sync_ack"))
}

fn progress(sync: &Sync, local: &str, peer: &str, frame: &Frame, session: u64, verified: bool, epoch: u64) {
    sync.reconciliation.progress.lock().unwrap().insert((local.into(), peer.into()), Progress {
        request: frame.request.clone(), through: frame.target, ordering_revision: frame.ordering_revision, title: frame.title.clone(),
        deferred_order_through: None, title_version: frame.title_version.clone(), session, epoch, verified, at: Instant::now(),
    });
}

/// Periodic inventory is small, rotates through every conversation and repairs existing shares.
/// Legacy peers ignore these unknown Chat kinds and never earn a green synchronization receipt.
pub(super) fn poll(sync: &Sync, link: &crate::link::Link) {
    let sessions: Vec<_> = link.status().peers.into_iter()
        .filter(|peer| peer.connected)
        .filter_map(|peer| link.session_generation(&peer.node_id).map(|session| (peer.node_id, session, peer.queued)))
        .collect();
    if sessions.is_empty() {
        sync.reconciliation.rotations.lock().unwrap().clear();
        sync.reconciliation.focus_heads.lock().unwrap().clear();
        return;
    }
    retry_failed(sync, link);
    // Keep an in-flight file page's nonce while its chunks drain, including on a slow link.
    // Snapshot once for the whole inventory: checking after each head would admit only one chat.
    let connected: Vec<_> = sessions.iter().filter(|(_, _, queued)| *queued == 0)
        .map(|(node, session, _)| (node.clone(), *session)).collect();
    if connected.is_empty() { return; }
    let conversations: Vec<_> = sync.store.list().into_iter().filter(|meta| !sync.is_mirror(&meta.id)).collect();
    if conversations.is_empty() { return; }
    let connected_nodes: HashSet<_> = sessions.iter().map(|(node, _, _)| node.as_str()).collect();
    sync.reconciliation.rotations.lock().unwrap().retain(|node, _| connected_nodes.contains(node.as_str()));
    sync.reconciliation.focus_heads.lock().unwrap().retain(|node, head| {
        sessions.iter().any(|(connected, session, _)| connected == node && *session == head.session)
    });
    for (node, session) in connected {
        let start = {
            let mut rotations = sync.reconciliation.rotations.lock().unwrap();
            let entry = rotations.entry(node.clone()).or_insert((session, 0));
            if entry.0 != session { *entry = (session, 0); }
            let start = entry.1 % conversations.len();
            entry.1 = (start + CATCH_UP) % conversations.len();
            start
        };
        // Only owners initiate checkpoints. Competing mirror polls would replace each other's
        // nonces indefinitely; offline mirror title edits return in the owner's request/ACK loop.
        for meta in conversations.iter().cycle().skip(start).take(CATCH_UP.min(conversations.len())) {
            let target = sync.store.last_seq(&meta.id);
            let mut frame = Frame::new("chat_sync_probe", meta.clone(), uuid::Uuid::new_v4().to_string(), target);
            frame.ordering_revision = sync.store.ordering(&meta.id).ok().map(|orders| orders.len() as u64);
            frame.retracted = sync.retracted_sources(&meta.id, &node, MAX_RETRACTED);
            let Ok(payload) = frame.value() else { continue };
            progress(sync, &meta.id, &node, &frame, session, false, sync.reconciliation.epoch(&meta.id));
            if link.send_connected_to(&node, PacketKind::Chat, payload).is_ok() {
                let mut mirrors = sync.mirrors.lock().unwrap();
                mirrors.shared_with.entry(meta.id.clone()).or_default().insert(node.clone());
                let _ = sync.save(&mirrors);
            }
        }
    }
    changed();
}

/// Re-admit only messages that failed before reaching the durable outbox. Stable source IDs
/// make a retry safe if the admission succeeded but saving its local receipt was interrupted.
fn retry_failed(sync: &Sync, link: &crate::link::Link) {
    let pending = {
        let mirrors = sync.mirrors.lock().unwrap();
        let mut pending = mirrors.chat_unsent.clone();
        for (local, ids) in &mirrors.chat_pending {
            pending.entry(local.clone()).or_default().extend(ids.iter().cloned());
        }
        pending
    };
    for (local, ids) in pending {
        let Some((node, conversation)) = sync.origin(&local) else { continue };
        if link.session_generation(&node).is_none() { continue; }
        let Ok(events) = sync.store.load(&local) else { continue };
        for event in events.into_iter().filter(|event| ids.contains(&event.id)).take(PAGE_EVENTS) {
            let (prepared, omitted) = sync.prepared_attachments(&event);
            let chunks = sync.attachment_packets(&event, &prepared);
            let payload = serde_json::to_value(Shared {
                conversation: conversation.clone(), title: String::new(), id: event.id.clone(),
                sender: event.sender.clone(), kind: "message".into(), to: event.to.clone(), text: event.text.clone(),
                via: None, owner: Some(node.clone()), history: vec![],
                attachments: prepared.into_iter().map(|attachment| attachment.file).collect(),
                attachments_omitted: omitted, attachment_chunk: None, board_sync: None,
            });
            let Ok(payload) = payload else { continue };
            if !chunks.into_iter().all(|chunk| link.send_connected_to(&node, PacketKind::Chat, chunk).is_ok())
                || link.send_connected_to(&node, PacketKind::Chat, payload).is_err() { continue; }
            {
                let mut mirrors = sync.mirrors.lock().unwrap();
                if let Some(ids) = mirrors.chat_unsent.get_mut(&local) { ids.remove(&event.id); }
                let _ = sync.save(&mirrors);
            }
            sync.reconciliation.changed(&local);
        }
    }
}

fn owner_page(sync: &Sync, mut request: Frame) -> Result<(Frame, Vec<Value>), String> {
    let meta = sync.store.meta(&request.conversation)?;
    let last = sync.store.last_seq(&request.conversation);
    let target = if request.target == 0 { last } else { request.target.min(last) };
    if request.after > target { request.after = 0; }
    let mut page = Frame::new("chat_sync_page", meta, request.request, target);
    page.after = request.after;
    page.ordering_revision = request.ordering_revision;
    page.through = target;
    page.complete = true;
    if target == 0 { return Ok((page, vec![])); }
    let repairs = sync.store.attachment_repairs(&request.conversation)?;
    let ordering = if page.ordering_revision.is_some() {
        sync.store.ordering(&request.conversation)?
    } else {
        HashMap::new()
    };
    let me = sync.me.lock().unwrap().clone();
    // A message the human deleted is not handed to a linked computer's history either.
    let retracted = sync.store.retracted(&request.conversation);
    let mut chunks = Vec::new();
    let mut bytes = 0;
    let file = std::fs::File::open(sync.store.dir().join(format!("{}.jsonl", request.conversation)))
        .map_err(|error| error.to_string())?;
    let length = file.metadata().map_err(|error| error.to_string())?.len();
    let offset = sync.reconciliation.offsets.lock().unwrap()
        .get(&(request.conversation.clone(), request.after)).copied().filter(|offset| *offset <= length).unwrap_or(0);
    let mut reader = BufReader::new(file);
    reader.seek(SeekFrom::Start(offset)).map_err(|error| error.to_string())?;
    let mut position = offset;
    let mut line = String::new();
    loop {
        line.clear();
        let read = reader.read_line(&mut line).map_err(|error| error.to_string())?;
        if read == 0 || !line.ends_with('\n') { break; }
        let Ok(mut event) = serde_json::from_str::<Event>(&line) else { position += read as u64; continue };
        if event.seq > target { break; }
        if event.kind != "message" || event.seq <= request.after || retracted.contains(&event.id) { position += read as u64; continue; }
        if let Some(attachments) = repairs.get(&event.id) { event.attachments = attachments.clone(); }
        let attached = !event.attachments.is_empty();
        // One attached message bounds queued file bytes to the existing 16 MiB/message budget.
        if attached && !page.events.is_empty() {
            page.complete = false;
            page.through = page.events.last().map_or(request.after, |item| item.seq);
            break;
        }
        if event.attachments.iter().any(|file| std::fs::metadata(&file.path)
            .is_ok_and(|metadata| metadata.len() > MAX_SYNC_ATTACHMENT_BYTES as u64)) {
            return Err("historical chat attachment exceeds the transfer limit".into());
        }
        let (prepared, omitted) = sync.prepared_attachments(&event);
        if omitted > 0 { return Err("historical chat attachments are missing or exceed the transfer limit".into()); }
        let manifests = prepared.iter().map(|attachment| attachment.file.clone()).collect();
        let attachment_chunks = sync.attachment_packets(&event, &prepared);
        let source = event.source_event.clone().unwrap_or_else(|| format!("ev:{me}/{}", event.id));
        if let Some(order) = ordering.get(&event.id) { event.source_order = Some(order.clone()); }
        let source_order = if page.ordering_revision.is_some() {
            sync.store.outgoing_order(&event, &me)?
        } else {
            None
        };
        let item = Item { seq: event.seq, id: event.id, ts: Some(event.ts), source_order, sender: event.sender, to: event.to,
            text: event.text, via: event.via, source_event: Some(source),
            attachments: manifests, attachments_omitted: omitted };
        let item_bytes = serde_json::to_vec(&item).map_err(|error| error.to_string())?.len();
        if !page.events.is_empty() && (page.events.len() >= PAGE_EVENTS || bytes + item_bytes > PAGE_BYTES) {
            page.complete = false;
            page.through = page.events.last().map_or(request.after, |item| item.seq);
            break;
        }
        bytes += item_bytes;
        page.events.push(item);
        chunks.extend(attachment_chunks);
        position += read as u64;
        if attached {
            page.through = page.events.last().map_or(request.after, |item| item.seq);
            page.complete = page.through == target;
            break;
        }
    }
    {
        let mut offsets = sync.reconciliation.offsets.lock().unwrap();
        if offsets.len() >= 128 { offsets.clear(); }
        offsets.insert((request.conversation, page.through), position);
    }
    Ok((page, chunks))
}

fn validate_page_files(item: &Item) -> Result<(), String> {
    if item.attachments_omitted > 0 || item.attachments.len() > MAX_SYNC_ATTACHMENTS {
        return Err("chat reconciliation attachment manifest is incomplete".into());
    }
    let mut bytes = 0u64;
    let mut ids = HashSet::new();
    for file in &item.attachments {
        validate_attachment(file)?;
        bytes = bytes.saturating_add(file.size);
        if !ids.insert(&file.id) || bytes > MAX_SYNC_MESSAGE_ATTACHMENT_BYTES as u64 {
            return Err("chat reconciliation attachments exceed their byte limit".into());
        }
    }
    Ok(())
}

fn local_files_match(sync: &Sync, local: &str, event: &Event, files: &[SharedAttachment]) -> bool {
    event.attachments.len() == files.len() && event.attachments.iter().zip(files).all(|(saved, expected)| {
        saved.name == expected.name && saved.size == expected.size
            && crate::attach::belongs(&sync.store.files_dir(local), saved)
            && std::fs::metadata(&saved.path).is_ok_and(|metadata| metadata.is_file() && metadata.len() == expected.size)
            && std::fs::read(&saved.path).is_ok_and(|bytes| bytes.len() as u64 == expected.size && sha256_hex(&bytes) == expected.sha256)
    })
}

fn repair_page_files(sync: &Sync, node: &str, local: &str, event: &Event, item: &Item) -> Result<Option<Event>, String> {
    validate_page_files(item)?;
    if local_files_match(sync, local, event, &item.attachments) {
        sync.discard_attachments(node, &item.attachments);
        return Ok(None);
    }
    let repaired = sync.store.repair_attachments(local, &event.id, |current| {
        if local_files_match(sync, local, current, &item.attachments) { return Ok(None); }
        if item.attachments.is_empty() {
            return Err("the owner omitted files already present on this chat message".into());
        }
        take_page_files(sync, node, local, &item.attachments).map(Some)
    })?;
    sync.discard_attachments(node, &item.attachments);
    Ok(repaired)
}

fn take_page_files(sync: &Sync, node: &str, local: &str, files: &[SharedAttachment]) -> Result<Vec<crate::attach::Attachment>, String> {
    sync.take_attachments(node, local, files).inspect_err(|_| sync.discard_attachments(node, files))
}

fn repair_replayed_files(
    sync: &Sync, node: &str, local: &str, frame: &Frame,
    history: &mut HistoryBatch<impl FnMut(Vec<Event>)>,
) -> Result<Option<Event>, String> {
    if !frame.events.iter().any(|item| !item.attachments.is_empty() || item.attachments_omitted > 0) { return Ok(None); }
    let events = sync.store.load_including_retracted(local)?;
    let legacy = sync.mirrors.lock().unwrap().chat_legacy_matches.clone();
    let me = sync.me.lock().unwrap().clone();
    let mut last = None;
    for item in &frame.events {
        validate_page_files(item)?;
        let source = item.source_event.clone().unwrap_or_else(|| format!("ev:{node}/{}", item.id));
        let event = events.iter().find(|event| event.source_event.as_deref() == Some(source.as_str())
            || legacy.get(&event.id) == Some(&source)
            || source == format!("ev:{me}/{}", event.id))
            .ok_or("replayed attachment page has no matching local event")?;
        if fingerprint(&event.sender, &event.text) != fingerprint(&item.sender, &item.text) {
            return Err("chat source identity changed its message".into());
        }
        if let Some(repaired) = repair_page_files(sync, node, local, event, item)? {
            history.push(repaired.clone());
            last = Some(repaired);
        }
    }
    Ok(last)
}

fn local_mirror(sync: &Sync, node: &str, frame: &Frame) -> Result<Option<String>, String> {
    let key = format!("{node}/{}", frame.conversation);
    let existing = sync.mirrors.lock().unwrap().map.get(&key).cloned();
    if let Some(local) = existing {
        // Keep a deliberate mirror deletion as a tombstone; reconnect never resurrects it.
        return Ok(sync.store.meta(&local).is_ok().then_some(local));
    }
    if frame.kind != "chat_sync_probe" { return Ok(None); }
    let local = sync.store.create(&frame.title)?.id;
    {
        let mut mirrors = sync.mirrors.lock().unwrap();
        mirrors.map.insert(key.clone(), local.clone());
        if let Err(error) = sync.save(&mirrors) {
            mirrors.map.remove(&key);
            return Err(error);
        }
    }
    sync.remember_mirror(node, &frame.conversation, &local);
    Ok(Some(local))
}

pub(super) fn fingerprint(sender: &str, text: &str) -> String {
    let text = crate::redact::scrub(text);
    sha256_hex(&serde_json::to_vec(&(sender, text.trim())).unwrap_or_default())
}

/// Recover a crash between a local journal append and its pending/outbox receipt. The receiving
/// mutex serializes these scans; disk access and hashing never hold the global mirrors mutex.
/// Historical local messages without an admission baseline remain red instead of rerunning old
/// council turns. Returns the complete journal bytes consumed, for incremental-scan regression tests.
fn recover_local_pending(sync: &Sync, local: &str, key: &str) -> Result<u64, String> {
    let me = sync.me.lock().unwrap().clone();
    if me.is_empty() { return Err("local chat identity is not ready".into()); }
    let baseline = sync.mirrors.lock().unwrap().chat_cursors.get(key).map(|cursor| cursor.local_seq);
    let path = sync.store.dir().join(format!("{local}.jsonl"));
    let mut file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(error.to_string()),
    };
    let length = file.metadata().map_err(|error| error.to_string())?.len();
    let last_seq = sync.store.last_seq(local);
    let previous = sync.reconciliation.local_scans.lock().unwrap().get(local).cloned()
        .filter(|scan| scan.offset <= length && scan.last_seq <= last_seq);
    let mut scanned = previous.clone().unwrap_or_default();
    let start = scanned.offset;
    file.seek(SeekFrom::Start(start)).map_err(|error| error.to_string())?;
    let mut reader = BufReader::new(file.take(length - start));
    let mut line = String::new();
    let mut candidates = Vec::new();
    loop {
        line.clear();
        let bytes = reader.read_line(&mut line).map_err(|error| error.to_string())?;
        if bytes == 0 || !line.ends_with('\n') { break; }
        scanned.offset += bytes as u64;
        let Ok(event) = serde_json::from_str::<Event>(&line) else { continue };
        scanned.last_seq = scanned.last_seq.max(event.seq);
        if event.kind == "message" && event.via.is_none() && event.source_event.is_none()
            && known_sender(&event.sender)
        {
            candidates.push((event.id, event.seq, fingerprint(&event.sender, &event.text)));
        }
    }
    let mut changed = false;
    {
        let mut mirrors = sync.mirrors.lock().unwrap();
        for (id, seq, digest) in candidates {
            if let Some(expected) = mirrors.chat_fingerprints.get(&id) {
                if expected != &digest { return Err("local chat source changed its message".into()); }
            } else {
                mirrors.chat_fingerprints.insert(id.clone(), digest);
                changed = true;
            }
            if mirrors.chat_confirmed.contains(&id) || mirrors.filed.contains(&format!("ev:{me}/{id}")) {
                changed |= mirrors.chat_confirmed.insert(id.clone());
                if let Some(events) = mirrors.chat_pending.get_mut(local) { changed |= events.remove(&id); }
                if let Some(events) = mirrors.chat_unsent.get_mut(local) { changed |= events.remove(&id); }
                if let Some(events) = mirrors.chat_uncertain.get_mut(local) { changed |= events.remove(&id); }
                continue;
            }
            let known_pending = mirrors.chat_pending.get(local).is_some_and(|events| events.contains(&id))
                || mirrors.chat_unsent.get(local).is_some_and(|events| events.contains(&id));
            let safely_new = baseline.is_some_and(|after| seq > after)
                || previous.as_ref().is_some_and(|scan| seq > scan.last_seq);
            if known_pending || safely_new {
                changed |= mirrors.chat_pending.entry(local.to_string()).or_default().insert(id.clone());
                changed |= mirrors.chat_unsent.entry(local.to_string()).or_default().insert(id.clone());
                if let Some(events) = mirrors.chat_uncertain.get_mut(local) { changed |= events.remove(&id); }
            } else {
                changed |= mirrors.chat_uncertain.entry(local.to_string()).or_default().insert(id);
            }
        }
        if changed { sync.save(&mirrors)?; }
    }
    sync.reconciliation.local_scans.lock().unwrap().insert(local.to_string(), scanned.clone());
    if changed { sync.reconciliation.invalidate(local); }
    Ok(scanned.offset - start)
}

fn local_pending_clear(sync: &Sync, local: &str) -> bool {
    let mirrors = sync.mirrors.lock().unwrap();
    mirrors.chat_pending.get(local).is_none_or(HashSet::is_empty)
        && mirrors.chat_uncertain.get(local).is_none_or(HashSet::is_empty)
}

/// New controls bypass the live-message flood quota, but have strict page/byte bounds and no AI wake.
pub(super) fn receive(
    sync: &Sync, packet: &PeerPacket, computer: &str, session: u64,
    send: impl FnMut(Value) -> Result<(), String>,
) -> Result<Option<Event>, String> {
    receive_with_history(sync, packet, computer, session, crate::store::now_ms(), send, publish_history)
}

fn receive_with_history(
    sync: &Sync, packet: &PeerPacket, computer: &str, session: u64, now: u64,
    mut send: impl FnMut(Value) -> Result<(), String>,
    history: impl FnMut(Vec<Event>),
) -> Result<Option<Event>, String> {
    let mut history = HistoryBatch::new(history);
    if serde_json::to_vec(&packet.payload).map_err(|error| error.to_string())?.len() > PAGE_BYTES + 16 * 1024 {
        return Err("oversized chat reconciliation frame".into());
    }
    let frame: Frame = serde_json::from_value(packet.payload.clone()).map_err(|error| error.to_string())?;
    if frame.attachment_version != ATTACHMENT_VERSION {
        return Err("linked chat reconciliation does not verify attachment manifests".into());
    }
    if !crate::store::valid_id(&frame.conversation) || frame.request.len() > 128
        || frame.title.chars().count() > 200 || frame.events.len() > PAGE_EVENTS
        || frame.title_version.as_ref().is_some_and(|version| version.id.len() > 128)
        || frame.retracted.len() > MAX_RETRACTED
        || frame.retracted.iter().any(|source| !source.starts_with("ev:") || source.len() > 300)
    { return Err("invalid chat reconciliation frame".into()); }
    if frame.events.iter().any(|item| item.source_order.as_ref().is_some_and(|order| !order.well_formed())) {
        return Err("invalid chat reconciliation source order".into());
    }
    if frame.events.iter().filter(|item| !item.attachments.is_empty()).count() > 1 {
        return Err("a chat reconciliation page may contain only one attached message".into());
    }
    let node = &packet.node_id;
    let mut last = None;
    match frame.kind.as_str() {
        "chat_sync_request" => {
            if sync.is_mirror(&frame.conversation) || sync.store.meta(&frame.conversation).is_err() { return Ok(None); }
            let pending = sync.reconciliation.progress.lock().unwrap().get(&(frame.conversation.clone(), node.clone())).cloned();
            if pending.is_none_or(|pending| pending.request != frame.request || pending.session != session) { return Ok(None); }
            sync.store.merge_title(&frame.conversation, &frame.title, frame.title_version.clone(), false)?;
            sync.apply_retractions(&frame.conversation, &frame.retracted)?;
            let (page, chunks) = owner_page(sync, frame)?;
            let payload = page.value()?;
            progress(sync, &page.conversation, node, &page, session, false, sync.reconciliation.epoch(&page.conversation));
            for chunk in chunks { send(chunk)?; }
            send(payload)?;
        }
        "chat_sync_ack" => {
            if sync.is_mirror(&frame.conversation) { return Ok(None); }
            let meta = sync.store.meta(&frame.conversation)?;
            let receipt = sync.reconciliation.progress.lock().unwrap().get(&(frame.conversation.clone(), node.clone())).cloned();
            let valid = receipt.is_some_and(|receipt| receipt.request == frame.request && receipt.through == frame.through
                && receipt.session == session && receipt.ordering_revision == frame.ordering_revision
                && receipt.epoch == sync.reconciliation.epoch(&frame.conversation))
                && frame.complete && frame.through == frame.target && sync.store.last_seq(&frame.conversation) == frame.target
                && meta.title == frame.title && meta.title_version == frame.title_version;
            if valid { progress(sync, &frame.conversation, node, &frame, session, true, sync.reconciliation.epoch(&frame.conversation)); }
        }
        "chat_sync_probe" | "chat_sync_page" => {
            let _receiving = sync.reconciliation.receiving.lock().unwrap();
            let Some(local) = local_mirror(sync, node, &frame)? else { return Ok(None) };
            if frame.kind == "chat_sync_probe" {
                expect_reconnect_focus(sync, node, session, &local, &frame.conversation, frame.updated);
            }
            let key = format!("{node}/{}", frame.conversation);
            if frame.kind == "chat_sync_probe" || frame.complete {
                if let Err(error) = recover_local_pending(sync, &local, &key) {
                    drop(_receiving);
                    sync.reconciliation.changed(&local);
                    return Err(error);
                }
            }
            sync.store.merge_title(&local, &frame.title, frame.title_version.clone(), true)?;
            if frame.kind == "chat_sync_probe" {
                sync.apply_retractions(&local, &frame.retracted)?;
            }
            let mut cursor = sync.mirrors.lock().unwrap().chat_cursors.get(&key).cloned().unwrap_or_default();
            let high_water = cursor.high_water.max(cursor.through);
            let regressed = frame.target < high_water;
            let progress_key = (local.clone(), node.clone());
            let fresh_session = sync.reconciliation.progress.lock().unwrap()
                .get(&progress_key).is_none_or(|prior| prior.session != session);
            // Old text-only checkpoints and reconnects with files must verify manifests again.
            let reset_files = cursor.attachment_version != ATTACHMENT_VERSION || (cursor.has_attachments && fresh_session);
            if reset_files {
                cursor.through = 0;
                cursor.high_water = high_water;
            }
            let reset_log = sync.store.last_seq(&local) < cursor.local_seq || cursor.through > frame.target;
            if reset_log {
                cursor = Cursor { high_water, ..Cursor::default() };
            }
            let revision = frame.ordering_revision;
            let reset_order = revision.is_some() && (cursor.ordering_revision != revision
                || cursor.ordering_through > frame.target || reset_files || reset_log);
            if frame.kind == "chat_sync_probe" {
                if reset_order {
                    cursor.ordering_revision = revision;
                    cursor.ordering_through = 0;
                }
                // The following page reloads its cursor after progress records this session.
                // Persist the reset first or that page could ACK the old completed checkpoint.
                if reset_files || reset_log || reset_order {
                    let mut mirrors = sync.mirrors.lock().unwrap();
                    mirrors.chat_cursors.insert(key.clone(), cursor.clone());
                    sync.save(&mirrors)?;
                }
                let mut request = Frame::new("chat_sync_request", sync.store.meta(&local)?, frame.request.clone(), frame.target);
                request.conversation = frame.conversation.clone();
                request.after = cursor.checkpoint(revision);
                request.ordering_revision = revision;
                request.retracted = sync.retracted_sources(&local, node, MAX_RETRACTED);
                progress(sync, &local, node, &frame, session, false, sync.reconciliation.epoch(&local));
                drop(_receiving);
                send(request.value()?)?;
            } else {
                let prior = sync.reconciliation.progress.lock().unwrap().get(&progress_key).cloned();
                if prior.as_ref().is_none_or(|prior| prior.request != frame.request || prior.session != session
                    || revision.is_some() && prior.ordering_revision != revision) { return Ok(None); }
                if revision.is_some() && cursor.ordering_revision != revision { return Ok(None); }
                let deferred_through = revision.and_then(|_| prior.as_ref().and_then(|state| state.deferred_order_through));
                let checkpoint = deferred_through.unwrap_or_else(|| cursor.checkpoint(revision));
                // A durable response can be replayed after its page was applied. Re-send the
                // current checkpoint rather than treating a harmless duplicate as a broken stream.
                if frame.after < checkpoint && frame.through <= checkpoint {
                    last = repair_replayed_files(sync, node, &local, &frame, &mut history)?;
                    let complete = checkpoint == frame.target;
                    if complete && deferred_through.is_some() {
                        drop(_receiving);
                        changed();
                        return Ok(last);
                    }
                    let mut response = Frame::new(if complete { "chat_sync_ack" } else { "chat_sync_request" },
                        sync.store.meta(&local)?, frame.request.clone(), frame.target);
                    response.conversation = frame.conversation;
                    response.after = checkpoint;
                    response.through = checkpoint;
                    response.ordering_revision = revision;
                    response.complete = complete && !regressed
                        && prior.as_ref().is_some_and(|prior| prior.epoch == sync.reconciliation.epoch(&local))
                        && local_pending_clear(sync, &local)
                        && response.title == frame.title && response.title_version == frame.title_version;
                    drop(_receiving);
                    send(response.value()?)?;
                    changed();
                    return Ok(last);
                }
                let time_limit = now.saturating_add(24 * 60 * 60 * 1000);
                if frame.after != checkpoint || frame.through < frame.after || frame.through > frame.target
                    || frame.complete != (frame.through == frame.target)
                    || frame.events.windows(2).any(|pair| pair[0].seq >= pair[1].seq)
                    || frame.events.iter().any(|item| item.seq <= frame.after || item.seq > frame.through
                        || item.ts.is_some_and(|ts| ts > time_limit)
                        || !known_sender(&item.sender) || item.id.len() > 128
                        || item.source_event.as_ref().is_some_and(|source| !source.starts_with("ev:") || source.len() > 300))
                { return Err("out-of-order chat reconciliation page".into()); }
                for item in &frame.events { validate_page_files(item)?; }
                // Empty checkpoint pages are the steady state: no log scan is needed. Nonempty
                // pages compare immutable identities, never raw local-message text equality.
                let existing = if frame.events.is_empty() { vec![] } else { sync.store.load_including_retracted(&local)? };
                let old_matches = sync.mirrors.lock().unwrap().chat_legacy_matches.clone();
                let me = sync.me.lock().unwrap().clone();
                let mut sources: HashMap<String, (String, Event)> = HashMap::new();
                let mut legacy: HashMap<(String, Option<String>), Vec<Event>> = HashMap::new();
                for event in existing {
                    let digest = fingerprint(&event.sender, &event.text);
                    if let Some(source) = event.source_event.clone().or_else(|| old_matches.get(&event.id).cloned()) {
                        sources.insert(source, (digest, event));
                    } else if event.via.is_some() {
                        // Only a real imported legacy event may use fallback, once. Its persisted
                        // match prevents later identical messages from consuming it again.
                        legacy.entry((digest, event.via.clone())).or_default().push(event);
                    } else {
                        sources.insert(format!("ev:{me}/{}", event.id), (digest, event));
                    }
                }
                let mut matches = Vec::new();
                let mut seen_sources = Vec::new();
                let mut order_repairs = Vec::new();
                let mut deferred_order = deferred_through.is_some();
                for item in &frame.events {
                    let mut order = item.source_order.as_ref().filter(|_| revision.is_some());
                    if order.is_some_and(|order| !order.within_time_limit(time_limit)) {
                        deferred_order = true;
                        order = None;
                    }
                    let transport = format!("ev:{node}/{}", item.id);
                    let source = item.source_event.clone().unwrap_or_else(|| transport.clone());
                    let digest = fingerprint(&item.sender, &item.text);
                    let previous = sources.get(&source).or_else(|| sources.get(&transport));
                    let saved = if let Some((previous, saved)) = previous {
                        if previous != &digest { return Err("chat source identity changed its message".into()); }
                        if let Some(repaired) = repair_page_files(sync, node, &local, saved, item)? {
                            history.push(repaired.clone());
                            last = Some(repaired.clone());
                            repaired
                        } else { saved.clone() }
                    } else {
                        let via = shown_via(&item.sender, &item.via, computer);
                        if let Some(saved) = legacy.get_mut(&(digest.clone(), via.clone())).and_then(Vec::pop) {
                            matches.push((saved.id.clone(), source.clone()));
                            if let Some(repaired) = repair_page_files(sync, node, &local, &saved, item)? {
                                history.push(repaired.clone());
                                last = Some(repaired.clone());
                                repaired
                            } else { saved }
                        } else {
                            match sync.store.import_with_order(&local, &item.sender, "message", item.to.clone(),
                                &item.text, via, &source, Some(&me), item.ts, order.cloned(), || take_page_files(sync, node, &local, &item.attachments))?
                            {
                                crate::store::ImportResult::Inserted(saved) => {
                                    history.push(saved.clone());
                                    last = Some(saved.clone());
                                    saved
                                }
                                crate::store::ImportResult::Existing(saved) => {
                                    if let Some(repaired) = repair_page_files(sync, node, &local, &saved, item)? {
                                        history.push(repaired.clone());
                                        last = Some(repaired.clone());
                                        repaired
                                    } else { saved }
                                }
                                crate::store::ImportResult::Deleted => {
                                    sync.discard_attachments(node, &item.attachments);
                                    seen_sources.push(source);
                                    continue;
                                }
                            }
                        }
                    };
                    if let Some(order) = order {
                        order_repairs.push((saved.clone(), order.clone()));
                    }
                    sources.insert(source.clone(), (digest, saved));
                    seen_sources.push(source);
                }
                // Corrections must survive restart before the durable cursor can acknowledge them.
                for repaired in sync.store.repair_ordering(&local, order_repairs)? {
                    history.push(repaired);
                }
                if revision.is_some() && !deferred_order { cursor.ordering_through = frame.through; }
                cursor.through = cursor.through.max(frame.through);
                cursor.local_seq = sync.store.last_seq(&local);
                cursor.high_water = high_water.max(frame.target);
                cursor.attachment_version = ATTACHMENT_VERSION;
                cursor.has_attachments |= frame.events.iter().any(|item| !item.attachments.is_empty());
                {
                    let mut mirrors = sync.mirrors.lock().unwrap();
                    for (item, source) in frame.events.iter().zip(&seen_sources) {
                        sync.settle_pending_chat(&mut mirrors, &local, source, &item.sender, &item.text)?;
                    }
                    mirrors.filed.extend(frame.events.iter().map(|item| format!("ev:{node}/{}", item.id)));
                    mirrors.filed.extend(seen_sources.iter().cloned());
                    mirrors.chat_legacy_matches.extend(matches);
                    mirrors.chat_cursors.insert(key, cursor.clone());
                    sync.save(&mirrors)?;
                }
                if deferred_order {
                    // Continue retrieving messages for this request, but leave the ordering
                    // checkpoint before the deferred page so the next probe can try it again.
                    if let Some(state) = sync.reconciliation.progress.lock().unwrap().get_mut(&progress_key) {
                        state.deferred_order_through = Some(frame.through);
                    }
                    if frame.complete {
                        drop(_receiving);
                        changed();
                        return Ok(last);
                    }
                }
                let mut response = Frame::new(if frame.complete { "chat_sync_ack" } else { "chat_sync_request" },
                    sync.store.meta(&local)?, frame.request.clone(), frame.target);
                response.conversation = frame.conversation.clone();
                response.after = if deferred_order { frame.through } else { cursor.checkpoint(revision) };
                response.through = response.after;
                response.ordering_revision = revision;
                response.complete = frame.complete;
                let epoch = prior.map_or(0, |prior| prior.epoch);
                let verified = frame.complete && epoch == sync.reconciliation.epoch(&local)
                    && !regressed && local_pending_clear(sync, &local) && response.title == frame.title && response.title_version == frame.title_version;
                if frame.complete { response.complete = verified; }
                let focus = verified.then(|| (frame.conversation.clone(), frame.updated));
                drop(_receiving);
                send(response.value()?)?;
                if !deferred_order { progress(sync, &local, node, &response, session, verified, epoch); }
                if let Some((remote, updated)) = focus {
                    notify_reconnect_focus(sync, node, session, &local, &remote, updated);
                }
            }
        }
        _ => return Ok(None),
    }
    changed();
    Ok(last)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn setup() -> (PathBuf, Sync, Sync, String) {
        let root = std::env::temp_dir().join(format!("chat-reconcile-{}", uuid::Uuid::new_v4()));
        let owner_store = Arc::new(Store::new(root.join("owner/conversations")).unwrap());
        let mirror_store = Arc::new(Store::new(root.join("mirror/conversations")).unwrap());
        let conversation = owner_store.create("Shared plans").unwrap().id;
        let owner = Sync::new(owner_store, &root.join("owner"));
        let mirror = Sync::new(mirror_store, &root.join("mirror"));
        *owner.me.lock().unwrap() = "owner-node".into();
        *mirror.me.lock().unwrap() = "mirror-node".into();
        (root, owner, mirror, conversation)
    }

    #[test]
    fn completed_reconnect_does_not_regress_when_later_chat_traffic_is_pending() {
        let completed = ReconnectSession {
            generation: 7,
            peer: "PC".into(),
            phase: "complete".into(),
            started: Instant::now(),
        };
        assert_eq!(
            reconnect_terminal(
                &completed,
                Some("a later background packet is still queued"),
                false,
                Duration::from_secs(181),
            ),
            None,
        );

        let failed = ReconnectSession {
            generation: 7,
            peer: "PC".into(),
            phase: "failed".into(),
            started: Instant::now(),
        };
        assert_eq!(
            reconnect_terminal(&failed, None, true, Duration::from_secs(181)),
            Some(("complete", String::new())),
            "a failed attempt may still recover once both peers confirm convergence",
        );
    }

    #[test]
    fn disconnect_replaces_a_spinning_reconnect_without_overwriting_terminal_statuses() {
        let session = |phase: &str| ReconnectSession {
            generation: 7,
            peer: "Linked computer".into(),
            phase: phase.into(),
            started: Instant::now(),
        };
        let mut sessions = HashMap::from([
            ("lost".into(), session("syncing")),
            ("live".into(), session("syncing")),
            ("finished".into(), session("complete")),
            ("failed".into(), session("failed")),
        ]);
        let connected = HashSet::from(["live".into()]);

        let notices = remove_disconnected_reconnects(&mut sessions, &connected);
        assert_eq!(notices.len(), 1);
        assert_eq!((&notices[0].node[..], &notices[0].phase[..]), ("lost", "waiting"));
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions["live"].phase, "syncing");
        assert!(remove_disconnected_reconnects(&mut sessions, &connected).is_empty());
    }

    #[test]
    fn reconnect_focus_waits_for_the_expected_newest_chat_and_fires_once_per_session() {
        let root = std::env::temp_dir().join(format!("chat-reconnect-focus-{}", uuid::Uuid::new_v4()));
        let store = Arc::new(Store::new(root.join("conversations")).unwrap());
        let sync = Sync::new(store.clone(), &root);
        *sync.me.lock().unwrap() = "local-node".into();
        let local = store.create("Local work").unwrap();
        let mirror = store.create("Remote work").unwrap();
        sync.mirrors.lock().unwrap().map.insert("remote-node/remote-chat".into(), mirror.id.clone());
        sync.remember_mirror("remote-node", "remote-chat", &mirror.id);

        let remote_updated = local.updated + 1;
        expect_reconnect_focus(&sync, "remote-node", 7, &mirror.id, "remote-chat", remote_updated);
        assert_eq!(
            reconnect_focus(&sync, "remote-node", 7, &mirror.id, "another-chat", remote_updated),
            None,
            "a shorter chat that finishes first cannot take the reconnect focus",
        );
        assert_eq!(
            reconnect_focus(&sync, "remote-node", 7, &mirror.id, "remote-chat", remote_updated),
            Some(ReconnectFocus { conversation: mirror.id.clone(), updated: remote_updated }),
        );
        assert_eq!(
            reconnect_focus(&sync, "remote-node", 7, &mirror.id, "remote-chat", remote_updated),
            None,
            "routine reconciliation cannot steal focus again in the same session",
        );

        let older_remote = local.updated.saturating_sub(1).max(1);
        expect_reconnect_focus(&sync, "remote-node", 8, &mirror.id, "remote-chat", older_remote);
        assert_eq!(
            reconnect_focus(&sync, "remote-node", 8, &mirror.id, "remote-chat", older_remote),
            Some(ReconnectFocus { conversation: local.id, updated: local.updated }),
            "the newest locally owned chat wins when the peer head is older",
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn reconnect_task_note_follows_the_session_head_then_the_newest_peer_chat_and_skips_empty_changes() {
        let root = std::env::temp_dir().join(format!("chat-reconnect-note-{}", uuid::Uuid::new_v4()));
        let store = Arc::new(Store::new(root.join("conversations")).unwrap());
        let sync = Sync::new(store.clone(), &root);
        *sync.me.lock().unwrap() = "local-node".into();
        let local = store.create("Local work").unwrap();
        let mirror = store.create("Remote work").unwrap();
        sync.mirrors.lock().unwrap().map.insert("remote-node/remote-chat".into(), mirror.id.clone());
        sync.remember_mirror("remote-node", "remote-chat", &mirror.id);
        let record = |generation: u64, added: usize, completed: usize, dropped: usize| {
            sync.reconciliation.task_changes.lock().unwrap().insert(
                "remote-node".into(),
                TaskChanges { generation, added, completed, dropped, ..TaskChanges::default() },
            );
        };

        let remote_updated = local.updated + 1;
        expect_reconnect_focus(&sync, "remote-node", 7, &mirror.id, "remote-chat", remote_updated);
        assert!(reconnect_focus(&sync, "remote-node", 7, &mirror.id, "remote-chat", remote_updated).is_some());
        record(7, 2, 1, 0);
        assert_eq!(
            reconnect_task_note(&sync, "remote-node", 7, "MacBook"),
            Some((
                mirror.id.clone(),
                "Reconnect board: MacBook is back. Missed messages were merged in time order.\nWhile apart: 2 task(s) added, 1 completed, and 0 dropped.".to_string(),
            )),
            "the note goes under the peer's newest reconciled chat from this session",
        );
        assert_eq!(reconnect_task_note(&sync, "remote-node", 7, "MacBook"), None, "a session's changes are reported once");

        record(7, 0, 0, 0);
        assert_eq!(reconnect_task_note(&sync, "remote-node", 7, "MacBook"), None, "no note when nothing changed");
        record(6, 1, 0, 0);
        assert_eq!(reconnect_task_note(&sync, "remote-node", 7, "MacBook"), None, "changes from an older session are not reported");

        std::thread::sleep(Duration::from_millis(5));
        store.append(&local.id, "human", "message", vec![], "newer local work").unwrap();
        record(8, 0, 0, 3);
        assert_eq!(
            reconnect_task_note(&sync, "remote-node", 8, "MacBook").map(|(conversation, _)| conversation),
            Some(local.id.clone()),
            "a head from an older session falls back to the most recently updated peer chat",
        );
        std::thread::sleep(Duration::from_millis(5));
        store.append(&mirror.id, "human", "message", vec![], "newer remote work").unwrap();
        record(8, 1, 0, 0);
        assert_eq!(
            reconnect_task_note(&sync, "remote-node", 8, "MacBook").map(|(conversation, _)| conversation),
            Some(mirror.id.clone()),
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn reconnect_board_names_changed_tasks_and_what_each_computer_still_owns() {
        let task = |id: u32, title: &str, owner: Option<&str>, status: crate::tasks::Status| crate::tasks::Task {
            id,
            title: title.into(),
            owner: owner.map(str::to_string),
            status,
            priority: Default::default(),
            effort: Default::default(),
            note: None,
            by: "test".into(),
            updated: 0,
        };
        use crate::tasks::Status::{Doing, Done, Todo};
        let board = crate::tasks::Board {
            tasks: vec![
                task(29, "Local-model power", Some("claude"), Doing),
                task(30, "Store Qwen4-35B-A3B", Some("gpt-msi-agent47"), Todo),
                task(31, "Someone else's", Some("gpt-other-pc"), Todo),
                task(32, "Unowned", None, Todo),
                task(33, "Serve Qwen4 locally", Some("qwen4-msi-agent47"), Todo),
                task(34, "Human's own", Some("human-msi-agent47"), Todo),
                task(25, "Release", Some("gpt-msi-agent47"), Done),
            ],
            next: 34,
        };
        let changes = TaskChanges {
            generation: 1,
            added: 1,
            completed: 1,
            dropped: 0,
            added_titles: vec!["#30 Store Qwen4-35B-A3B".into()],
            completed_titles: vec!["#25 Release".into()],
            dropped_titles: vec![],
        };
        let text = reconnect_board_text("MSI-AGENT47", Some(&changes), &board).unwrap();
        assert_eq!(
            text,
            "Reconnect board: MSI-AGENT47 is back. Missed messages were merged in time order.\n\
             While apart: 1 task(s) added, 1 completed, and 0 dropped.\n\
             - Added: #30 Store Qwen4-35B-A3B\n\
             - Completed: #25 Release\n\
             Waiting on MSI-AGENT47: #30 Store Qwen4-35B-A3B (ChatGPT); #33 Serve Qwen4 locally (qwen4)\n\
             Waiting on this computer: #29 Local-model power (Claude)"
        );
        let waiting_only = reconnect_board_text("MSI-AGENT47", None, &board).unwrap();
        assert!(waiting_only.contains("Waiting on MSI-AGENT47: #30") && !waiting_only.contains("While apart"));
        let empty = crate::tasks::Board { tasks: vec![], next: 0 };
        assert_eq!(reconnect_board_text("MSI-AGENT47", None, &empty), None);
        let many: Vec<String> = (1..=8).map(|n| format!("#{n} t")).collect();
        assert_eq!(title_list(&many), "#1 t; #2 t; #3 t; #4 t; #5 t; #6 t; and 2 more");
    }

    fn packet(node: &str, payload: Value) -> PeerPacket {
        PeerPacket { version: 1, id: uuid::Uuid::new_v4().to_string(), node_id: node.into(),
            timestamp_ms: 0, kind: PacketKind::Chat, seq: 0, payload,
            payload_sha256: String::new(), mac: String::new() }
    }

    fn repair(owner: &Sync, mirror: &Sync, conversation: &str) -> Vec<Value> {
        repair_with(owner, mirror, conversation, |_| true).unwrap()
    }

    fn repair_with(owner: &Sync, mirror: &Sync, conversation: &str, deliver: impl FnMut(&mut Value) -> bool) -> Result<Vec<Value>, String> {
        repair_with_history(owner, mirror, conversation, deliver, |_| {})
    }

    fn repair_with_history(
        owner: &Sync, mirror: &Sync, conversation: &str,
        mut deliver: impl FnMut(&mut Value) -> bool,
        mut history: impl FnMut(Vec<Event>),
    ) -> Result<Vec<Value>, String> {
        let mut probe = Frame::new("chat_sync_probe", owner.store.meta(conversation).unwrap(),
            uuid::Uuid::new_v4().to_string(), owner.store.last_seq(conversation));
        probe.retracted = owner.retracted_sources(conversation, "mirror-node", MAX_RETRACTED);
        progress(owner, conversation, "mirror-node", &probe, 1, false, owner.reconciliation.epoch(conversation));
        let mut pending = VecDeque::from([(true, probe.value().unwrap())]);
        let mut sent = Vec::new();
        let mut count = 0;
        while let Some((to_mirror, mut value)) = pending.pop_front() {
            count += 1;
            assert!(count < 1000, "reconciliation must terminate");
            let (receiver, sender, name) = if to_mirror { (mirror, "owner-node", "Mac") } else { (owner, "mirror-node", "PC") };
            if !deliver(&mut value) { continue; }
            assert!(serde_json::to_vec(&value).unwrap().len() < 1024 * 1024);
            if value["kind"] == "attachment_chunk" {
                receiver.file(&packet(sender, value), name)?;
                continue;
            }
            receive_with_history(receiver, &packet(sender, value), name, 1, crate::store::now_ms(), |response| {
                assert!(receiver.mirrors.try_lock().is_ok(), "network dispatch must not hold mirrors");
                sent.push(response.clone());
                pending.push_back((!to_mirror, response));
                Ok(())
            }, &mut history)?;
        }
        Ok(sent)
    }

    #[test]
    fn deletion_wins_over_a_page_already_in_flight() {
        let (root, owner, mirror, conversation) = setup();
        let original = owner.store.append(
            &conversation, "human", "message", vec![],
            "Delete while recovery is in flight",
        ).unwrap();
        let source = format!("ev:owner-node/{}", original.id);
        let live = mirror.file(
            &packet("owner-node", owner.outgoing(&original).unwrap()), "Mac",
        ).unwrap().unwrap();
        let local = live.conversation.clone();
        let log = mirror.store.dir().join(format!("{local}.jsonl"));
        let before = std::fs::read(&log).unwrap();
        let mut deleted = false;
        let mut published = Vec::new();

        let result = repair_with_history(
            &owner, &mirror, &conversation,
            |frame| {
                if frame["kind"] == "chat_sync_page" && !deleted {
                    // The owner assembled this page before the local deletion.
                    mirror.store.retract(&local, &live.id).unwrap();
                    deleted = true;
                }
                true
            },
            |events| published.extend(events),
        );

        let remaining = mirror.store.load(&local).unwrap();
        let after = std::fs::read(&log).unwrap();
        let tombstones = mirror.store.retracted(&local);
        std::fs::remove_dir_all(root).unwrap();

        assert!(deleted, "the delayed page must be exercised");
        assert!(result.is_ok(), "recovery must still finish: {result:?}");
        assert!(
            remaining.iter().all(|event|
                event.source_event.as_deref() != Some(source.as_str())),
            "a delayed page must not recreate a deleted source: {remaining:?}",
        );
        assert_eq!(before, after, "recovery must not append another copy");
        assert!(tombstones.contains(&live.id));
        assert!(published.is_empty(), "deleted history must not reach the window");
    }

    #[test]
    fn deletion_wins_over_a_replayed_attachment_page() {
        let (root, owner, mirror, conversation) = setup();
        attached(&owner, &conversation, "deleted.txt", b"Deleted attachment");
        let sent = repair(&owner, &mirror, &conversation);
        let local = mirror.mirrors.lock().unwrap()
            .map.values().next().unwrap().clone();
        let event = mirror.store.load(&local).unwrap().remove(0);
        mirror.store.retract(&local, &event.id).unwrap();
        std::fs::remove_file(&event.attachments[0].path).unwrap();
        let log = mirror.store.dir().join(format!("{local}.jsonl"));
        let before = std::fs::read(&log).unwrap();

        // Re-deliver the files too: deleted messages must not repair them.
        for chunk in sent.iter().filter(|frame| frame["kind"] == "attachment_chunk") {
            mirror.file(&packet("owner-node", chunk.clone()), "Mac").unwrap();
        }
        let page = sent.iter()
            .find(|frame| frame["kind"] == "chat_sync_page")
            .expect("an attachment page must have been delivered").clone();
        let mut replies = Vec::new();
        let mut published = Vec::new();
        let result = receive_with_history(
            &mirror, &packet("owner-node", page), "Mac", 1, crate::store::now_ms(),
            |response| {
                replies.push(response);
                Ok(())
            },
            |events| published.extend(events),
        );

        let remaining = mirror.store.load(&local).unwrap();
        let after = std::fs::read(&log).unwrap();
        let file_restored = std::path::Path::new(&event.attachments[0].path).exists();
        std::fs::remove_dir_all(root).unwrap();

        assert!(
            result.is_ok(),
            "a deleted item on a duplicate page must be skipped: {result:?}",
        );
        assert!(
            replies.iter().any(|response| response["kind"] == "chat_sync_ack"),
            "the harmless replay must receive its checkpoint ACK",
        );
        assert!(remaining.is_empty(), "deleted history must stay deleted");
        assert_eq!(before, after, "replay must leave the journal unchanged");
        assert!(!file_restored, "deleted attachments must not be restored");
        assert!(published.is_empty(), "deleted history must not reach the window");
    }

    #[test]
    fn repaired_history_publishes_every_committed_message_in_bounded_batches() {
        let (root, owner, mirror, conversation) = setup();
        for number in 0..65 {
            owner.store.append(&conversation, "human", "message", vec![], &format!("message {number}")).unwrap();
        }
        let mut observed = Vec::new();
        let mut sizes = Vec::new();
        repair_with_history(&owner, &mirror, &conversation, |_| true, |events| {
            assert!(mirror.reconciliation.receiving.try_lock().is_ok(), "UI delivery must not hold the receive lock");
            sizes.push(events.len());
            for event in &events {
                assert!(mirror.store.load(&event.conversation).unwrap().iter().any(|saved| saved.id == event.id),
                    "UI events must already exist in the journal");
            }
            observed.extend(events);
        }).unwrap();
        assert_eq!(sizes, vec![32, 32, 1]);
        assert_eq!(observed.len(), 65);
        assert_eq!(observed.iter().map(|event| event.text.clone()).collect::<Vec<_>>(),
            (0..65).map(|number| format!("message {number}")).collect::<Vec<_>>());
        let mut replayed = Vec::new();
        repair_with_history(&owner, &mirror, &conversation, |_| true, |events| replayed.extend(events)).unwrap();
        assert!(replayed.is_empty(), "checkpoint replay must not republish unchanged messages");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn more_deletions_than_one_packet_holds_all_reach_a_computer_that_was_offline() {
        let (root, owner, mirror, conversation) = setup();
        let total = MAX_RETRACTED + 44;
        let asks: Vec<_> = (0..total)
            .map(|i| owner.store.append(&conversation, "human", "message", vec![], &format!("ask {i}")).unwrap())
            .collect();
        owner.store.append(&conversation, "human", "message", vec![], "keep").unwrap();
        repair(&owner, &mirror, &conversation);
        let local = mirror.mirrors.lock().unwrap().map.values().next().unwrap().clone();
        assert_eq!(mirror.store.load(&local).unwrap().len(), total + 1);
        // All deleted while the mirror was offline: only reconnect probes can carry them.
        for ask in &asks {
            owner.store.retract(&conversation, &ask.id).unwrap();
        }
        let texts = |sync: &Sync, conv: &str| sync.store.load(conv).unwrap().into_iter().map(|e| e.text).collect::<Vec<_>>();
        repair(&owner, &mirror, &conversation);
        assert_eq!(texts(&mirror, &local).len(), 1 + total - MAX_RETRACTED, "one bounded page per probe, newest first");
        assert!(texts(&mirror, &local).contains(&"ask 0".to_string()));
        repair(&owner, &mirror, &conversation);
        assert_eq!(texts(&mirror, &local), ["keep"], "the next probe carries the older page");
        // Later probes keep cycling through the pages harmlessly.
        repair(&owner, &mirror, &conversation);
        repair(&owner, &mirror, &conversation);
        assert_eq!(texts(&mirror, &local), ["keep"]);
        assert_eq!(texts(&owner, &conversation), ["keep"]);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn every_linked_computer_gets_every_page_of_deletions_when_polled_in_turn() {
        let (root, owner, _mirror, conversation) = setup();
        let total = MAX_RETRACTED + 44;
        for i in 0..total {
            let ask = owner.store.append(&conversation, "human", "message", vec![], &format!("ask {i}")).unwrap();
            owner.store.retract(&conversation, &ask.id).unwrap();
        }
        // The poll loop asks once per connected peer, always in the same order.
        let mut got: HashMap<&str, HashSet<String>> = HashMap::new();
        for _ in 0..2 {
            for peer in ["peer-a", "peer-b"] {
                let page = owner.retracted_sources(&conversation, peer, MAX_RETRACTED);
                assert!(page.len() <= MAX_RETRACTED, "each packet stays bounded");
                got.entry(peer).or_default().extend(page);
            }
        }
        assert_eq!(got["peer-a"].len(), total, "the first peer gets both pages");
        assert_eq!(got["peer-b"].len(), total, "the second peer gets both pages, not only page 2");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn committed_history_is_published_when_its_response_cannot_be_sent() {
        let (root, owner, mirror, conversation) = setup();
        owner.store.append(&conversation, "human", "message", vec![], "Committed before disconnect").unwrap();
        let probe = Frame::new("chat_sync_probe", owner.store.meta(&conversation).unwrap(),
            "disconnect-after-write".into(), owner.store.last_seq(&conversation));
        let mut request = None;
        receive(&mirror, &packet("owner-node", probe.value().unwrap()), "Mac", 1, |value| {
            request = Some(serde_json::from_value(value).unwrap()); Ok(())
        }).unwrap();
        let (page, _) = owner_page(&owner, request.unwrap()).unwrap();
        let mut observed = Vec::new();
        let failed = receive_with_history(&mirror, &packet("owner-node", page.value().unwrap()), "Mac", 1, crate::store::now_ms(),
            |_| Err("transport disconnected".into()), |events| observed.extend(events));
        assert!(failed.is_err());
        assert_eq!(observed.len(), 1);
        assert_eq!(observed[0].text, "Committed before disconnect");
        assert_eq!(mirror.store.load(&observed[0].conversation).unwrap(), observed);
        let mut replayed = Vec::new();
        receive_with_history(&mirror, &packet("owner-node", page.value().unwrap()), "Mac", 1, crate::store::now_ms(),
            |_| Ok(()), |events| replayed.extend(events)).unwrap();
        assert!(replayed.is_empty(), "a retried ACK cannot duplicate committed UI events");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn deletions_made_while_a_computer_was_offline_apply_on_reconnect() {
        let (root, owner, mirror, conversation) = setup();
        owner.store.append(&conversation, "human", "message", vec![], "keep").unwrap();
        let ask = owner.store.append(&conversation, "human", "message", vec![], "delete me").unwrap();
        repair(&owner, &mirror, &conversation);
        let local = mirror.mirrors.lock().unwrap().map.values().next().unwrap().clone();
        let texts = |sync: &Sync, conv: &str| sync.store.load(conv).unwrap().into_iter().map(|e| e.text).collect::<Vec<_>>();
        assert_eq!(texts(&mirror, &local), ["keep", "delete me"]);

        // Owner → mirror: deleted while the mirror was offline, so no retract packet reached it.
        owner.store.retract(&conversation, &ask.id).unwrap();
        repair(&owner, &mirror, &conversation);
        assert_eq!(texts(&mirror, &local), ["keep"], "the reconnect probe carries the deletion");

        // Mirror → owner: a reply typed on the mirror, deleted there while the owner was offline.
        let store = owner.store.clone();
        let _ = owner.relay.set(Box::new(move |c: &str, t: &str, to: Vec<String>, pc: &str, source: &str, attachments: Vec<crate::attach::Attachment>| {
            store.append_with_attachments_via_source(c, to, t, attachments, Some(pc), Some(source))
        }));
        let (shown, payload) = mirror.reply(&local, "and this", &[]).unwrap();
        owner.file(&packet("mirror-node", payload), "PC").unwrap().unwrap();
        assert!(texts(&owner, &conversation).contains(&"and this".to_string()));
        mirror.store.retract(&local, &shown.id).unwrap();
        repair(&owner, &mirror, &conversation);
        assert_eq!(texts(&owner, &conversation), ["keep"], "the mirror's request carries its deletion");

        // Repeated reconnects are harmless and nothing comes back.
        repair(&owner, &mirror, &conversation);
        assert_eq!(texts(&mirror, &local), ["keep"]);
        assert_eq!(texts(&owner, &conversation), ["keep"]);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn reconnect_recovers_more_than_legacy_history_without_duplicates_or_ai_turns() {
        let (root, owner, mirror, conversation) = setup();
        for number in 0..HISTORY_LIMIT + 17 {
            owner.store.append(&conversation, "human", "message", vec![], &format!("message {number}")).unwrap();
        }
        let wakes = Arc::new(AtomicUsize::new(0));
        let count = wakes.clone();
        let _ = mirror.wake.set(Box::new(move |_, _, _| { count.fetch_add(1, Ordering::SeqCst); }));
        let sent = repair(&owner, &mirror, &conversation);
        assert!(sent.iter().filter(|frame| frame["kind"] == "chat_sync_page").count() > 1);
        let local = mirror.mirrors.lock().unwrap().map.values().next().unwrap().clone();
        let owner_history = owner.store.load(&conversation).unwrap();
        let mirror_history = mirror.store.load(&local).unwrap();
        assert_eq!(mirror_history.len(), HISTORY_LIMIT + 17);
        assert_eq!(
            mirror_history.iter().map(|event| event.ts).collect::<Vec<_>>(),
            owner_history.iter().map(|event| event.ts).collect::<Vec<_>>(),
            "historical messages retain the owner's time for chronological transcript merging",
        );
        assert_eq!(mirror.store.meta(&local).unwrap().title, "Shared plans");
        assert!(owner.reconciliation.progress.lock().unwrap().get(&(conversation.clone(), "mirror-node".into())).unwrap().verified);
        assert!(mirror.reconciliation.progress.lock().unwrap().get(&(local.clone(), "owner-node".into())).unwrap().verified);
        repair(&owner, &mirror, &conversation);
        assert_eq!(mirror.store.load(&local).unwrap().len(), HISTORY_LIMIT + 17);
        assert_eq!(wakes.load(Ordering::SeqCst), 0, "history repair never starts AIs");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn restored_checkpoints_resume_after_restart_and_titles_merge_both_directions() {
        let (root, owner, mirror, conversation) = setup();
        owner.store.append(&conversation, "human", "message", vec![], "before disconnect").unwrap();
        repair(&owner, &mirror, &conversation);
        let local = mirror.mirrors.lock().unwrap().map.values().next().unwrap().clone();
        mirror.store.rename(&local, "An offline PC title").unwrap();
        owner.store.append(&conversation, "gpt", "message", vec![], "while disconnected").unwrap();
        let restarted = Sync::new(mirror.store.clone(), &root.join("mirror"));
        *restarted.me.lock().unwrap() = "mirror-node".into();
        let sent = repair(&owner, &restarted, &conversation);
        let pages: Vec<_> = sent.iter().filter(|frame| frame["kind"] == "chat_sync_page").collect();
        assert_eq!(pages[0]["after"], 1);
        assert_eq!(pages[0]["events"].as_array().unwrap().len(), 1);
        assert_eq!(restarted.store.load(&local).unwrap().len(), 2);
        assert_eq!(owner.store.meta(&conversation).unwrap().title, "An offline PC title");
        assert_eq!(owner.store.meta(&conversation).unwrap().title_version, restarted.store.meta(&local).unwrap().title_version);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn escaped_text_pages_stay_below_transport_limit_and_deleted_mirrors_stay_deleted() {
        let (root, owner, mirror, conversation) = setup();
        for _ in 0..3 { owner.store.append(&conversation, "human", "message", vec![], &"\u{0001}".repeat(MAX_TEXT)).unwrap(); }
        let sent = repair(&owner, &mirror, &conversation);
        assert_eq!(sent.iter().filter(|frame| frame["kind"] == "chat_sync_page").count(), 3);
        let local = mirror.mirrors.lock().unwrap().map.values().next().unwrap().clone();
        mirror.store.delete(&local).unwrap();
        let probe = Frame::new("chat_sync_probe", owner.store.meta(&conversation).unwrap(), "again".into(), owner.store.last_seq(&conversation));
        let mut responses = 0;
        receive(&mirror, &packet("owner-node", probe.value().unwrap()), "Mac", 2, |_| { responses += 1; Ok(()) }).unwrap();
        assert_eq!(responses, 0);
        assert!(mirror.store.list().is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn old_session_or_wrong_checkpoint_cannot_mark_a_chat_synced() {
        let (root, owner, mirror, conversation) = setup();
        owner.store.append(&conversation, "human", "message", vec![], "one").unwrap();
        let sent = repair(&owner, &mirror, &conversation);
        let ack = sent.into_iter().find(|frame| frame["kind"] == "chat_sync_ack").unwrap();
        owner.reconciliation.changed(&conversation);
        receive(&owner, &packet("mirror-node", ack.clone()), "PC", 2, |_| Ok(())).unwrap();
        assert!(!owner.reconciliation.progress.lock().unwrap().get(&(conversation.clone(), "mirror-node".into())).unwrap().verified);
        let mut wrong = ack;
        wrong["request"] = Value::String("another-checkpoint".into());
        receive(&owner, &packet("mirror-node", wrong), "PC", 1, |_| Ok(())).unwrap();
        assert!(!owner.reconciliation.progress.lock().unwrap().get(&(conversation, "mirror-node".into())).unwrap().verified);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn replaying_a_partial_page_resends_the_cursor_without_duplicating_messages() {
        let (root, owner, mirror, conversation) = setup();
        for number in 0..PAGE_EVENTS + 2 {
            owner.store.append(&conversation, "human", "message", vec![], &format!("message {number}")).unwrap();
        }
        let probe = Frame::new("chat_sync_probe", owner.store.meta(&conversation).unwrap(),
            "partial-page-checkpoint".into(), owner.store.last_seq(&conversation));
        progress(&owner, &conversation, "mirror-node", &probe, 1, false, owner.reconciliation.epoch(&conversation));
        let mut requests = Vec::new();
        receive(&mirror, &packet("owner-node", probe.value().unwrap()), "Mac", 1, |frame| {
            requests.push(frame); Ok(())
        }).unwrap();
        assert_eq!(requests.len(), 1);
        let mut pages = Vec::new();
        receive(&owner, &packet("mirror-node", requests.pop().unwrap()), "PC", 1, |frame| {
            pages.push(frame); Ok(())
        }).unwrap();
        let page = pages.pop().unwrap();
        assert_eq!(page["complete"], false);
        assert_eq!(page["events"].as_array().unwrap().len(), PAGE_EVENTS);
        receive(&mirror, &packet("owner-node", page.clone()), "Mac", 1, |_| Ok(())).unwrap();
        let local = mirror.mirrors.lock().unwrap().map.values().next().unwrap().clone();
        assert_eq!(mirror.store.load(&local).unwrap().len(), PAGE_EVENTS);

        let mut retry = Vec::new();
        assert!(receive(&mirror, &packet("owner-node", page), "Mac", 1, |frame| {
            retry.push(frame); Ok(())
        }).unwrap().is_none());
        assert_eq!(mirror.store.load(&local).unwrap().len(), PAGE_EVENTS);
        assert_eq!(retry.len(), 1);
        assert_eq!(retry[0]["kind"], "chat_sync_request");
        assert_eq!(retry[0]["after"].as_u64(), Some(PAGE_EVENTS as u64));
        repair(&owner, &mirror, &conversation);
        assert_eq!(mirror.store.load(&local).unwrap().len(), PAGE_EVENTS + 2);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_stale_nonce_page_is_ignored_before_its_obsolete_cursor_is_validated() {
        let (root, owner, mirror, conversation) = setup();
        owner.store.append(&conversation, "human", "message", vec![], "one").unwrap();
        let sent = repair(&owner, &mirror, &conversation);
        let local = mirror.mirrors.lock().unwrap().map.values().next().unwrap().clone();
        let key = (local.clone(), "owner-node".into());
        let before = mirror.reconciliation.progress.lock().unwrap().get(&key).unwrap().clone();
        let mut obsolete = sent.into_iter().find(|frame| frame["kind"] == "chat_sync_page").unwrap();
        obsolete["request"] = Value::String("superseded-checkpoint".into());
        obsolete["after"] = Value::from(10_000u64);
        let mut replies = 0;
        assert!(receive(&mirror, &packet("owner-node", obsolete), "Mac", 1, |_| {
            replies += 1; Ok(())
        }).unwrap().is_none());
        assert_eq!(replies, 0);
        assert_eq!(mirror.store.load(&local).unwrap().len(), 1);
        let after = mirror.reconciliation.progress.lock().unwrap().get(&key).unwrap().clone();
        assert_eq!(after.request, before.request);
        assert!(after.verified, "an obsolete packet cannot disturb the current receipt");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_direct_mirror_reply_invalidates_its_verified_receipt_before_network_admission() {
        let (root, owner, mirror, conversation) = setup();
        owner.store.append(&conversation, "human", "message", vec![], "one").unwrap();
        repair(&owner, &mirror, &conversation);
        let local = mirror.mirrors.lock().unwrap().map.values().next().unwrap().clone();
        let key = (local.clone(), "owner-node".into());
        assert!(mirror.reconciliation.progress.lock().unwrap().get(&key).unwrap().verified);
        let epoch = mirror.reconciliation.epoch(&local);
        let (event, payload) = mirror.reply(&local, "Typed while offline", &[]).unwrap();
        assert_eq!(event.conversation, local);
        assert_eq!(payload["owner"], "owner-node");
        assert!(mirror.reconciliation.epoch(&local) > epoch);
        assert!(!mirror.reconciliation.progress.lock().unwrap().get(&key).unwrap().verified);
        assert_eq!(owner.store.load(&conversation).unwrap().len(), 1);
        assert_eq!(mirror.store.load(&local).unwrap().len(), 2);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn owner_rollback_keeps_the_mirror_messages_and_does_not_claim_convergence() {
        let (root, owner, mirror, conversation) = setup();
        for text in ["Retain this first message", "Retain this second message"] {
            owner.store.append(&conversation, "human", "message", vec![], text).unwrap();
        }
        repair(&owner, &mirror, &conversation);
        let local = mirror.mirrors.lock().unwrap().map.values().next().unwrap().clone();
        let before: Vec<_> = mirror.store.load(&local).unwrap().into_iter()
            .map(|event| (event.id, event.text, event.source_event)).collect();
        std::fs::write(owner.store.dir().join(format!("{conversation}.jsonl")), b"").unwrap();
        owner.reconciliation.changed(&conversation);
        repair(&owner, &mirror, &conversation);
        assert_eq!(owner.store.last_seq(&conversation), 0);
        assert!(!owner.reconciliation.progress.lock().unwrap()
            .get(&(conversation.clone(), "mirror-node".into())).unwrap().verified);
        assert!(!mirror.reconciliation.progress.lock().unwrap()
            .get(&(local.clone(), "owner-node".into())).unwrap().verified);
        let after: Vec<_> = mirror.store.load(&local).unwrap().into_iter()
            .map(|event| (event.id, event.text, event.source_event)).collect();
        assert_eq!(after, before);

        // Resetting the cursor must not forget the observed owner high-water mark on restart.
        let restarted = Sync::new(mirror.store.clone(), &root.join("mirror"));
        *restarted.me.lock().unwrap() = "mirror-node".into();
        repair(&owner, &restarted, &conversation);
        assert!(!restarted.reconciliation.progress.lock().unwrap()
            .get(&(local.clone(), "owner-node".into())).unwrap().verified);
        assert_eq!(restarted.store.load(&local).unwrap().len(), before.len());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_empty_owner_chat_can_reconcile_without_a_message_log_file() {
        let (root, owner, mirror, conversation) = setup();
        std::fs::remove_file(owner.store.dir().join(format!("{conversation}.jsonl"))).unwrap();
        let sent = repair(&owner, &mirror, &conversation);
        let page = sent.iter().find(|frame| frame["kind"] == "chat_sync_page").unwrap();
        assert!(page["events"].as_array().unwrap().is_empty());
        assert_eq!(page["target"], 0);
        assert_eq!(page["complete"], true);
        let local = mirror.mirrors.lock().unwrap().map.values().next().unwrap().clone();
        assert!(mirror.store.load(&local).unwrap().is_empty());
        assert_eq!(mirror.store.meta(&local).unwrap().title, "Shared plans");
        assert!(owner.reconciliation.progress.lock().unwrap()
            .get(&(conversation, "mirror-node".into())).unwrap().verified);
        assert!(mirror.reconciliation.progress.lock().unwrap()
            .get(&(local, "owner-node".into())).unwrap().verified);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn identical_ai_text_from_distinct_sources_remains_two_messages_after_repair() {
        let (root, owner, mirror, conversation) = setup();
        owner.store.append(&conversation, "human", "message", vec![], "Begin").unwrap();
        repair(&owner, &mirror, &conversation);
        let local = mirror.mirrors.lock().unwrap().map.values().next().unwrap().clone();
        let local_answer = mirror.store.append(&local, "gpt", "message", vec![], "OK").unwrap();
        let contribution = mirror.outgoing(&local_answer).unwrap();
        let owner_answer = owner.store.append(&conversation, "gpt", "message", vec![], "OK").unwrap();
        let contributed = owner.file(&packet("mirror-node", contribution), "PC").unwrap().unwrap();
        let contribution_source = format!("ev:mirror-node/{}", local_answer.id);
        assert_eq!(contributed.source_event.as_deref(), Some(contribution_source.as_str()));
        assert_ne!(owner_answer.id, contributed.id);

        repair(&owner, &mirror, &conversation);
        let answers: Vec<_> = mirror.store.load(&local).unwrap().into_iter()
            .filter(|event| event.sender == "gpt" && event.text == "OK").collect();
        assert_eq!(answers.len(), 2, "equal text is not an event identity");
        assert!(answers.iter().any(|event| event.id == local_answer.id), "retain the original local contribution");
        let owner_source = format!("ev:owner-node/{}", owner_answer.id);
        assert!(answers.iter().any(|event| event.source_event.as_deref() == Some(owner_source.as_str())),
            "the independently authored owner answer must be imported as its own source");
        assert!(mirror.mirrors.lock().unwrap().chat_pending.get(&local).is_none_or(HashSet::is_empty));
        assert!(mirror.reconciliation.progress.lock().unwrap()
            .get(&(local.clone(), "owner-node".into())).unwrap().verified);
        repair(&owner, &mirror, &conversation);
        assert_eq!(mirror.store.load(&local).unwrap().len(), 3);
        assert_eq!(owner.store.load(&conversation).unwrap().len(), 3);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_page_confirming_a_local_human_reply_settles_it_before_the_live_echo_arrives() {
        let (root, owner, mirror, conversation) = setup();
        owner.store.append(&conversation, "human", "message", vec![], "Begin").unwrap();
        repair(&owner, &mirror, &conversation);
        let local = mirror.mirrors.lock().unwrap().map.values().next().unwrap().clone();
        let (reply, _) = mirror.reply(&local, "Typed on the PC", &[]).unwrap();
        assert!(mirror.mirrors.lock().unwrap().chat_pending.get(&local)
            .is_some_and(|pending| pending.contains(&reply.id)));
        assert_eq!(mirror.sent.lock().unwrap().iter().filter(|(id, _)| id == &local).count(), 1);
        let accepted = owner.store.append_imported(&conversation, "human", "message", vec![], &reply.text,
            Some("PC".into()), Some(format!("ev:mirror-node/{}", reply.id))).unwrap();
        let echo = owner.outgoing(&accepted).unwrap();

        // Reconciliation wins the race with the ordinary live-message path.
        repair(&owner, &mirror, &conversation);
        assert_eq!(mirror.store.load(&local).unwrap().len(), 2);
        assert!(mirror.mirrors.lock().unwrap().chat_pending.get(&local).is_none_or(HashSet::is_empty));
        assert!(!mirror.sent.lock().unwrap().iter().any(|(id, _)| id == &local));
        assert!(mirror.file(&packet("owner-node", echo.clone()), "Mac").unwrap().is_none());
        assert!(mirror.file(&packet("owner-node", echo), "Mac").unwrap().is_none());
        assert_eq!(mirror.store.load(&local).unwrap().len(), 2, "a late/replayed echo cannot append another copy");
        assert!(!mirror.sent.lock().unwrap().iter().any(|(id, _)| id == &local));

        let restarted = Sync::new(mirror.store.clone(), &root.join("mirror"));
        *restarted.me.lock().unwrap() = "mirror-node".into();
        assert!(restarted.mirrors.lock().unwrap().chat_pending.get(&local).is_none_or(HashSet::is_empty));
        repair(&owner, &restarted, &conversation);
        assert!(restarted.reconciliation.progress.lock().unwrap()
            .get(&(local.clone(), "owner-node".into())).unwrap().verified);
        assert_eq!(restarted.store.load(&local).unwrap().len(), 2);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_unconfirmed_local_reply_survives_restart_and_cannot_earn_a_green_receipt() {
        let (root, owner, mirror, conversation) = setup();
        owner.store.append(&conversation, "human", "message", vec![], "Begin").unwrap();
        repair(&owner, &mirror, &conversation);
        let local = mirror.mirrors.lock().unwrap().map.values().next().unwrap().clone();
        let (reply, _) = mirror.reply(&local, "Still waiting to be admitted", &[]).unwrap();
        let restarted = Sync::new(mirror.store.clone(), &root.join("mirror"));
        *restarted.me.lock().unwrap() = "mirror-node".into();
        assert!(restarted.mirrors.lock().unwrap().chat_pending.get(&local)
            .is_some_and(|pending| pending.contains(&reply.id)), "the unresolved identity is durable");
        repair(&owner, &restarted, &conversation);
        assert!(!restarted.reconciliation.progress.lock().unwrap()
            .get(&(local.clone(), "owner-node".into())).unwrap().verified,
            "matching the owner's older prefix cannot confirm a local-only message");
        assert_eq!(restarted.store.load(&local).unwrap().len(), 2);

        owner.store.append_imported(&conversation, "human", "message", vec![], &reply.text,
            Some("PC".into()), Some(format!("ev:mirror-node/{}", reply.id))).unwrap();
        repair(&owner, &restarted, &conversation);
        assert!(restarted.mirrors.lock().unwrap().chat_pending.get(&local).is_none_or(HashSet::is_empty));
        assert!(restarted.reconciliation.progress.lock().unwrap()
            .get(&(local.clone(), "owner-node".into())).unwrap().verified);
        assert_eq!(restarted.store.load(&local).unwrap().len(), 2);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_crash_before_the_pending_receipt_is_recovered_before_an_empty_checkpoint() {
        let (root, owner, mirror, conversation) = setup();
        owner.store.append(&conversation, "human", "message", vec![], "Begin").unwrap();
        repair(&owner, &mirror, &conversation);
        let local = mirror.mirrors.lock().unwrap().map.values().next().unwrap().clone();
        // The journal write succeeded, then the process died before track_pending_chat/outbox.
        let reply = mirror.store.append(&local, "human", "message", vec![], "Not yet admitted").unwrap();
        let restarted = Sync::new(mirror.store.clone(), &root.join("mirror"));
        *restarted.me.lock().unwrap() = "mirror-node".into();
        repair(&owner, &restarted, &conversation);
        {
            let mirrors = restarted.mirrors.lock().unwrap();
            assert!(mirrors.chat_pending.get(&local).unwrap().contains(&reply.id));
            assert!(mirrors.chat_unsent.get(&local).unwrap().contains(&reply.id));
            assert_eq!(mirrors.chat_fingerprints.get(&reply.id), Some(&fingerprint("human", &reply.text)));
        }
        assert!(!restarted.reconciliation.progress.lock().unwrap()
            .get(&(local.clone(), "owner-node".into())).unwrap().verified);
        assert!(!owner.reconciliation.progress.lock().unwrap()
            .get(&(conversation.clone(), "mirror-node".into())).unwrap().verified);

        let durable = Sync::new(mirror.store.clone(), &root.join("mirror"));
        *durable.me.lock().unwrap() = "mirror-node".into();
        assert!(durable.mirrors.lock().unwrap().chat_pending.get(&local).unwrap().contains(&reply.id));
        owner.store.append_imported(&conversation, "human", "message", vec![], &reply.text,
            Some("PC".into()), Some(format!("ev:mirror-node/{}", reply.id))).unwrap();
        repair(&owner, &durable, &conversation);
        assert!(local_pending_clear(&durable, &local));
        assert!(durable.reconciliation.progress.lock().unwrap()
            .get(&(local.clone(), "owner-node".into())).unwrap().verified);
        assert_eq!(durable.store.load(&local).unwrap().len(), 2, "repair confirms the original local event, not a duplicate");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn ambiguous_history_is_not_replayed_but_new_journal_tail_is_recovered_incrementally() {
        let (root, owner, mirror, conversation) = setup();
        owner.store.append(&conversation, "human", "message", vec![], "Begin").unwrap();
        repair(&owner, &mirror, &conversation);
        let local = mirror.mirrors.lock().unwrap().map.values().next().unwrap().clone();
        let historical = mirror.store.append(&local, "gpt", "message", vec![], "Old ambiguous work").unwrap();
        {
            let mut mirrors = mirror.mirrors.lock().unwrap();
            mirrors.chat_cursors.clear();
            mirror.save(&mirrors).unwrap();
        }
        let restarted = Sync::new(mirror.store.clone(), &root.join("mirror"));
        *restarted.me.lock().unwrap() = "mirror-node".into();
        let key = format!("owner-node/{conversation}");
        assert!(recover_local_pending(&restarted, &local, &key).unwrap() > 0);
        assert_eq!(recover_local_pending(&restarted, &local, &key).unwrap(), 0, "unchanged history is not scanned again");
        let fresh = restarted.store.append(&local, "human", "message", vec![], "New since the scan").unwrap();
        assert!(recover_local_pending(&restarted, &local, &key).unwrap() > 0);
        {
            let mirrors = restarted.mirrors.lock().unwrap();
            assert!(mirrors.chat_uncertain.get(&local).unwrap().contains(&historical.id));
            assert!(!mirrors.chat_pending.get(&local).unwrap().contains(&historical.id));
            assert!(!mirrors.chat_unsent.get(&local).unwrap().contains(&historical.id));
            assert!(mirrors.chat_pending.get(&local).unwrap().contains(&fresh.id));
            assert!(mirrors.chat_unsent.get(&local).unwrap().contains(&fresh.id));
        }
        repair(&owner, &restarted, &conversation);
        assert!(!restarted.reconciliation.progress.lock().unwrap()
            .get(&(local.clone(), "owner-node".into())).unwrap().verified);
        let durable = Sync::new(mirror.store.clone(), &root.join("mirror"));
        assert!(durable.mirrors.lock().unwrap().chat_uncertain.get(&local).unwrap().contains(&historical.id));
        assert_eq!(owner.store.load(&conversation).unwrap().len(), 1, "recovery never replays ambiguous old council turns");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_incomplete_local_tail_is_revisited_when_its_newline_arrives() {
        use std::io::Write;
        let (root, owner, mirror, conversation) = setup();
        owner.store.append(&conversation, "human", "message", vec![], "Begin").unwrap();
        repair(&owner, &mirror, &conversation);
        let local = mirror.mirrors.lock().unwrap().map.values().next().unwrap().clone();
        let reply = mirror.store.append(&local, "human", "message", vec![], "Interrupted receipt").unwrap();
        let path = mirror.store.dir().join(format!("{local}.jsonl"));
        let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_len(file.metadata().unwrap().len() - 1).unwrap();
        drop(file);
        let restarted = Sync::new(mirror.store.clone(), &root.join("mirror"));
        *restarted.me.lock().unwrap() = "mirror-node".into();
        let key = format!("owner-node/{conversation}");
        recover_local_pending(&restarted, &local, &key).unwrap();
        assert!(local_pending_clear(&restarted, &local), "a partial line is not a durable local event");
        let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(b"\n").unwrap();
        drop(file);
        assert!(recover_local_pending(&restarted, &local, &key).unwrap() > 0);
        assert!(restarted.mirrors.lock().unwrap().chat_pending.get(&local).unwrap().contains(&reply.id));
        assert_eq!(recover_local_pending(&restarted, &local, &key).unwrap(), 0);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn proven_local_sources_repair_missing_descriptors_and_stale_pending_markers() {
        let (root, owner, mirror, conversation) = setup();
        owner.store.append(&conversation, "human", "message", vec![], "Begin").unwrap();
        repair(&owner, &mirror, &conversation);
        let local = mirror.mirrors.lock().unwrap().map.values().next().unwrap().clone();
        let (reply, _) = mirror.reply(&local, "Already admitted", &[]).unwrap();
        let source = format!("ev:mirror-node/{}", reply.id);
        owner.store.append_imported(&conversation, "human", "message", vec![], &reply.text,
            Some("PC".into()), Some(source.clone())).unwrap();
        {
            let mut mirrors = mirror.mirrors.lock().unwrap();
            mirrors.filed.insert(source);
            mirrors.chat_fingerprints.remove(&reply.id);
            mirrors.chat_unsent.entry(local.clone()).or_default().insert(reply.id.clone());
            mirror.save(&mirrors).unwrap();
        }
        let restarted = Sync::new(mirror.store.clone(), &root.join("mirror"));
        *restarted.me.lock().unwrap() = "mirror-node".into();
        recover_local_pending(&restarted, &local, &format!("owner-node/{conversation}")).unwrap();
        assert!(local_pending_clear(&restarted, &local));
        {
            let mirrors = restarted.mirrors.lock().unwrap();
            assert!(mirrors.chat_confirmed.contains(&reply.id));
            assert!(mirrors.chat_unsent.get(&local).unwrap().is_empty());
            assert_eq!(mirrors.chat_fingerprints.get(&reply.id), Some(&fingerprint("human", &reply.text)));
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn legacy_mirror_activity_timestamps_do_not_override_canonical_or_explicit_titles() {
        let (root, owner, mirror, conversation) = setup();
        owner.store.append(&conversation, "human", "message", vec![], "Begin").unwrap();
        repair(&owner, &mirror, &conversation);
        let local = mirror.mirrors.lock().unwrap().map.values().next().unwrap().clone();
        let canonical = owner.store.meta(&conversation).unwrap();
        let mut legacy = mirror.store.meta(&local).unwrap();
        legacy.title = format!("{} (PC)", canonical.title);
        legacy.title_version = None;
        legacy.updated = canonical.updated.saturating_add(60_000);
        std::fs::write(mirror.store.dir().join(format!("{local}.json")), serde_json::to_vec(&legacy).unwrap()).unwrap();
        repair(&owner, &mirror, &conversation);
        assert_eq!(mirror.store.meta(&local).unwrap().title, canonical.title);
        assert_eq!(mirror.store.meta(&local).unwrap().updated, legacy.updated,
            "title authority is independent of conversation activity order");
        assert!(mirror.store.meta(&local).unwrap().title_version.is_none());

        let explicit = mirror.store.rename(&local, "Explicit title chosen on the PC").unwrap();
        assert!(explicit.title_version.is_some());
        repair(&owner, &mirror, &conversation);
        assert_eq!(owner.store.meta(&conversation).unwrap().title, explicit.title);
        assert_eq!(owner.store.meta(&conversation).unwrap().title_version, explicit.title_version);
        assert_eq!(mirror.store.meta(&local).unwrap().title_version, explicit.title_version);
        std::fs::remove_dir_all(root).unwrap();
    }

    fn repair_until_error(owner: &Sync, mirror: &Sync, conversation: &str) -> String {
        let mut probe = Frame::new("chat_sync_probe", owner.store.meta(conversation).unwrap(),
            uuid::Uuid::new_v4().to_string(), owner.store.last_seq(conversation));
        probe.retracted = owner.retracted_sources(conversation, "mirror-node", MAX_RETRACTED);
        progress(owner, conversation, "mirror-node", &probe, 1, false, owner.reconciliation.epoch(conversation));
        let mut pending = VecDeque::from([(true, probe.value().unwrap())]);
        for _ in 0..20 {
            let Some((to_mirror, value)) = pending.pop_front() else { break };
            let (receiver, sender) = if to_mirror { (mirror, "owner-node") } else { (owner, "mirror-node") };
            if let Err(error) = receive(receiver, &packet(sender, value), "PC", 1, |response| {
                pending.push_back((!to_mirror, response)); Ok(())
            }) { return error; }
        }
        panic!("the divergent checkpoint must fail rather than acknowledge synchronization");
    }

    #[test]
    fn messages_beyond_the_old_text_cap_are_complete_or_leave_the_checkpoint_unverified() {
        let (root, owner, mirror, conversation) = setup();
        let text = format!("{} retained tail", "x".repeat(MAX_TEXT + 17));
        owner.store.append(&conversation, "human", "message", vec![], &text).unwrap();
        repair(&owner, &mirror, &conversation);
        let local = mirror.mirrors.lock().unwrap().map.values().next().unwrap().clone();
        assert_eq!(mirror.store.load(&local).unwrap()[0].text, text);
        owner.store.append(&conversation, "gpt", "message", vec![], &"x".repeat(PAGE_BYTES + 32 * 1024)).unwrap();
        assert!(repair_until_error(&owner, &mirror, &conversation).contains("byte limit"));
        assert_eq!(mirror.store.load(&local).unwrap().len(), 1, "a too-large event is never truncated into the journal");
        assert_eq!(mirror.mirrors.lock().unwrap().chat_cursors.values().next().unwrap().through, 1);
        assert!(!mirror.reconciliation.progress.lock().unwrap().get(&(local, "owner-node".into())).unwrap().verified);
        assert!(!owner.reconciliation.progress.lock().unwrap().get(&(conversation, "mirror-node".into())).unwrap().verified);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_already_truncated_legacy_copy_cannot_acknowledge_the_original_source_as_equal() {
        let (root, owner, mirror, conversation) = setup();
        let text = format!("{} original tail", "x".repeat(MAX_TEXT + 17));
        let original = owner.store.append(&conversation, "human", "message", vec![], &text).unwrap();
        let truncated = mirror.file(&packet("owner-node", owner.outgoing(&original).unwrap()), "PC").unwrap().unwrap();
        assert_ne!(truncated.text, original.text, "this fixture exercises the previous live-copy text cap");
        assert_eq!(truncated.source_event, Some(format!("ev:owner-node/{}", original.id)));
        assert!(repair_until_error(&owner, &mirror, &conversation).contains("identity changed its message"));
        let kept = mirror.store.load(&truncated.conversation).unwrap();
        assert_eq!(kept, vec![truncated.clone()], "repair cannot discard or silently overwrite append-only history");
        assert!(!mirror.reconciliation.progress.lock().unwrap().get(&(truncated.conversation, "owner-node".into())).unwrap().verified);
        assert!(!owner.reconciliation.progress.lock().unwrap().get(&(conversation, "mirror-node".into())).unwrap().verified);
        std::fs::remove_dir_all(root).unwrap();
    }

    fn attached(owner: &Sync, conversation: &str, name: &str, bytes: &[u8]) -> Event {
        let file = crate::attach::save(&owner.store.files_dir(conversation), name, bytes).unwrap();
        owner.store.append_with_attachments(conversation, vec![], "Historical file", vec![file]).unwrap()
    }

    #[test]
    fn replayed_file_repairs_publish_before_a_later_manifest_error() {
        for declared_omission in [false, true] {
            let (root, owner, mirror, conversation) = setup();
            attached(&owner, &conversation, "first.txt", b"Repair before the later error");
            attached(&owner, &conversation, "second.txt", b"Retain the second file");
            let sent = repair(&owner, &mirror, &conversation);
            let local = mirror.mirrors.lock().unwrap().map.values().next().unwrap().clone();
            let before = mirror.store.load(&local).unwrap();
            let log = mirror.store.dir().join(format!("{local}.jsonl"));
            let journal = std::fs::read(&log).unwrap();

            // Force the first replayed item to repair its already-known file.
            std::fs::remove_file(&before[0].attachments[0].path).unwrap();
            for chunk in sent.iter().filter(|frame| frame["kind"] == "attachment_chunk") {
                mirror.file(&packet("owner-node", chunk.clone()), "Mac").unwrap();
            }

            // One attached item passes the frame limit. The following item
            // either declares omitted files or incorrectly claims none exist.
            let mut pages = sent.iter()
                .filter(|frame| frame["kind"] == "chat_sync_page").cloned();
            let mut page: Frame = serde_json::from_value(pages.next().unwrap()).unwrap();
            let mut tail: Frame = serde_json::from_value(pages.next().unwrap()).unwrap();
            assert!(pages.next().is_none());
            page.through = tail.through;
            page.complete = tail.complete;
            let mut omitted = tail.events.pop().unwrap();
            omitted.attachments.clear();
            omitted.attachments_omitted = if declared_omission { 1 } else { 0 };
            page.events.push(omitted);

            let mut observed = Vec::new();
            let mut batches = 0;
            let error = receive_with_history(
                &mirror, &packet("owner-node", page.value().unwrap()), "Mac", 1, crate::store::now_ms(),
                |_| Ok(()),
                |events| {
                    assert!(mirror.reconciliation.receiving.try_lock().is_ok(),
                        "publication must release the receiving lock");
                    assert!(mirror.mirrors.try_lock().is_ok(),
                        "publication must release the mirrors lock");
                    batches += 1;
                    observed.extend(events);
                },
            ).unwrap_err();

            let expected = if declared_omission {
                "attachment manifest is incomplete"
            } else {
                "owner omitted files"
            };
            assert!(error.contains(expected), "{error}");
            let saved = mirror.store.load(&local).unwrap();
            assert_eq!(saved.len(), 2);
            assert_eq!(batches, 1);
            assert_eq!(observed, vec![saved[0].clone()],
                "the earlier committed repair must publish despite the later error");
            assert_eq!(saved[0].id, before[0].id);
            assert_eq!(saved[1], before[1]);
            assert_eq!(std::fs::read(&saved[0].attachments[0].path).unwrap(),
                b"Repair before the later error");
            assert_eq!(std::fs::read(&log).unwrap(), journal,
                "attachment repair must preserve the append-only journal");
            std::fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn historical_files_arrive_in_bounded_pages_and_replay_without_duplicate_messages_or_files() {
        let (root, owner, mirror, conversation) = setup();
        attached(&owner, &conversation, "first.txt", b"First historical bytes");
        attached(&owner, &conversation, "second.txt", b"Second historical bytes");
        let sent = repair(&owner, &mirror, &conversation);
        let local = mirror.mirrors.lock().unwrap().map.values().next().unwrap().clone();
        let events = mirror.store.load(&local).unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(std::fs::read(&events[0].attachments[0].path).unwrap(), b"First historical bytes");
        assert_eq!(std::fs::read(&events[1].attachments[0].path).unwrap(), b"Second historical bytes");
        let pages: Vec<_> = sent.iter().filter(|frame| frame["kind"] == "chat_sync_page").collect();
        assert_eq!(pages.len(), 2);
        assert!(pages.iter().all(|page| page["events"].as_array().unwrap().len() == 1));
        let log = mirror.store.dir().join(format!("{local}.jsonl"));
        let before = std::fs::read(&log).unwrap();
        for chunk in sent.iter().filter(|frame| frame["kind"] == "attachment_chunk") {
            mirror.file(&packet("owner-node", chunk.clone()), "Mac").unwrap();
        }
        for page in pages {
            receive(&mirror, &packet("owner-node", page.clone()), "Mac", 1, |_| Ok(())).unwrap();
        }
        assert_eq!(mirror.store.load(&local).unwrap(), events);
        assert_eq!(std::fs::read(log).unwrap(), before);
        assert!(mirror.reconciliation.progress.lock().unwrap().get(&(local, "owner-node".into())).unwrap().verified);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn ordering_upgrade_repairs_acknowledged_messages_without_rewriting_the_log() {
        let (root, owner, mirror, conversation) = setup();
        let mut owner_events = Vec::new();
        for (id, time, text) in [("b", 300, "A"), ("z", 0, "Z1"), ("y", 0, "Z2"), ("a", 300, "B")] {
            let mut event = owner.store.append(&conversation, "human", "message", vec![], text).unwrap();
            event.id = id.into();
            event.ts = time;
            owner_events.push(event);
        }
        let journal = owner_events.iter().map(|event| serde_json::to_string(event).unwrap() + "\n").collect::<String>();
        std::fs::write(owner.store.dir().join(format!("{conversation}.jsonl")), journal).unwrap();

        // Old live delivery stamps its own arrival time. Its persisted source IDs are still valid.
        for index in [2, 3, 1, 0] {
            let mut payload = owner.outgoing(&owner_events[index]).unwrap();
            payload.as_object_mut().unwrap().remove("source_order");
            mirror.file(&packet("owner-node", payload), "Mac").unwrap();
        }
        repair(&owner, &mirror, &conversation);
        let key = format!("owner-node/{conversation}");
        let local = mirror.mirrors.lock().unwrap().map[&key].clone();
        assert_eq!(mirror.mirrors.lock().unwrap().chat_cursors[&key].through, 4);
        let journal_path = mirror.store.dir().join(format!("{local}.jsonl"));
        let bytes = std::fs::read(&journal_path).unwrap();
        let ids = |sync: &Sync| sync.store.load(&local).unwrap().iter().map(|event| event.id.clone()).collect::<Vec<_>>();
        let before_ids = ids(&mirror);
        let ordered = |sync: &Sync| {
            let mut events = sync.store.load(&local).unwrap();
            crate::store::order_chronologically(&mut events);
            events.into_iter().map(|event| event.text).collect::<Vec<_>>()
        };
        assert_ne!(ordered(&mirror), ["B", "A", "Z1", "Z2"]);

        let reopened = Sync::new(mirror.store.clone(), &root.join("mirror"));
        *reopened.me.lock().unwrap() = "mirror-node".into();
        reopened.store.fail_next_ordering_write();
        let mut acknowledged_failed_write = false;
        let failure = repair_with_history(&owner, &reopened, &conversation, |frame| {
            if frame["kind"] == "chat_sync_probe" { frame["ordering_v1_revision"] = 0.into(); }
            if frame["kind"] == "chat_sync_ack" { acknowledged_failed_write = true; }
            true
        }, |_| {}).unwrap_err();
        assert!(failure.contains("source-order write failed"));
        assert!(!acknowledged_failed_write);
        assert!(reopened.store.ordering(&local).unwrap().is_empty());
        {
            let state = reopened.mirrors.lock().unwrap();
            assert_eq!(state.chat_cursors[&key].through, 4);
            assert_eq!(state.chat_cursors[&key].ordering_through, 0);
        }

        let mut announced = Vec::new();
        let mut dropped_ack = false;
        let sent = repair_with_history(&owner, &reopened, &conversation, |frame| {
            if frame["kind"] == "chat_sync_probe" { frame["ordering_v1_revision"] = 0.into(); }
            if frame["kind"] == "chat_sync_ack" {
                assert_eq!(ordered(&reopened), ["B", "A", "Z1", "Z2"]);
                assert_eq!(reopened.mirrors.lock().unwrap().chat_cursors[&key].ordering_through, 4);
                dropped_ack = true;
                return false; // The owner never sees this ACK, but the mirror already saved the repair.
            }
            true
        }, |events| announced.extend(events)).unwrap();
        let first = sent.iter().find(|frame| frame["kind"] == "chat_sync_request").unwrap();
        assert_eq!(first["after"], 0, "an acknowledged legacy cursor must still replay ordering");
        assert!(dropped_ack, "the fixture must interrupt after the repair is durable");
        assert_eq!(announced.len(), 4);
        assert_eq!(ids(&reopened), before_ids);
        assert_eq!(std::fs::read(&journal_path).unwrap(), bytes);

        let restarted = Sync::new(mirror.store.clone(), &root.join("mirror"));
        *restarted.me.lock().unwrap() = "mirror-node".into();
        assert_eq!(ordered(&restarted), ["B", "A", "Z1", "Z2"]);
        let retry = repair_with(&owner, &restarted, &conversation, |frame| {
            if frame["kind"] == "chat_sync_probe" { frame["ordering_v1_revision"] = 0.into(); }
            true
        }).unwrap();
        assert!(retry.iter().any(|frame| frame["kind"] == "chat_sync_request" && frame["after"] == 4));
        assert!(retry.iter().any(|frame| frame["kind"] == "chat_sync_ack" && frame["complete"] == true));
        repair(&owner, &restarted, &conversation); // an older peer cannot clear the ordering checkpoint
        let sent = repair_with(&owner, &restarted, &conversation, |frame| {
            if frame["kind"] == "chat_sync_probe" { frame["ordering_v1_revision"] = 1.into(); }
            if frame["kind"] == "chat_sync_page" {
                for item in frame["events"].as_array_mut().unwrap() {
                    item.as_object_mut().unwrap().remove("source_order");
                }
            }
            true
        }).unwrap();
        assert!(sent.iter().any(|frame| frame["kind"] == "chat_sync_page" && frame["events"].as_array().is_some_and(|events| events.len() == 4)));
        assert_eq!(ordered(&restarted), ["B", "A", "Z1", "Z2"]);
        assert_eq!(ids(&restarted), before_ids);
        assert_eq!(std::fs::read(&journal_path).unwrap(), bytes);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_legacy_mirror_can_acknowledge_an_upgraded_owners_probe() {
        let (root, owner, mirror, conversation) = setup();
        owner.store.append(&conversation, "human", "message", vec![], "legacy").unwrap();
        let mut probe = Frame::new("chat_sync_probe", owner.store.meta(&conversation).unwrap(), "mixed".into(), 1);
        probe.ordering_revision = Some(0);
        progress(&owner, &conversation, "mirror-node", &probe, 1, false, owner.reconciliation.epoch(&conversation));

        let mut old_wire = probe.value().unwrap();
        old_wire.as_object_mut().unwrap().remove("ordering_v1_revision");
        let pass = |receiver: &Sync, sender: &str, value: Value| {
            let mut response = None;
            receive(receiver, &packet(sender, value), sender, 1, |frame| {
                response = Some(frame);
                Ok(())
            }).unwrap();
            response
        };
        let request = pass(&mirror, "owner-node", old_wire).unwrap();
        assert!(request.get("ordering_v1_revision").is_none());
        let page = pass(&owner, "mirror-node", request).unwrap();
        assert!(page.get("ordering_v1_revision").is_none());
        let ack = pass(&mirror, "owner-node", page).unwrap();
        assert!(ack.get("ordering_v1_revision").is_none());
        assert!(ack["complete"].as_bool().unwrap());
        assert!(pass(&owner, "mirror-node", ack).is_none());
        assert!(owner.reconciliation.progress.lock().unwrap().get(&(conversation, "mirror-node".into())).unwrap().verified);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn unreadable_owner_ordering_does_not_block_legacy_catch_up() {
        let (root, owner, mirror, conversation) = setup();
        owner.store.append(&conversation, "human", "message", vec![], "legacy").unwrap();
        repair(&owner, &mirror, &conversation);
        let key = format!("owner-node/{conversation}");
        let local = mirror.mirrors.lock().unwrap().map[&key].clone();
        std::fs::write(owner.store.dir().join(format!("{conversation}.source-order.json")), b"invalid JSON").unwrap();
        owner.store.append(&conversation, "human", "message", vec![], "missed").unwrap();

        let sent = repair(&owner, &mirror, &conversation);
        assert!(sent.iter().all(|frame| frame.get("ordering_v1_revision").is_none()));
        let events = mirror.store.load(&local).unwrap();
        assert_eq!(events.iter().map(|event| event.text.as_str()).collect::<Vec<_>>(), ["legacy", "missed"]);
        let state = mirror.mirrors.lock().unwrap();
        assert_eq!(state.chat_cursors[&key].through, 2);
        assert_eq!(state.chat_cursors[&key].ordering_through, 0);
        drop(state);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_relay_replays_newly_learned_order_at_the_same_message_checkpoint() {
        let (root, relay, mirror, conversation) = setup();
        let import = |text, source, time| {
            match relay.store.import_once_at(&conversation, "human", "message", vec![], text,
                Some("Origin".into()), source, None, Some(time), || Ok(vec![])).unwrap()
            {
                crate::store::ImportResult::Inserted(event) => event,
                _ => panic!("test event must be new"),
            }
        };
        import("A", "ev:origin/b", 300);
        import("B", "ev:origin/a", 400);
        let zero = import("Z", "ev:origin/z", 20_000);

        let reconnect = |revision: u64| {
            repair_with(&relay, &mirror, &conversation, |frame| {
                if frame["kind"] == "chat_sync_probe" { frame["ordering_v1_revision"] = revision.into(); }
                true
            }).unwrap()
        };
        reconnect(0);
        let key = format!("owner-node/{conversation}");
        let local = mirror.mirrors.lock().unwrap().map[&key].clone();
        let ordered = || {
            let mut events = mirror.store.load(&local).unwrap();
            crate::store::order_chronologically(&mut events);
            events.into_iter().map(|event| event.text).collect::<Vec<_>>()
        };
        assert_eq!(ordered(), ["A", "B", "Z"]);
        assert_eq!(mirror.mirrors.lock().unwrap().chat_cursors[&key].ordering_through, 3);
        let mirror_file = mirror.store.dir().join(format!("{local}.jsonl"));
        let bytes = std::fs::read(&mirror_file).unwrap();

        let anchor = crate::store::OrderAnchor { source: "ev:origin/b".into(), time: 300 };
        relay.store.repair_ordering(&conversation, vec![(zero, SourceOrder { time: 0, anchor: Some(anchor), run: 1 })]).unwrap();
        let revision = relay.store.ordering(&conversation).unwrap().len() as u64;
        assert_eq!(revision, 1);
        let sent = reconnect(revision);
        let request = sent.iter().find(|frame| frame["kind"] == "chat_sync_request").unwrap();
        assert_eq!(request["after"], 0);
        assert_eq!(request["target"], 3, "no new message was added at the relay");
        assert_eq!(ordered(), ["A", "Z", "B"]);
        assert_eq!(std::fs::read(mirror_file).unwrap(), bytes, "repair updates existing IDs only");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_future_zero_anchor_keeps_reading_pages_without_acknowledging_order() {
        let (root, relay, mirror, conversation) = setup();
        let relay_now = crate::store::now_ms();
        let mirror_now = relay_now - 60_000;
        let anchor_time = relay_now + 24 * 60 * 60 * 1000 - 30_000;
        let import = |text, source, time| {
            match relay.store.import_once_at(&conversation, "human", "message", vec![], text,
                Some("Origin".into()), source, None, Some(time), || Ok(vec![])).unwrap()
            {
                crate::store::ImportResult::Inserted(event) => event,
                _ => panic!("test event must be new"),
            }
        };
        let file = crate::attach::save(&relay.store.files_dir(&conversation), "zero.txt", b"Force a page boundary").unwrap();
        let crate::store::ImportResult::Inserted(zero) = relay.store.import_once_at(
            &conversation, "human", "message", vec![], "Z", Some("Origin".into()),
            "ev:origin/z", None, Some(0), || Ok(vec![file]),
        ).unwrap() else { panic!("test event must be new") };
        import("A", "ev:origin/a", relay_now - 300);
        import("B", "ev:origin/b", relay_now - 100);
        assert_eq!(zero.ts, 0);
        repair(&relay, &mirror, &conversation);
        let key = format!("owner-node/{conversation}");
        let local = mirror.mirrors.lock().unwrap().map[&key].clone();
        let transcript = |store: &Store| {
            let mut events = store.load(&local).unwrap();
            crate::store::order_chronologically(&mut events);
            events
        };
        let ids = |events: &[Event]| events.iter().map(|event| event.id.clone()).collect::<HashSet<_>>();
        let words = |events: &[Event]| events.iter().map(|event| event.text.clone()).collect::<Vec<_>>();
        let prior = transcript(&mirror.store);
        assert_eq!(words(&prior), ["Z", "A", "B"]);
        let zero_id = prior[0].id.clone();

        // The original anchor can be absent from a relay's visible journal (for example, retracted).
        let anchor = crate::store::OrderAnchor { source: "ev:origin/historical-anchor".into(), time: anchor_time };
        let order = SourceOrder { time: 0, anchor: Some(anchor), run: 1 };
        assert!(order.valid());
        relay.store.repair_ordering(&conversation, vec![(zero, order.clone())]).unwrap();
        import("missed", "ev:origin/missed", relay_now);

        let round_trip = |receiver: &Sync, session, clock, request_id: &str, visible: &mut Vec<Event>| {
            let mut probe = Frame::new("chat_sync_probe", relay.store.meta(&conversation).unwrap(),
                request_id.into(), relay.store.last_seq(&conversation));
            probe.ordering_revision = Some(relay.store.ordering(&conversation).unwrap().len() as u64);
            progress(&relay, &conversation, "mirror-node", &probe, session, false, relay.reconciliation.epoch(&conversation));
            let mut to_mirror = VecDeque::from([probe.value().unwrap()]);
            let mut pages = Vec::new();
            let mut ack = None;
            while let Some(payload) = to_mirror.pop_front() {
                if payload["kind"] == "attachment_chunk" {
                    receiver.file(&packet("owner-node", payload), "Mac").unwrap();
                    continue;
                }
                if payload["kind"] == "chat_sync_page" { pages.push(payload.clone()); }
                receive_with_history(receiver, &packet("owner-node", payload), "Mac", session,
                    clock, |response| {
                        if response["kind"] == "chat_sync_ack" { ack = Some(response.clone()); }
                        if response["kind"] == "chat_sync_request" && pages.is_empty() {
                            assert_eq!(response["after"], 0, "retry starts at the durable ordering checkpoint");
                        }
                        receive(&relay, &packet("mirror-node", response), "PC", session, |payload| {
                            to_mirror.push_back(payload);
                            Ok(())
                        })?;
                        Ok(())
                    }, |events| visible.extend(events)).unwrap();
                assert!(pages.len() <= 2, "must finish the paginated request");
            }
            assert_eq!(pages.len(), 2);
            assert_eq!(pages[0]["events"][0]["text"], "Z");
            assert_eq!(pages[0]["events"][0]["source_order"]["anchor"]["time"], anchor_time);
            assert!(pages[1]["events"].as_array().unwrap().iter().any(|item| item["text"] == "missed"));
            if ack.is_none() {
                // A replay of the final clean page cannot acknowledge the early deferred hint.
                receive_with_history(receiver, &packet("owner-node", pages.pop().unwrap()), "Mac", session,
                    clock, |_| panic!("a deferred revision must not be acknowledged"), |events| visible.extend(events)).unwrap();
            }
            ack
        };

        let mut visible = Vec::new();
        assert!(round_trip(&mirror, 7, mirror_now, "before-restart", &mut visible).is_none());
        assert_eq!(words(&visible), ["missed"]);
        let stored = Arc::new(Store::new(mirror.store.dir().to_path_buf()).unwrap());
        let saved = transcript(&stored);
        assert_eq!(words(&saved), ["Z", "A", "B", "missed"]);
        let first_ids = ids(&saved);
        assert!(ids(&prior).is_subset(&first_ids));
        assert_eq!(saved[0].id, zero_id);
        assert!(saved[0].source_order.is_none());
        let reopened = Sync::new(stored.clone(), &root.join("mirror"));
        *reopened.me.lock().unwrap() = "mirror-node".into();
        assert_eq!(reopened.mirrors.lock().unwrap().chat_cursors[&key].through, 4);
        assert_eq!(reopened.mirrors.lock().unwrap().chat_cursors[&key].ordering_through, 0);
        assert!(!relay.reconciliation.progress.lock().unwrap()[&(conversation.clone(), "mirror-node".into())].verified);

        visible.clear();
        assert!(round_trip(&reopened, 8, mirror_now, "after-restart", &mut visible).is_none());
        assert!(visible.is_empty(), "a restarted retry cannot append the missed message again");
        assert_eq!(transcript(&stored), saved);
        assert_eq!(reopened.mirrors.lock().unwrap().chat_cursors[&key].ordering_through, 0);
        let ack = round_trip(&reopened, 8, relay_now, "after-clock-correction", &mut visible).unwrap();
        assert_eq!(ack["kind"], "chat_sync_ack");
        assert_eq!(ack["complete"], true);
        assert_eq!(ack["ordering_v1_revision"], 1);
        assert_eq!(ack["through"], 4);
        assert_eq!(words(&visible), ["Z"]);
        assert_eq!(visible[0].id, zero_id);
        assert_eq!(visible[0].source_order.as_ref(), Some(&order));
        let saved = transcript(&stored);
        assert_eq!(words(&saved), ["A", "B", "missed", "Z"]);
        assert_eq!(ids(&saved), first_ids);
        assert_eq!(saved[3], visible[0]);
        let reopened = Sync::new(stored.clone(), &root.join("mirror"));
        assert_eq!(reopened.mirrors.lock().unwrap().chat_cursors[&key].ordering_through, 4);
        assert!(relay.reconciliation.progress.lock().unwrap()[&(conversation, "mirror-node".into())].verified);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn old_text_only_checkpoints_repair_existing_event_files_through_the_sidecar() {
        let (root, owner, mirror, conversation) = setup();
        let original = attached(&owner, &conversation, "legacy.txt", b"Files omitted by old history");
        let history = owner.history(&conversation, None, "old-history").unwrap();
        let old = mirror.file(&packet("owner-node", history), "Mac").unwrap().unwrap();
        assert!(old.attachments.is_empty());
        let local = old.conversation.clone();
        {
            let mut mirrors = mirror.mirrors.lock().unwrap();
            mirrors.chat_cursors.insert(format!("owner-node/{conversation}"), Cursor {
                through: original.seq, local_seq: old.seq, high_water: original.seq, ..Cursor::default()
            });
            mirror.save(&mirrors).unwrap();
        }
        let log = mirror.store.dir().join(format!("{local}.jsonl"));
        let before = std::fs::read(&log).unwrap();
        let sent = repair(&owner, &mirror, &conversation);
        let first = sent.iter().find(|frame| frame["kind"] == "chat_sync_page").unwrap();
        assert_eq!(first["after"], 0, "the old text-only checkpoint must revisit its manifests");
        let saved = mirror.store.load(&local).unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].id, old.id);
        assert_eq!(std::fs::read(&saved[0].attachments[0].path).unwrap(), b"Files omitted by old history");
        assert_eq!(std::fs::read(&log).unwrap(), before, "repair does not rewrite append-only history");
        std::fs::remove_file(&saved[0].attachments[0].path).unwrap();
        let restarted = Sync::new(mirror.store.clone(), &root.join("mirror"));
        *restarted.me.lock().unwrap() = "mirror-node".into();
        repair(&owner, &restarted, &conversation);
        let restored = restarted.store.load(&local).unwrap();
        assert_eq!(restored[0].id, old.id);
        assert_eq!(std::fs::read(&restored[0].attachments[0].path).unwrap(), b"Files omitted by old history");
        assert_eq!(std::fs::read(log).unwrap(), before);
        assert!(restarted.reconciliation.progress.lock().unwrap().get(&(local, "owner-node".into())).unwrap().verified);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn restarting_rechecks_every_attachment_page_before_acknowledging_the_old_target() {
        let (root, owner, mirror, conversation) = setup();
        attached(&owner, &conversation, "first.txt", b"First page still present");
        attached(&owner, &conversation, "second.txt", b"Second page must return");
        repair(&owner, &mirror, &conversation);
        let local = mirror.mirrors.lock().unwrap().map.values().next().unwrap().clone();
        let original = mirror.store.load(&local).unwrap();
        let log = mirror.store.dir().join(format!("{local}.jsonl"));
        let before = std::fs::read(&log).unwrap();
        let missing = original[1].attachments[0].path.clone();
        std::fs::remove_file(&missing).unwrap();
        let restarted = Sync::new(mirror.store.clone(), &root.join("mirror"));
        *restarted.me.lock().unwrap() = "mirror-node".into();
        let key = format!("owner-node/{conversation}");
        let mut pages = 0;
        // repair_with deliberately reuses session generation 1 after constructing a new Sync.
        let sent = repair_with(&owner, &restarted, &conversation, |frame| {
            if frame["kind"] == "chat_sync_page" {
                let cursor = restarted.mirrors.lock().unwrap().chat_cursors.get(&key).unwrap().clone();
                assert_eq!(cursor.through, pages, "old progress cannot skip an unverified file page");
                assert_eq!(cursor.local_seq, original.last().unwrap().seq, "keep the local admission baseline");
                assert_eq!(cursor.high_water, 2, "keep the owner's high-water evidence");
                assert!(!restarted.reconciliation.progress.lock().unwrap()
                    .get(&(local.clone(), "owner-node".into())).unwrap().verified);
                assert!(!owner.reconciliation.progress.lock().unwrap()
                    .get(&(conversation.clone(), "mirror-node".into())).unwrap().verified);
                if pages == 0 {
                    let durable = Sync::new(mirror.store.clone(), &root.join("mirror"));
                    assert_eq!(durable.mirrors.lock().unwrap().chat_cursors.get(&key).unwrap().through, 0,
                        "the reset must reach disk before the first page is dispatched");
                }
                assert!(!std::path::Path::new(&missing).exists(), "the second file is not restored by the first page");
                pages += 1;
            }
            true
        }).unwrap();
        assert_eq!(pages, 2);
        assert_eq!(sent.iter().find(|frame| frame["kind"] == "chat_sync_request").unwrap()["after"], 0);
        let restored = restarted.store.load(&local).unwrap();
        assert_eq!(restored.iter().map(|event| &event.id).collect::<Vec<_>>(), original.iter().map(|event| &event.id).collect::<Vec<_>>());
        assert_eq!(std::fs::read(&restored[1].attachments[0].path).unwrap(), b"Second page must return");
        assert_eq!(std::fs::read(log).unwrap(), before);
        assert!(restarted.reconciliation.progress.lock().unwrap().get(&(local, "owner-node".into())).unwrap().verified);
        assert!(owner.reconciliation.progress.lock().unwrap().get(&(conversation, "mirror-node".into())).unwrap().verified);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn incomplete_or_corrupted_file_chunks_never_advance_the_checkpoint_and_can_retry() {
        for failure in 0..3 {
            let (root, owner, mirror, conversation) = setup();
            attached(&owner, &conversation, "retry.txt", b"Hash-checked historical bytes");
            let mut changed = false;
            let error = repair_with(&owner, &mirror, &conversation, |frame| {
                if failure == 2 && frame["kind"] == "chat_sync_page" {
                    frame["events"][0]["attachments_omitted"] = Value::from(1u64);
                }
                if frame["kind"] != "attachment_chunk" { return true; }
                if failure == 0 { return false; }
                if failure == 1 && !changed {
                    changed = true;
                    let data = frame["attachment_chunk"]["data"].as_str().unwrap();
                    let replacement = if data.starts_with('A') { "B" } else { "A" };
                    let data = format!("{replacement}{}", &data[1..]);
                    frame["attachment_chunk"]["data"] = Value::String(data);
                }
                true
            }).unwrap_err();
            assert!(error.contains("incomplete") || error.contains("integrity"), "{error}");
            let local = mirror.mirrors.lock().unwrap().map.values().next().unwrap().clone();
            assert!(mirror.store.load(&local).unwrap().is_empty());
            assert!(mirror.mirrors.lock().unwrap().chat_cursors.values().all(|cursor| cursor.through == 0));
            assert!(!mirror.reconciliation.progress.lock().unwrap().get(&(local.clone(), "owner-node".into())).unwrap().verified);
            assert!(!owner.reconciliation.progress.lock().unwrap().get(&(conversation.clone(), "mirror-node".into())).unwrap().verified);
            repair(&owner, &mirror, &conversation);
            let events = mirror.store.load(&local).unwrap();
            assert_eq!(events.len(), 1);
            assert_eq!(std::fs::read(&events[0].attachments[0].path).unwrap(), b"Hash-checked historical bytes");
            std::fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn an_omitted_or_oversized_owner_file_keeps_both_chats_unverified() {
        for oversize in [false, true] {
            let (root, owner, mirror, conversation) = setup();
            let event = attached(&owner, &conversation, "unavailable.txt", b"Required bytes");
            if oversize {
                let file = std::fs::OpenOptions::new().write(true).open(&event.attachments[0].path).unwrap();
                file.set_len(MAX_SYNC_ATTACHMENT_BYTES as u64 + 1).unwrap();
            } else {
                std::fs::remove_file(&event.attachments[0].path).unwrap();
            }
            let error = repair_with(&owner, &mirror, &conversation, |_| true).unwrap_err();
            assert!(error.contains("missing") || error.contains("transfer limit"), "{error}");
            assert!(!owner.reconciliation.progress.lock().unwrap().get(&(conversation, "mirror-node".into())).unwrap().verified);
            assert!(mirror.reconciliation.progress.lock().unwrap().values().all(|receipt| !receipt.verified));
            std::fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn streaming_owner_pages_include_sidecar_files_and_require_attachment_capability() {
        let (root, owner, mirror, conversation) = setup();
        let event = owner.store.append(&conversation, "human", "message", vec![], "Repaired owner file").unwrap();
        let file = crate::attach::save(&owner.store.files_dir(&conversation), "sidecar.txt", b"Sidecar bytes").unwrap();
        owner.store.repair_attachments(&conversation, &event.id, |_| Ok(Some(vec![file]))).unwrap().unwrap();
        repair(&owner, &mirror, &conversation);
        let local = mirror.mirrors.lock().unwrap().map.values().next().unwrap().clone();
        assert_eq!(std::fs::read(&mirror.store.load(&local).unwrap()[0].attachments[0].path).unwrap(), b"Sidecar bytes");
        let mut old = Frame::new("chat_sync_ack", owner.store.meta(&conversation).unwrap(), "old-peer".into(), event.seq).value().unwrap();
        old.as_object_mut().unwrap().remove("attachment_version");
        assert!(receive(&owner, &packet("mirror-node", old), "PC", 1, |_| Ok(())).unwrap_err().contains("attachment manifests"));
        std::fs::remove_dir_all(root).unwrap();
    }
}
