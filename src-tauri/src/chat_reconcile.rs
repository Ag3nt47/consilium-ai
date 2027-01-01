//! Bounded, resumable owner-to-mirror repair. Transport ACKs alone do not prove chat agreement.
use super::*;
use crate::store::TitleVersion;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::time::{Duration, Instant};

const PAGE_EVENTS: usize = 32;
const PAGE_BYTES: usize = 512 * 1024;

/// Count the JSON-escaped text and recipients on both sides of an offer. A page may be
/// `PAGE_BYTES` and 16 KiB more (`Frame::value`). Leave as much again for IDs and routing.
pub(super) fn page_carries(text: &str, to: &[String]) -> bool {
    text.len() <= PAGE_BYTES && serde_json::to_vec(&(text, to))
        .is_ok_and(|json| json.len() + 16 * 1024 <= PAGE_BYTES)
}

const ATTACHMENT_VERSION: u32 = 1;
const RECEIPT_LIFETIME: Duration = Duration::from_secs(90);

/// How long a verified receipt counts as "in sync" on a computer sharing `conversations`.
///
/// An owner checks `CATCH_UP` conversations with each linked computer every `CATCH_UP_EVERY`, so
/// one conversation is checked again only after a whole turn of the list. With the fixed 90
/// seconds, anyone with more than 60 conversations saw each of them fall "out of sync" between
/// turns though nothing differed. A receipt now lasts one turn and two checks more. A change to
/// the conversation still ends it at once (`epoch`), as does a new connection (`session`).
fn receipt_lifetime(conversations: usize) -> Duration {
    let turns = conversations.div_ceil(CATCH_UP).max(1);
    RECEIPT_LIFETIME.max(CATCH_UP_EVERY.saturating_mul(u32::try_from(turns).unwrap_or(u32::MAX).saturating_add(2)))
}

/// The least time a reconnect is given before it is reported as slow.
const RECONNECT_LIMIT: Duration = Duration::from_secs(180);

/// How long a reconnect over `conversations` may take before it is reported as slow.
///
/// A reconnect is complete only when every conversation has been checked, and `CATCH_UP` of them
/// are checked every `CATCH_UP_EVERY`. With the fixed 180 seconds, anyone with well over 100
/// conversations was told "Sync is taking longer than expected" after every reconnect though
/// nothing was wrong. The limit is now one turn of the list and two checks more, as for
/// `receipt_lifetime`, and never under 180 seconds.
fn reconnect_limit(conversations: usize) -> Duration {
    let turns = conversations.div_ceil(CATCH_UP).max(1);
    RECONNECT_LIMIT.max(CATCH_UP_EVERY.saturating_mul(u32::try_from(turns).unwrap_or(u32::MAX).saturating_add(2)))
}

/// The longer of the two lists checked in turn with `node`: this computer's own conversations,
/// and that computer's, of which this one sees those it holds a copy of.
fn reconnect_conversations(sync: &Sync, node: &str) -> usize {
    let theirs = sync.mirrors.lock().unwrap().map.keys()
        .filter(|origin| origin.split_once('/').is_some_and(|(owner, _)| owner == node))
        .count();
    theirs.max(sync.reconciliation.listed.load(std::sync::atomic::Ordering::Relaxed))
}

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
}

#[derive(Clone)]
struct Progress {
    request: String,
    through: u64,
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
    /// The periodic and reconnect-triggered workers share one inventory cursor. Serializing the
    /// poll prevents a new session from admitting the same batch twice when both workers wake.
    polling: Mutex<()>,
    /// Page writes serialize without holding the mirrors/status mutex during disk reads.
    pub(super) receiving: Mutex<()>,
    /// Each peer starts a new transport session at the newest chat, independently of other peers.
    rotations: Mutex<HashMap<String, (u64, usize)>>,
    /// Conversations in the list this computer last checked in turn (see `receipt_lifetime`).
    listed: std::sync::atomic::AtomicUsize,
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
    /// `syncing`, `slow` (still syncing, past its limit), `waiting`, `complete`, or `failed`.
    pub phase: String,
    pub detail: String,
}

struct ReconnectSession {
    generation: u64,
    peer: String,
    phase: String,
    started: Instant,
    caught_up: CaughtUp,
}

/// What has been seen current at least once since the computer came back. A chat the AIs keep
/// writing in, or a task list they keep changing, is behind again a moment later; asking for all
/// of it to be current in the same instant meant a busy council never finished catching up.
#[derive(Default)]
struct CaughtUp {
    chats: HashSet<String>,
    board: bool,
}

impl CaughtUp {
    /// What is left, for the person: `None` once everything has been current once.
    fn left(&self, chats: &[String]) -> Option<String> {
        let behind = chats.iter().filter(|chat| !self.chats.contains(*chat)).count();
        let chats = match behind {
            0 => None,
            1 => Some("1 chat".to_string()),
            many => Some(format!("{many} chats")),
        };
        match (chats, self.board) {
            (None, true) => None,
            (Some(chats), true) => Some(chats),
            (None, false) => Some("the task list".into()),
            (Some(chats), false) => Some(format!("{chats} and the task list")),
        }
    }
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
        if matches!(session.phase.as_str(), "syncing" | "slow") {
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
    left: Option<&str>,
    elapsed: Duration,
    limit: Duration,
) -> Option<(&'static str, String)> {
    if status.phase == "complete" {
        return None;
    }
    if let Some(error) = board_error {
        Some(("failed", format!("Task sync failed: {error}. Consilium will retry.")))
    } else {
        match left {
            None => Some(("complete", String::new())),
            Some(left) if elapsed >= limit => Some(("slow", format!("Still syncing: {left} left to check. Nothing is lost, and Consilium keeps trying."))),
            Some(_) => None,
        }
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
    // The list being checked in turn is this computer's own conversations, or a linked
    // computer's, of which this one sees those shared with it. The longer of the two is used.
    let lifetime = receipt_lifetime(shared.len().max(sync.reconciliation.listed.load(std::sync::atomic::Ordering::Relaxed)));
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
            receipt.verified && receipt.at.elapsed() <= lifetime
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
    /// Original journal time. Older peers omit it and are filed at arrival time.
    #[serde(default)]
    ts: u64,
    sender: String,
    #[serde(default)]
    to: Vec<String>,
    text: String,
    #[serde(default)]
    via: Option<String>,
    #[serde(flatten)]
    routing: ChatRouting,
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
    /// Owning computer's last journal activity time. Older builds omit it and do not auto-focus.
    #[serde(default)]
    updated: u64,
    /// The owner's creation time when sending the probe that can first create a mirror.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    conversation_created: Option<u64>,
    /// Canonical ids (`ev:<node>/<id>`) of the human messages the sender has deleted. Carried by
    /// the owner's probe and the mirror's request, which hold no messages, so a deletion missed
    /// while a computer was offline or the link was off is applied on the next reconnect.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    retracted: Vec<String>,
}

impl Frame {
    fn new(kind: &str, meta: crate::store::ConversationMeta, request: String, target: u64) -> Self {
        let updated = meta.updated;
        let conversation_created = (kind == "chat_sync_probe").then_some(meta.created);
        Self { kind: kind.into(), conversation: meta.id, request, title: meta.title,
            title_version: meta.title_version, after: 0, through: 0, target, complete: false, events: vec![],
            attachment_version: ATTACHMENT_VERSION, updated, conversation_created, retracted: vec![] }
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

/// The chats among `conversations` that are current with `node` right now.
fn current_chats(sync: &Sync, conversations: &[String], node: &str, session: u64) -> Vec<String> {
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
    conversations.iter().filter(|local| {
        unsent
            .get(*local)
            .is_none_or(HashSet::is_empty)
            && pending
                .get(*local)
                .is_none_or(HashSet::is_empty)
            && uncertain
                .get(*local)
                .is_none_or(HashSet::is_empty)
            && !pending_replies
                .iter()
                .any(|(conversation, _)| conversation == *local)
            && progress.get(&((*local).clone(), node.to_string())).is_some_and(|receipt| {
                receipt.verified
                    && receipt.session == session
                    && epochs.get(*local) == Some(&receipt.epoch)
            })
    }).cloned().collect()
}

/// Publishes exactly one reconnect notice, a persistent syncing state, and one terminal state for
/// each authenticated transport generation. Completion requires every known chat and the universal
/// task board to have been current once in this generation (`CaughtUp`).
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
                    caught_up: CaughtUp::default(),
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
        // A finished reconnect stays finished; there is nothing left to work out for it.
        if status.phase == "complete" { continue; }
        let chats = peer_conversations(sync, &node);
        if link.peer_queue_idle(&node) {
            status.caught_up.chats.extend(current_chats(sync, &chats, &node, generation));
        }
        status.caught_up.board |= sync.board_synced_with(link, &node).unwrap_or(false);
        let left = status.caught_up.left(&chats);
        let limit = reconnect_limit(reconnect_conversations(sync, &node));
        let terminal = reconnect_terminal(status, board_error.as_deref(), left.as_deref(), status.started.elapsed(), limit)
            .map(|(phase, detail)| {
                if phase != "complete" { return (phase, detail); }
                let chats = chats.len();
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
        request: frame.request.clone(), through: frame.target, title: frame.title.clone(),
        title_version: frame.title_version.clone(), session, epoch, verified, at: Instant::now(),
    });
}

fn due_sessions(
    rotations: &HashMap<String, (u64, usize)>,
    sessions: &[(String, u64, usize)],
    new_only: bool,
) -> Vec<(String, u64)> {
    sessions.iter().filter(|(node, session, queued)| {
        *queued == 0 && (!new_only || rotations.get(node).is_none_or(|(seen, _)| seen != session))
    }).map(|(node, session, _)| (node.clone(), *session)).collect()
}

fn session_change_pending(
    rotations: &HashMap<String, (u64, usize)>,
    sessions: &[(String, u64, usize)],
) -> bool {
    rotations.len() != sessions.len()
        || sessions.iter().any(|(node, session, _)| {
            rotations.get(node).is_none_or(|(seen, _)| seen != session)
        })
}

/// The reconnect-status worker runs every second. Start the first inventory for a new authenticated
/// transport generation there instead of waiting for the 30-second background rotation. A peer
/// whose durable queue is still draining remains pending and is retried on the next worker pass.
pub(super) fn poll_new_sessions(sync: &Sync, link: &crate::link::Link) {
    let _poll = sync.reconciliation.polling.lock().unwrap();
    let sessions = link.connected_sessions();
    let pending = session_change_pending(&sync.reconciliation.rotations.lock().unwrap(), &sessions);
    if pending {
        poll_sessions(sync, link, sessions, true);
    }
}

/// Periodic inventory is small, rotates through every conversation and repairs existing shares.
/// Legacy peers ignore these unknown Chat kinds and never earn a green synchronization receipt.
pub(super) fn poll(sync: &Sync, link: &crate::link::Link) {
    let _poll = sync.reconciliation.polling.lock().unwrap();
    poll_sessions(sync, link, link.connected_sessions(), false);
}

fn poll_sessions(sync: &Sync, link: &crate::link::Link, sessions: Vec<(String, u64, usize)>, new_only: bool) {
    if sessions.is_empty() {
        sync.reconciliation.rotations.lock().unwrap().clear();
        sync.reconciliation.focus_heads.lock().unwrap().clear();
        return;
    }
    // Keep an in-flight file page's nonce while its chunks drain, including on a slow link.
    // Snapshot once for the whole inventory: checking after each head would admit only one chat.
    let connected_nodes: HashSet<_> = sessions.iter().map(|(node, _, _)| node.as_str()).collect();
    let connected: Vec<_> = {
        let mut rotations = sync.reconciliation.rotations.lock().unwrap();
        rotations.retain(|node, _| connected_nodes.contains(node.as_str()));
        due_sessions(&rotations, &sessions, new_only)
    };
    sync.reconciliation.focus_heads.lock().unwrap().retain(|node, head| {
        sessions.iter().any(|(connected, session, _)| connected == node && *session == head.session)
    });
    if connected.is_empty() { return; }
    retry_failed(sync, link, &connected);
    let conversations: Vec<_> = sync.store.list().into_iter().filter(|meta| !sync.is_mirror(&meta.id)).collect();
    sync.reconciliation.listed.store(conversations.len(), std::sync::atomic::Ordering::Relaxed);
    if conversations.is_empty() {
        let mut rotations = sync.reconciliation.rotations.lock().unwrap();
        for (node, session) in connected {
            rotations.insert(node, (session, 0));
        }
        return;
    }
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
fn retry_failed(sync: &Sync, link: &crate::link::Link, due: &[(String, u64)]) {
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
        if !due.iter().any(|(id, generation)| *id == node && link.session_generation(id) == Some(*generation)) {
            continue;
        }
        retry_conversation(sync, &local, &node, &conversation, &ids, |packet| {
            link.send_connected_to(&node, PacketKind::Chat, packet).is_ok()
        });
    }
}

/// What the human is told about `event`, which the computer keeping the conversation never took.
fn undelivered_note(event: &Event) -> String {
    let start: String = event.text.chars().take(60).map(|c| if c.is_whitespace() { ' ' } else { c }).collect();
    format!(
        "A message written here was too long for a conversation kept on another computer ({} characters; {MAX_TEXT} is the most) and was never delivered there. It begins \"{}\" and stays in this copy only. Send it in parts, or attach it as a file on that computer.",
        event.text.chars().count(), start.trim()
    )
}

/// One conversation's part of `retry_failed`: sends again the waiting messages (`ids`) of the
/// copy `local` to its owner `node`. `send` hands one packet to that computer's durable outbox.
fn retry_conversation(
    sync: &Sync, local: &str, node: &str, conversation: &str, ids: &HashSet<String>,
    mut send: impl FnMut(Value) -> bool,
) {
    let Ok(events) = sync.store.load(local) else { return };
    let me = sync.me.lock().unwrap().clone();
    for event in events.iter().filter(|event| ids.contains(&event.id)).take(PAGE_EVENTS) {
        // The owner drops a reply this long, so sending it again could never settle it. It
        // stops waiting here, and a note in the conversation says it was not delivered.
        if Sync::undeliverable(event) {
            if matches!(sync.give_up_pending_chat(event), Ok(true)) {
                sync.reconciliation.changed(local);
                if let Some(note) = sync.sync_note.get() { note(local, &undelivered_note(event)); }
            }
            continue;
        }
        let (prepared, omitted) = sync.prepared_attachments(event);
        let chunks = sync.attachment_packets(event, &prepared);
        let Some((kind, to)) = chat_targets(event, || crate::prompt::handoff_receipt(event, &events)) else { continue };
        let payload = contribution_payload(Shared {
            conversation: conversation.to_string(), title: String::new(), id: event.id.clone(),
            sender: event.sender.clone(), kind, to, text: event.text.clone(),
            via: None, owner: Some(node.to_string()), history: vec![],
            routing: ChatRouting::live(event, |trigger| {
                events.iter().find(|candidate| candidate.id == trigger)
                    .and_then(|candidate| canonical_source_of(candidate, &me))
            }),
            attachments: prepared.into_iter().map(|attachment| attachment.file).collect(),
            attachments_omitted: omitted, attachment_chunk: None, board_sync: None,
        });
        let Ok(payload) = payload else { continue };
        if !chunks.into_iter().all(&mut send) || !send(payload) { continue; }
        {
            let mut mirrors = sync.mirrors.lock().unwrap();
            if let Some(ids) = mirrors.chat_unsent.get_mut(local) { ids.remove(&event.id); }
            let _ = sync.save(&mirrors);
        }
        sync.reconciliation.changed(local);
    }
}

fn owner_page(sync: &Sync, mut request: Frame) -> Result<(Frame, Vec<Value>), String> {
    let meta = sync.store.meta(&request.conversation)?;
    let last = sync.store.last_seq(&request.conversation);
    let target = if request.target == 0 { last } else { request.target.min(last) };
    if request.after > target { request.after = 0; }
    let mut page = Frame::new("chat_sync_page", meta, request.request, target);
    page.after = request.after;
    page.through = target;
    page.complete = true;
    if target == 0 { return Ok((page, vec![])); }
    let repairs = sync.store.attachment_repairs(&request.conversation)?;
    // A message the human deleted is not handed to a linked computer's history either.
    let retracted = sync.store.retracted(&request.conversation);
    let me = sync.me.lock().unwrap().clone();
    let mut trigger_sources = None;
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
        let routing = ChatRouting::outgoing(&event, |trigger| {
            // Resolve older local references only for pages that actually carry one.
            let sources = trigger_sources.get_or_insert_with(|| {
                sync.store.load(&request.conversation).unwrap_or_default().into_iter().filter_map(|event| {
                    canonical_source_of(&event, &me).map(|source| (event.id, source))
                }).collect::<HashMap<_, _>>()
            });
            sources.get(trigger).cloned()
        });
        let item = Item { seq: event.seq, id: event.id, ts: event.ts, sender: event.sender, to: event.to,
            text: event.text, via: event.via, source_event: Some(source), routing,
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

fn local_mirror(sync: &Sync, packet: &PeerPacket, frame: &Frame) -> Result<Option<String>, String> {
    let node = &packet.node_id;
    let key = format!("{node}/{}", frame.conversation);
    let existing = sync.mirrors.lock().unwrap().map.get(&key).cloned();
    if let Some(local) = existing {
        // Keep a deliberate mirror deletion as a tombstone; reconnect never resurrects it.
        return Ok(sync.store.meta(&local).is_ok().then_some(local));
    }
    if frame.kind != "chat_sync_probe" { return Ok(None); }
    let Some(meta) = sync.create_peer_mirror(
        packet, &frame.conversation, &frame.title, frame.conversation_created,
    )? else {
        return Ok(None);
    };
    let local = meta.id;
    {
        let mut mirrors = sync.mirrors.lock().unwrap();
        mirrors.map.insert(key.clone(), local.clone());
        if let Err(error) = sync.save(&mirrors) {
            mirrors.map.remove(&key);
            sync.forget_mirror(&local);
            return Err(error);
        }
    }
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
    receive_with_history(sync, packet, computer, session, send, publish_history)
}

fn receive_with_history(
    sync: &Sync, packet: &PeerPacket, computer: &str, session: u64,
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
                && receipt.session == session && receipt.epoch == sync.reconciliation.epoch(&frame.conversation))
                && frame.complete && frame.through == frame.target && sync.store.last_seq(&frame.conversation) == frame.target
                && meta.title == frame.title && meta.title_version == frame.title_version;
            if valid { progress(sync, &frame.conversation, node, &frame, session, true, sync.reconciliation.epoch(&frame.conversation)); }
        }
        "chat_sync_probe" | "chat_sync_page" => {
            let _receiving = sync.reconciliation.receiving.lock().unwrap();
            let Some(local) = local_mirror(sync, packet, &frame)? else { return Ok(None) };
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
            let fresh_session = sync.reconciliation.progress.lock().unwrap()
                .get(&(local.clone(), node.clone())).is_none_or(|prior| prior.session != session);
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
            if frame.kind == "chat_sync_probe" {
                // The following page reloads its cursor after progress records this session.
                // Persist the reset first or that page could ACK the old completed checkpoint.
                if reset_files || reset_log {
                    let mut mirrors = sync.mirrors.lock().unwrap();
                    mirrors.chat_cursors.insert(key.clone(), cursor.clone());
                    sync.save(&mirrors)?;
                }
                let mut request = Frame::new("chat_sync_request", sync.store.meta(&local)?, frame.request.clone(), frame.target);
                request.conversation = frame.conversation.clone();
                request.after = cursor.through;
                request.retracted = sync.retracted_sources(&local, node, MAX_RETRACTED);
                progress(sync, &local, node, &frame, session, false, sync.reconciliation.epoch(&local));
                drop(_receiving);
                send(request.value()?)?;
            } else {
                let prior = sync.reconciliation.progress.lock().unwrap().get(&(local.clone(), node.clone())).cloned();
                if prior.as_ref().is_none_or(|prior| prior.request != frame.request || prior.session != session) { return Ok(None); }
                // A durable response can be replayed after its page was applied. Re-send the
                // current checkpoint rather than treating a harmless duplicate as a broken stream.
                if frame.after < cursor.through && frame.through <= cursor.through {
                    last = repair_replayed_files(sync, node, &local, &frame, &mut history)?;
                    let complete = cursor.through == frame.target;
                    let mut response = Frame::new(if complete { "chat_sync_ack" } else { "chat_sync_request" },
                        sync.store.meta(&local)?, frame.request.clone(), frame.target);
                    response.conversation = frame.conversation;
                    response.after = cursor.through;
                    response.through = cursor.through;
                    response.complete = complete && !regressed
                        && prior.as_ref().is_some_and(|prior| prior.epoch == sync.reconciliation.epoch(&local))
                        && local_pending_clear(sync, &local)
                        && response.title == frame.title && response.title_version == frame.title_version;
                    drop(_receiving);
                    send(response.value()?)?;
                    changed();
                    return Ok(last);
                }
                if frame.after != cursor.through || frame.through < frame.after || frame.through > frame.target
                    || frame.complete != (frame.through == frame.target)
                    || frame.events.windows(2).any(|pair| pair[0].seq >= pair[1].seq)
                    || frame.events.iter().any(|item| item.seq <= frame.after || item.seq > frame.through
                        || item.ts > crate::store::now_ms().saturating_add(24 * 60 * 60 * 1000)
                        || !peer_sender(&item.sender) || item.id.len() > 128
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
                // AI answers written here that the owner keeps cut, by source, as written here.
                let mut cut: HashMap<String, String> = HashMap::new();
                for item in &frame.events {
                    let transport = format!("ev:{node}/{}", item.id);
                    let source = item.source_event.clone().unwrap_or_else(|| transport.clone());
                    let digest = fingerprint(&item.sender, &item.text);
                    let previous = sources.get(&source).or_else(|| sources.get(&transport));
                    let saved = if let Some((previous, saved)) = previous {
                        if previous != &digest {
                            // The owner's cut copy of a long answer written here is that answer,
                            // not a changed message. The whole answer stays in this copy.
                            if !Sync::cut_by_owner(saved, &item.sender, &item.text) {
                                return Err("chat source identity changed its message".into());
                            }
                            cut.insert(source.clone(), saved.text.clone());
                        }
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
                            let trigger = item.routing.message_trigger_in(&item.sender, &item.text, item.via.as_deref(), &source, node, &me, |trigger| {
                                sources.get(trigger).map(|(_, event)| event.id.clone())
                            });
                            let signal_group = item.routing.signal_group_in(&item.sender, item.via.as_deref(), &source, node);
                            match sync.store.import_once_at_with_trigger(&local, &item.sender, "message", item.to.clone(),
                                &item.text, via, &source, Some(&me), (item.ts > 0).then_some(item.ts), trigger,
                                signal_group, || take_page_files(sync, node, &local, &item.attachments))?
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
                    sources.insert(source.clone(), (digest, saved));
                    seen_sources.push(source);
                }
                cursor = Cursor { through: frame.through, local_seq: sync.store.last_seq(&local), high_water: high_water.max(frame.target),
                    attachment_version: ATTACHMENT_VERSION,
                    has_attachments: cursor.has_attachments || frame.events.iter().any(|item| !item.attachments.is_empty()) };
                {
                    let mut mirrors = sync.mirrors.lock().unwrap();
                    for (item, source) in frame.events.iter().zip(&seen_sources) {
                        // What waits here is the answer as written here, so a cut one is settled
                        // by that text: the owner's copy was checked against it above.
                        let text = cut.get(source).unwrap_or(&item.text);
                        sync.settle_pending_chat(&mut mirrors, &local, source, &item.sender, text)?;
                    }
                    mirrors.filed.extend(frame.events.iter().map(|item| format!("ev:{node}/{}", item.id)));
                    mirrors.filed.extend(seen_sources.iter().cloned());
                    mirrors.chat_legacy_matches.extend(matches);
                    mirrors.chat_cursors.insert(key, cursor.clone());
                    sync.save(&mirrors)?;
                }
                let mut response = Frame::new(if frame.complete { "chat_sync_ack" } else { "chat_sync_request" },
                    sync.store.meta(&local)?, frame.request.clone(), frame.target);
                response.conversation = frame.conversation.clone();
                response.after = cursor.through;
                response.through = cursor.through;
                response.complete = frame.complete;
                let epoch = prior.map_or(0, |prior| prior.epoch);
                let verified = frame.complete && epoch == sync.reconciliation.epoch(&local)
                    && !regressed && local_pending_clear(sync, &local) && response.title == frame.title && response.title_version == frame.title_version;
                if frame.complete { response.complete = verified; }
                let focus = verified.then(|| (frame.conversation.clone(), frame.updated));
                drop(_receiving);
                send(response.value()?)?;
                progress(sync, &local, node, &response, session, verified, epoch);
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
    fn a_new_transport_generation_is_due_before_the_periodic_reconciliation_pass() {
        let mut rotations = HashMap::from([
            ("peer-a".to_string(), (7, 3)),
            ("peer-b".to_string(), (4, 0)),
        ]);
        let current = vec![("peer-a".to_string(), 7, 0), ("peer-b".to_string(), 4, 2)];
        assert!(!session_change_pending(&rotations, &current), "queue depth does not create a new session");

        let draining = vec![("peer-a".to_string(), 8, 2), ("peer-b".to_string(), 4, 0)];
        assert!(due_sessions(&rotations, &draining, true).is_empty());
        assert_eq!(due_sessions(&rotations, &draining, false), vec![("peer-b".into(), 4)]);
        assert!(session_change_pending(&rotations, &draining),
            "a replacement session stays due while its durable queue drains");

        let reconnected = vec![("peer-a".to_string(), 8, 0), ("peer-b".to_string(), 4, 0)];
        assert_eq!(due_sessions(&rotations, &reconnected, true), vec![("peer-a".into(), 8)]);
        assert!(session_change_pending(&rotations, &reconnected), "the ready replacement is due immediately");

        rotations.insert("peer-a".into(), (8, 0));
        assert!(!session_change_pending(&rotations, &reconnected), "the same generation is not polled twice");
        assert!(session_change_pending(&rotations, &[("peer-a".to_string(), 8, 0)]),
            "disconnecting a peer prunes its old generation");
    }

    #[test]
    fn completed_reconnect_does_not_regress_when_later_chat_traffic_is_pending() {
        let completed = ReconnectSession {
            generation: 7,
            peer: "PC".into(),
            phase: "complete".into(),
            started: Instant::now(),
            caught_up: CaughtUp::default(),
        };
        assert_eq!(
            reconnect_terminal(
                &completed,
                Some("a later background packet is still queued"),
                Some("1 chat"),
                Duration::from_secs(181),
                RECONNECT_LIMIT,
            ),
            None,
        );

        let failed = ReconnectSession {
            generation: 7,
            peer: "PC".into(),
            phase: "failed".into(),
            started: Instant::now(),
            caught_up: CaughtUp::default(),
        };
        assert_eq!(
            reconnect_terminal(&failed, None, None, Duration::from_secs(181), RECONNECT_LIMIT),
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
            caught_up: CaughtUp::default(),
        };
        let mut sessions = HashMap::from([
            ("lost".into(), session("syncing")),
            ("late".into(), session("slow")),
            ("live".into(), session("syncing")),
            ("finished".into(), session("complete")),
            ("failed".into(), session("failed")),
        ]);
        let connected = HashSet::from(["live".into()]);

        let notices = remove_disconnected_reconnects(&mut sessions, &connected);
        let told: HashSet<_> = notices.iter().map(|notice| (&notice.node[..], &notice.phase[..])).collect();
        assert_eq!(told, HashSet::from([("lost", "waiting"), ("late", "waiting")]));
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

    #[test]
    fn cleanup_cutoff_blocks_unmapped_chats_in_live_history_and_reconciliation() {
        let (root, owner, mirror, id) = setup();
        let meta = owner.store.meta(&id).unwrap();
        let cutoff = meta.created;
        let message = owner.store.append(&id, "human", "message", vec![], "Old chat").unwrap();
        crate::conversation_cleanup::install_test_cutoff(&mirror.store, "owner-node", cutoff).unwrap();

        let mut live = packet("owner-node", owner.outgoing(&message).unwrap());
        live.seq = cutoff + 1;
        live.timestamp_ms = cutoff + 2;
        assert!(mirror.file(&live, "Mac").unwrap().is_none());

        let mut history = owner.history(&id, None, "old-history").unwrap();
        assert_eq!(history["conversation_created"].as_u64(), Some(cutoff));
        history.as_object_mut().unwrap().remove("conversation_created");
        let mut legacy = packet("owner-node", history.clone());
        legacy.seq = cutoff;
        legacy.timestamp_ms = cutoff + 2;
        assert!(mirror.file(&legacy, "Mac").unwrap().is_none());

        let probe = Frame::new("chat_sync_probe", meta, "old-probe".into(), message.seq);
        let mut old_probe = packet("owner-node", probe.value().unwrap());
        old_probe.seq = cutoff + 1;
        old_probe.timestamp_ms = cutoff + 2;
        receive(&mirror, &old_probe, "Mac", 1, |_| panic!("the old probe must be ignored")).unwrap();
        assert!(mirror.store.list().is_empty());

        let newer = owner.store.create_mirror("New chat", cutoff + 1).unwrap();
        let probe = Frame::new("chat_sync_probe", newer, "new-probe".into(), 0);
        receive(&mirror, &packet("owner-node", probe.value().unwrap()), "Mac", 1, |_| Ok(())).unwrap();
        mirror.file(&packet("another-node", history), "PC").unwrap();
        let chats = mirror.store.list();
        assert_eq!(chats.len(), 2);
        assert_eq!(chats.iter().find(|chat| chat.title == "New chat").unwrap().created, cutoff + 1);
        std::fs::remove_dir_all(root).unwrap();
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
            receive_with_history(receiver, &packet(sender, value), name, 1, |response| {
                assert!(receiver.mirrors.try_lock().is_ok(), "network dispatch must not hold mirrors");
                sent.push(response.clone());
                pending.push_back((!to_mirror, response));
                Ok(())
            }, &mut history)?;
        }
        Ok(sent)
    }

    #[test]
    fn peer_custom_sender_does_not_block_a_later_denial_or_duplicate_history() {
        let (root, owner, mirror, conversation) = setup();
        owner.store.append(&conversation, "human", "message", vec![], "Shared work").unwrap();
        repair(&owner, &mirror, &conversation);
        let local = mirror.mirrors.lock().unwrap().map.values().next().unwrap().clone();
        let original = mirror.store.append(&local, "mirrorlocalqwen", "message", vec![], "```bash\ngit checkout stale\n```").unwrap();
        assert!(!known_sender("ownerlocalqwen"));
        let remote = owner.store.append(&conversation, "ownerlocalqwen", "message", vec![], "```bash\necho remote\n```\nADD_AI: remote").unwrap();
        let denial = owner.store.append(&conversation, "human", "message", vec![], &format!(
            "Denied command from Qwen's message: don't run it.\n{}", crate::runcmd::reference(&original.id, 0),
        )).unwrap();
        let frames = repair(&owner, &mirror, &conversation);
        assert!(frames.iter().any(|frame| frame["kind"] == "chat_sync_ack"
            && frame["complete"] == true && frame["through"] == denial.seq));
        let events = mirror.store.load(&local).unwrap();
        let remote_source = format!("ev:owner-node/{}", remote.id);
        let imported = events.iter().find(|event| event.source_event.as_deref() == Some(remote_source.as_str())).unwrap();
        assert_eq!(imported.sender, "ownerlocalqwen");
        assert_eq!(imported.via.as_deref(), Some("Mac"));
        assert!(imported.add_ai.is_empty());
        assert!(crate::agents::by_id(&imported.sender).is_none());
        assert!(crate::runcmd::take(&events, &imported.id, 0).err().unwrap().contains("for Mac"));
        assert!(crate::runcmd::handled(&events, &original.id, 0), "a linked human denial still refers to the mirror's original command UUID");
        let page = frames.iter().find(|frame| frame["kind"] == "chat_sync_page").unwrap().clone();
        let mut published = Vec::new();
        receive_with_history(&mirror, &packet("owner-node", page), "Mac", 1, |_| Ok(()), |events| published.extend(events)).unwrap();
        repair(&owner, &mirror, &conversation);
        assert!(published.is_empty());
        let after = mirror.store.load(&local).unwrap();
        assert_eq!(after.iter().map(|event| &event.id).collect::<Vec<_>>(), events.iter().map(|event| &event.id).collect::<Vec<_>>());
        assert!(crate::runcmd::handled(&after, &original.id, 0));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn repaired_history_resolves_the_signal_trigger_to_the_mirrors_event_id() {
        let (root, owner, mirror, conversation) = setup();
        let request = owner.store.append_imported_with_trigger(
            &conversation, "human", "message", vec![], "Check the first item", Some("Signal".into()), None,
            None, Some("fixture-agent-group".into()),
        ).unwrap();
        owner.store.append_imported_with_trigger(
            &conversation, "human", "message", vec![], "Check a different item", Some("Signal".into()), None,
            None, Some("fixture-council-group".into()),
        ).unwrap();
        owner.store.append_imported_with_trigger(
            &conversation, "claude", "message", vec![], "The first item is checked", None, None,
            Some(request.id.clone()), None,
        ).unwrap();
        repair(&owner, &mirror, &conversation);
        let local = mirror.mirrors.lock().unwrap().map.values().next().unwrap().clone();
        let events = mirror.store.load(&local).unwrap();
        assert_eq!(events.len(), 3);
        assert_ne!(events[0].id, request.id);
        assert_eq!(events[0].signal_group.as_deref(), Some("fixture-agent-group"));
        assert_eq!(events[1].signal_group.as_deref(), Some("fixture-council-group"));
        assert_eq!(events[2].trigger.as_deref(), Some(events[0].id.as_str()));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn repaired_history_resolves_native_command_receipts_and_their_followup() {
        let (root, owner, mirror, conversation) = setup();
        let request = owner.store.append_imported_with_trigger(
            &conversation, "human", "message", vec![], "Check the first item", Some("Signal".into()), None,
            None, Some("fixture-agent-group".into()),
        ).unwrap();
        let suggestion = owner.store.append_imported_with_trigger(
            &conversation, "claude", "message", vec![], "```powershell\nGet-Date\n```", None, None,
            Some(request.id), None,
        ).unwrap();
        let report = crate::runcmd::report("Claude", &suggestion.id, 0, &crate::runcmd::Outcome {
            code: Some(0), output: String::new(), elapsed: std::time::Duration::from_secs(1), timed_out: false,
        }, false);
        let receipt = owner.store.append_imported_with_trigger(
            &conversation, "human", "message", vec![], &report, None, None, Some(suggestion.id), None,
        ).unwrap();
        owner.store.append_imported_with_trigger(
            &conversation, "claude", "message", vec![], "The check succeeded", None, None, Some(receipt.id), None,
        ).unwrap();

        repair(&owner, &mirror, &conversation);
        let local = mirror.mirrors.lock().unwrap().map.values().next().unwrap().clone();
        let events = mirror.store.load(&local).unwrap();
        assert_eq!(events.len(), 4);
        assert_eq!(events[0].signal_group.as_deref(), Some("fixture-agent-group"));
        assert_eq!(events[1].trigger.as_deref(), Some(events[0].id.as_str()));
        assert_eq!(events[2].trigger.as_deref(), Some(events[1].id.as_str()));
        assert_eq!(events[3].trigger.as_deref(), Some(events[2].id.as_str()));
        let _ = std::fs::remove_dir_all(root);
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
            &mirror, &packet("owner-node", page), "Mac", 1,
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
        let failed = receive_with_history(&mirror, &packet("owner-node", page.value().unwrap()), "Mac", 1,
            |_| Err("transport disconnected".into()), |events| observed.extend(events));
        assert!(failed.is_err());
        assert_eq!(observed.len(), 1);
        assert_eq!(observed[0].text, "Committed before disconnect");
        assert_eq!(mirror.store.load(&observed[0].conversation).unwrap(), observed);
        let mut replayed = Vec::new();
        receive_with_history(&mirror, &packet("owner-node", page.value().unwrap()), "Mac", 1,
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
        let _ = owner.relay.set(Box::new(move |c: &str, t: &str, to: Vec<String>, pc: &str, source: JournalSource<'_>, attachments: Vec<crate::attach::Attachment>, _trigger| {
            store.append_with_attachments_via_source(c, to, t, attachments, Some(pc), Some(source.id))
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
    fn crossed_offline_messages_keep_original_times_after_live_delivery_repair_and_reload() {
        let (root, owner, mirror, chat) = setup();
        let start = owner.store.append(&chat, "human", "message", vec![], "Shared").unwrap();
        let local = mirror.file(&packet("owner-node", owner.outgoing(&start).unwrap()), "Owner")
            .unwrap().unwrap().conversation;
        let store = owner.store.clone();
        let _ = owner.relay.set(Box::new(move |id, text, to, computer, source, files, trigger| {
            store.append_human_with_context(id, to, text, files, Some(computer), Some(source),
                crate::store::DeliveryContext { trigger, signal_group: None })
        }));

        for owner_first in [true, false] {
            // Both messages are saved locally before either packet arrives.
            let write_owner = || owner.store.append(&chat, "human", "message", vec![], &format!("Owner {owner_first}")).unwrap();
            let write_mirror = || mirror.reply(&local, &format!("Mirror {owner_first}"), &[]).unwrap();
            let (a, (b, reply)) = if owner_first {
                (write_owner(), write_mirror())
            } else {
                let b = write_mirror();
                (write_owner(), b)
            };
            let live = owner.outgoing(&a).unwrap();
            assert_eq!(live["journal_time_v1"].as_u64(), Some(a.ts));
            assert_eq!(reply["journal_time_v1"].as_u64(), Some(b.ts));
            let imported_a = mirror.file(&packet("owner-node", live.clone()), "Owner").unwrap().unwrap();
            let imported_b = owner.file(&packet("mirror-node", reply.clone()), "Mirror").unwrap().unwrap();
            assert_eq!((imported_a.ts, imported_b.ts), (a.ts, b.ts));
            assert!(imported_a.seq > b.seq && imported_b.seq > a.seq, "storage cursors keep arrival order");
            assert!(mirror.file(&packet("owner-node", live), "Owner").unwrap().is_none());
            assert!(owner.file(&packet("mirror-node", reply), "Mirror").unwrap().is_none());
        }
        let answer = mirror.store.append(&local, "gpt", "message", vec![], "Linked answer").unwrap();
        let mut retry = Vec::new();
        retry_conversation(&mirror, &local, "owner-node", &chat, &HashSet::from([answer.id.clone()]),
            |packet| { retry.push(packet); true });
        assert_eq!(retry.len(), 1);
        let imported = owner.file(&packet("mirror-node", retry.pop().unwrap()), "Mirror").unwrap().unwrap();
        assert_eq!(imported.ts, answer.ts);
        repair(&owner, &mirror, &chat);
        repair(&owner, &mirror, &chat);
        let read = |side: &str, id: &str| {
            let store = Store::new(root.join(side).join("conversations")).unwrap();
            let mut rows = store.load(id).unwrap();
            crate::store::order_chronologically(&mut rows);
            rows.into_iter().map(|e| (e.text, e.ts)).collect::<Vec<_>>()
        };
        let expected = read("owner", &chat);
        assert_eq!(expected.len(), 6);
        assert_eq!(read("mirror", &local), expected);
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
    fn a_receipt_outlasts_one_turn_of_the_list_however_long_the_list_is() {
        let every = CATCH_UP_EVERY;
        let batch = CATCH_UP;
        for conversations in [0, 1, batch, 3 * batch, 3 * batch + 1, 200, 1000, 50_000] {
            let turn = every * conversations.div_ceil(batch).max(1) as u32;
            assert!(receipt_lifetime(conversations) > turn, "{conversations} conversations");
        }
        // A short list keeps the lifetime it always had.
        assert_eq!(receipt_lifetime(1), RECEIPT_LIFETIME);
        assert_eq!(receipt_lifetime(batch), RECEIPT_LIFETIME);
        // The fixed lifetime was already too short one conversation past three batches.
        assert!(RECEIPT_LIFETIME <= every * (3 * batch + 1).div_ceil(batch) as u32);
        assert_eq!(receipt_lifetime(usize::MAX), every.saturating_mul(u32::MAX));
    }

    #[test]
    fn a_reconnect_is_given_one_turn_of_the_list_before_it_is_called_slow() {
        let every = CATCH_UP_EVERY;
        let batch = CATCH_UP;
        let syncing = ReconnectSession { generation: 7, peer: "PC".into(), phase: "syncing".into(), started: Instant::now(), caught_up: CaughtUp::default() };
        let slow = Some(("slow", "Still syncing: 1 chat left to check. Nothing is lost, and Consilium keeps trying.".to_string()));
        for conversations in [0, 1, batch, 6 * batch, 6 * batch + 1, 200, 1000, 50_000] {
            // The last batch is checked a whole turn after the first; it is not slow before then.
            let turn = every * conversations.div_ceil(batch).max(1) as u32;
            let limit = reconnect_limit(conversations);
            assert!(limit > turn && limit >= RECONNECT_LIMIT, "{conversations} conversations");
            assert_eq!(reconnect_terminal(&syncing, None, Some("1 chat"), turn, limit), None, "{conversations} conversations");
            assert_eq!(reconnect_terminal(&syncing, None, Some("1 chat"), limit, limit), slow, "{conversations} conversations");
        }
        // A short list keeps the limit it always had.
        assert_eq!(reconnect_limit(1), Duration::from_secs(180));
        assert_eq!(reconnect_limit(4 * batch), Duration::from_secs(180));
        // 300 conversations take fifteen checks, 30 seconds apart: 181 seconds in is not slow.
        assert_eq!(reconnect_terminal(&syncing, None, Some("1 chat"), Duration::from_secs(181), reconnect_limit(300)), None);
        assert_eq!(reconnect_limit(usize::MAX), every.saturating_mul(u32::MAX));

        // The list counted is the longer of this computer's own and the linked computer's.
        let (root, _owner, mirror, _conversation) = setup();
        assert_eq!(reconnect_conversations(&mirror, "owner-node"), 0);
        {
            let mut mirrors = mirror.mirrors.lock().unwrap();
            for index in 0..300 {
                mirrors.map.insert(format!("owner-node/chat-{index}"), format!("local-{index}"));
            }
            mirrors.map.insert("another-node/chat".into(), "local-other".into());
        }
        assert_eq!(reconnect_conversations(&mirror, "owner-node"), 300);
        assert_eq!(reconnect_conversations(&mirror, "another-node"), 1);
        mirror.reconciliation.listed.store(420, Ordering::Relaxed);
        assert_eq!(reconnect_conversations(&mirror, "another-node"), 420);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn linked_checked_handoff_retry_recovers_only_the_matching_local_receipt() {
        let (root, owner, mirror, conversation) = setup();
        owner.store.append(&conversation, "human", "message", vec![], "Begin").unwrap();
        repair(&owner, &mirror, &conversation);
        let local = mirror.mirrors.lock().unwrap().map.values().next().unwrap().clone();
        let text = format!("{}TASK: hand #2 to @ChatGPT-windows-pc", crate::prompt::HANDOFF_PROPOSAL);
        let first = mirror.store.append(&local, "claude", "message", vec![], &text).unwrap();
        mirror.store.append_handoff_note(&first, "Tasks: held", vec![], None).unwrap();
        let second = mirror.store.append(&local, "claude", "message", vec![], &text).unwrap();
        mirror.store.append_handoff_note(&second, "Tasks: assigned", vec![], Some("gpt-windows-pc".into())).unwrap();
        let ids = HashSet::from([first.id, second.id]);
        drop(mirror);
        let restored = Sync::new(Arc::new(Store::new(root.join("mirror/conversations")).unwrap()), &root.join("mirror"));
        *restored.me.lock().unwrap() = "mirror-node".into();
        let mut packets = Vec::new();
        retry_conversation(&restored, &local, "owner-node", &conversation, &ids, |payload| { packets.push(payload); true });
        assert_eq!(packets.len(), 2);
        assert!(packets.iter().all(|item| item["kind"] == CHECKED_HANDOFF && item["text"] == text));
        assert!(packets.iter().all(|item| item["owner"].is_null() && item["handoff_owner"] == "owner-node"));
        assert_eq!(packets[0]["to"], serde_json::json!([]));
        assert_eq!(packets[1]["to"], serde_json::json!(["gpt-windows-pc"]));
        for (i, payload) in packets.into_iter().enumerate() {
            let received = owner.file(&packet("mirror-node", payload.clone()), "MacBook").unwrap().unwrap();
            assert_eq!(received.conversation, conversation);
            assert_eq!(received.text, text);
            assert_eq!(crate::prompt::mentioned_on(&text, "windows-pc", &received.to).len(), i);
            assert!(owner.file(&packet("mirror-node", payload), "MacBook").unwrap().is_none());
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_reply_too_long_for_the_owner_left_by_an_older_version_stops_being_retried() {
        let (root, owner, mirror, conversation) = setup();
        owner.store.append(&conversation, "human", "message", vec![], "Begin").unwrap();
        repair(&owner, &mirror, &conversation);
        let local = mirror.mirrors.lock().unwrap().map.values().next().unwrap().clone();
        let store = owner.store.clone();
        let _ = owner.relay.set(Box::new(move |c: &str, t: &str, to: Vec<String>, pc: &str, source: JournalSource<'_>, attachments: Vec<crate::attach::Attachment>, _trigger| {
            store.append_with_attachments_via_source(c, to, t, attachments, Some(pc), Some(source.id))
        }));
        // In the app the note is written by the engine, which also shows it in the window.
        let notes = mirror.store.clone();
        let _ = mirror.sync_note.set(Box::new(move |conversation, note| {
            notes.append(conversation, crate::council::CONSILIUM, "system", vec![], note).unwrap();
        }));

        // What a version before 0.3.92 did with a reply over the limit: stored it, queued it and
        // remembered it as sent. `reply` now refuses it, so those steps are repeated here.
        let long = format!("Too long for the owner\n{}", "x".repeat(MAX_TEXT));
        let stuck = mirror.store.append_imported_with_trigger(
            &local, "human", "message", vec![], &long, None, None, None, None,
        ).unwrap();
        mirror.track_pending_chat(&stuck).unwrap();
        mirror.reconciliation.changed(&local);
        mirror.sent.lock().unwrap().push((local.clone(), stuck.text.trim().to_string()));
        let (short, _) = mirror.reply(&local, "Short enough", &[]).unwrap();

        let retry = |sync: &Sync| {
            let ids = sync.mirrors.lock().unwrap().chat_pending.get(&local).cloned().unwrap_or_default();
            let mut packets = Vec::new();
            retry_conversation(sync, &local, "owner-node", &conversation, &ids, |packet| { packets.push(packet); true });
            packets
        };
        let system_notes = |sync: &Sync| sync.store.load(&local).unwrap().into_iter()
            .filter(|event| event.kind == "system").collect::<Vec<_>>();
        let waiting = |sync: &Sync| sync.mirrors.lock().unwrap().chat_pending.get(&local).cloned().unwrap_or_default();

        let packets = retry(&mirror);
        assert_eq!(packets.iter().map(|packet| packet["id"].as_str().unwrap()).collect::<Vec<_>>(), [short.id.as_str()],
            "only the reply the owner can take is sent again");
        assert_eq!(waiting(&mirror), HashSet::from([short.id.clone()]));
        assert!(mirror.sent.lock().unwrap().iter().all(|(_, text)| text != stuck.text.trim()));
        // The message itself is kept, and the human is told once that it never arrived.
        assert!(mirror.store.load(&local).unwrap().iter().any(|event| event.id == stuck.id && event.text == stuck.text));
        let told = system_notes(&mirror);
        assert_eq!(told.len(), 1);
        assert!(told[0].text.contains("too long") && told[0].text.contains("never delivered")
            && told[0].text.contains(&MAX_TEXT.to_string()) && told[0].text.contains("\"Too long for the owner xxx"),
            "{}", told[0].text);

        // The owner takes the short reply, and the conversation is then in sync again.
        assert!(owner.file(&packet("mirror-node", packets[0].clone()), "PC").unwrap().is_some());
        repair(&owner, &mirror, &conversation);
        assert!(waiting(&mirror).is_empty());
        assert!(mirror.sent.lock().unwrap().is_empty());
        assert!(mirror.reconciliation.progress.lock().unwrap()
            .get(&(local.clone(), "owner-node".into())).unwrap().verified);
        assert!(owner.reconciliation.progress.lock().unwrap()
            .get(&(conversation.clone(), "mirror-node".into())).unwrap().verified);
        assert_eq!(owner.store.load(&conversation).unwrap().len(), 2, "the owner never had the long reply");
        assert!(retry(&mirror).is_empty());

        // A restart reads the whole journal again and must not queue the long reply once more.
        let restarted = Sync::new(mirror.store.clone(), &root.join("mirror"));
        *restarted.me.lock().unwrap() = "mirror-node".into();
        repair(&owner, &restarted, &conversation);
        assert!(waiting(&restarted).is_empty());
        assert!(restarted.mirrors.lock().unwrap().chat_uncertain.get(&local).is_none_or(HashSet::is_empty));
        assert!(restarted.outgoing(&stuck).is_none(), "showing it in the window does not send it again");
        assert!(restarted.reconciliation.progress.lock().unwrap()
            .get(&(local.clone(), "owner-node".into())).unwrap().verified);
        assert_eq!(system_notes(&restarted).len(), 1);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_ai_answer_too_long_for_the_owner_is_kept_there_cut_and_stops_waiting_here() {
        let (root, owner, mirror, conversation) = setup();
        owner.store.append(&conversation, "human", "message", vec![], "Begin").unwrap();
        repair(&owner, &mirror, &conversation);
        let local = mirror.mirrors.lock().unwrap().map.values().next().unwrap().clone();
        let waiting = |sync: &Sync| sync.mirrors.lock().unwrap().chat_pending.get(&local).cloned().unwrap_or_default();
        let retry = |sync: &Sync| {
            let ids = waiting(sync);
            let mut packets = Vec::new();
            retry_conversation(sync, &local, "owner-node", &conversation, &ids, |packet| { packets.push(packet); true });
            packets
        };
        let verified = |sync: &Sync, conversation: &str, node: &str| sync.reconciliation.progress.lock().unwrap()
            .get(&(conversation.to_string(), node.to_string())).is_some_and(|receipt| receipt.verified);

        // An AI on the linked computer answers at length. The answer goes to the owner as any
        // other does: once the window shows it, in one packet that fits one frame.
        let long = format!("A long answer\n{}", "x".repeat(MAX_TEXT + 1000));
        let answer = mirror.store.append(&local, "claude", "message", vec![], &long).unwrap();
        let payload = mirror.outgoing(&answer).expect("the answer is sent to the owner");
        assert!(PeerPacket::signed("mirror-node", 1, PacketKind::Chat, 1, payload.clone(), &[7; 32]).is_ok());
        assert_eq!(waiting(&mirror), HashSet::from([answer.id.clone()]));

        // The owner keeps it, cut to what it takes, with a note saying so.
        let kept = owner.file(&packet("mirror-node", payload), "PC").unwrap().expect("the owner files the answer");
        assert_eq!(kept.source_event, Some(format!("ev:mirror-node/{}", answer.id)));
        assert!(kept.text.starts_with("A long answer\nxxx") && kept.text.contains("cut short"));
        assert!(kept.text.chars().count() < answer.text.chars().count());
        // Sent again before the owner's next check, it is not filed a second time.
        let again = retry(&mirror);
        assert_eq!(again.len(), 1);
        assert!(owner.file(&packet("mirror-node", again[0].clone()), "PC").unwrap().is_none());
        owner.store.append(&conversation, "human", "message", vec![], "Thank you").unwrap();

        // The owner's next check settles the answer against the owner's cut copy: it stops
        // waiting here, the message after it arrives, and both computers call the chat in sync.
        repair_with(&owner, &mirror, &conversation, |_| true).expect("the check accepts the owner's cut copy");
        assert!(waiting(&mirror).is_empty());
        assert!(retry(&mirror).is_empty(), "nothing is sent again");
        assert!(verified(&mirror, &local, "owner-node"));
        assert!(verified(&owner, &conversation, "mirror-node"));
        let texts = |sync: &Sync, conversation: &str| sync.store.load(conversation).unwrap().into_iter()
            .map(|event| event.text).collect::<Vec<_>>();
        // This computer keeps its own answer whole, once; the owner keeps the cut one, once.
        assert_eq!(texts(&mirror, &local), ["Begin", answer.text.as_str(), "Thank you"]);
        assert_eq!(texts(&owner, &conversation), ["Begin", kept.text.as_str(), "Thank you"]);

        // A restart reads the whole journal again and must not wait for the answer once more.
        let restarted = Sync::new(mirror.store.clone(), &root.join("mirror"));
        *restarted.me.lock().unwrap() = "mirror-node".into();
        owner.store.append(&conversation, "human", "message", vec![], "One more thing").unwrap();
        repair_with(&owner, &restarted, &conversation, |_| true).expect("a later check still agrees");
        assert!(waiting(&restarted).is_empty());
        assert!(restarted.mirrors.lock().unwrap().chat_uncertain.get(&local).is_none_or(HashSet::is_empty));
        assert!(restarted.outgoing(&answer).is_none(), "showing it in the window does not send it again");
        assert!(verified(&restarted, &local, "owner-node"));
        assert_eq!(restarted.store.load(&local).unwrap().len(), 4);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_chat_the_ais_keep_writing_in_does_not_hold_up_a_reconnect() {
        let (root, owner, mirror, conversation) = setup();
        owner.store.append(&conversation, "human", "message", vec![], "Begin").unwrap();
        let quiet = owner.store.create("Quiet").unwrap().id;
        owner.store.append(&quiet, "human", "message", vec![], "Hello").unwrap();
        let chats = peer_conversations(&owner, "mirror-node");
        assert!(chats.contains(&conversation) && chats.contains(&quiet));
        let session = |sync: &Sync, chat: &str| sync.reconciliation.progress.lock().unwrap()
            .get(&(chat.to_string(), "mirror-node".to_string())).map(|receipt| receipt.session);
        let mut caught_up = CaughtUp { board: true, ..CaughtUp::default() };

        // The busy chat is checked, then written in again before the quiet one has its turn.
        repair(&owner, &mirror, &conversation);
        let generation = session(&owner, &conversation).unwrap();
        caught_up.chats.extend(current_chats(&owner, &chats, "mirror-node", generation));
        assert_eq!(caught_up.left(&chats).as_deref(), Some("1 chat"));
        owner.reconciliation.changed(&conversation);
        repair(&owner, &mirror, &quiet);
        let now = current_chats(&owner, &chats, "mirror-node", generation);
        assert_eq!(now, std::slice::from_ref(&quiet), "the two are never current in the same instant");
        caught_up.chats.extend(now);
        assert_eq!(caught_up.left(&chats), None, "each has been current since the reconnect");

        // A check from an earlier connection is not proof about this one.
        assert!(current_chats(&owner, &chats, "mirror-node", generation + 1).is_empty());
        assert_eq!(CaughtUp::default().left(&[]).as_deref(), Some("the task list"));
        assert_eq!(CaughtUp::default().left(&chats).as_deref(), Some("2 chats and the task list"));
        std::fs::remove_dir_all(root).unwrap();
    }

    /// A long AI answer as 0.3.93 writes one: a card whose fence closes only at the very end.
    fn long_card() -> String {
        format!("Here is the model.\n```widget\n{{\"title\":\"T. rex\",\"data\":\"{}\"}}\n```", "x".repeat(MAX_TEXT + 1000))
    }

    fn verified(sync: &Sync, conversation: &str, node: &str) -> bool {
        sync.reconciliation.progress.lock().unwrap()
            .get(&(conversation.to_string(), node.to_string())).is_some_and(|receipt| receipt.verified)
    }

    fn texts(sync: &Sync, conversation: &str) -> Vec<String> {
        sync.store.load(conversation).unwrap().into_iter().map(|event| event.text).collect()
    }

    #[test]
    fn the_first_page_budget_counts_json_escaping_and_recipients() {
        assert!(page_carries(&long_card(), &[]));
        assert!(!page_carries(&"\n".repeat(PAGE_BYTES / 2), &[]));
        assert!(!page_carries(&long_card(), &["x".repeat(PAGE_BYTES - MAX_TEXT)]));
    }

    #[test]
    fn a_first_long_answer_waits_for_a_page_whether_live_or_history_arrives_first() {
        for history_first in [false, true] {
            let (root, owner, mirror, conversation) = setup();
            let text = format!("password=hunter2hunter2\n{}", long_card());
            let answer = owner.store.append(&conversation, "claude", "message", vec![], &text).unwrap();
            let live = owner.outgoing(&answer).unwrap();
            assert_eq!(live["owner_page_v1"], true);
            assert!(!live["text"].as_str().unwrap().contains("hunter2hunter2"));
            owner.store.append(&conversation, "human", "message", vec![], "Thank you").unwrap();
            let history = owner.history(&conversation, None, "first-history").unwrap();
            assert_eq!(history["history"][0]["owner_page_v1"], true);
            assert!(history["history"][1].get("owner_page_v1").is_none());
            let packets = if history_first { [history, live] } else { [live, history] };
            for payload in &packets {
                mirror.file(&packet("owner-node", payload.clone()), "Mac").unwrap();
            }
            let source = format!("ev:owner-node/{}", answer.id);
            let local = {
                let m = mirror.mirrors.lock().unwrap();
                assert!(m.chat_cursors.is_empty());
                assert!(!m.filed.contains(&source));
                m.map[&format!("owner-node/{conversation}")].clone()
            };
            assert_eq!(texts(&mirror, &local), ["Thank you"], "later messages still arrive");
            assert!(!verified(&mirror, &local, "owner-node"));

            let frames = repair(&owner, &mirror, &conversation);
            assert!(frames.iter().all(|frame| !frame.to_string().contains("hunter2hunter2")));
            assert!(verified(&mirror, &local, "owner-node"));
            assert!(verified(&owner, &conversation, "mirror-node"));
            for payload in packets {
                mirror.file(&packet("owner-node", payload), "Mac").unwrap();
            }
            let saved = mirror.store.load(&local).unwrap();
            assert_eq!(saved.len(), 2, "neither replay adds a copy");
            let whole = saved.iter().find(|e| e.source_event.as_deref() == Some(source.as_str())).unwrap();
            assert_eq!(whole.text, answer.text);
            assert!(whole.text.ends_with("\n```"));
            std::fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn a_first_answer_needs_an_explicit_matching_owner_offer_and_no_files() {
        let (root, owner, mirror, conversation) = setup();
        for case in ["legacy", "relay", "wrong_event", "missing", "via", "omitted"] {
            let answer = owner.store.append(&conversation, "claude", "message", vec![], &long_card()).unwrap();
            let mut live = owner.outgoing(&answer).unwrap();
            match case {
                "legacy" => { live.as_object_mut().unwrap().remove("owner_page_v1"); }
                "relay" => live["source_event"] = Value::String(format!("ev:other/{}", answer.id)),
                "wrong_event" => live["source_event"] = Value::String("ev:owner-node/different".into()),
                "missing" => { live.as_object_mut().unwrap().remove("source_event"); }
                "via" => live["via"] = Value::String("Relay".into()),
                "omitted" => live["attachments_omitted"] = Value::from(1),
                _ => unreachable!(),
            }
            let filed = mirror.file(&packet("owner-node", live), "Mac").unwrap()
                .unwrap_or_else(|| panic!("{case} must keep the immediate fallback"));
            assert!(filed.text.contains("cut short"), "{case}");
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_long_answer_from_the_owner_is_left_for_its_check_and_arrives_whole() {
        let (root, owner, mirror, conversation) = setup();
        owner.store.append(&conversation, "human", "message", vec![], "Begin").unwrap();
        repair(&owner, &mirror, &conversation);
        let local = mirror.mirrors.lock().unwrap().map.values().next().unwrap().clone();
        assert!(verified(&mirror, &local, "owner-node"));

        // The owner's AI answers with a card longer than one live message may be here.
        let answer = owner.store.append(&conversation, "claude", "message", vec![], &long_card()).unwrap();
        let mut live = owner.outgoing(&answer).unwrap();
        // An older owner that already checked here never needed to offer the page explicitly.
        live.as_object_mut().unwrap().remove("owner_page_v1");
        assert!(mirror.file(&packet("owner-node", live.clone()), "Mac").unwrap().is_none(), "no cut copy is filed");
        assert_eq!(texts(&mirror, &local), ["Begin"]);
        assert!(!verified(&mirror, &local, "owner-node"), "this copy is behind until the owner's check");
        owner.store.append(&conversation, "human", "message", vec![], "Thank you").unwrap();

        // The owner's next check brings the answer whole, with the message after it.
        repair_with(&owner, &mirror, &conversation, |_| true).expect("the check delivers the answer");
        assert_eq!(texts(&mirror, &local), ["Begin", answer.text.as_str(), "Thank you"]);
        assert!(texts(&mirror, &local)[1].ends_with("\n```"), "the card's fence is still closed");
        assert!(verified(&mirror, &local, "owner-node"));
        assert!(verified(&owner, &conversation, "mirror-node"));
        // The live packet delivered again, or late, adds nothing.
        assert!(mirror.file(&packet("owner-node", live), "Mac").unwrap().is_none());
        assert_eq!(mirror.store.load(&local).unwrap().len(), 3);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_persons_long_message_from_the_owner_is_still_filed_at_once() {
        let (root, owner, mirror, conversation) = setup();
        owner.store.append(&conversation, "human", "message", vec![], "Begin").unwrap();
        repair(&owner, &mirror, &conversation);
        let local = mirror.mirrors.lock().unwrap().map.values().next().unwrap().clone();

        // What a person typed wakes the AIs on this computer, and a check does not: it is not
        // left to wait, even though the copy filed is cut.
        let pasted = format!("Read this log\n{}", "x".repeat(MAX_TEXT + 1000));
        let ask = owner.store.append(&conversation, "human", "message", vec![], &pasted).unwrap();
        let filed = mirror.file(&packet("owner-node", owner.outgoing(&ask).unwrap()), "Mac").unwrap()
            .expect("a person's message is filed when it arrives");
        assert!(filed.text.contains("cut short"));
        assert_eq!(mirror.store.load(&local).unwrap().len(), 2);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_long_answer_among_the_owners_earlier_messages_is_left_for_its_check_and_arrives_whole() {
        let (root, owner, mirror, checked) = setup();
        owner.store.append(&checked, "human", "message", vec![], "Begin").unwrap();
        repair(&owner, &mirror, &checked);
        // A second conversation reaches this computer first as a packet of earlier messages.
        let conversation = owner.store.create("Models").unwrap().id;
        owner.store.append(&conversation, "human", "message", vec![], "Build it").unwrap();
        let answer = owner.store.append(&conversation, "claude", "message", vec![], &long_card()).unwrap();
        owner.store.append(&conversation, "human", "message", vec![], "Thank you").unwrap();
        let history = owner.catch_up(&["mirror-node".to_string()]).into_iter()
            .find(|packet| packet["conversation"] == conversation.as_str()).unwrap();
        assert_eq!(history["history"].as_array().unwrap().len(), 3);
        mirror.file(&packet("owner-node", history.clone()), "Mac").unwrap();
        let local = mirror.mirrors.lock().unwrap().map.get(&format!("owner-node/{conversation}")).unwrap().clone();
        assert_eq!(texts(&mirror, &local), ["Build it", "Thank you"], "no cut copy, and the message after it is filed");

        repair_with(&owner, &mirror, &conversation, |_| true).expect("the check delivers the answer");
        let held = texts(&mirror, &local);
        assert_eq!(held.len(), 3);
        assert!(held.contains(&answer.text), "the answer is here whole");
        assert!(verified(&mirror, &local, "owner-node"));
        assert!(verified(&owner, &conversation, "mirror-node"));
        // The same packet again adds nothing.
        mirror.file(&packet("owner-node", history), "Mac").unwrap();
        assert_eq!(mirror.store.load(&local).unwrap().len(), 3);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_message_too_large_for_a_check_page_is_still_filed_cut() {
        let (root, owner, mirror, conversation) = setup();
        owner.store.append(&conversation, "human", "message", vec![], "Begin").unwrap();
        repair(&owner, &mirror, &conversation);
        let local = mirror.mirrors.lock().unwrap().map.values().next().unwrap().clone();
        // No check can bring this one, so leaving it out would lose it altogether.
        let huge = owner.store.append(&conversation, "claude", "message", vec![], &"x".repeat(PAGE_BYTES + 32 * 1024)).unwrap();
        let mut live = owner.outgoing(&huge).unwrap();
        assert!(live.get("owner_page_v1").is_none());
        live["owner_page_v1"] = Value::Bool(true); // A claimed offer cannot override the receiver's page bound.
        let copy = mirror.file(&packet("owner-node", live), "Mac").unwrap()
            .expect("the cut copy is filed as before");
        assert!(copy.text.contains("cut short") && copy.text.chars().count() < MAX_TEXT + 200);
        // As before, the owner cannot put it in a page, and the copy stays out of sync.
        let error = repair_with(&owner, &mirror, &conversation, |_| true).unwrap_err();
        assert!(error.contains("byte limit"), "{error}");
        assert!(!verified(&mirror, &local, "owner-node"));
        assert!(!verified(&owner, &conversation, "mirror-node"));
        assert_eq!(mirror.store.load(&local).unwrap().len(), 2);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_reply_holding_a_secret_settles_like_any_other() {
        let (root, owner, mirror, conversation) = setup();
        owner.store.append(&conversation, "human", "message", vec![], "Begin").unwrap();
        repair(&owner, &mirror, &conversation);
        let local = mirror.mirrors.lock().unwrap().map.values().next().unwrap().clone();
        let typed = "use password=hunter2hunter2 for staging";
        let (reply, payload) = mirror.reply(&local, typed, &[]).unwrap();
        assert_ne!(reply.text, typed, "the store masks the secret");
        assert_eq!(payload["text"], typed, "the owner is sent what was typed and masks it itself");
        // What is remembered is what the owner will send back.
        assert_eq!(mirror.sent.lock().unwrap().as_slice(), [(local.clone(), reply.text.trim().to_string())]);
        let accepted = owner.store.append_imported(&conversation, "human", "message", vec![], typed,
            Some("PC".into()), Some(format!("ev:mirror-node/{}", reply.id))).unwrap();
        assert_eq!(accepted.text, reply.text, "both computers mask it the same way");
        let echo = owner.outgoing(&accepted).unwrap();
        // The live echo arrives first here, the order that left the reply waiting for good.
        assert!(mirror.file(&packet("owner-node", echo), "Mac").unwrap().is_none());
        assert!(!mirror.sent.lock().unwrap().iter().any(|(id, _)| id == &local), "nothing is left waiting for its echo");
        assert_eq!(mirror.store.load(&local).unwrap().len(), 2);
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
                &mirror, &packet("owner-node", page.value().unwrap()), "Mac", 1,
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
