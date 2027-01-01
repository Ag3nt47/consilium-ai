//! Copies conversations between the user's linked computers (Document 3, first step).
//!
//! Each chat message shown on one computer is sent to every paired computer as a `Chat` packet.
//! The receiver files it in a mirror conversation of its own, with the same synchronized title,
//! so the two councils never answer the same message: the computer the message was typed on
//! owns the turn. Mirrors are never sent back, which keeps two computers from echoing forever.
//! What the human types in a mirror (an answer to a REQUEST, or anything else) is not answered
//! here: it goes back to the computer that owns the conversation, which records it as
//! "You (<this computer>)" and runs the turn, so requests can be answered from either computer.
//!
//! Joint turns: both computers' AIs answer in one conversation.
//! - The human's message arriving in a mirror starts a turn there, with this computer's council.
//!   Their answers are sent back to the computer that owns the conversation and filed there as
//!   "<AI> (<computer>)", so the owner's AIs see them too (`take_contribution`).
//! - An AI answer from the other computer is read by a turn still running here (`Council::heard`).
//!   If none is, the AIs here get one turn of their own to react, at most once per human message
//!   on each computer (`may_react`), so two councils can never keep each other going.
//! - A conversation started before the computers were linked, or before a new computer was
//!   paired, is sent to it in full (`catch_up`), so its AIs can join in from the next message.
//! - Resumable reconciliation pages repair older gaps on reconnect; verified receipts, separate
//!   from transport acknowledgements, drive the shared-chat status shown in the sidebar.
//!
//! Fail-safes, because AIs on two computers may both be working:
//! - Each AI from another computer is named "<AI> (<computer>)", e.g. "Claude (MacBook)", on
//!   screen and in every AI's transcript, so two Claudes are never mistaken for one another.
//! - Imported messages never act here: no REQUEST, ADD_AI or REMEMBER takes effect. Only a
//!   human message starts a turn freely; an AI's answer starts at most one per human message.
//!   The network-wide task board is replicated independently of conversation ownership. Every
//!   authenticated computer can edit it; versioned records and deletion tombstones converge after
//!   simultaneous offline changes (`share_board`, `take_board`).
//! - Human messages and valid AI IDs are accepted from authenticated peers. Peer-specific
//!   custom IDs remain remote identities; text is capped in size.
//! - A computer that sends more than `MAX_PER_MINUTE` messages in a minute is paused for the
//!   rest of that minute, with one note in the mirror, so a runaway loop can't flood this one.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::mirror_journal::{Journaled, MirrorFile};
use crate::peer_protocol::{PacketKind, PeerPacket};
use crate::signal_chat::signal_text::native_command_receipt_ref;
use crate::store::{Event, JournalSource, Store};

#[path = "chat_reconcile.rs"]
mod reconcile;
pub use reconcile::{
    conversation_sync_status, set_focus_notifier, set_history_notifier, set_reconnect_notifier, set_sync_notifier,
    ConversationSyncStatus,
};

/// How many recently shared event ids are remembered, so an event shown twice is sent once.
const RECENT: usize = 4096;
/// Most messages accepted from one computer in any minute (by the time it sent them).
const MAX_PER_MINUTE: usize = 40;
/// Longest message text accepted from another computer, in characters.
const MAX_TEXT: usize = 64_000;
// Older peers dispatch ordinary messages by scanning their text. They must
// ignore a live proposal rather than interpreting every suggested owner as a request.
const CHECKED_HANDOFF: &str = "checked_handoff";

fn chat_targets(event: &Event, receipt: impl FnOnce() -> Option<Vec<String>>) -> Option<(String, Vec<String>)> {
    if event.sender != "human" && event.text.starts_with(crate::prompt::HANDOFF_PROPOSAL) {
        Some((CHECKED_HANDOFF.into(), receipt()?))
    } else {
        Some((event.kind.clone(), event.to.clone()))
    }
}

pub(crate) fn truncated_chat(text: &str) -> bool {
    text.chars().nth(MAX_TEXT).is_some()
}

const MINUTE_MS: u64 = 60_000;
/// Most earlier messages sent when a conversation is first shared with linked computers.
const HISTORY_LIMIT: usize = 200;
/// Largest earlier messages in one history packet, as they are written on the wire. The packet
/// travels in one peer frame, so this stays under that limit with room for the packet's own
/// fields. The rest of a long conversation follows page by page (`chat_reconcile`).
const HISTORY_BYTES: usize = crate::peer_protocol::MAX_FRAME_BYTES - 96 * 1024;
/// Turns another computer's AIs may start here by addressing AIs here by handle, per human message.
const MENTION_TURNS: u32 = 3;
/// How many of this computer's most recent conversations are sent to a newly linked computer.
const CATCH_UP: usize = 20;
/// How often to check for conversations a linked computer hasn't been sent yet.
const CATCH_UP_EVERY: std::time::Duration = std::time::Duration::from_secs(30);
/// Refresh transient model routes even when a peer disconnects and reconnects between polls.
const MODEL_CAPABILITY_REFRESH: std::time::Duration = std::time::Duration::from_secs(60);
/// `filed` marker for a packet whose message is being written: its retry checks the conversation first.
const PENDING: &str = "pending-event:";
const LEGACY_PENDING: &str = "pending:";
/// Replaces the raw filed packet ID for contributions that were checked by this version.
/// Only old raw IDs can identify an inbox packet dropped by the legacy local-sender filter.
const FILED_CONTRIBUTION: &str = "contribution-filed:";
/// A human reply is pending until its canonical journal event is durably present.
const PENDING_REPLY: &str = "pending-reply:";
/// How many events to inspect when recovering a pending write from an older version.
const RECHECK_EVENTS: usize = 50;
/// Raw bytes in one attachment packet. Base64 plus the signed JSON envelope stays below the
/// peer protocol's 1 MiB frame limit.
const ATTACHMENT_CHUNK_BYTES: usize = 640 * 1024;
/// PeerSync is a chat transport, not bulk storage. This covers ordinary phone photos and PDFs
/// while bounding queued disk/network use from one message.
const MAX_SYNC_ATTACHMENT_BYTES: usize = 8 * 1024 * 1024;
/// Bound one message as well as each file, so a large set of otherwise valid attachments cannot
/// fill the durable outbox or the receiver's staging folder.
const MAX_SYNC_MESSAGE_ATTACHMENT_BYTES: usize = 16 * 1024 * 1024;
const MAX_SYNC_ATTACHMENTS: usize = 8;
const MAX_ATTACHMENT_CHUNKS: u32 =
    (MAX_SYNC_ATTACHMENT_BYTES.div_ceil(ATTACHMENT_CHUNK_BYTES)) as u32;
const WORKSPACE_CHUNK_KIND: &str = "workspace_chunk_v1";
const WORKSPACE_OPEN_KIND: &str = "workspace_open_v1";
const MAX_WORKSPACE_FILES: usize = 16;
const MAX_WORKSPACE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_WORKSPACE_STAGES_PER_PEER: usize = 8;
const WORKSPACE_STAGE_TTL: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);

#[derive(Default, Serialize, Deserialize)]
struct Mirrors {
    /// "<node id>/<their conversation id>" -> the local mirror conversation id.
    map: HashMap<String, String>,
    /// Packet ids already filed, so re-reading the inbox at startup files nothing twice.
    #[serde(default)]
    filed: Journaled,
    /// This computer's conversations whose earlier messages have been sent to linked computers.
    #[serde(default)]
    backfilled: HashSet<String>,
    /// This computer's conversations -> the linked computers (node ids) sent all of it.
    #[serde(default)]
    shared_with: HashMap<String, HashSet<String>>,
    /// Owner sequence checkpoints are separate from the local mirror's event numbers.
    #[serde(default)]
    chat_cursors: HashMap<String, reconcile::Cursor>,
    /// Mirror messages whose durable transport admission failed; retried on the next inventory.
    #[serde(default)]
    chat_unsent: HashMap<String, HashSet<String>>,
    /// Locally authored mirror events remain pending until their original identity is seen on
    /// the owner; unlike the live echo hint, these receipts survive app restart.
    #[serde(default)]
    chat_pending: HashMap<String, HashSet<String>>,
    /// Local mirror events with nothing left to deliver: the owner has them, or can never take
    /// them (`give_up_pending_chat`).
    #[serde(default)]
    chat_confirmed: HashSet<String>,
    /// One-to-one migration receipts for imports predating source event identities.
    #[serde(default)]
    chat_legacy_matches: HashMap<String, String>,
    /// Relays confirmed by a source-bearing journal write, unlike old pre-write filed markers.
    #[serde(default)]
    chat_relayed: Journaled,
    /// Expected sender/body fingerprints for local mirror events, written with their pending IDs.
    #[serde(default)]
    chat_fingerprints: HashMap<String, String>,
    /// Historical local events without a provable admission baseline stay visibly unverified;
    /// replaying an ambiguous old human message could run its council twice.
    #[serde(default)]
    chat_uncertain: HashMap<String, HashSet<String>>,
    /// Latest host-specific switch request for each conversation and remote AI. Its pending
    /// state survives restart; only the destination's authenticated receipt can confirm it.
    #[serde(default)]
    linked_switches: HashMap<String, Vec<LinkedSwitchState>>,
    /// Exact, short-lived review grants from a mirror's authenticated conversation owner.
    #[serde(default)]
    owner_review_permits: HashMap<String, Vec<OwnerReviewPermit>>,
    #[serde(default)]
    owner_review_cutoffs: HashMap<String, OwnerReviewCutoff>,
}

/// The two sets that grow with every message go to the journal beside `mirrors.json`.
impl crate::mirror_journal::Kept for Mirrors {
    fn sets(&self) -> Vec<(&'static str, &Journaled)> {
        vec![("filed", &self.filed), ("chat_relayed", &self.chat_relayed)]
    }
    fn set_mut(&mut self, name: &str) -> Option<&mut Journaled> {
        match name {
            "filed" => Some(&mut self.filed),
            "chat_relayed" => Some(&mut self.chat_relayed),
            _ => None,
        }
    }
}

const LINKED_SWITCH_KIND: &str = "linked_ai_switch_v1";
const LINKED_SWITCH_OUTCOME_KIND: &str = "linked_ai_switch_outcome_v1";
const LINKED_SWITCH_RECEIPT: &str = "Linked AI switch outcome: ";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct LinkedSwitchRequest {
    node: String,
    agent: String,
    on: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct LinkedSwitchOutcome {
    request: LinkedSwitchRequest,
    applied: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct LinkedSwitchState {
    node: String,
    agent: String,
    on: bool,
    id: String,
    /// None while pending, Some only after the destination validates and responds.
    applied: Option<bool>,
    #[serde(default)]
    attempts: u8,
    /// Missing on older saved requests. Never automatically renew their authority.
    #[serde(default)]
    pairing: Option<String>,
}

#[derive(Serialize)]
pub struct LinkedSwitchView {
    node: String,
    agent: String,
    on: bool,
    id: String,
    applied: Option<bool>,
    needs_new_request: bool,
}

impl LinkedSwitchState {
    fn request(&self) -> LinkedSwitchRequest {
        LinkedSwitchRequest { node: self.node.clone(), agent: self.agent.clone(), on: self.on }
    }
}


// The unreleased v1 sender could evict unfinished records. Keep its wire traffic separate from
// lossless v2 chunks while retaining the existing version-1 on-disk replica/migration format.
const NETWORK_TASKS_KIND: &str = "network_tasks_v2";
const NETWORK_TASKS_ACK_KIND: &str = "network_tasks_v2_ack";
const NETWORK_TASKS_REJECTED: &str = "The peer rejected this task-board cycle and will retry.";
const BOARD_PACKET_BYTES: usize = 256 * 1024;
const MAX_BOARD_CHUNKS: usize = 1024;
/// How long no message has to arrive before the journal of `mirrors.json` is folded into it.
const FOLD_QUIET: std::time::Duration = std::time::Duration::from_secs(10);
const BOARD_POLL_EVERY: std::time::Duration = std::time::Duration::from_secs(1);
/// Even a continuously busy chat queue must make bounded progress on the task board. One board
/// page may join that queue after this wait; the next page waits again, so a large board cannot
/// crowd out live messages.
const BOARD_STARVATION: std::time::Duration = std::time::Duration::from_secs(5);

#[derive(Clone)]
struct BoardPackets {
    fingerprint: String,
    packets: Arc<Vec<Value>>,
}

struct BoardTransfer {
    snapshot: BoardPackets,
    session: Option<u64>,
    cycle: String,
    next: usize,
    admitting: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct BoardSyncMeta {
    fingerprint: String,
    cycle: String,
    index: usize,
    total: usize,
}

struct BoardReceive {
    session: u64,
    meta: BoardSyncMeta,
    received: HashSet<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct BoardCycle {
    fingerprint: String,
    cycle: String,
    session: Option<u64>,
}

fn board_page_ready(
    waiting: &mut HashMap<String, (u64, std::time::Instant)>,
    node: &str,
    generation: u64,
    queue_idle: bool,
    now: std::time::Instant,
) -> bool {
    if queue_idle {
        waiting.remove(node);
        return true;
    }
    let entry = waiting.entry(node.to_string()).or_insert((generation, now));
    if entry.0 != generation {
        *entry = (generation, now);
    }
    if now.saturating_duration_since(entry.1) >= BOARD_STARVATION {
        entry.1 = now;
        true
    } else {
        false
    }
}

pub struct Sync {
    store: Arc<Store>,
    lan_notes: crate::lan_notes::Inbox,
    path: PathBuf,
    /// `mirrors.json` and its journal. Reconciliation revisits unchanged checkpoints often; it
    /// compares in memory, so those saves write nothing.
    mirror_file: MirrorFile,
    /// Why the mirrors could not be read. Until then nothing is filed or saved.
    unreadable: Option<String>,
    mirrors: Mutex<Mirrors>,
    /// Identity reads serve synchronous UI requests and must not wait for history filing,
    /// attachment work or durable writes performed under `mirrors`.
    mirror_origins: RwLock<HashMap<String, (String, String)>>,
    recent: Mutex<(HashSet<String>, VecDeque<String>)>,
    /// Per computer: send times of recently accepted messages, and when it was last paused.
    rate: Mutex<HashMap<String, (VecDeque<u64>, u64)>>,
    /// This computer's node id, to pick out replies meant for it.
    me: Mutex<String>,
    /// Messages typed in a mirror here, as (mirror, text): already shown, so the owner's copy
    /// coming back is skipped once.
    sent: Mutex<Vec<(String, String)>>,
    relay: OnceLock<Relay>,
    relay_recovery: OnceLock<RelayRecovery>,
    wake: OnceLock<Wake>,
    owner_approval: OnceLock<OwnerApproval>,
    owner_review: OnceLock<OwnerReview>,
    switch_changed: OnceLock<SwitchChanged>,
    /// Stops a conversation here for a linked computer; says whether that was news.
    stop_linked: OnceLock<StopLinked>,
    switch_member: OnceLock<SwitchMember>,
    switch_send: Mutex<()>,
    /// Per conversation: the human message the AIs here last started a turn of their own to react
    /// to another computer's answer for (its sequence number).
    reacted: Mutex<HashMap<String, u64>>,
    /// Per conversation: the human message, and how many turns handles have started since it.
    addressed: Mutex<HashMap<String, (u64, u32)>>,
    /// Host resources reported by authenticated peer node ID.
    resources: Mutex<HashMap<String, PeerResourceReport>>,
    reconciliation: reconcile::Reconciliation,
    /// Retry the journal-backed approval proofs after failed outbox admission.
    approval_replay_needed: AtomicBool,
    /// Last task-board fingerprint successfully queued for each connected peer.
    board_sent: Mutex<HashMap<String, String>>,
    /// Transport generation that earned each receipt; reconnects must receive a full cycle.
    board_sessions: Mutex<HashMap<String, u64>>,
    board_transfers: Mutex<HashMap<String, BoardTransfer>>,
    /// Transfer identity last fully admitted to the durable outbox for each peer.
    board_cycles: Mutex<HashMap<String, BoardCycle>>,
    /// Application-level receipts: the peer merged and saved every page in this cycle.
    board_acked: Mutex<HashMap<String, BoardCycle>>,
    board_receives: Mutex<HashMap<String, BoardReceive>>,
    /// Current sessions in which this computer merged a complete incoming cycle from the peer.
    board_received_sessions: Mutex<HashMap<String, u64>>,
    board_waiting: Mutex<HashMap<String, (u64, std::time::Instant)>>,
    board_cache: Mutex<Option<((std::time::SystemTime, u64), BoardPackets)>>,
    /// Most recent board-send failure. It is visible in reconnect status and the startup check
    /// instead of being discarded by a best-effort polling caller.
    board_error: Mutex<Option<String>>,
    /// Most recent authenticated board page per peer that could not be validated or saved.
    /// A malformed board from one computer must not mark every reconnect as failed.
    board_receive_errors: Mutex<HashMap<String, String>>,
    /// Authenticated rejection returned by the peer for this computer's current board cycle.
    board_peer_errors: Mutex<HashMap<String, String>>,
    /// Tells every app window that a linked computer changed the universal board.
    board_change: OnceLock<BoardChange>,
    sync_note: OnceLock<SyncNote>,
    reply_filing: Mutex<()>,
    workspace_dir: PathBuf,
}

#[derive(Clone, Serialize)]
pub struct PeerResourceReport {
    #[serde(flatten)]
    resources: crate::resources::HostResources,
    supports_request_id: bool,
    request_id: Option<String>,
    /// Credential-free local model routes learned from this authenticated peer packet.
    model_capabilities: Vec<crate::customai::ModelCapability>,
    /// Local classification is independent of the optional provider model name.
    local_review_agents: Vec<String>,
    voice_capabilities: Vec<crate::voice_packs::VoiceProfile>,
}

/// Why an incoming message was turned away.
#[derive(Debug, PartialEq)]
enum Verdict {
    Accept,
    /// Over the limit; `true` the first time in this pause, so one note is written.
    Flooding(bool),
}

static SYNC: OnceLock<Sync> = OnceLock::new();

#[derive(Clone, Debug, Serialize)]
pub struct WorkspaceNotice {
    pub conversation: String,
    pub path: String,
    pub name: String,
    pub computer: String,
    pub revision: String,
    pub omitted: usize,
}

type WorkspaceHandler = Box<dyn Fn(WorkspaceNotice) + Send + std::marker::Sync>;
static WORKSPACE_NOTIFIER: OnceLock<WorkspaceHandler> = OnceLock::new();

pub fn set_workspace_notifier(
    handler: impl Fn(WorkspaceNotice) + Send + std::marker::Sync + 'static,
) {
    let _ = WORKSPACE_NOTIFIER.set(Box::new(handler));
}

/// Packet kind for "the human deleted this message". Older builds ignore it.
const RETRACT_KIND: &str = "retract";
/// "Stop all": stops every AI in one conversation. Sent as Consilium, so an older version ignores it.
const STOP_KIND: &str = "stop_v1";
/// Only explicit, locally journaled ordinary automatic approvals use this control frame.
const AUTO_APPROVAL_KIND: &str = "auto_approval_v1";
const AUTO_APPROVAL_REQUEST_KIND: &str = "auto_approval_request_v1";
const CLOUD_REVIEW_OUTCOME_KIND: &str = "cloud_review_outcome_v1";
const LOCAL_REVIEW_INTENT_KIND: &str = "local_review_intent_v1";
const LOCAL_REVIEW_REVOKE_KIND: &str = "local_review_revoke_v1";
pub(crate) const PEER_CLOUD_REVIEW_OUTCOME: &str = "Peer cloud review outcome: ";
const APPROVAL_INTENT_MAX_AGE_MS: u64 = 120_000;
const MAX_APPROVAL_REFS: usize = 1024;

/// Runs after a linked computer's deletion is applied here (stops the turn, drops its tasks).
type RetractedHandler = Box<dyn Fn(&str, &Event) + Send + std::marker::Sync>;
static RETRACTED: OnceLock<RetractedHandler> = OnceLock::new();

/// Sets what happens here after a linked computer deletes one of the human's messages.
pub fn on_retracted(handler: impl Fn(&str, &Event) + Send + std::marker::Sync + 'static) {
    let _ = RETRACTED.set(Box::new(handler));
}

/// Pending owner requests are cheap to retry even in a large unchanged conversation.
struct OwnerApprovalSnapshot {
    log_len: u64,
    updated: u64,
    retracted: HashSet<String>,
    requests: Vec<crate::autocontinue::RemoteApprovalRequest>,
    reviews: Vec<RemoteReviewItem>,
}

impl OwnerApprovalSnapshot {
    /// Auto-run covers ordinary requests independently of task rounds. Recheck the review
    /// setting on every poll because toggling Auto-continue leaves the journal unchanged.
    fn scheduled(&self, auto_continue: bool) -> (&[crate::autocontinue::RemoteApprovalRequest], Option<&[RemoteReviewItem]>) {
        (&self.requests, auto_continue.then_some(self.reviews.as_slice()))
    }
}

#[derive(Clone)]
struct RemoteReviewItem {
    item: crate::cloud_review::Item,
    ts: u64,
}

#[derive(Clone, Deserialize, Serialize)]
struct OwnerReviewIntent {
    item: crate::cloud_review::Item,
    issued_ms: u64,
}

#[derive(Clone, Deserialize, Serialize)]
struct OwnerReviewPermit {
    item: crate::cloud_review::Item,
    owner: String,
    pairing: String,
    issued_ms: u64,
    expires_ms: u64,
}

#[derive(Clone, Deserialize, Serialize)]
struct OwnerReviewCutoff {
    owner: String,
    pairing: String,
    issued_ms: u64,
}

#[derive(Clone, Deserialize, Serialize)]
pub(crate) struct CloudReviewProof {
    #[serde(flatten)]
    pub receipt: crate::cloud_review::Receipt,
    pub quote: String,
}

fn completed_cloud_review(receipt: &crate::cloud_review::Receipt) -> bool {
    use crate::cloud_review::{Action, Kind};
    receipt.completed && matches!((receipt.item.kind, receipt.action),
        (Kind::Request, Action::Approve | Action::Deny) | (Kind::Command, Action::Deny))
}

/// Whether the computer that wrote imported AI message `event` already ran, denied or reviewed
/// box `index`. Its records name the message by its original ID, not by this computer's copy.
pub(crate) fn handled_at_source(events: &[Event], event: &Event, index: usize) -> bool {
    let Some(source) = event.source_event.as_deref() else { return false };
    let Some((_, original)) = source_parts(source) else { return false };
    if crate::runcmd::handled(events, original, index) { return true; }
    let Some(quote) = review_quote(event, crate::cloud_review::Kind::Command, index) else { return false };
    events.iter().filter_map(peer_cloud_review_proof).any(|proof| {
        let item = &proof.receipt.item;
        item.kind == crate::cloud_review::Kind::Command && item.event_id == source && item.index == index
            && item.sender == event.sender && proof.quote == quote
    })
}

fn review_quote(event: &Event, kind: crate::cloud_review::Kind, index: usize) -> Option<String> {
    match kind {
        crate::cloud_review::Kind::Request => {
            let request = crate::store::requests_in(&event.text).into_iter().nth(index)?;
            (!crate::prompt::requires_human_approval(&request)).then_some(request)
        }
        crate::cloud_review::Kind::Command => {
            let block = crate::runcmd::fenced_blocks(&event.text).into_iter().nth(index)?;
            crate::runcmd::closed_shell_box(&block).then(|| format!("{}\n{}", block.lang, block.code))
        }
    }
}

fn remote_review_candidates(events: &[Event], requests: &[crate::autocontinue::RemoteApprovalRequest], now: u64) -> Vec<RemoteReviewItem> {
    use crate::cloud_review::{Item, Kind, MAX_AGE, MAX_PROPOSAL};
    let proofs: Vec<_> = events.iter().filter_map(peer_cloud_review_proof).collect();
    let mut requests_by_source = HashMap::<&str, Vec<_>>::new();
    for request in requests { requests_by_source.entry(&request.source).or_default().push(request); }
    let cutoff = now.saturating_sub(MAX_AGE);
    let mut candidates = Vec::new();
    for event in events.iter().filter(|event| event.via.is_some() && event.ts >= cutoff
        && event.sender != "human" && event.sender != crate::council::CONSILIUM
        && matches!(event.kind.as_str(), "message" | "error")) {
        let Some(source) = event.source_event.as_ref().filter(|source| source_parts(source).is_some()) else { continue };
        let asks = requests_by_source.get(source.as_str());
        let blocks = if event.kind == "message" && event.text.contains("```") { crate::runcmd::fenced_blocks(&event.text) } else { vec![] };
        if asks.is_none() && blocks.is_empty() { continue; }
        let mut original = event.clone();
        original.requests = crate::store::requests_in(&original.text);
        let digest = crate::cloud_review::source_digest(&original);
        let make_item = |index, kind| Item { event_id: source.clone(), index, kind, digest: digest.clone(), sender: event.sender.clone() };
        for request in asks.into_iter().flatten() {
            if review_quote(event, Kind::Request, request.index).is_some_and(|quote| quote.len() <= MAX_PROPOSAL) {
                candidates.push(RemoteReviewItem { item: make_item(request.index, Kind::Request), ts: event.ts });
            }
        }
        let Some((_, source_id)) = source_parts(source) else { continue };
        for (index, block) in blocks.into_iter().enumerate() {
            if !crate::runcmd::closed_shell_box(&block) || block.code.len() > MAX_PROPOSAL { continue; }
            let item = make_item(index, Kind::Command);
            let quote = format!("{}\n{}", block.lang, block.code);
            if proofs.iter().any(|proof| proof.receipt.item == item && proof.quote == quote)
                || crate::runcmd::handled(events, &event.id, index) || crate::runcmd::handled(events, source_id, index) { continue; }
            candidates.push(RemoteReviewItem { item, ts: event.ts });
        }
    }
    candidates
}

/// Imported cloud-review notes are evidence only. The originating node must match the
/// exact source identity, with a completed allowed action. Consumers also match the quote
/// against the actual stored request/fence before resolving the card.
impl CloudReviewProof {
    pub(crate) fn matches_request(&self, event: &Event, index: usize, request: &str) -> bool {
        let item = &self.receipt.item;
        if item.kind != crate::cloud_review::Kind::Request || item.index != index || item.sender != event.sender
            || event.via.is_none() || event.source_event.as_deref() != Some(item.event_id.as_str())
            || self.quote != request || crate::prompt::requires_human_approval(request)
        { return false; }
        let mut original = event.clone();
        original.requests = crate::store::requests_in(&original.text);
        crate::cloud_review::source_digest(&original) == item.digest
    }
}

pub(crate) fn peer_cloud_review_proof(event: &Event) -> Option<CloudReviewProof> {
    if event.sender != crate::council::CONSILIUM || event.kind != "system" || event.via.is_none() { return None; }
    let (origin, _) = source_parts(event.source_event.as_deref()?)?;
    let proof: CloudReviewProof = serde_json::from_str(event.text.lines().next()?.strip_prefix(PEER_CLOUD_REVIEW_OUTCOME)?).ok()?;
    (completed_cloud_review(&proof.receipt)
        && source_parts(&proof.receipt.item.event_id).is_some_and(|(node, _)| node == origin)
        && valid_hex_digest(&proof.receipt.item.digest)).then_some(proof)
}

struct OwnerApprovalRetry {
    references: String,
    retry_at: u64,
    delay_ms: u64,
}

impl OwnerApprovalRetry {
    fn sent(references: String, now: u64, previous: Option<&Self>) -> Self {
        let delay_ms = previous.filter(|saved| saved.references == references)
            .map_or(30_000, |saved| (saved.delay_ms * 2).min(120_000));
        Self { references, retry_at: now.saturating_add(delay_ms), delay_ms }
    }
}

/// The wire form of one shared message.
#[derive(Serialize, Deserialize)]
struct Shared {
    conversation: String,
    title: String,
    id: String,
    sender: String,
    kind: String,
    #[serde(default)]
    to: Vec<String>,
    text: String,
    #[serde(default)]
    via: Option<String>,
    #[serde(flatten)]
    routing: ChatRouting,
    /// Set when the human typed this in a mirror: the node id of the computer that owns
    /// `conversation`, which is its own id there. Every other computer ignores it.
    #[serde(default)]
    owner: Option<String>,
    /// With kind "history": the conversation's earlier messages, oldest first. Older versions
    /// skip anything that isn't kind "message", so they ignore it.
    #[serde(default)]
    history: Vec<Earlier>,
    /// Files on this message. Their bytes arrive first in bounded `attachment_chunk` packets.
    #[serde(default)]
    attachments: Vec<SharedAttachment>,
    /// Local files that could not safely cross PeerSync (unreadable or larger than its limit).
    #[serde(default)]
    attachments_omitted: usize,
    /// Present only when `kind` is `attachment_chunk`.
    #[serde(default)]
    attachment_chunk: Option<AttachmentChunk>,
    /// Present only for task-board pages and their application-level receipt. Older builds ignore
    /// it and continue to merge the page, but cannot claim reconnect completion.
    #[serde(default)]
    board_sync: Option<BoardSyncMeta>,
}

/// One earlier message in a history packet.
#[derive(Serialize, Deserialize)]
struct Earlier {
    id: String,
    sender: String,
    #[serde(default)]
    to: Vec<String>,
    text: String,
    #[serde(default)]
    via: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_event: Option<String>,
    #[serde(flatten)]
    routing: ChatRouting,
}

fn contribution_payload(mut shared: Shared) -> Result<Value, serde_json::Error> {
    if shared.kind == CHECKED_HANDOFF {
        shared.routing.handoff_owner = shared.owner.take();
    }
    serde_json::to_value(shared)
}

// Keep a real chat message even when an older or skewed peer supplied no usable time.
// Use the same upper bound as the reconciliation pages. A zero needs a source anchor
// that this field cannot represent, so it keeps the existing arrival-time fallback.
fn read_journal_time<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<u64>, D::Error> {
    Ok(Value::deserialize(input)?.as_u64().filter(|&time| {
        time > 0 && time <= crate::store::now_ms().saturating_add(24 * 60 * 60 * 1_000)
    }))
}

/// Optional provenance travels separately from the visible message and its chat identity.
#[derive(Clone, Default, Serialize, Deserialize)]
struct ChatRouting {
    #[serde(default, deserialize_with = "read_journal_time", skip_serializing_if = "Option::is_none")]
    journal_time_v1: Option<u64>,
    /// Older conversation owners mark unknown contributions filed, even when
    /// skipped. Keep this route out of their ordinary contribution handler.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    handoff_owner: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    trigger: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    signal_group: Option<String>,
    /// This owner can supply the whole answer on its next check, even on a new link.
    /// Never sent in a contribution or a check page. Older peers can ignore it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    owner_page_v1: bool,
}

pub(crate) fn source_parts(source: &str) -> Option<(&str, &str)> {
    let (node, id) = source.strip_prefix("ev:")?.split_once('/')?;
    let valid_part = |value: &str, max| !value.is_empty() && value.len() <= max
        && value.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'));
    (valid_part(node, 64) && valid_part(id, 128)).then_some((node, id))
}

fn valid_signal_group(group: &str) -> bool {
    !group.is_empty() && group.len() <= 512 && group.bytes().all(|byte| byte.is_ascii_graphic())
}

/// The system of the linked computer that wrote imported message `event`, as that computer last
/// reported it over its authenticated link. None until it has reported since this app started.
pub(crate) fn author_os(event: &Event) -> Option<String> {
    let (node, _) = source_parts(event.source_event.as_deref()?)?;
    SYNC.get()?.peer_resources().get(node).map(|host| host.os.clone())
}

fn canonical_source_of(event: &Event, node: &str) -> Option<String> {
    event.source_event.clone().or_else(|| (!node.is_empty()).then(|| format!("ev:{node}/{}", event.id)))
}

impl ChatRouting {
    // Live messages, legacy history and mirror retries can reach the journal before
    // a reconciliation page. The page already carries its own timestamp.
    fn live(event: &Event, resolve: impl FnOnce(&str) -> Option<String>) -> Self {
        Self { journal_time_v1: (event.ts > 0).then_some(event.ts), ..Self::outgoing(event, resolve) }
    }

    fn outgoing(event: &Event, resolve: impl FnOnce(&str) -> Option<String>) -> Self {
        let trigger = event.trigger.as_deref().and_then(|id| {
            if source_parts(id).is_some() { Some(id.to_string()) } else { resolve(id) }
        }).filter(|source| {
            let Some((_, id)) = source_parts(source) else { return false };
            event.sender != "human"
                || native_command_receipt_ref(&event.sender, &event.kind, &event.text, event.via.as_deref()) == Some(id)
        });
        let signal_group = if event.sender == "human" && event.via.as_deref() == Some("Signal") {
            event.signal_group.clone().filter(|group| valid_signal_group(group))
        } else { None };
        Self { trigger, signal_group, ..Self::default() }
    }

    fn with_owner_page(mut self, event: &Event) -> Self {
        // History carries no attachment manifest. Only the owner can tell whether the
        // original can travel without a separate file transfer.
        self.owner_page_v1 = event.sender != "human" && event.kind == "message"
            && event.via.is_none() && event.source_event.is_none() && event.attachments.is_empty()
            && event.text.len() > MAX_TEXT && truncated_chat(&event.text)
            && reconcile::page_carries(&event.text, &event.to);
        self
    }

    fn offers_page(&self, node: &str, id: &str, source: Option<&str>, via: Option<&str>) -> bool {
        // Only trust an offer for the authenticated owner's own journal event. A relay,
        // an inferred legacy source or an offer alone can never verify a message.
        self.owner_page_v1 && via.is_none() && source.and_then(source_parts) == Some((node, id))
    }

    fn trigger_in(&self, me: &str, resolve: impl FnOnce(&str) -> Option<String>) -> Option<String> {
        let trigger = self.trigger.as_deref()?;
        let (node, id) = source_parts(trigger)?;
        resolve(trigger).or_else(|| {
            // An owner's own ID is unchanged. Preserve other unresolved identities so an
            // earlier message arriving during catch-up can still establish the route.
            if node == me && crate::store::valid_id(id) { Some(id.to_string()) } else { Some(trigger.to_string()) }
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn message_trigger_in(
        &self, sender: &str, text: &str, via: Option<&str>, source: &str, peer: &str, me: &str,
        resolve: impl FnOnce(&str) -> Option<String>,
    ) -> Option<String> {
        if sender == "human" {
            // Only the authenticated runner's own journal source can carry a human receipt's
            // trigger, and the referenced command must match that exact trigger.
            let (origin, _) = source_parts(source)?;
            let (_, trigger_id) = source_parts(self.trigger.as_deref()?)?;
            if origin != peer || native_command_receipt_ref(sender, "message", text, via) != Some(trigger_id) {
                return None;
            }
        }
        self.trigger_in(me, resolve)
    }

    fn signal_group_in(&self, sender: &str, via: Option<&str>, source: &str, peer: &str) -> Option<String> {
        // Only the authenticated peer that originated a native Signal message may attest its
        // group. A desktop/relay message cannot acquire a route from a label or another peer.
        if sender != "human" || via != Some("Signal") || source_parts(source).map(|(node, _)| node) != Some(peer) {
            return None;
        }
        self.signal_group.clone().filter(|group| valid_signal_group(group))
    }
}

/// A file named by a shared message. The digest binds every chunk to the final file.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct SharedAttachment {
    id: String,
    name: String,
    size: u64,
    chunks: u32,
    sha256: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct AttachmentChunk {
    #[serde(flatten)]
    file: SharedAttachment,
    index: u32,
    data: String,
}

struct PreparedAttachment {
    file: SharedAttachment,
    bytes: Vec<u8>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct WorkspaceFileWire {
    path: String,
    size: u64,
    chunks: u32,
    sha256: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct WorkspaceChunkWire {
    transfer: String,
    owner: String,
    file: WorkspaceFileWire,
    index: u32,
    data: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct WorkspaceOpenWire {
    transfer: String,
    owner: String,
    main: String,
    revision: String,
    files: Vec<WorkspaceFileWire>,
    #[serde(default)]
    omitted: usize,
}

/// Records a message typed in a mirror in the owner's conversation and runs its turn:
/// (conversation, text, targets, sending computer's name, original journal source, files, runner trigger).
type Relay = Box<dyn Fn(&str, &str, Vec<String>, &str, JournalSource<'_>, Vec<crate::attach::Attachment>, Option<String>) -> Result<Event, String> + Send + std::marker::Sync>;
/// Accounts for a runner receipt already present in the owner's journal.
type RelayRecovery = Box<dyn Fn(&Event) -> Result<(), String> + Send + std::marker::Sync>;

/// Lets this computer's AIs answer a message filed from a linked computer:
/// (conversation, the event, whether they may start a turn of their own). See `Engine::from_linked`.
type Wake = Box<dyn Fn(&str, &Event, &dyn Fn() -> bool) + Send + std::marker::Sync>;
type OwnerApproval = Box<dyn Fn(&str, &[(String, usize)]) + Send + std::marker::Sync>;
type OwnerReview = Box<dyn Fn(&str, &crate::cloud_review::Item) + Send + std::marker::Sync>;
type SwitchChanged = Box<dyn Fn(&str, &str, bool) + Send + std::marker::Sync>;
type StopLinked = Box<dyn Fn(&str) -> Result<bool, String> + Send + std::marker::Sync>;
type SwitchMember = Box<dyn Fn(&str) -> bool + Send + std::marker::Sync>;
type BoardChange = Box<dyn Fn() + Send + std::marker::Sync>;
type SyncNote = Box<dyn Fn(&str, &str) + Send + std::marker::Sync>;

impl Sync {
    pub fn new(store: Arc<Store>, link_dir: &Path) -> Self {
        let path = link_dir.join("mirrors.json");
        // Starting this anew would file every shared conversation a second time, so when it cannot
        // be read nothing is filed or saved, and the person is told why.
        let (mirrors, mirror_file, unreadable) = match MirrorFile::open::<Mirrors>(&path) {
            Ok((mirrors, file)) => (mirrors, file, None),
            Err(why) => {
                crate::saved::problem(&path, &why);
                (Mirrors::default(), MirrorFile::closed(&path), Some(why))
            }
        };
        let mirror_origins = mirrors.map.iter().map(|(key, local)| {
            // Even an unreadable legacy origin remains a mirror/tombstone, just as map.values()
            // previously reported it. Only origin() needs a parseable owner/conversation pair.
            let origin = key.split_once('/').map(|(node, remote)| (node.to_string(), remote.to_string())).unwrap_or_default();
            (local.clone(), origin)
        }).collect();
        Sync {
            store,
            lan_notes: crate::lan_notes::Inbox::open(link_dir),
            path,
            mirror_file,
            unreadable,
            mirrors: Mutex::new(mirrors),
            mirror_origins: RwLock::new(mirror_origins),
            recent: Mutex::new((HashSet::new(), VecDeque::new())),
            rate: Mutex::new(HashMap::new()),
            me: Mutex::new(String::new()),
            sent: Mutex::new(Vec::new()),
            relay: OnceLock::new(),
            relay_recovery: OnceLock::new(),
            wake: OnceLock::new(),
            owner_approval: OnceLock::new(),
            owner_review: OnceLock::new(),
            switch_changed: OnceLock::new(),
            stop_linked: OnceLock::new(),
            switch_member: OnceLock::new(),
            switch_send: Mutex::new(()),
            reacted: Mutex::new(HashMap::new()),
            addressed: Mutex::new(HashMap::new()),
            resources: Mutex::new(HashMap::new()),
            reconciliation: reconcile::Reconciliation::default(),
            approval_replay_needed: AtomicBool::new(false),
            board_sent: Mutex::new(HashMap::new()),
            board_sessions: Mutex::new(HashMap::new()),
            board_transfers: Mutex::new(HashMap::new()),
            board_cycles: Mutex::new(HashMap::new()),
            board_acked: Mutex::new(HashMap::new()),
            board_receives: Mutex::new(HashMap::new()),
            board_received_sessions: Mutex::new(HashMap::new()),
            board_waiting: Mutex::new(HashMap::new()),
            board_cache: Mutex::new(None),
            board_error: Mutex::new(None),
            board_receive_errors: Mutex::new(HashMap::new()),
            board_peer_errors: Mutex::new(HashMap::new()),
            board_change: OnceLock::new(),
            sync_note: OnceLock::new(),
            reply_filing: Mutex::new(()),
            workspace_dir: link_dir.join("workspaces"),
        }
    }

    /// Records an authenticated control packet before it starts any side effect. Reliable
    /// delivery can replay an inbox after restart; model inference must never run twice for it.
    fn take_control_once(&self, packet: &PeerPacket) -> Result<bool, String> {
        let mut mirrors = self.mirrors.lock().unwrap();
        if !mirrors.filed.insert(packet.id.clone()) { return Ok(false); }
        if let Err(error) = self.save(&mirrors) {
            mirrors.filed.remove(&packet.id);
            return Err(error);
        }
        Ok(true)
    }

    /// The newest human message in `conversation` (its sequence number).
    fn last_human(&self, conversation: &str) -> Option<u64> {
        self.store.load(conversation).unwrap_or_default().into_iter().rev().find(|e| e.sender == "human" && e.kind == "message").map(|e| e.seq)
    }

    /// Whether another computer's AI addressing AIs here by handle may start a turn for them:
    /// up to `MENTION_TURNS` times per human message, so two councils can't keep calling each other.
    fn may_address(&self, conversation: &str) -> bool {
        let Some(human) = self.last_human(conversation) else { return false };
        let mut a = self.addressed.lock().unwrap();
        let entry = a.entry(conversation.to_string()).or_insert((human, 0));
        if entry.0 != human {
            *entry = (human, 0);
        }
        if entry.1 >= MENTION_TURNS {
            return false;
        }
        entry.1 += 1;
        true
    }

    /// Whether the AIs here may start a turn of their own to react to another computer's AI in
    /// `conversation`: once per human message there.
    fn may_react(&self, conversation: &str) -> bool {
        let Some(human) = self.last_human(conversation) else { return false };
        let mut reacted = self.reacted.lock().unwrap();
        if reacted.get(conversation) == Some(&human) {
            return false;
        }
        reacted.insert(conversation.to_string(), human);
        true
    }

    /// Hands `e`, just filed in `conversation` from a linked computer, to this computer's AIs.
    fn notify(&self, conversation: &str, e: &Event) {
        if let Some(wake) = self.wake.get() {
            let human = e.sender == "human";
            let addressed = !human && !crate::prompt::linked_mentions(e).is_empty();
            if !human && !addressed && crate::prompt::checked_proposal(&e.text) { return; }
            wake(conversation, e, &|| human || if addressed { self.may_address(conversation) } else { self.may_react(conversation) });
        }
    }

    /// Counts a message `node` sent at `ts`, against the per-minute limit.
    fn admit(&self, node: &str, ts: u64) -> Verdict {
        let mut rate = self.rate.lock().unwrap();
        let (times, paused_at) = rate.entry(node.to_string()).or_default();
        while times.front().is_some_and(|&t| t + MINUTE_MS <= ts) {
            times.pop_front();
        }
        if times.len() >= MAX_PER_MINUTE {
            let first = *paused_at == 0 || *paused_at + MINUTE_MS <= ts;
            if first {
                *paused_at = ts;
            }
            return Verdict::Flooding(first);
        }
        times.push_back(ts);
        Verdict::Accept
    }

    fn is_mirror(&self, conversation: &str) -> bool {
        self.mirror_origins.read().unwrap().contains_key(conversation)
    }

    /// The owning computer's node id and its conversation id, if `conversation` is a mirror.
    fn origin(&self, conversation: &str) -> Option<(String, String)> {
        let index = self.mirror_origins.read().unwrap();
        let origin = index.get(conversation)?;
        if origin.0.is_empty() && origin.1.is_empty() { return None; }
        Some(origin.clone())
    }

    /// Publish the identity while mirror creation still holds the cleanup admission lock.
    /// Never perform I/O or acquire `mirrors` while holding this tiny index lock.
    fn remember_mirror(&self, node: &str, remote: &str, local: &str) {
        let identity = (node.to_string(), remote.to_string());
        self.mirror_origins.write().unwrap().insert(local.to_string(), identity);
    }

    fn forget_mirror(&self, local: &str) {
        self.mirror_origins.write().unwrap().remove(local);
    }

    fn retain_failed_chat(&self, event: &Event) {
        if !self.is_mirror(&event.conversation) { return; }
        let mut mirrors = self.mirrors.lock().unwrap();
        mirrors.chat_unsent.entry(event.conversation.clone()).or_default().insert(event.id.clone());
        let _ = self.save(&mirrors);
    }

    fn track_pending_chat(&self, event: &Event) -> Result<(), String> {
        let source = format!("ev:{}/{}", self.me.lock().unwrap(), event.id);
        let digest = reconcile::fingerprint(&event.sender, &event.text);
        let mut mirrors = self.mirrors.lock().unwrap();
        if mirrors.chat_confirmed.contains(&event.id) || mirrors.filed.contains(&source) { return Ok(()); }
        mirrors.chat_fingerprints.insert(event.id.clone(), digest);
        mirrors.chat_pending.entry(event.conversation.clone()).or_default().insert(event.id.clone());
        self.save(&mirrors)
    }

    /// Settle only the local event named by the owner's canonical source identity. Text is an
    /// old live-UI echo hint, never the identity used for durable synchronization receipts.
    fn settle_pending_chat(&self, mirrors: &mut Mirrors, local: &str, source: &str, sender: &str, text: &str) -> Result<bool, String> {
        let prefix = format!("ev:{}/", self.me.lock().unwrap());
        let Some(id) = source.strip_prefix(&prefix) else { return Ok(false) };
        let pending = mirrors.chat_pending.get(local).is_some_and(|events| events.contains(id));
        let uncertain = mirrors.chat_uncertain.get(local).is_some_and(|events| events.contains(id));
        if let Some(expected) = mirrors.chat_fingerprints.get(id) {
            if expected != &reconcile::fingerprint(sender, text) {
                return Err("owner echo disagrees with the local source message".into());
            }
        } else if pending || uncertain {
            return Err("owner echo source has not been checked against the local journal".into());
        }
        if !pending && !uncertain { return Ok(false); }
        if let Some(events) = mirrors.chat_pending.get_mut(local) { events.remove(id); }
        if let Some(events) = mirrors.chat_uncertain.get_mut(local) { events.remove(id); }
        mirrors.chat_confirmed.insert(id.to_string());
        if let Some(events) = mirrors.chat_unsent.get_mut(local) { events.remove(id); }
        let mut sent = self.sent.lock().unwrap();
        if let Some(index) = sent.iter().position(|(conversation, body)| conversation == local && body == text.trim()) {
            sent.remove(index);
        }
        Ok(true)
    }

    /// Whether the owning computer can never take `event`. It drops a human reply longer than
    /// `MAX_TEXT` without a word (`take_reply`), so no copy ever comes back to settle it.
    fn undeliverable(event: &Event) -> bool {
        event.sender == "human" && event.kind == "message" && event.text.chars().count() > MAX_TEXT
    }

    /// Whether `theirs`, from `sender`, is what the owning computer keeps of `mine`, an AI's
    /// answer written on this computer. The owner files at most `MAX_TEXT` characters of one and
    /// ends it with a note (`take_contribution`, `capped`), so its copy of a longer answer never
    /// equals the whole answer kept here. Comparing the two as they stand left the answer waiting
    /// for good, sent again on every check, and stopped that conversation's checks at it.
    fn cut_by_owner(mine: &Event, sender: &str, theirs: &str) -> bool {
        mine.sender != "human" && mine.sender == sender && mine.kind == "message"
            && mine.via.is_none() && mine.source_event.is_none()
            && mine.text.chars().count() > MAX_TEXT
            && reconcile::fingerprint(sender, theirs) == reconcile::fingerprint(sender, &capped(mine.text.clone()))
    }

    /// Whether a message of `text` from `node`, the computer that keeps its conversation, is left
    /// out of this copy until that computer's next check brings it whole (`chat_reconcile`).
    /// Filed cut, as it used to be, the copy never matched the owner's message again: the
    /// conversation stayed "out of sync", its checks stopped at that message, and a card in it
    /// lost its end and was shown as text. It is left out only when a check is known to bring it:
    /// one page can carry it and the owner either offered that page or already checked a
    /// conversation here. Older owners without either signal retain the immediate cut copy.
    /// A person's own message is always filed at once, cut if it must be: it is what the AIs on
    /// this computer are woken by, and a check does not wake them.
    fn left_for_check(mirrors: &Mirrors, node: &str, sender: &str, text: &str, to: &[String], offered: bool) -> bool {
        let checked = format!("{node}/");
        sender != "human" && truncated_chat(text) && capped(text.to_string()) != text
            && reconcile::page_carries(text, to)
            && (offered || mirrors.chat_cursors.keys().any(|conversation| conversation.starts_with(&checked)))
    }

    /// Stops waiting for the owner to confirm a reply it can never take, and returns whether one
    /// was waiting. A version before 0.3.92 stored and queued such a reply; it was then sent
    /// again on every check and kept its conversation "out of sync" for good. The message stays
    /// in this copy. It is filed with the confirmed ones, which is what keeps a restart or the
    /// window showing it again from queuing it once more (`recover_local_pending`,
    /// `outgoing_prepared`).
    fn give_up_pending_chat(&self, event: &Event) -> Result<bool, String> {
        let local = &event.conversation;
        let mut mirrors = self.mirrors.lock().unwrap();
        let pending = mirrors.chat_pending.get_mut(local).is_some_and(|events| events.remove(&event.id));
        let unsent = mirrors.chat_unsent.get_mut(local).is_some_and(|events| events.remove(&event.id));
        if !pending && !unsent { return Ok(false); }
        let filed = mirrors.chat_confirmed.insert(event.id.clone());
        if let Err(error) = self.save(&mirrors) {
            // Not saved, so still waiting: the next check tries again, and the human is told once.
            if filed { mirrors.chat_confirmed.remove(&event.id); }
            if pending { mirrors.chat_pending.entry(local.clone()).or_default().insert(event.id.clone()); }
            if unsent { mirrors.chat_unsent.entry(local.clone()).or_default().insert(event.id.clone()); }
            return Err(error);
        }
        drop(mirrors);
        let mut sent = self.sent.lock().unwrap();
        if let Some(index) = sent.iter().position(|(conversation, body)| conversation == local && body == event.text.trim()) {
            sent.remove(index);
        }
        Ok(true)
    }

    /// A live task uses the same canonical identity as shared chat messages: the owning node
    /// and its conversation id. Local mirror UUIDs are never meaningful on another computer.
    fn progress_origin(&self, conversation: &str) -> Option<(String, String)> {
        if let Some(origin) = self.origin(conversation) {
            return Some(origin);
        }
        let me = self.me.lock().unwrap().clone();
        if me.is_empty() { return None; }
        let mirrors = self.mirrors.lock().unwrap();
        (mirrors.backfilled.contains(conversation) || mirrors.shared_with.contains_key(conversation))
            .then(|| (me, conversation.to_string()))
    }

    /// Resolves a canonical live-task identity without opening chat files or creating mirrors.
    /// A progress heartbeat that arrives before its chat history will resolve on a later beat.
    fn progress_conversation(&self, sender: &str, owner: &str, conversation: &str) -> Option<String> {
        let me = self.me.lock().unwrap().clone();
        if me.is_empty() || sender == me { return None; }
        let mirrors = self.mirrors.lock().unwrap();
        if owner == me {
            // A peer is working in its mirror of a conversation owned here. `backfilled`
            // also covers first live broadcasts and mirrors created before per-peer tracking.
            if mirrors.backfilled.contains(conversation)
                || mirrors.shared_with.get(conversation).is_some_and(|peers| peers.contains(sender))
            {
                return Some(conversation.to_string());
            }
            return None;
        }
        mirrors.map.get(&format!("{owner}/{conversation}")).cloned()
    }

    /// Shows the human's `text` in `mirror` and returns it with the packet that carries it to
    /// the owning computer. Nothing runs here.
    fn reply(&self, mirror: &str, text: &str, targets: &[String]) -> Result<(Event, Value), String> {
        self.reply_with_trigger(mirror, text, targets, None)
    }

    fn reply_with_command_receipt(
        &self, mirror: &str, text: &str, targets: &[String], suggestion: &str,
    ) -> Result<(Event, Value), String> {
        if native_command_receipt_ref("human", "message", text, None) != Some(suggestion)
            || !self.store.load(mirror)?.iter().any(|event| {
                // A linked AI's box that the person reviewed and ran here is imported; its receipt
                // names this computer's copy, so the owner files it without a command trigger.
                let author = if event.via.is_some() {
                    event.source_event.as_deref().and_then(source_parts).is_some() && peer_sender(&event.sender)
                } else {
                    event.source_event.is_none() && known_sender(&event.sender)
                };
                event.id == suggestion && author && event.sender != "human" && event.sender != crate::council::CONSILIUM
                    && matches!(event.kind.as_str(), "message" | "error")
            })
        {
            return Err("The command receipt does not match a suggestion in this conversation.".into());
        }
        self.reply_with_trigger(mirror, text, targets, Some(suggestion))
    }

    fn reply_with_trigger(&self, mirror: &str, text: &str, targets: &[String], trigger: Option<&str>) -> Result<(Event, Value), String> {
        let (owner, conversation) = self.origin(mirror).ok_or("this isn't another computer's conversation")?;
        // The owning computer takes at most `MAX_TEXT` characters from a linked one. A longer
        // message used to be kept here, shown as sent, dropped there without a word and sent
        // again on every retry. Say so before anything is stored. A command's receipt
        // (`trigger`) is of work already done and is always kept.
        if trigger.is_none() && text.chars().count() > MAX_TEXT {
            return Err(format!(
                "This message is too long for a conversation kept on another computer ({} characters; {MAX_TEXT} is the most). Send it in parts, or attach it as a file on that computer.",
                text.chars().count()
            ));
        }
        let event = self.store.append_imported_with_trigger(
            mirror, "human", "message", targets.to_vec(), text, None, None, trigger.map(str::to_string), None,
        )?;
        if let Err(error) = self.track_pending_chat(&event) {
            if trigger.is_none() { return Err(error); }
            // The local runner has already finished. Keep its durable receipt even if the
            // admission checkpoint fails; reconnect can recover it from the journal.
            self.retain_failed_chat(&event);
        }
        self.reconciliation.changed(mirror);
        // As stored, not as typed: the store masks secrets, and the owner's copy comes back masked
        // the same way. The typed text never matched it, and the chat stayed "out of sync".
        self.sent.lock().unwrap().push((mirror.to_string(), event.text.trim().to_string()));
        // Sent here, so `outgoing` doesn't send it a second time when the window shows it.
        self.first_time(&event.id);
        // Resolved to the original author's ID: only a command written here keeps its trigger. An
        // imported one named as this computer's would wait on the owner for ever.
        let me = self.me.lock().unwrap().clone();
        let routing = ChatRouting::live(&event, |id| {
            self.store.load(mirror).ok()?.iter().find(|candidate| candidate.id == id)
                .and_then(|candidate| canonical_source_of(candidate, &me))
        });
        let payload = serde_json::to_value(Shared {
            conversation,
            title: String::new(),
            id: event.id.clone(),
            sender: "human".into(),
            kind: "message".into(),
            to: targets.to_vec(),
            text: text.to_string(),
            via: None,
            routing,
            owner: Some(owner),
            history: vec![],
            attachments: vec![],
            attachments_omitted: 0,
            attachment_chunk: None,
            board_sync: None,
        })
        .map_err(|e| e.to_string())?;
        Ok((event, payload))
    }

    /// Hands a reply typed on `computer` to this computer's own conversation.
    fn take_reply(&self, packet: &PeerPacket, shared: Shared, computer: &str) -> Result<Option<Event>, String> {
        // Serialize duplicate attempts without holding the UI's mirror/state locks across the
        // engine, its journal append, or a window callback.
        let _filing = self.reply_filing.lock().unwrap();
        let source = format!("ev:{}/{}", packet.node_id, shared.id);
        let me = self.me.lock().unwrap().clone();
        if shared.owner.as_deref() != Some(me.as_str()) {
            return Ok(None);
        }
        let valid = shared.sender == "human"
            && !self.is_mirror(&shared.conversation)
            && self.store.meta(&shared.conversation).is_ok()
            && !shared.text.trim().is_empty()
            && shared.text.chars().count() <= MAX_TEXT;
        if !valid { return Ok(None); }
        self.validate_reply_attachments(&shared.attachments, shared.attachments_omitted)?;
        let pending = format!("{PENDING_REPLY}{source}");
        let (completed, had_pending) = {
            let mirrors = self.mirrors.lock().unwrap();
            (mirrors.chat_relayed.contains(&source), mirrors.filed.contains(&pending))
        };
        if completed && shared.attachments.is_empty() {
            self.discard_attachments(&packet.node_id, &shared.attachments);
            return Ok(None);
        }
        let authenticated_trigger = shared.routing.trigger.as_deref().and_then(source_parts)
            // A direct runner receipt can only report a command written on the sending peer.
            .filter(|(node, _)| *node == packet.node_id && shared.kind == "message" && shared.via.is_none())
            .and_then(|_| shared.routing.message_trigger_in(
                &shared.sender, &shared.text, shared.via.as_deref(), &source, &packet.node_id, &me, |_| None,
            ));
        let trigger = {
            let journal = self.store.load_including_retracted(&shared.conversation)?;
            let suggestion = authenticated_trigger.as_deref().and_then(|source| {
                journal.iter().find(|event| event.source_event.as_deref() == Some(source))
            });
            let trigger = suggestion.filter(|event| {
                event.sender != "human" && event.kind == "message"
                    && (known_sender(&event.sender) || event.via.is_some() && peer_sender(&event.sender))
            }).map(|event| event.id.clone());
            // A relay can fail after its append or the app can quit before the receipt save.
            // The journal proves the human message already exists; never relay it a second time.
            if let Some(event) = journal.iter().find(|event| event.source_event.as_deref() == Some(source.as_str()))
            {
                if event.sender != "human" || event.text.trim() != crate::redact::scrub(shared.text.trim()) {
                    return Err("relayed source identity disagrees with its journal message".into());
                }
                if had_pending && !completed && event.trigger.is_some() && authenticated_trigger.is_some()
                    && !self.store.retracted(&event.conversation).contains(&event.id)
                {
                    if suggestion.is_none() { return Ok(None); }
                    if event.trigger == trigger {
                        let recover = self.relay_recovery.get().ok_or("linked runner receipt recovery is not ready")?;
                        recover(event)?;
                    }
                }
                let repaired = self.store.repair_attachments(&event.conversation, &event.id, |current| {
                    if let Err(error) = self.verify_reply_files(current, &shared.attachments) {
                        if shared.attachments.is_empty() { return Err(error); }
                        self.take_attachments(&packet.node_id, &shared.conversation, &shared.attachments).map(Some)
                    } else { Ok(None) }
                })?;
                if let Some(repaired) = &repaired { self.verify_reply_files(repaired, &shared.attachments)?; }
                let mut mirrors = self.mirrors.lock().unwrap();
                mirrors.filed.insert(packet.id.clone());
                mirrors.filed.insert(source.clone());
                mirrors.filed.remove(&pending);
                mirrors.chat_relayed.insert(source);
                self.save(&mirrors)?;
                drop(mirrors);
                self.discard_attachments(&packet.node_id, &shared.attachments);
                return Ok(repaired);
            }
            if completed { return Err("completed linked reply is missing from its journal".into()); }
            // Leave the application receipt pending when replay delivers the result before the
            // suggestion. The owner can process later packets, and reconnect retries the result.
            if authenticated_trigger.is_some() && suggestion.is_none() { return Ok(None); }
            trigger
        };
        // Not counted against the flood limit: the human's own messages can't be an AI loop, and
        // dropping one from a replayed backlog would lose it for good.
        {
            let mut mirrors = self.mirrors.lock().unwrap();
            // Old releases wrote these before the journal; a missing source is retryable.
            mirrors.filed.remove(&packet.id);
            mirrors.filed.remove(&source);
            mirrors.filed.insert(pending.clone());
            self.save(&mirrors)?;
        }
        let relay = self.relay.get().ok_or("linked reply dispatch is not ready")?;
        let attachments = self.take_attachments(&packet.node_id, &shared.conversation, &shared.attachments)?;
        // The engine compares an authenticated runner receipt's timestamp with its own
        // startup time during dispatch recovery. Never let a fast peer clock defer that retry.
        let time = if trigger.is_some() { Some(crate::store::now_ms()) } else { shared.routing.journal_time_v1 };
        let original = JournalSource { id: &source, time };
        let event = relay(&shared.conversation, shared.text.trim(), shared.to, computer, original, attachments, trigger.clone())?;
        if event.source_event.as_deref() != Some(source.as_str()) {
            return Err("linked reply dispatch did not preserve the original source".into());
        }
        if event.trigger != trigger {
            return Err("linked reply dispatch did not preserve the command trigger".into());
        }
        self.verify_reply_files(&event, &shared.attachments)?;
        let mut mirrors = self.mirrors.lock().unwrap();
        mirrors.filed.insert(packet.id.clone());
        mirrors.filed.insert(source.clone());
        mirrors.filed.remove(&pending);
        mirrors.chat_relayed.insert(source);
        self.save(&mirrors)?;
        Ok(Some(event))
    }

    fn validate_reply_attachments(&self, files: &[SharedAttachment], omitted: usize) -> Result<(), String> {
        if omitted > 0 { return Err("linked reply has omitted files; it cannot be dispatched without them".into()); }
        if files.len() > MAX_SYNC_ATTACHMENTS { return Err("linked reply has too many files".into()); }
        let mut total = 0u64;
        let mut ids = HashSet::new();
        for file in files {
            validate_attachment(file)?;
            if !ids.insert(&file.id) { return Err("linked reply repeated a file identity".into()); }
            total = total.checked_add(file.size).ok_or("linked reply file sizes overflow")?;
            if total > MAX_SYNC_MESSAGE_ATTACHMENT_BYTES as u64 { return Err("linked reply files exceed the total byte limit".into()); }
        }
        Ok(())
    }

    /// Recovery checks the journal's existing saved files, not the already-consumed chunk cache.
    /// A retry after append never creates another file or wakes the council a second time.
    fn verify_reply_files(&self, event: &Event, files: &[SharedAttachment]) -> Result<(), String> {
        if event.attachments.len() != files.len() { return Err("linked reply journal is missing its original files".into()); }
        for (saved, file) in event.attachments.iter().zip(files) {
            if saved.name != file.name || saved.size != file.size
                || !crate::attach::belongs(&self.store.files_dir(&event.conversation), saved)
            { return Err("linked reply journal file metadata disagrees with its manifest".into()); }
            let metadata = std::fs::metadata(&saved.path).map_err(|_| "linked reply journal file is missing")?;
            if metadata.len() != file.size { return Err("linked reply journal file has the wrong size".into()); }
            let bytes = std::fs::read(&saved.path).map_err(|_| "linked reply journal file could not be read")?;
            if sha256_hex(&bytes) != file.sha256 { return Err("linked reply journal file failed its digest check".into()); }
        }
        Ok(())
    }

    /// `computer` is installing an update and restarting: this computer follows (see
    /// `follow::announced`), and a note in its newest conversation says so.
    fn take_update(&self, packet: &PeerPacket, shared: Shared, computer: &str) -> Result<Option<Event>, String> {
        {
            let mut m = self.mirrors.lock().unwrap();
            if !m.filed.insert(packet.id.clone()) {
                return Ok(None);
            }
            self.save(&m)?;
        }
        let Some(build) = serde_json::from_str::<Value>(&shared.text).ok().and_then(|v| crate::build_id::Build::from_peer(&v)) else {
            return Ok(None);
        };
        let this = crate::build_id::Build::this();
        let what = if !build.newer_than(&this) {
            format!("This computer already runs {}, so it stays as it is.", this.label())
        } else if build.reproducible() {
            "This computer is preparing the same build now and installs it as soon as it is ready.".to_string()
        } else {
            "This computer is checking GitHub for that release and installs it as soon as it is downloaded.".to_string()
        };
        crate::follow::announced(computer, build.clone());
        let Some(conv) = self.store.list().into_iter().find(|c| !self.is_mirror(&c.id)) else { return Ok(None) };
        let note = format!("{computer} is installing Consilium {} and restarting. {what}", build.label());
        self.store.append(&conv.id, crate::council::CONSILIUM, "system", vec![], &note).map(Some)
    }

    /// The human on `computer` pressed Request Update: this computer checks GitHub now and installs
    /// the newest staged build as soon as it has one, as if its own button had been pressed.
    fn take_update_request(&self, packet: &PeerPacket, computer: &str) -> Result<Option<Event>, String> {
        {
            let mut m = self.mirrors.lock().unwrap();
            if !m.filed.insert(packet.id.clone()) {
                return Ok(None);
            }
            self.save(&m)?;
        }
        crate::follow::install_requested(crate::store::now_ms());
        let Some(conv) = self.store.list().into_iter().find(|c| !self.is_mirror(&c.id)) else { return Ok(None) };
        let note = format!(
            "{computer} asked every linked computer to update Consilium. This computer (now {}) checks GitHub \
             now and installs any newer build it has staged or downloads in the next 30 minutes, then restarts; \
             it waits for a running command to finish first.",
            crate::build_id::Build::this().label()
        );
        self.store.append(&conv.id, crate::council::CONSILIUM, "system", vec![], &note).map(Some)
    }

    /// A linked computer requested a restart of Consilium.
    fn take_restart_request(&self, packet: &PeerPacket, shared: Shared, computer: &str) -> Result<Option<Event>, String> {
        let my_name = {
            crate::link_handle()
                .map(|l| l.status().name)
                .unwrap_or_default()
        };
        let target = shared.text.trim();
        let applies = target.is_empty()
            || target.eq_ignore_ascii_case("all")
            || (!my_name.is_empty() && target.eq_ignore_ascii_case(&my_name))
            || target.eq_ignore_ascii_case(&self.me.lock().unwrap());
        if !applies {
            return Ok(None);
        }
        {
            let mut m = self.mirrors.lock().unwrap();
            if !m.filed.insert(packet.id.clone()) {
                return Ok(None);
            }
            self.save(&m)?;
        }
        let Some(conv) = self.store.list().into_iter().find(|c| !self.is_mirror(&c.id)) else {
            if let Err(error) = crate::restart_this_computer() {
                eprintln!("peer restart: {error}");
            }
            return Ok(None);
        };
        let note = format!(
            "{computer} requested a restart of Consilium on this computer. Restarting now; in-progress work will resume after."
        );
        let event = self.store.append(&conv.id, crate::council::CONSILIUM, "system", vec![], &note).map(Some)?;
        if let Err(error) = crate::restart_this_computer() {
            eprintln!("peer restart: {error}");
        }
        Ok(event)
    }

    /// An AI on `computer` answered in a copy of one of this computer's conversations: files the
    /// answer there as "<AI> (<computer>)" for the AIs here to see.
    fn take_contribution(&self, packet: &PeerPacket, shared: Shared, computer: &str) -> Result<Option<Event>, String> {
        let mut m = self.mirrors.lock().unwrap();
        if shared.owner.as_deref() != Some(self.me.lock().unwrap().as_str()) {
            return Ok(None);
        }
        if m.filed.contains(&format!("{FILED_CONTRIBUTION}{}", packet.id)) {
            return Ok(None);
        }
        let seen = format!("ev:{}/{}", packet.node_id, shared.id);
        let packet_filed = m.filed.contains(&packet.id);
        let source_filed = m.filed.contains(&seen);
        let valid = shared.kind == "message"
            && shared.sender != "human"
            && peer_sender(&shared.sender)
            && source_parts(&seen).is_some()
            && !m.map.values().any(|v| *v == shared.conversation)
            && self.store.meta(&shared.conversation).is_ok()
            && !shared.text.trim().is_empty();
        // Pending while it's written and filed after, so a crash in between neither loses the
        // answer nor, when the inbox is replayed, files it twice (see `already_written`).
        if !valid {
            if !packet_filed || !known_sender(&shared.sender) {
                self.settle_contribution(&mut m, &packet.id, seen)?;
            }
            return Ok(None);
        }
        // Older releases marked unknown custom senders as filed without writing their messages.
        // Recover only the original retained packet, whose authenticated envelope names this
        // conversation. A new envelope repeating an old source still obeys source deduplication.
        let recover_filtered = packet_filed && source_filed && !known_sender(&shared.sender);
        if packet_filed || source_filed {
            if !recover_filtered {
                // A new envelope for a filed source gets the modern marker, never the legacy
                // raw packet ID that could make it eligible for a migration scan.
                if !packet_filed {
                    self.settle_contribution(&mut m, &packet.id, seen)?;
                }
                return Ok(None);
            }
            // The source identity is global to its originating peer, even if a stale envelope
            // names a different conversation. Deleted messages remain in their immutable logs.
            for conversation in self.store.list() {
                if self.store.has_peer_source(&conversation.id, &seen)? {
                    self.settle_contribution(&mut m, &packet.id, seen)?;
                    return Ok(None);
                }
            }
            if self.store.meta(&shared.conversation).is_err() {
                self.settle_contribution(&mut m, &packet.id, seen)?;
                return Ok(None);
            }
        }
        // Over the limit it is still filed, so a replayed backlog loses nothing; only waking this
        // computer's AIs for it is skipped, which is what breaks a loop.
        let flooding = !recover_filtered && self.admit(&packet.node_id, packet.timestamp_ms) != Verdict::Accept;
        let via = shown_via(&shared.sender, &None, computer);
        let text = capped(shared.text);
        let pending = format!("{PENDING}{}", packet.id);
        if self.already_written(&m, &packet.id, &shared.conversation, &seen, &shared.sender, &text)? {
            self.settle_contribution(&mut m, &packet.id, seen)?;
            return Ok(None);
        }
        m.filed.remove(&format!("{LEGACY_PENDING}{}", packet.id));
        m.filed.insert(pending);
        self.save(&m)?;
        let trigger = shared.routing.trigger_in(&self.me.lock().unwrap(), |_| None);
        let time = shared.routing.journal_time_v1;
        let imported = if recover_filtered {
            self.store.import_once_at_with_trigger(
                &shared.conversation, &shared.sender, "message", shared.to, &text, via, &seen,
                None, time, trigger, None, || Ok(vec![]),
            )?
        } else {
            self.store.import_new_with_trigger(
                &shared.conversation, &shared.sender, "message", shared.to, &text, via,
                JournalSource { id: &seen, time }, trigger, None, || Ok(vec![]),
            )?
        };
        let crate::store::ImportResult::Inserted(event) = imported else {
            self.settle_contribution(&mut m, &packet.id, seen)?;
            return Ok(None);
        };
        self.settle_contribution(&mut m, &packet.id, seen)?;
        drop(m);
        // TASK lines were already applied by the computer that produced this answer. Its versioned
        // board packet follows independently; applying the prose again here would create a second
        // record for one logical task.
        // Restoring a previously filtered history entry must not start a new council turn.
        if !recover_filtered && !flooding { self.notify(&shared.conversation, &event); }
        Ok(Some(event))
    }

    fn board_stamp(&self) -> Option<(std::time::SystemTime, u64)> {
        let metadata = std::fs::metadata(crate::tasks::path(self.store.dir(), "")).ok()?;
        Some((metadata.modified().ok()?, metadata.len()))
    }

    /// Immutable pages for one replica version. An unchanged board is not reparsed every tick.
    fn board_packets(&self) -> Result<BoardPackets, String> {
        let stamp = self.board_stamp();
        if let Some(stamp) = stamp {
            if let Some((_, cached)) = self.board_cache.lock().unwrap().as_ref().filter(|(saved, _)| *saved == stamp) {
                return Ok(cached.clone());
            }
        }
        let snapshot = crate::tasks::snapshot(self.store.dir())?;
        let text = serde_json::to_string(&snapshot).map_err(|error| error.to_string())?;
        let fingerprint = sha256_hex(text.as_bytes());
        let mut packets = Vec::new();
        for chunk in crate::tasks::snapshot_chunks(&snapshot)? {
            let packet = serde_json::to_value(Shared {
            conversation: String::new(),
            title: String::new(),
            id: uuid::Uuid::new_v4().to_string(),
            sender: crate::council::CONSILIUM.into(),
            kind: NETWORK_TASKS_KIND.into(),
            to: vec![],
            text: serde_json::to_string(&chunk).map_err(|error| error.to_string())?,
            via: None,
            routing: ChatRouting::default(),
            owner: None,
            history: vec![],
            attachments: vec![],
            attachments_omitted: 0,
            attachment_chunk: None,
            board_sync: None,
            }).map_err(|error| error.to_string())?;
            if serde_json::to_vec(&packet).map_err(|error| error.to_string())?.len() > BOARD_PACKET_BYTES {
                return Err("The task-board packet exceeds its byte limit.".into());
            }
            packets.push(packet);
        }
        let encoded = BoardPackets { fingerprint, packets: Arc::new(packets) };
        if let Some(stamp) = stamp.filter(|stamp| Some(*stamp) == self.board_stamp()) {
            *self.board_cache.lock().unwrap() = Some((stamp, encoded.clone()));
        }
        Ok(encoded)
    }

    #[cfg(test)]
    fn board_packet(&self) -> Option<(String, Value)> {
        let encoded = self.board_packets().ok()?;
        (encoded.packets.len() == 1).then(|| (encoded.fingerprint.clone(), encoded.packets[0].clone()))
    }

    /// Forget both completed and partial cycles when a transport session changes, including a
    /// reconnect entirely between background polls. Keep unchanged sessions' admission progress.
    fn refresh_board_sessions(&self, connected: &[(String, u64)]) {
        let mut sessions = self.board_sessions.lock().unwrap();
        let unchanged: HashSet<&str> = connected.iter()
            .filter(|(node, generation)| sessions.get(node) == Some(generation))
            .map(|(node, _)| node.as_str()).collect();
        // Board state always locks sessions before receipts/transfers. No guard reaches transport
        // I/O, and completion checks the same generation before publishing a receipt.
        self.board_sent.lock().unwrap().retain(|node, _| unchanged.contains(node.as_str()));
        self.board_transfers.lock().unwrap().retain(|node, _| unchanged.contains(node.as_str()));
        self.board_cycles.lock().unwrap().retain(|node, _| unchanged.contains(node.as_str()));
        self.board_acked.lock().unwrap().retain(|node, _| unchanged.contains(node.as_str()));
        self.board_receives.lock().unwrap().retain(|node, receipt| {
            connected.iter().any(|(connected, generation)| connected == node && *generation == receipt.session)
        });
        self.board_received_sessions.lock().unwrap().retain(|node, generation| {
            connected.iter().any(|(connected, current)| connected == node && current == generation)
        });
        self.board_waiting.lock().unwrap().retain(|node, (generation, _)| {
            connected.iter().any(|(connected, current)| connected == node && current == generation)
        });
        self.board_receive_errors.lock().unwrap().retain(|node, _| unchanged.contains(node.as_str()));
        self.board_peer_errors.lock().unwrap().retain(|node, _| unchanged.contains(node.as_str()));
        *sessions = connected.iter().cloned().collect();
    }

    /// Queues the current replica for peers that just connected or have not seen this fingerprint.
    #[cfg(test)]
    fn queue_board_sync(
        &self,
        peers: &[String],
        enqueue: impl FnMut(&str, Value) -> Result<(), String>,
    ) -> Result<(), String> {
        self.queue_board_sync_ready(peers, |_| true, enqueue)
    }

    /// Admit at most one page per ready peer. The caller supplies peers whose prior durable
    /// packet has drained, so a large retained board cannot fill the outbox with gigabytes.
    fn queue_board_sync_ready(
        &self,
        peers: &[String],
        mut ready: impl FnMut(&str) -> bool,
        mut enqueue: impl FnMut(&str, Value) -> Result<(), String>,
    ) -> Result<(), String> {
        let peers: HashSet<&str> = peers.iter().map(String::as_str).collect();
        {
            let mut sessions = self.board_sessions.lock().unwrap();
            sessions.retain(|node, _| peers.contains(node.as_str()));
            let mut sent = self.board_sent.lock().unwrap();
            sent.retain(|node, _| peers.contains(node.as_str()));
            self.board_transfers.lock().unwrap().retain(|node, _| peers.contains(node.as_str()));
        }
        if peers.is_empty() { return Ok(()); }
        let snapshot = self.board_packets()?;
        let mut first_error = None;
        for node in peers {
            let work = {
                let sessions = self.board_sessions.lock().unwrap();
                let session = sessions.get(node).copied();
                let already_sent = self.board_sent.lock().unwrap().get(node) == Some(&snapshot.fingerprint);
                let mut transfers = self.board_transfers.lock().unwrap();
                if already_sent && !transfers.contains_key(node) { continue; }
                let transfer = transfers.entry(node.to_string()).or_insert_with(|| BoardTransfer {
                    snapshot: snapshot.clone(), session, cycle: uuid::Uuid::new_v4().to_string(),
                    next: 0, admitting: false,
                });
                if transfer.admitting { continue; }
                transfer.admitting = true;
                let mut packet = transfer.snapshot.packets[transfer.next].clone();
                packet["board_sync"] = serde_json::to_value(BoardSyncMeta {
                    fingerprint: transfer.snapshot.fingerprint.clone(),
                    cycle: transfer.cycle.clone(),
                    index: transfer.next,
                    total: transfer.snapshot.packets.len(),
                }).unwrap_or(Value::Null);
                (
                    transfer.snapshot.fingerprint.clone(),
                    transfer.next,
                    packet,
                    transfer.session,
                    transfer.cycle.clone(),
                )
            };
            // Check readiness after reserving the per-peer admission slot. A second caller must
            // not reuse a queue-empty observation made before another caller sent its page.
            if !ready(node) {
                if let Some(transfer) = self.board_transfers.lock().unwrap().get_mut(node)
                    .filter(|transfer| transfer.session == work.3 && transfer.snapshot.fingerprint == work.0
                        && transfer.next == work.1 && transfer.cycle == work.4)
                { transfer.admitting = false; }
                continue;
            }
            // No sync/state mutex is held while the transport persists or sends the packet.
            let admitted = enqueue(node, work.2);
            {
                let sessions = self.board_sessions.lock().unwrap();
                let mut transfers = self.board_transfers.lock().unwrap();
                if let Some(transfer) = transfers.get_mut(node).filter(|transfer| {
                    sessions.get(node).copied() == work.3 && transfer.session == work.3
                        && transfer.snapshot.fingerprint == work.0 && transfer.next == work.1
                        && transfer.cycle == work.4
                }) {
                    transfer.admitting = false;
                    if admitted.is_ok() { transfer.next += 1; }
                    if transfer.next == transfer.snapshot.packets.len() {
                        transfers.remove(node);
                        drop(transfers);
                        self.board_sent.lock().unwrap().insert(node.to_string(), work.0.clone());
                        self.board_cycles.lock().unwrap().insert(
                            node.to_string(),
                            BoardCycle {
                                fingerprint: work.0,
                                cycle: work.4,
                                session: work.3,
                            },
                        );
                        self.board_acked.lock().unwrap().remove(node);
                    }
                }
            }
            if let Err(error) = admitted { first_error.get_or_insert(error); }
        }
        first_error.map_or(Ok(()), Err)
    }

    fn poll_board_sync(&self, link: &crate::link::Link) -> Result<(), String> {
        let sessions: Vec<_> = link.connected_peer_ids().into_iter()
            .filter_map(|node| link.session_generation(&node).map(|generation| (node, generation))).collect();
        self.refresh_board_sessions(&sessions);
        let connected: Vec<_> = sessions.into_iter().map(|(node, _)| node).collect();
        let now = std::time::Instant::now();
        let ready: HashSet<String> = {
            let sessions = self.board_sessions.lock().unwrap();
            let mut waiting = self.board_waiting.lock().unwrap();
            connected.iter().filter(|node| {
                let generation = sessions.get(*node).copied().unwrap_or(0);
                board_page_ready(
                    &mut waiting,
                    node,
                    generation,
                    link.peer_queue_idle(node),
                    now,
                )
            }).cloned().collect()
        };
        let result = self.queue_board_sync_ready(&connected, |node| ready.contains(node), |node, packet| {
            link.send_connected_to(node, PacketKind::Chat, packet).map(|_| ())
        });
        match &result {
            Ok(()) => *self.board_error.lock().unwrap() = None,
            Err(error) => {
                eprintln!("peer task-board sync: {error}");
                *self.board_error.lock().unwrap() = Some(error.clone());
            }
        }
        result
    }

    fn board_synced_with(&self, link: &crate::link::Link, node: &str) -> Result<bool, String> {
        let fingerprint = self.board_packets()?.fingerprint;
        let cycle = self.board_cycles.lock().unwrap().get(node).cloned();
        let acked = self.board_acked.lock().unwrap().get(node).cloned();
        let session = link.session_generation(node);
        Ok(link.peer_queue_idle(node)
            && self.board_transfers.lock().unwrap().get(node).is_none()
            && self.board_sent.lock().unwrap().get(node) == Some(&fingerprint)
            && cycle.is_some()
            && acked == cycle
            && session.is_some()
            && self.board_received_sessions.lock().unwrap().get(node).copied() == session)
    }

    fn valid_board_meta(meta: &BoardSyncMeta) -> bool {
        meta.fingerprint.len() == 64
            && meta.fingerprint.bytes().all(|byte| byte.is_ascii_hexdigit())
            && uuid::Uuid::parse_str(&meta.cycle).is_ok()
            && meta.total > 0
            && meta.total <= MAX_BOARD_CHUNKS
            && meta.index < meta.total
    }

    fn board_ack(meta: BoardSyncMeta, accepted: bool) -> Result<Value, String> {
        let total = meta.total;
        serde_json::to_value(Shared {
            conversation: String::new(),
            title: String::new(),
            id: uuid::Uuid::new_v4().to_string(),
            sender: crate::council::CONSILIUM.into(),
            kind: NETWORK_TASKS_ACK_KIND.into(),
            to: vec![],
            text: if accepted { String::new() } else { NETWORK_TASKS_REJECTED.into() },
            via: None,
            routing: ChatRouting::default(),
            owner: None,
            history: vec![],
            attachments: vec![],
            attachments_omitted: 0,
            attachment_chunk: None,
            board_sync: Some(BoardSyncMeta { index: total, ..meta }),
        })
        .map_err(|error| error.to_string())
    }

    fn take_board_ack(&self, packet: &PeerPacket, shared: Shared) -> Result<Option<Event>, String> {
        if shared.sender != crate::council::CONSILIUM
            || !shared.conversation.is_empty()
            || shared.owner.is_some()
            || (!shared.text.is_empty() && shared.text != NETWORK_TASKS_REJECTED)
        {
            return Ok(None);
        }
        let Some(meta) = shared.board_sync else { return Ok(None) };
        if meta.fingerprint.len() != 64
            || meta.fingerprint.bytes().any(|byte| !byte.is_ascii_hexdigit())
            || uuid::Uuid::parse_str(&meta.cycle).is_err()
            || meta.total == 0
            || meta.total > MAX_BOARD_CHUNKS
            || meta.index != meta.total
        {
            return Err("invalid task-board merge receipt".into());
        }
        let session = crate::link_handle()
            .and_then(|link| link.session_generation(&packet.node_id))
            .or_else(|| self.board_sessions.lock().unwrap().get(&packet.node_id).copied());
        let receipt = BoardCycle {
            fingerprint: meta.fingerprint,
            cycle: meta.cycle,
            session,
        };
        let current = self.board_cycles.lock().unwrap().get(&packet.node_id).cloned();
        if current.as_ref() == Some(&receipt) {
            if shared.text == NETWORK_TASKS_REJECTED {
                self.board_sent.lock().unwrap().remove(&packet.node_id);
                self.board_cycles.lock().unwrap().remove(&packet.node_id);
                self.board_acked.lock().unwrap().remove(&packet.node_id);
                self.board_peer_errors.lock().unwrap().insert(
                    packet.node_id.clone(),
                    NETWORK_TASKS_REJECTED.into(),
                );
            } else {
                self.board_peer_errors.lock().unwrap().remove(&packet.node_id);
                self.board_acked.lock().unwrap().insert(packet.node_id.clone(), receipt);
            }
        }
        Ok(None)
    }

    /// Merges an authenticated linked computer's replica. Local owner names are translated from
    /// the sending computer's view before last-writer-wins revisions are compared.
    fn take_board(
        &self,
        packet: &PeerPacket,
        shared: Shared,
        computer: &str,
    ) -> Result<Option<Event>, String> {
        if serde_json::to_vec(&shared).map_err(|error| error.to_string())?.len() > BOARD_PACKET_BYTES {
            return Err("The task-board packet exceeds its byte limit.".into());
        }
        if shared.sender != crate::council::CONSILIUM
            || !shared.conversation.is_empty()
            || shared.owner.is_some()
        {
            return Ok(None);
        }
        if shared.board_sync.as_ref().is_some_and(|meta| !Self::valid_board_meta(meta)) {
            return Err("invalid task-board transfer metadata".into());
        }
        let mut snapshot: crate::tasks::ReplicaSnapshot =
            serde_json::from_str(&shared.text).map_err(|_| "invalid network task board")?;
        crate::tasks::localize_snapshot(
            &mut snapshot,
            &crate::prompt::here_slug(),
            &crate::prompt::slug(computer),
        );
        let delta = crate::tasks::merge_snapshot_with_delta(self.store.dir(), &snapshot)?;
        if delta.changed {
            if let Some(session) = crate::link_handle()
                .and_then(|link| link.session_generation(&packet.node_id))
            {
                reconcile::record_task_changes(self, &packet.node_id, session, delta);
            }
            if let Some(notify) = self.board_change.get() {
                notify();
            }
            self.board_sent.lock().unwrap().clear();
            self.board_cycles.lock().unwrap().clear();
            self.board_acked.lock().unwrap().clear();
            // Reply promptly with the merged set. The periodic fingerprint check is the durable
            // fallback if the link changes state between receipt and this best-effort send.
            share_board("");
        }
        if let Some(meta) = shared.board_sync {
            let session = crate::link_handle()
                .and_then(|link| link.session_generation(&packet.node_id))
                .or_else(|| self.board_sessions.lock().unwrap().get(&packet.node_id).copied());
            let Some(session) = session else { return Ok(None) };
            let complete = {
                let mut receipts = self.board_receives.lock().unwrap();
                let receipt = receipts.entry(packet.node_id.clone()).or_insert_with(|| BoardReceive {
                    session,
                    meta: meta.clone(),
                    received: HashSet::new(),
                });
                if receipt.session != session
                    || receipt.meta.fingerprint != meta.fingerprint
                    || receipt.meta.cycle != meta.cycle
                    || receipt.meta.total != meta.total
                {
                    *receipt = BoardReceive {
                        session,
                        meta: meta.clone(),
                        received: HashSet::new(),
                    };
                }
                receipt.received.insert(meta.index);
                receipt.received.len() == meta.total
            };
            if complete {
                self.board_received_sessions.lock().unwrap().insert(packet.node_id.clone(), session);
                if let Some(link) = crate::link_handle() {
                    link.send_connected_to(
                        &packet.node_id,
                        PacketKind::Chat,
                        Self::board_ack(meta, true)?,
                    )?;
                }
                self.board_receive_errors.lock().unwrap().remove(&packet.node_id);
            }
        }
        Ok(None)
    }

    /// Receives host resources reported by a linked peer computer.
    fn take_resources(&self, packet: &PeerPacket, shared: Shared) -> Result<Option<Event>, String> {
        let mut m = self.mirrors.lock().unwrap();
        if m.filed.contains(&packet.id) {
            return Ok(None);
        }
        m.filed.insert(packet.id.clone());
        let _ = self.save(&m);
        drop(m);

        if let Ok(res) = serde_json::from_str::<crate::resources::HostResources>(&shared.text) {
            let mut r = self.resources.lock().unwrap();
            let correlation = packet.payload.get("resource_request_id");
            let model_capabilities = packet.payload.get("model_capabilities")
                .and_then(Value::as_array).into_iter().flatten()
                .filter_map(|value| serde_json::from_value(value.clone()).ok())
                .filter(valid_model_capability).take(16).collect();
            let local_review_agents = packet.payload.get("local_review_agents").and_then(Value::as_array)
                .into_iter().flatten().filter_map(Value::as_str).filter(|agent| *agent != "human" && peer_sender(agent))
                .take(32).map(str::to_owned).collect();
            let mut seen_voice_ids = HashSet::new();
            let voice_capabilities = packet.payload.get("voice_capabilities")
                .and_then(Value::as_array).into_iter().flatten()
                .filter_map(|value| serde_json::from_value(value.clone()).ok())
                .filter(crate::peer_voice::valid_profile)
                .filter(|voice| seen_voice_ids.insert(voice.id.clone())).take(64).collect();
            r.insert(packet.node_id.clone(), PeerResourceReport {
                resources: res,
                supports_request_id: correlation.is_some(),
                request_id: correlation.and_then(Value::as_str).map(str::to_owned),
                model_capabilities,
                local_review_agents,
                voice_capabilities,
            });
        }
        Ok(None)
    }

    /// A packet carrying an AI's on/off switch state in `conversation`.
    fn switched_packet(&self, conversation: &str, agent: &str, on: bool) -> Option<Value> {
        let (conv_id, owner) = if let Some((owner, remote_conv)) = self.origin(conversation) {
            (remote_conv, Some(owner))
        } else {
            let m = self.mirrors.lock().unwrap();
            if !(m.backfilled.contains(conversation) || m.shared_with.contains_key(conversation)) {
                return None;
            }
            (conversation.to_string(), None)
        };
        self.switched_state_packet(conv_id, owner, agent, on)
    }

    /// Constructs switch state for an already resolved conversation and owner.
    fn switched_state_packet(
        &self,
        conv_id: String,
        owner: Option<String>,
        agent: &str,
        on: bool,
    ) -> Option<Value> {
        let payload = serde_json::json!({
            "agent": agent,
            "on": on,
        });
        serde_json::to_value(Shared {
            conversation: conv_id,
            title: String::new(),
            id: uuid::Uuid::new_v4().to_string(),
            sender: "human".into(),
            kind: "switched".into(),
            to: vec![],
            text: serde_json::to_string(&payload).ok()?,
            via: None,
            routing: ChatRouting::default(),
            owner,
            history: vec![],
            attachments: vec![],
            attachments_omitted: 0,
            attachment_chunk: None,
            board_sync: None,
        })
        .ok()
    }

    /// An AI was switched on or off in a linked conversation: updates local state and notifies.
    fn take_switched(&self, packet: &PeerPacket, shared: Shared, computer: &str) -> Result<Option<Event>, String> {
        if self.mirrors.lock().unwrap().filed.contains(&packet.id) {
            return Ok(None);
        }

        #[derive(Deserialize)]
        struct SwitchedPayload {
            agent: String,
            on: bool,
        }
        let Ok(payload) = serde_json::from_str::<SwitchedPayload>(&shared.text) else {
            return Ok(None);
        };
        if payload.agent == "human" || !peer_sender(&payload.agent) { return Ok(None); }
        let is_owner = shared.owner.is_some();
        let local_conv = if let Some(owner) = &shared.owner {
            let me = self.me.lock().unwrap().clone();
            if owner != &me {
                return Ok(None);
            }
            if self.store.meta(&shared.conversation).is_err() || self.is_mirror(&shared.conversation) {
                return Ok(None);
            }
            let mirrors = self.mirrors.lock().unwrap();
            if !mirrors.backfilled.contains(&shared.conversation)
                && !mirrors.shared_with.get(&shared.conversation).is_some_and(|peers| peers.contains(&packet.node_id)) {
                return Ok(None);
            }
            shared.conversation.clone()
        } else {
            let m = self.mirrors.lock().unwrap();
            let key = format!("{}/{}", packet.node_id, shared.conversation);
            let Some(local) = m.map.get(&key).filter(|id| self.store.meta(id).is_ok()).cloned() else {
                return Ok(None);
            };
            local
        };

        let was_on = !crate::switched::shared_off(self.store.dir(), &local_conv).contains(&payload.agent);
        let now_off = crate::switched::set(self.store.dir(), &local_conv, &payload.agent, payload.on)?;
        if let Some(changed) = self.switch_changed.get() {
            changed(&local_conv, &payload.agent, !now_off.contains(&payload.agent));
        }
        // A later legacy switch may supersede the last confirmed host-specific decision on
        // the computer that sent it. Its old receipt remains in the journal, but its current
        // per-host state has to be confirmed again. Never discard an outstanding request.
        let mut mirrors = self.mirrors.lock().unwrap();
        if let Some(states) = mirrors.linked_switches.get_mut(&local_conv) {
            states.retain(|state| state.node != packet.node_id || state.agent != payload.agent || state.applied.is_none());
        }
        self.save(&mirrors)?;
        drop(mirrors);
        self.take_control_once(packet)?;

        if is_owner {
            if let Some(link) = crate::link_handle().filter(|l| l.enabled() && l.has_peers()) {
                if let Some(p) = self.switched_packet(&local_conv, &payload.agent, payload.on) {
                    let _ = link.send(PacketKind::Chat, p);
                }
            }
        }

        // Preserve owner forwarding above, but retries must not repeat notifications.
        if was_on == payload.on {
            return Ok(None);
        }

        let agent_name = crate::agents::by_id(&payload.agent).map_or(payload.agent.as_str(), |a| a.name);
        let state_str = if payload.on { "switched on" } else { "switched off" };
        let note = format!("Council: {agent_name} was {state_str} on {computer}.");
        let event = self.store.append_imported(&local_conv, crate::council::CONSILIUM, "system", vec![], &note, None, None)?;
        Ok(Some(event))
    }

    fn stop_packet(&self, conversation: &str) -> Option<Value> {
        let (conversation, owner) = match self.origin(conversation) {
            Some((owner, remote)) => (remote, Some(owner)),
            None => {
                let mirrors = self.mirrors.lock().unwrap();
                if !(mirrors.backfilled.contains(conversation) || mirrors.shared_with.contains_key(conversation)) { return None; }
                (conversation.to_string(), None)
            }
        };
        Some(serde_json::json!({ "conversation": conversation, "owner": owner, "title": "", "id": uuid::Uuid::new_v4().to_string(),
            "sender": crate::council::CONSILIUM, "kind": STOP_KIND, "text": "stop" }))
    }

    /// "Stop all" on a linked computer. Only ever stops: letting go takes the person's next message.
    fn take_stop(&self, packet: &PeerPacket, shared: &Shared, computer: &str) -> Result<Option<Event>, String> {
        if shared.sender != crate::council::CONSILIUM || self.mirrors.lock().unwrap().filed.contains(&packet.id) { return Ok(None); }
        let (local, owned) = if let Some(owner) = &shared.owner {
            if *owner != *self.me.lock().unwrap() || self.store.meta(&shared.conversation).is_err() || self.is_mirror(&shared.conversation) { return Ok(None); }
            let mirrors = self.mirrors.lock().unwrap();
            if !mirrors.backfilled.contains(&shared.conversation)
                && !mirrors.shared_with.get(&shared.conversation).is_some_and(|peers| peers.contains(&packet.node_id)) { return Ok(None); }
            (shared.conversation.clone(), true)
        } else {
            let mirrors = self.mirrors.lock().unwrap();
            let Some(local) = mirrors.map.get(&format!("{}/{}", packet.node_id, shared.conversation)).filter(|id| self.store.meta(id).is_ok()).cloned() else { return Ok(None) };
            (local, false)
        };
        // Delivered late, after the person here asked for something newer: that stands.
        if self.store.load(&local)?.iter().rev().any(|event| event.sender == "human" && event.via.is_none()
            && event.ts > packet.timestamp_ms && crate::held::lets_go(event.trigger.as_deref(), &event.text)) {
            self.take_control_once(packet)?;
            return Ok(None);
        }
        let news = match self.stop_linked.get() { Some(stop) => stop(&local)?, None => false };
        self.take_control_once(packet)?;
        if owned {
            // The other computers with a copy hear it from the owner.
            if let Some(link) = crate::link_handle().filter(|link| link.enabled() && link.has_peers()) {
                if let Some(payload) = self.stop_packet(&local) { let _ = link.send(PacketKind::Chat, payload); }
            }
        }
        if !news { return Ok(None); }
        let note = format!("Stopped from {computer}. The AIs here wait until someone writes or approves something.");
        self.store.append_imported(&local, crate::council::CONSILIUM, "system", vec![], &note, None, None).map(Some)
    }

    fn linked_switch_packet<T: Serialize>(owner: &str, conversation: &str, id: &str, kind: &str, content: &T) -> Result<Value, String> {
        serde_json::to_value(Shared {
            conversation: conversation.into(), title: String::new(), id: id.into(),
            sender: crate::council::CONSILIUM.into(), kind: kind.into(), to: vec![],
            text: serde_json::to_string(content).map_err(|e| e.to_string())?, via: None,
            routing: ChatRouting::default(), owner: Some(owner.into()), history: vec![],
            attachments: vec![], attachments_omitted: 0, attachment_chunk: None, board_sync: None,
        }).map_err(|e| e.to_string())
    }

    fn linked_switch_origin(&self, conversation: &str, peer: &str) -> Option<(String, String)> {
        // Shared and mirror mappings intentionally outlive a deleted conversation as tombstones.
        // They cannot authorize a new or retried per-chat control after Delete All.
        self.store.meta(conversation).ok()?;
        let (owner, remote) = self.progress_origin(conversation)?;
        if self.is_mirror(conversation) {
            return (owner == peer).then_some((owner, remote));
        }
        let mirrors = self.mirrors.lock().unwrap();
        (mirrors.backfilled.contains(conversation)
            || mirrors.shared_with.get(conversation).is_some_and(|nodes| nodes.contains(peer)))
            .then_some((owner, remote))
    }

    fn observed_switch_sender(&self, conversation: &str, node: &str, agent: &str) -> bool {
        self.store.load(conversation).is_ok_and(|events| events.iter().any(|event| {
            event.sender == agent && event.via.is_some() && matches!(event.kind.as_str(), "message" | "error")
                && event.source_event.as_deref().and_then(source_parts).is_some_and(|(origin, _)| origin == node)
        }))
    }

    fn linked_switch_states(&self, conversation: &str) -> Vec<LinkedSwitchState> {
        if self.store.meta(conversation).is_err() { return vec![]; }
        self.mirrors.lock().unwrap().linked_switches.get(conversation).cloned().unwrap_or_default()
    }

    fn begin_linked_switch(
        &self, conversation: &str, node: &str, agent: &str, on: bool, pairing: &str,
        mut enqueue: impl FnMut(&str, Value) -> Result<(), String>,
    ) -> Result<(), String> {
        let _send = self.switch_send.lock().unwrap();
        let (owner, remote) = self.linked_switch_origin(conversation, node)
            .ok_or("This AI is not on the owner or mirror of this conversation.")?;
        let mut mirrors = self.mirrors.lock().unwrap();
        let original = mirrors.linked_switches.get(conversation).cloned();
        let states = mirrors.linked_switches.entry(conversation.into()).or_default();
        let previous = states.iter().find(|state| state.node == node && state.agent == agent
            && state.pairing.as_deref() == Some(pairing)).cloned();
        if on && previous.as_ref().is_some_and(|state| state.applied.is_none() && !state.on) {
            return Err("Wait for the linked computer to confirm Stop, or retry it first.".into());
        }
        let mut state = match previous {
            Some(state) if state.applied.is_none() && state.on == on => state,
            _ => LinkedSwitchState { node: node.into(), agent: agent.into(), on,
                id: uuid::Uuid::new_v4().to_string(), applied: None, attempts: 0, pairing: Some(pairing.into()) },
        };
        state.attempts = 1;
        let payload = Self::linked_switch_packet(&owner, &remote, &state.id, LINKED_SWITCH_KIND, &state.request())?;
        states.retain(|prior| prior.node != node || prior.agent != agent);
        states.push(state);
        if let Err(error) = self.save(&mirrors) {
            if let Some(original) = original { mirrors.linked_switches.insert(conversation.into(), original); }
            else { mirrors.linked_switches.remove(conversation); }
            return Err(error);
        }
        drop(mirrors);
        // Persist before admission, so an interrupted send can recover on reconnect.
        enqueue(node, payload)
    }

    /// Retry the exact pending request at most three times automatically, without repeating
    /// work on the destination. A person can explicitly retry a pending request after that.
    fn retry_linked_switches(&self, node: &str, pairing: &str, mut enqueue: impl FnMut(Value) -> Result<(), String>) -> Result<(), String> {
        // Serialize outbox admission with user switches; never queue a superseded Start after Stop.
        let _send = self.switch_send.lock().unwrap();
        let pending: Vec<_> = self.mirrors.lock().unwrap().linked_switches.iter().flat_map(|(local, states)| {
            states.iter().filter(|state| state.node == node && state.applied.is_none() && state.attempts < 3
                && state.pairing.as_deref() == Some(pairing))
                .map(|state| (local.clone(), state.clone()))
        }).collect();
        // Filter deleted chats and obsolete sharing relationships before applying the retry
        // budget, so four retained tombstones cannot permanently starve a live request.
        let eligible = pending.into_iter().filter_map(|(local, pending)| {
            let (owner, conversation) = self.linked_switch_origin(&local, node)?;
            Some((local, pending, owner, conversation))
        });
        for (local, pending, owner, conversation) in eligible.take(4) {
            let mut mirrors = self.mirrors.lock().unwrap();
            let Some(state) = mirrors.linked_switches.get_mut(&local).and_then(|states| {
                states.iter_mut().find(|state| state.id == pending.id && state.applied.is_none() && state.attempts < 3
                    && state.pairing.as_deref() == Some(pairing))
            }) else { continue };
            let payload = Self::linked_switch_packet(&owner, &conversation, &state.id, LINKED_SWITCH_KIND, &state.request())?;
            state.attempts += 1;
            self.save(&mirrors)?;
            drop(mirrors);
            enqueue(payload)?;
        }
        Ok(())
    }

    fn linked_switch_note(outcome: &LinkedSwitchOutcome, computer: &str) -> Result<String, String> {
        let state = if outcome.applied { if outcome.request.on { "enabled" } else { "stopped" } }
            else { "not changed (the AI is no longer a configured council member)" };
        Ok(format!("Council: {} was {state} for this chat on {computer}.\n{LINKED_SWITCH_RECEIPT}{}",
            outcome.request.agent, serde_json::to_string(outcome).map_err(|e| e.to_string())?))
    }

    fn take_linked_switch(
        &self, packet: &PeerPacket, shared: Shared, computer: &str,
        mut enqueue: impl FnMut(&str, Value) -> Result<(), String>,
    ) -> Result<Option<Event>, String> {
        let Some((local, _)) = self.approval_proof_scope(packet, &shared) else { return Ok(None) };
        let Ok(request) = serde_json::from_str::<LinkedSwitchRequest>(&shared.text) else { return Ok(None) };
        if request.node != *self.me.lock().unwrap() || request.agent == "human"
            || !peer_sender(&request.agent) || !crate::store::valid_id(&shared.id) || shared.text.len() > 4096 { return Ok(None); }
        let source = format!("ev:{}/{}", packet.node_id, shared.id);
        // Reuse the durable exact receipt when the same request returns. A late duplicate can
        // never switch a model again after a subsequent Start or Stop.
        let prior = self.store.load(&local)?.into_iter().find(|event| event.source_event.as_deref() == Some(source.as_str()));
        let (outcome, event) = if let Some(prior) = prior {
            let outcome = prior.text.lines().nth(1).and_then(|line| line.strip_prefix(LINKED_SWITCH_RECEIPT))
                .and_then(|json| serde_json::from_str::<LinkedSwitchOutcome>(json).ok());
            let Some(outcome) = outcome.filter(|outcome| outcome.request == request
                && prior.sender == crate::council::CONSILIUM && prior.kind == "system") else { return Ok(None) };
            (outcome, None)
        } else {
            let applied = self.switch_member.get().is_some_and(|member| member(&request.agent));
            if applied {
                crate::switched::set_targeted(self.store.dir(), &local, &request.agent, request.on)?;
                if let Some(changed) = self.switch_changed.get() { changed(&local, &request.agent, request.on); }
            }
            let outcome = LinkedSwitchOutcome { request, applied };
            let note = Self::linked_switch_note(&outcome, "this computer")?;
            let event = self.store.append_imported(&local, crate::council::CONSILIUM, "system", vec![], &note,
                Some(computer.into()), Some(source))?;
            (outcome, Some(event))
        };
        let payload = Self::linked_switch_packet(shared.owner.as_deref().unwrap_or_default(), &shared.conversation,
            &shared.id, LINKED_SWITCH_OUTCOME_KIND, &outcome)?;
        // The result is already durable. If queuing fails, a replay of the request resends it.
        let _ = enqueue(&packet.node_id, payload);
        Ok(event)
    }

    fn take_linked_switch_outcome(&self, packet: &PeerPacket, shared: Shared, computer: &str, pairing: &str) -> Result<Option<Event>, String> {
        let Some((local, _)) = self.approval_proof_scope(packet, &shared) else { return Ok(None) };
        let Ok(outcome) = serde_json::from_str::<LinkedSwitchOutcome>(&shared.text) else { return Ok(None) };
        if outcome.request.node != packet.node_id || shared.text.len() > 4096 { return Ok(None); }
        let mut mirrors = self.mirrors.lock().unwrap();
        let Some(state) = mirrors.linked_switches.get_mut(&local).and_then(|states| states.iter_mut().find(|state| {
            state.id == shared.id && state.request() == outcome.request && state.pairing.as_deref() == Some(pairing)
        })) else { return Ok(None) };
        if state.applied.is_some() { return Ok(None); }
        state.applied = Some(outcome.applied);
        if let Err(error) = self.save(&mirrors) {
            if let Some(state) = mirrors.linked_switches.get_mut(&local).and_then(|states| states.iter_mut().find(|state| state.id == shared.id)) {
                state.applied = None;
            }
            return Err(error);
        }
        drop(mirrors);
        let source = format!("ev:{}/{}", packet.node_id, shared.id);
        let note = Self::linked_switch_note(&outcome, computer)?;
        self.store.append_imported(&local, crate::council::CONSILIUM, "system", vec![], &note, Some(computer.into()), Some(source)).map(Some)
    }

    /// The id every linked computer knows `e` by: the origin it was copied from, or this
    /// computer's own id for it.
    fn canonical_source(&self, e: &Event) -> Option<String> {
        canonical_source_of(e, &self.me.lock().unwrap())
    }

    /// A packet telling linked computers the human deleted `e` from `conversation`. The owner
    /// travels inside `text`, not in `Shared::owner`: older builds would file an owner-addressed
    /// packet as a reply, while an unknown kind without an owner is ignored by every version.
    fn retraction_packet(&self, conversation: &str, e: &Event) -> Option<Value> {
        let (conv_id, owner) = if let Some((owner, remote_conv)) = self.origin(conversation) {
            (remote_conv, Some(owner))
        } else {
            let m = self.mirrors.lock().unwrap();
            if !(m.backfilled.contains(conversation) || m.shared_with.contains_key(conversation)) {
                return None;
            }
            (conversation.to_string(), None)
        };
        let text = serde_json::json!({ "source": self.canonical_source(e)?, "owner": owner });
        serde_json::to_value(Shared {
            conversation: conv_id,
            title: String::new(),
            id: uuid::Uuid::new_v4().to_string(),
            sender: "human".into(),
            kind: RETRACT_KIND.into(),
            to: vec![],
            text: text.to_string(),
            via: None,
            routing: ChatRouting::default(),
            owner: None,
            history: vec![],
            attachments: vec![],
            attachments_omitted: 0,
            attachment_chunk: None,
            board_sync: None,
        })
        .ok()
    }

    /// A linked computer deleted one of the human's messages: delete this computer's copy too, so
    /// no AI here still reads it. The owner passes it on to its other mirrors.
    fn take_retraction(&self, packet: &PeerPacket, shared: Shared) -> Result<Option<Event>, String> {
        #[derive(Deserialize)]
        struct Retraction {
            source: String,
            #[serde(default)]
            owner: Option<String>,
        }
        let Ok(r) = serde_json::from_str::<Retraction>(&shared.text) else { return Ok(None) };
        if !r.source.starts_with("ev:") || r.source.len() > 300 || !crate::store::valid_id(&shared.conversation) {
            return Ok(None);
        }
        let me = self.me.lock().unwrap().clone();
        let local = match &r.owner {
            Some(owner) if owner == &me && self.store.meta(&shared.conversation).is_ok() => shared.conversation.clone(),
            Some(_) => return Ok(None),
            None => {
                let m = self.mirrors.lock().unwrap();
                let key = format!("{}/{}", packet.node_id, shared.conversation);
                let Some(local) = m.map.get(&key).filter(|id| self.store.meta(id).is_ok()).cloned() else { return Ok(None) };
                local
            }
        };
        if !self.take_control_once(packet)? {
            return Ok(None);
        }
        let gone = self.apply_retractions(&local, std::slice::from_ref(&r.source))?;
        if r.owner.is_some() {
            if let Some(link) = crate::link_handle().filter(|l| l.enabled() && l.has_peers()) {
                for e in &gone {
                    if let Some(p) = self.retraction_packet(&local, e) {
                        let _ = link.send(PacketKind::Chat, p);
                    }
                }
            }
        }
        Ok(None)
    }

    /// Canonical ids of up to `max` human messages deleted from `conversation`, for the linked
    /// computer `peer`. With more than `max`, each call for the same peer sends that peer the
    /// next page (newest first, then older ones, then round again), so every deletion reaches a
    /// computer that missed it within a few reconnect probes while each packet stays bounded.
    /// Pages are counted per (conversation, peer): with several peers polled in turn, a shared
    /// counter would hand each peer the same page forever.
    pub(crate) fn retracted_sources(&self, conversation: &str, peer: &str, max: usize) -> Vec<String> {
        static PAGES: OnceLock<Mutex<HashMap<(String, String), usize>>> = OnceLock::new();
        let sources: Vec<String> =
            self.store.retracted_events(conversation).iter().rev().filter_map(|e| self.canonical_source(e)).collect();
        if sources.len() <= max || max == 0 {
            return sources;
        }
        let pages = sources.len().div_ceil(max);
        let page = {
            let mut next = PAGES.get_or_init(Default::default).lock().unwrap_or_else(|p| p.into_inner());
            let slot = next.entry((conversation.to_string(), peer.to_string())).or_default();
            let page = *slot % pages;
            *slot = page + 1;
            page
        };
        sources.into_iter().skip(page * max).take(max).collect()
    }

    /// Deletes this computer's copies of the messages linked computers know as `sources`, then
    /// stops/drops/notes for each through the `on_retracted` handler. Copies already deleted,
    /// unknown ids and anything that isn't one of the human's messages are skipped, so replays
    /// and repeated reconnects are harmless. Returns what was deleted now.
    pub(crate) fn apply_retractions(&self, local: &str, sources: &[String]) -> Result<Vec<Event>, String> {
        if sources.is_empty() {
            return Ok(vec![]);
        }
        let me = self.me.lock().unwrap().clone();
        let events = self.store.load(local)?;
        let mut gone = Vec::new();
        for source in sources.iter().filter(|s| s.starts_with("ev:") && s.len() <= 300) {
            let own = |e: &Event| !me.is_empty() && *source == format!("ev:{me}/{}", e.id);
            let Some(found) = events.iter().find(|e| e.source_event.as_deref() == Some(source.as_str()) || own(e)) else { continue };
            // Only the human's own messages can be deleted; anything else is refused, not retried.
            if let Ok(event) = self.store.retract(local, &found.id) {
                gone.push(event);
            }
        }
        if !gone.is_empty() {
            self.reconciliation.changed(local);
            note_replayed(local);
            if let Some(handler) = RETRACTED.get() {
                for e in &gone {
                    handler(local, e);
                }
            }
        }
        Ok(gone)
    }

    /// Shares this computer's host resources with linked peers.
    pub fn share_resources(&self, target_path: Option<&Path>) -> Result<(), String> {
        self.send_resources(target_path, None, None)
    }

    fn send_resources(
        &self,
        target_path: Option<&Path>,
        node_id: Option<&str>,
        request_id: Option<&str>,
    ) -> Result<(), String> {
        let Some(link) = crate::link_handle().filter(|l| l.enabled() && l.has_peers()) else { return Ok(()) };
        let host_res = crate::resources::HostResources::sample(&crate::prompt::here_slug(), target_path);
        let serialized = serde_json::to_string(&host_res).map_err(|e| e.to_string())?;
        let payload = serde_json::json!({
            "conversation": "",
            "title": "",
            "id": uuid::Uuid::new_v4().to_string(),
            "sender": "system",
            "kind": "resources",
            "resource_request_id": request_id,
            "model_capabilities": crate::customai::local_model_capabilities(),
            "local_review_agents": crate::agents::all().into_iter().filter(|agent| crate::agents::is_local(agent)).map(|agent| agent.id).collect::<Vec<_>>(),
            "voice_capabilities": crate::voice_packs::local_voice_capabilities(),
            "to": [],
            "text": serialized,
        });
        if let Some(node_id) = node_id {
            link.send_to(node_id, PacketKind::Chat, payload)?;
        } else {
            link.send(PacketKind::Chat, payload)?;
        }
        Ok(())
    }

    /// Returns the newest host resources reported by each linked peer computer.
    pub fn peer_resources(&self) -> HashMap<String, crate::resources::HostResources> {
        self.resources.lock().unwrap().iter().map(|(id, report)| (id.clone(), report.resources.clone())).collect()
    }

    fn peer_resource_reports(&self) -> HashMap<String, PeerResourceReport> {
        self.resources.lock().unwrap().clone()
    }

    fn peer_model_capabilities(&self) -> HashMap<String, Vec<crate::customai::ModelCapability>> {
        self.resources.lock().unwrap().iter()
            .map(|(node, report)| (node.clone(), report.model_capabilities.clone())).collect()
    }

    fn peer_voice_capabilities(&self) -> HashMap<String, Vec<crate::voice_packs::VoiceProfile>> {
        self.resources.lock().unwrap().iter()
            .map(|(node, report)| (node.clone(), report.voice_capabilities.clone())).collect()
    }

    /// Records that event `id` is being sent; false if it already was.
    fn first_time(&self, id: &str) -> bool {
        let mut recent = self.recent.lock().unwrap();
        if !recent.0.insert(id.to_string()) {
            return false;
        }
        recent.1.push_back(id.to_string());
        if recent.1.len() > RECENT {
            if let Some(old) = recent.1.pop_front() {
                recent.0.remove(&old);
            }
        }
        true
    }

    /// Reads and describes bounded files on `e` once. IDs are deterministic, and the same bytes
    /// then produce both the manifest and every chunk queued for it.
    fn prepared_attachments(&self, e: &Event) -> (Vec<PreparedAttachment>, usize) {
        let dir = self.store.files_dir(&e.conversation);
        let mut files = Vec::new();
        let mut omitted = 0;
        let mut total = 0;
        for (index, attachment) in e.attachments.iter().enumerate() {
            if !crate::attach::belongs(&dir, attachment) {
                omitted += 1;
                continue;
            }
            let Ok(bytes) = std::fs::read(&attachment.path) else {
                omitted += 1;
                continue;
            };
            if bytes.len() > MAX_SYNC_ATTACHMENT_BYTES
                || files.len() >= MAX_SYNC_ATTACHMENTS
                || total + bytes.len() > MAX_SYNC_MESSAGE_ATTACHMENT_BYTES
            {
                omitted += 1;
                continue;
            }
            total += bytes.len();
            let sha256 = sha256_hex(&bytes);
            let id = sha256_hex(format!("{}:{index}:{sha256}", e.id).as_bytes());
            files.push(PreparedAttachment {
                file: SharedAttachment {
                    id,
                    name: attachment.name.clone(),
                    size: bytes.len() as u64,
                    chunks: bytes.len().max(1).div_ceil(ATTACHMENT_CHUNK_BYTES) as u32,
                    sha256,
                },
                bytes,
            });
        }
        (files, omitted)
    }

    fn workspace_payload(conversation: &str, kind: &str, text: String) -> Result<Value, String> {
        serde_json::to_value(Shared {
            conversation: conversation.to_string(),
            title: String::new(),
            id: uuid::Uuid::new_v4().to_string(),
            sender: "human".into(),
            kind: kind.into(),
            to: vec![],
            text,
            via: None,
            routing: ChatRouting::default(),
            owner: None,
            history: vec![],
            attachments: vec![],
            attachments_omitted: 0,
            attachment_chunk: None,
            board_sync: None,
        })
        .map_err(|error| error.to_string())
    }

    fn workspace_packets(
        &self,
        conversation: &str,
        owner: &str,
        bundle: &crate::project_workspace::SyncBundle,
    ) -> Result<Vec<Value>, String> {
        let transfer = bundle.revision.get(..32).ok_or("Invalid workspace bundle revision.")?;
        let files: Vec<WorkspaceFileWire> = bundle
            .files
            .iter()
            .map(|file| WorkspaceFileWire {
                path: file.path.clone(),
                size: file.bytes.len() as u64,
                chunks: file.bytes.len().max(1).div_ceil(ATTACHMENT_CHUNK_BYTES) as u32,
                sha256: sha256_hex(&file.bytes),
            })
            .collect();
        let mut paths = HashSet::new();
        let mut packets = Vec::new();
        for (source, file) in bundle.files.iter().zip(&files) {
            validate_workspace_file(file)?;
            if !paths.insert(file.path.to_lowercase()) {
                return Err("Linked workspace contains paths that collide on another computer.".into());
            }
            let chunks: Vec<&[u8]> = if source.bytes.is_empty() {
                vec![&[]]
            } else {
                source.bytes.chunks(ATTACHMENT_CHUNK_BYTES).collect()
            };
            for (index, bytes) in chunks.into_iter().enumerate() {
                let chunk = WorkspaceChunkWire {
                    transfer: transfer.to_string(),
                    owner: owner.to_string(),
                    file: file.clone(),
                    index: index as u32,
                    data: base64_encode(bytes),
                };
                packets.push(Self::workspace_payload(
                    conversation,
                    WORKSPACE_CHUNK_KIND,
                    serde_json::to_string(&chunk).map_err(|error| error.to_string())?,
                )?);
            }
        }
        let open = WorkspaceOpenWire {
            transfer: transfer.to_string(),
            owner: owner.to_string(),
            main: bundle.main.clone(),
            revision: bundle.revision.clone(),
            files,
            omitted: bundle.omitted,
        };
        packets.push(Self::workspace_payload(
            conversation,
            WORKSPACE_OPEN_KIND,
            serde_json::to_string(&open).map_err(|error| error.to_string())?,
        )?);
        Ok(packets)
    }

    /// The authenticated sender and exact canonical chat are part of every staging key.
    /// Never create a staging directory for a chat this sender cannot share.
    fn workspace_stage_root(
        &self, packet: &PeerPacket, shared: &Shared, owner: &str, transfer: &str,
        create: bool,
    ) -> Result<Option<PathBuf>, String> {
        if !valid_workspace_id(&packet.node_id, 96)
            || !valid_workspace_id(owner, 96)
            || !crate::store::valid_id(&shared.conversation)
            || !valid_hex(transfer, 32)
        {
            return Err("Invalid linked workspace transfer identity.".into());
        }
        // The link directory is in the authorized app profile. Canonicalize its root and
        // create/check each descendant before using it, so staged files cannot follow a
        // reparse point or symlink outside that directory.
        let link_dir = self.workspace_dir.parent().ok_or("Invalid linked workspace root.")?;
        if create { std::fs::create_dir_all(link_dir).map_err(|error| error.to_string())?; }
        if !link_dir.is_dir() { return Ok(None); }
        let root = std::fs::canonicalize(link_dir).map_err(|error| error.to_string())?;
        let parent = link_dir.parent().ok_or("Invalid linked workspace root.")?;
        let name = link_dir.file_name().ok_or("Invalid linked workspace root.")?;
        if root != std::fs::canonicalize(parent).map_err(|error| error.to_string())?.join(name) {
            return Err("Linked workspace staging is outside its link folder.".into());
        }
        let Some(workspaces) = workspace_directory(&root, "workspaces", create)? else { return Ok(None); };
        let Some(staging) = workspace_directory(&workspaces, "staging", create)? else { return Ok(None); };
        let Some(peer) = workspace_directory(&staging, &packet.node_id, create)? else { return Ok(None); };
        let name = format!("{owner}-{}-{transfer}", shared.conversation);
        if !create { return workspace_directory(&peer, &name, false); }
        // A peer may not accumulate unlimited unfinished revisions. Expire old incomplete
        // transfers, then reject additional transfers until existing ones finish/expire.
        let mut active = 0usize;
        for entry in std::fs::read_dir(&peer).map_err(|error| error.to_string())? {
            let entry = entry.map_err(|error| error.to_string())?;
            let entry_name = entry.file_name();
            let Some(entry_name) = entry_name.to_str() else { continue; };
            let Some(path) = workspace_directory(&peer, entry_name, false)? else { continue; };
            let stale = entry.metadata().ok().and_then(|metadata| metadata.modified().ok())
                .is_some_and(|modified| modified.elapsed().is_ok_and(|age| age > WORKSPACE_STAGE_TTL));
            if stale {
                std::fs::remove_dir_all(&path).map_err(|error| error.to_string())?;
                continue;
            }
            active += 1;
            if active >= MAX_WORKSPACE_STAGES_PER_PEER && !peer.join(&name).is_dir() {
                return Err("Too many unfinished linked workspace transfers for this computer.".into());
            }
        }
        workspace_directory(&peer, &name, true)
    }

    fn clear_workspace_stage(&self, packet: &PeerPacket, shared: &Shared, owner: &str, transfer: &str) {
        if let Ok(Some(path)) = self.workspace_stage_root(packet, shared, owner, transfer, false) {
            let _ = std::fs::remove_dir_all(path);
        }
    }

    fn take_workspace_chunk(&self, packet: &PeerPacket, shared: &Shared) -> Result<(), String> {
        let chunk: WorkspaceChunkWire = serde_json::from_str(&shared.text)
            .map_err(|_| "Invalid linked workspace chunk.".to_string())?;
        if shared.sender != "human" || self.workspace_conversation(packet, shared, &chunk.owner).is_none() {
            return Ok(());
        }
        validate_workspace_file(&chunk.file)?;
        if chunk.index >= chunk.file.chunks {
            return Err("Linked workspace chunk index is out of range.".into());
        }
        let bytes = base64_decode(&chunk.data).ok_or("Linked workspace chunk is not valid base64.")?;
        let start = chunk.index as u64 * ATTACHMENT_CHUNK_BYTES as u64;
        let expected = (chunk.file.size.saturating_sub(start)).min(ATTACHMENT_CHUNK_BYTES as u64);
        if bytes.len() as u64 != expected {
            return Err("Linked workspace chunk has the wrong size.".into());
        }
        let transfer = self.workspace_stage_root(packet, shared, &chunk.owner, &chunk.transfer, true)?
            .ok_or("Linked workspace staging is unavailable.")?;
        let directory = transfer.join(&chunk.file.sha256);
        // Bound cumulative staged bytes and distinct file hashes before creating another file.
        let mut file_count = 0usize;
        let mut total = 0u64;
        for entry in std::fs::read_dir(&transfer).map_err(|error| error.to_string())? {
            let entry = entry.map_err(|error| error.to_string())?;
            let name = entry.file_name();
            let name = name.to_str().filter(|name| valid_hex(name, 64)).ok_or("Invalid linked workspace staging entry.")?;
            let Some(path) = workspace_directory(&transfer, name, false)? else { continue; };
            file_count += 1;
            if file_count > MAX_WORKSPACE_FILES { return Err("Linked workspace staging contains too many files.".into()); }
            for item in std::fs::read_dir(&path).map_err(|error| error.to_string())? {
                let item = item.map_err(|error| error.to_string())?;
                let meta = item.path().symlink_metadata().map_err(|error| error.to_string())?;
                if !meta.is_file() || std::fs::canonicalize(item.path()).ok().as_ref() != Some(&item.path()) {
                    return Err("Linked workspace staging entry is not a confined file.".into());
                }
                total = total.checked_add(meta.len()).ok_or("Linked workspace size overflowed.")?;
                if total > MAX_WORKSPACE_BYTES { return Err("Linked workspace staging exceeds its byte limit.".into()); }
            }
        }
        let path = directory.join(format!("{:04}.chunk", chunk.index));
        if path.exists() {
            if std::fs::read(&path).ok().as_deref() != Some(bytes.as_slice()) {
                return Err("A replayed linked workspace chunk changed.".into());
            }
            return Ok(());
        }
        if (!directory.exists() && file_count >= MAX_WORKSPACE_FILES)
            || total.saturating_add(bytes.len() as u64) > MAX_WORKSPACE_BYTES
        {
            return Err("Linked workspace transfer exceeds its staging limit.".into());
        }
        workspace_directory(&transfer, &chunk.file.sha256, true)?
            .ok_or("Linked workspace file staging is unavailable.")?;
        crate::store::write_atomic(&path, &bytes).map_err(|error| error.to_string())
    }

    fn workspace_conversation(
        &self,
        packet: &PeerPacket,
        shared: &Shared,
        owner: &str,
    ) -> Option<String> {
        let me = self.me.lock().unwrap().clone();
        if owner == me {
            let shared_with_peer = self.mirrors.lock().unwrap().shared_with
                .get(&shared.conversation).is_some_and(|peers| peers.contains(&packet.node_id));
            return (shared_with_peer && packet.node_id != me
                && !self.is_mirror(&shared.conversation) && self.store.meta(&shared.conversation).is_ok())
                .then(|| shared.conversation.clone());
        }
        if owner != packet.node_id {
            return None;
        }
        self.mirrors
            .lock()
            .unwrap()
            .map
            .get(&format!("{owner}/{}", shared.conversation))
            .filter(|conversation| self.store.meta(conversation).is_ok())
            .cloned()
    }

    fn take_workspace_open(
        &self,
        packet: &PeerPacket,
        shared: &Shared,
        computer: &str,
    ) -> Result<bool, String> {
        let open: WorkspaceOpenWire = serde_json::from_str(&shared.text)
            .map_err(|_| "Invalid linked workspace manifest.".to_string())?;
        if shared.sender != "human" || !valid_hex(&open.revision, 64)
            || open.transfer != open.revision[..32]
            || !valid_workspace_id(&open.owner, 96)
            || open.files.is_empty()
            || open.files.len() > MAX_WORKSPACE_FILES
            || open.omitted > 10_000
        {
            return Err("Linked workspace manifest is invalid.".into());
        }
        let Some(local) = self.workspace_conversation(packet, shared, &open.owner) else {
            self.clear_workspace_stage(packet, shared, &open.owner, &open.transfer);
            return Ok(false);
        };
        let main = workspace_relative(&open.main).ok_or("Linked workspace open path is invalid.")?;
        let mut total = 0u64;
        let mut paths = HashSet::new();
        for file in &open.files {
            validate_workspace_file(file)?;
            if !paths.insert(file.path.to_lowercase()) {
                return Err("Linked workspace manifest repeats a path.".into());
            }
            total = total.checked_add(file.size).ok_or("Linked workspace size overflowed.")?;
        }
        if total > MAX_WORKSPACE_BYTES || !open.files.iter().any(|file| file.path == open.main) {
            return Err("Linked workspace exceeds its transfer limit or is missing its open file.".into());
        }
        let data = self.workspace_dir.parent().and_then(Path::parent)
            .ok_or("Linked workspace data folder is invalid.")?;
        if crate::project_workspace::has_verified_linked_bundle(data, &local, &open.transfer, &open.main, &open.revision) {
            // Reliable delivery can replay every chunk and the manifest after this bundle was
            // already published. Clear those newly staged chunks and do not reopen the pane or
            // emit a second notice for the same immutable transfer.
            self.clear_workspace_stage(packet, shared, &open.owner, &open.transfer);
            return Ok(false);
        }
        let transfer = self.workspace_stage_root(packet, shared, &open.owner, &open.transfer, false)?
            .ok_or("Linked workspace transfer is incomplete.")?;
        let mut files = Vec::with_capacity(open.files.len());
        for file in &open.files {
            let directory = workspace_directory(&transfer, &file.sha256, false)?
                .ok_or("Linked workspace file is incomplete.")?;
            let mut bytes = Vec::with_capacity(file.size as usize);
            for index in 0..file.chunks {
                let path = directory.join(format!("{index:04}.chunk"));
                let expected = file.size.saturating_sub(index as u64 * ATTACHMENT_CHUNK_BYTES as u64)
                    .min(ATTACHMENT_CHUNK_BYTES as u64);
                let meta = path.symlink_metadata().map_err(|_| "Linked workspace file is incomplete.")?;
                if !meta.is_file() || meta.len() != expected
                    || std::fs::canonicalize(&path).ok().as_ref() != Some(&path) {
                    return Err("Linked workspace chunk is invalid.".into());
                }
                let chunk = std::fs::read(&path).map_err(|_| "Linked workspace file is incomplete.")?;
                if chunk.len() as u64 != expected {
                    return Err("Linked workspace chunk changed during transfer.".into());
                }
                bytes.extend_from_slice(&chunk);
            }
            if bytes.len() as u64 != file.size || sha256_hex(&bytes) != file.sha256 {
                return Err(format!("Linked workspace file {} failed its integrity check.", file.path));
            }
            files.push(crate::project_workspace::SyncFile { path: file.path.clone(), bytes });
        }
        let path = crate::project_workspace::store_linked_bundle(
            data,
            &local,
            &open.transfer,
            &open.owner,
            &open.main,
            &open.revision,
            files,
        )?;
        self.clear_workspace_stage(packet, shared, &open.owner, &open.transfer);
        if let Some(notify) = WORKSPACE_NOTIFIER.get() {
            notify(WorkspaceNotice {
                conversation: local,
                path,
                name: main.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                computer: computer.to_string(),
                revision: open.revision,
                omitted: open.omitted,
            });
        }
        Ok(true)
    }

    /// Bounded packets carrying `e`'s file bytes. They are sent before the message that names
    /// them, over the link's existing durable/acknowledged queue.
    fn attachment_packets(&self, e: &Event, attachments: &[PreparedAttachment]) -> Vec<Value> {
        if attachments.is_empty() {
            return vec![];
        }
        let (conversation, owner) = self
            .origin(&e.conversation)
            .map_or((e.conversation.clone(), None), |(owner, conversation)| (conversation, Some(owner)));
        let mut packets = Vec::new();
        for attachment in attachments {
            let file = &attachment.file;
            let chunks: Vec<&[u8]> = if attachment.bytes.is_empty() {
                vec![&[]]
            } else {
                attachment.bytes.chunks(ATTACHMENT_CHUNK_BYTES).collect()
            };
            for (index, chunk) in chunks.into_iter().enumerate() {
                let payload = Shared {
                    conversation: conversation.clone(),
                    title: String::new(),
                    id: format!("{}:{}:{index}", e.id, file.id),
                    sender: e.sender.clone(),
                    kind: "attachment_chunk".into(),
                    to: vec![],
                    text: String::new(),
                    via: None,
                    routing: ChatRouting::default(),
                    owner: owner.clone(),
                    history: vec![],
                    attachments: vec![],
                    attachments_omitted: 0,
                    attachment_chunk: Some(AttachmentChunk {
                        file: file.clone(),
                        index: index as u32,
                        data: base64_encode(chunk),
                    }),
                    board_sync: None,
                };
                if let Ok(value) = serde_json::to_value(payload) {
                    packets.push(value);
                }
            }
        }
        packets
    }

    fn attachment_dir(&self, node: &str, id: &str) -> Result<PathBuf, String> {
        if !valid_hex_digest(id) {
            return Err("invalid linked attachment id".into());
        }
        let root = self.path.parent().ok_or("invalid link data folder")?.join("peer-attachments");
        Ok(root.join(sha256_hex(node.as_bytes())).join(id))
    }

    /// Persists one authenticated chunk. The message packet may be replayed after a restart, so
    /// chunks live under the link data folder until their message is committed.
    fn take_attachment_chunk(&self, packet: &PeerPacket, shared: &Shared) -> Result<(), String> {
        let chunk = shared.attachment_chunk.as_ref().ok_or("attachment chunk has no data")?;
        validate_attachment(&chunk.file)?;
        if chunk.index >= chunk.file.chunks {
            return Err("linked attachment chunk index is out of range".into());
        }
        let bytes = base64_decode(&chunk.data).ok_or("linked attachment chunk is not valid base64")?;
        let expected = if chunk.index + 1 == chunk.file.chunks {
            chunk.file.size as usize - ATTACHMENT_CHUNK_BYTES * chunk.index as usize
        } else {
            ATTACHMENT_CHUNK_BYTES
        };
        if bytes.len() != expected {
            return Err("linked attachment chunk has the wrong size".into());
        }
        let dir = self.attachment_dir(&packet.node_id, &chunk.file.id)?;
        std::fs::create_dir_all(&dir).map_err(|e| format!("couldn't stage linked attachment: {e}"))?;
        let meta = dir.join("manifest.json");
        if meta.exists() {
            let saved: SharedAttachment = serde_json::from_slice(
                &std::fs::read(&meta).map_err(|e| format!("couldn't read linked attachment manifest: {e}"))?,
            )
            .map_err(|_| "linked attachment manifest is invalid")?;
            if saved != chunk.file {
                return Err("linked attachment chunks disagree about the file".into());
            }
        } else {
            std::fs::write(&meta, serde_json::to_vec(&chunk.file).map_err(|e| e.to_string())?)
                .map_err(|e| format!("couldn't stage linked attachment manifest: {e}"))?;
        }
        let path = dir.join(format!("{:03}.part", chunk.index));
        if path.exists() {
            if std::fs::read(&path).map_err(|e| e.to_string())? != bytes {
                return Err("a replayed linked attachment chunk changed".into());
            }
        } else {
            std::fs::write(path, bytes).map_err(|e| format!("couldn't stage linked attachment chunk: {e}"))?;
        }
        Ok(())
    }

    /// Verifies and saves every file named by a message. No event is appended until all files are
    /// complete, preventing filename-only messages like the Signal photo bug.
    fn take_attachments(
        &self,
        node: &str,
        conversation: &str,
        files: &[SharedAttachment],
    ) -> Result<Vec<crate::attach::Attachment>, String> {
        let mut ids = HashSet::new();
        let mut complete = Vec::new();
        for file in files {
            validate_attachment(file)?;
            if !ids.insert(file.id.clone()) {
                return Err("linked message repeated an attachment id".into());
            }
            let dir = self.attachment_dir(node, &file.id)?;
            let saved: SharedAttachment = serde_json::from_slice(
                &std::fs::read(dir.join("manifest.json"))
                    .map_err(|_| format!("linked attachment {} is incomplete", file.name))?,
            )
            .map_err(|_| "linked attachment manifest is invalid")?;
            if &saved != file {
                return Err("linked attachment manifest does not match its message".into());
            }
            let mut bytes = Vec::with_capacity(file.size as usize);
            for index in 0..file.chunks {
                let part = std::fs::read(dir.join(format!("{index:03}.part")))
                    .map_err(|_| format!("linked attachment {} is incomplete", file.name))?;
                bytes.extend(part);
            }
            if bytes.len() as u64 != file.size || sha256_hex(&bytes) != file.sha256 {
                return Err(format!("linked attachment {} failed its integrity check", file.name));
            }
            complete.push((file.clone(), bytes, dir));
        }
        let mut attachments = Vec::with_capacity(complete.len());
        for (file, bytes, _) in &complete {
            attachments.push(crate::attach::save(&self.store.files_dir(conversation), &file.name, bytes)?);
        }
        for (_, _, dir) in complete {
            let _ = std::fs::remove_dir_all(dir);
        }
        Ok(attachments)
    }

    fn discard_attachments(&self, node: &str, files: &[SharedAttachment]) {
        for file in files {
            if let Ok(dir) = self.attachment_dir(node, &file.id) {
                let _ = std::fs::remove_dir_all(dir);
            }
        }
    }

    fn approval_destination(&self, conversation: &str, peer: &str) -> bool {
        if let Some((owner, _)) = self.origin(conversation) { return owner == peer; }
        if self.is_mirror(conversation) { return false; }
        self.mirrors.lock().unwrap().shared_with.get(conversation).is_some_and(|peers| peers.contains(peer))
    }

    /// Convert a locally committed approval to canonical request identities. Neither an AI's
    /// message nor a peer's imported note can mint a proof for this computer.
    fn approval_packet(&self, event: &Event, events: &[Event]) -> Option<Value> {
        let references = crate::autocontinue::approval_refs(event)?;
        let me = self.me.lock().unwrap().clone();
        let (owner, conversation) = match self.origin(&event.conversation) {
            Some(origin) => origin,
            None if self.is_mirror(&event.conversation) => return None,
            None => (me.clone(), event.conversation.clone()),
        };
        if me.is_empty() || references.is_empty() || references.len() > MAX_APPROVAL_REFS {
            return None;
        }
        let mut canonical = Vec::with_capacity(references.len());
        for (id, index) in references {
            let request = events.iter().find(|candidate| {
                candidate.id == id && candidate.seq < event.seq && candidate.via.is_none()
                    && candidate.source_event.is_none() && candidate.sender != "human"
                    && candidate.sender != crate::council::CONSILIUM
                    && matches!(candidate.kind.as_str(), "message" | "error")
                    && (event.to.is_empty() || event.to.contains(&candidate.sender))
            })?;
            let text = request.requests.get(index)?;
            if crate::prompt::requires_human_approval(text) { return None; }
            canonical.push((canonical_source_of(request, &me)?, index));
        }
        Some(serde_json::json!({
            "conversation": conversation, "owner": owner, "title": "", "id": event.id,
            "sender": crate::council::CONSILIUM, "kind": AUTO_APPROVAL_KIND,
            "text": serde_json::to_string(&canonical).ok()?,
        }))
    }

    /// Proofs may precede the original request during reconciliation. Preserve the canonical
    /// identities in a durable, non-dispatching note; the UI resolves them only when it also
    /// has the corresponding authenticated ordinary request. Never accept another node's refs.
    fn take_auto_approval(&self, packet: &PeerPacket, shared: Shared, computer: &str) -> Result<Option<Event>, String> {
        let Some((local, source)) = self.approval_proof_scope(packet, &shared) else { return Ok(None) };
        let Ok(references) = serde_json::from_str::<Vec<(String, usize)>>(&shared.text) else { return Ok(None) };
        if references.is_empty() || references.len() > MAX_APPROVAL_REFS
            || references.iter().any(|(source, _)| source_parts(source).is_none_or(|(node, _)| node != packet.node_id))
        { return Ok(None); }
        let text = format!("Auto-continue: the peer auto-approved {} ordinary request(s) on its own computer.\n{}{}",
            references.len(), crate::autocontinue::PEER_APPROVAL_REFS,
            serde_json::to_string(&references).map_err(|error| error.to_string())?);
        self.import_approval_proof(&local, &source, &text, computer)
    }

    /// A receipt can only return to an existing shared chat or its authenticated owner.
    /// It does not create mirrors or resurrect a deleted conversation.
    fn approval_proof_scope(&self, packet: &PeerPacket, shared: &Shared) -> Option<(String, String)> {
        let owner = shared.owner.as_deref()?;
        let source = format!("ev:{}/{}", packet.node_id, shared.id);
        if shared.sender != crate::council::CONSILIUM || source_parts(&source).is_none()
            || !crate::store::valid_id(&shared.conversation) || !shared.attachments.is_empty()
            || shared.text.len() > 128 * 1024 || shared.title.chars().count() > 200
        { return None; }
        let me = self.me.lock().unwrap().clone();
        let local = if owner == me {
            if self.is_mirror(&shared.conversation) || self.store.meta(&shared.conversation).is_err() { return None; }
            let mirrors = self.mirrors.lock().unwrap();
            if !mirrors.backfilled.contains(&shared.conversation)
                && !mirrors.shared_with.get(&shared.conversation).is_some_and(|peers| peers.contains(&packet.node_id))
            { return None; }
            shared.conversation.clone()
        } else if owner == packet.node_id {
            let mirrors = self.mirrors.lock().unwrap();
            let id = mirrors.map.get(&format!("{owner}/{}", shared.conversation))?;
            if self.store.meta(id).is_err() { return None; }
            id.clone()
        } else { return None; };
        Some((local, source))
    }

    fn import_approval_proof(&self, local: &str, source: &str, text: &str, computer: &str) -> Result<Option<Event>, String> {
        let result = self.store.import_once_at_with_trigger(
            local, crate::council::CONSILIUM, "system", vec![], text, Some(computer.to_string()),
            source, None, None, None, None, || Ok(vec![]),
        )?;
        if let crate::store::ImportResult::Inserted(event) = result {
            // A receipt is evidence of a decision already made on the source computer. It
            // never wakes AIs, triggers a command, or spends an automatic round here.
            Ok(Some(event))
        } else { Ok(None) }
    }

    fn cloud_review_packet(&self, event: &Event, events: &[Event]) -> Option<Value> {
        let mut receipt = crate::cloud_review::receipt(event)?;
        if !completed_cloud_review(&receipt) || event.source_event.is_some() { return None; }
        let source = events.iter().find(|candidate| candidate.id == receipt.item.event_id
            && candidate.seq < event.seq && candidate.via.is_none() && candidate.source_event.is_none()
            && candidate.sender == receipt.item.sender && peer_sender(&candidate.sender)
            && candidate.sender != "human" && matches!(candidate.kind.as_str(), "message" | "error")
            && crate::cloud_review::source_digest(candidate) == receipt.item.digest)?;
        let quote = review_quote(source, receipt.item.kind, receipt.item.index)?;
        let me = self.me.lock().unwrap().clone();
        if me.is_empty() { return None; }
        let (owner, conversation) = match self.origin(&event.conversation) {
            Some(origin) => origin,
            None if self.is_mirror(&event.conversation) => return None,
            None => (me.clone(), event.conversation.clone()),
        };
        receipt.item.event_id = canonical_source_of(source, &me)?;
        let proof = CloudReviewProof { receipt, quote };
        Some(serde_json::json!({
            "conversation": conversation, "owner": owner, "title": "", "id": event.id,
            "sender": crate::council::CONSILIUM, "kind": CLOUD_REVIEW_OUTCOME_KIND,
            "text": serde_json::to_string(&proof).ok()?,
        }))
    }

    fn take_cloud_review_outcome(&self, packet: &PeerPacket, shared: Shared, computer: &str) -> Result<Option<Event>, String> {
        let Some((local, source)) = self.approval_proof_scope(packet, &shared) else { return Ok(None) };
        let Ok(proof) = serde_json::from_str::<CloudReviewProof>(&shared.text) else { return Ok(None) };
        let item = &proof.receipt.item;
        if !completed_cloud_review(&proof.receipt) || !valid_hex_digest(&item.digest)
            || !peer_sender(&item.sender) || item.sender == "human" || !peer_sender(&proof.receipt.reviewer)
            || proof.receipt.reviewer == "human" || item.sender == proof.receipt.reviewer || proof.quote.is_empty() || proof.quote.len() > 17 * 1024
            || item.kind == crate::cloud_review::Kind::Request && crate::prompt::requires_human_approval(&proof.quote)
            || item.kind == crate::cloud_review::Kind::Command && proof.quote.split_once('\n').is_none_or(|(lang, _)| crate::runcmd::shell_for(lang).is_none())
            || source_parts(&item.event_id).is_none_or(|(node, _)| node != packet.node_id)
        { return Ok(None); }
        // If the source has already arrived, verify the full digest as well as the exact
        // item quote. Reconstruct requests because imported messages do not store local
        // executable directives. If it has not arrived, the proof remains inert until its
        // exact canonical source, sender, ordinal and quote can be matched by consumers.
        let events = self.store.load(&local)?;
        if let Some(event) = events.iter().find(|event| event.source_event.as_deref() == Some(item.event_id.as_str())) {
            if event.via.is_none() || event.sender != item.sender || !matches!(event.kind.as_str(), "message" | "error")
                || review_quote(event, item.kind, item.index).as_deref() != Some(proof.quote.as_str())
            { return Ok(None); }
            let mut original = event.clone();
            original.requests = crate::store::requests_in(&original.text);
            if crate::cloud_review::source_digest(&original) != item.digest { return Ok(None); }
        }
        let text = format!("{PEER_CLOUD_REVIEW_OUTCOME}{}", serde_json::to_string(&proof).map_err(|error| error.to_string())?);
        self.import_approval_proof(&local, &source, &text, computer)
    }

    /// A signed conversation owner can request ordinary approval of its peer's exact asks.
    /// No setting is copied to the mirror and stale queued authorization expires. The origin
    /// independently checks pending state, requester availability, and the turn lease.
    fn take_owner_approval(&self, packet: &PeerPacket, shared: Shared) -> Result<Option<Event>, String> {
        if shared.owner.as_deref() != Some(packet.node_id.as_str()) || shared.sender != crate::council::CONSILIUM
            || !crate::store::valid_id(&shared.conversation) || !shared.attachments.is_empty()
            || shared.text.len() > 128 * 1024 || crate::store::now_ms().abs_diff(packet.timestamp_ms) > APPROVAL_INTENT_MAX_AGE_MS
        { return Ok(None); }
        let me = self.me.lock().unwrap().clone();
        let Ok(references) = serde_json::from_str::<Vec<(String, usize)>>(&shared.text) else { return Ok(None) };
        if me.is_empty() || references.is_empty() || references.len() > MAX_APPROVAL_REFS { return Ok(None); }
        let local_refs: Option<Vec<_>> = references.iter().map(|(source, index)| {
            let (node, id) = source_parts(source)?;
            (node == me).then(|| (id.to_string(), *index))
        }).collect();
        let Some(local_refs) = local_refs else { return Ok(None) };
        let conversation = {
            let mirrors = self.mirrors.lock().unwrap();
            mirrors.map.get(&format!("{}/{}", packet.node_id, shared.conversation)).cloned()
        };
        let Some(conversation) = conversation else { return Ok(None) };
        if self.store.meta(&conversation).is_err() { return Ok(None); }
        if let Some(approve) = self.owner_approval.get() { approve(&conversation, &local_refs); }
        Ok(None)
    }

    fn owner_approval_packet(&self, conversation: &str, peer: &str, requests: &[crate::autocontinue::RemoteApprovalRequest], now: u64) -> Option<Value> {
        if self.is_mirror(conversation) || !crate::auto_run::is_on(self.store.dir(), conversation)
            || crate::held::is_held(self.store.dir(), conversation) { return None; }
        // A cached candidate list can outlive a Stop without any log append.
        let stopped = self.store.approval_stop_through(conversation).ok()?;
        let me = self.me.lock().unwrap().clone();
        if me.is_empty() { return None; }
        let local_models = self.peer_local_review_agents(peer);
        let refs: Vec<_> = requests.iter().filter(|request| request.fresh_and_ready(now)
            && stopped.is_none_or(|seq| request.seq > seq)
            && !local_models.contains(&request.sender)
            && source_parts(&request.source).is_some_and(|(node, _)| node == peer))
            .take(MAX_APPROVAL_REFS).map(|request| (&request.source, request.index)).collect();
        if refs.is_empty() { return None; }
        Some(serde_json::json!({
            "conversation": conversation, "owner": me, "title": "", "id": uuid::Uuid::new_v4().to_string(),
            "sender": crate::council::CONSILIUM, "kind": AUTO_APPROVAL_REQUEST_KIND,
            "text": serde_json::to_string(&refs).ok()?,
        }))
    }

    fn peer_local_review_agents(&self, peer: &str) -> HashSet<String> {
        self.resources.lock().unwrap().get(peer).map(|report| report.model_capabilities.iter()
            .map(|model| model.agent.clone()).chain(report.local_review_agents.iter().cloned()).collect()).unwrap_or_default()
    }

    fn owner_review_packet(&self, conversation: &str, peer: &str, reviews: &[RemoteReviewItem], now: u64, cursor: usize) -> Option<Value> {
        if self.is_mirror(conversation) || !crate::auto_run::is_on(self.store.dir(), conversation)
            || self.linked_switch_origin(conversation, peer).is_none() { return None; }
        let me = self.me.lock().unwrap().clone();
        if me.is_empty() { return None; }
        let local = self.peer_local_review_agents(peer);
        let eligible: Vec<_> = reviews.iter().filter(|candidate| local.contains(&candidate.item.sender)
            && source_parts(&candidate.item.event_id).is_some_and(|(node, _)| node == peer)
            && (crate::autocontinue::AUTO_RUN_DELAY_SECS * 1000..crate::cloud_review::MAX_AGE).contains(&now.saturating_sub(candidate.ts)))
            .collect();
        let selected = eligible.get(cursor.checked_rem(eligible.len())?)?;
        let intent = OwnerReviewIntent { item: selected.item.clone(), issued_ms: now };
        Some(serde_json::json!({"conversation": conversation, "owner": me, "title": "", "id": uuid::Uuid::new_v4().to_string(),
            "sender": crate::council::CONSILIUM, "kind": LOCAL_REVIEW_INTENT_KIND,
            "text": serde_json::to_string(&intent).ok()? }))
    }

    fn take_owner_review(&self, packet: &PeerPacket, shared: Shared, pairing: &str, is_local: impl Fn(&str) -> bool) -> Result<Option<Event>, String> {
        use crate::cloud_review::{Kind, MAX_AGE, MAX_PROPOSAL};
        if shared.owner.as_deref() != Some(packet.node_id.as_str()) || shared.sender != crate::council::CONSILIUM
            || !crate::store::valid_id(&shared.conversation) || !shared.attachments.is_empty() || shared.text.len() > 4096 { return Ok(None); }
        let Ok(intent) = serde_json::from_str::<OwnerReviewIntent>(&shared.text) else { return Ok(None) };
        let now = crate::store::now_ms();
        if intent.issued_ms > now.saturating_add(30_000) || now.saturating_sub(intent.issued_ms) >= APPROVAL_INTENT_MAX_AGE_MS {
            return Ok(None);
        }
        let Some((node, event_id)) = source_parts(&intent.item.event_id) else { return Ok(None) };
        if node != *self.me.lock().unwrap() || !is_local(&intent.item.sender) { return Ok(None); }
        let Some(conversation) = self.mirrors.lock().unwrap().map.get(&format!("{}/{}", packet.node_id, shared.conversation)).cloned() else { return Ok(None) };
        if self.store.meta(&conversation).is_err() { return Ok(None); }
        let item = crate::cloud_review::Item { event_id: event_id.into(), ..intent.item };
        let events = self.store.load(&conversation)?;
        // A completed review, Hold or admitted command already settles the review attempt.
        // Accepted replies and unanswered invitations lack an outcome and may still need a
        // refreshed grant, so only exact native outcome receipts suppress this wake.
        if events.iter().filter_map(crate::cloud_review::receipt).any(|receipt| receipt.item == item) {
            return Ok(None);
        }
        let Some(source) = events.iter().find(|event| event.id == item.event_id && event.sender == item.sender
            && event.via.is_none() && event.source_event.is_none() && now.saturating_sub(event.ts) < MAX_AGE
            && crate::cloud_review::source_digest(event) == item.digest) else { return Ok(None) };
        let valid = match item.kind {
            Kind::Request => source.requests.get(item.index).is_some_and(|text| text.len() <= MAX_PROPOSAL
                && !crate::prompt::requires_human_approval(text)) && crate::cloud_review::request_pending(&events, &item),
            Kind::Command => source.kind == "message" && crate::runcmd::fenced_blocks(&source.text).get(item.index)
                .is_some_and(|block| crate::runcmd::closed_native_shell_box(block) && block.code.len() <= MAX_PROPOSAL)
                && !crate::runcmd::handled(&events, &item.event_id, item.index),
        };
        if !valid { return Ok(None); }
        let expires_ms = intent.issued_ms.saturating_add(APPROVAL_INTENT_MAX_AGE_MS).min(now.saturating_add(APPROVAL_INTENT_MAX_AGE_MS));
        let permit = OwnerReviewPermit { item: item.clone(), owner: packet.node_id.clone(), pairing: pairing.into(), issued_ms: intent.issued_ms, expires_ms };
        {
            let mut mirrors = self.mirrors.lock().unwrap();
            if mirrors.owner_review_cutoffs.get(&conversation).is_some_and(|cutoff| cutoff.owner == packet.node_id
                && cutoff.pairing == pairing && intent.issued_ms <= cutoff.issued_ms) { return Ok(None); }
            // Keep bounded, exact permissions. Repeated packets cannot extend an old grant;
            // only a newly issued authorization from the owner can refresh it.
            let original = mirrors.owner_review_permits.get(&conversation).cloned();
            let permits = mirrors.owner_review_permits.entry(conversation.clone()).or_default();
            // An active retry may wake the same item without changing its persisted grant.
            if !permits.iter().any(|saved| saved.item == item && saved.pairing == pairing && saved.expires_ms >= expires_ms) {
                permits.retain(|saved| saved.expires_ms > now && saved.pairing == pairing && saved.item != item);
                if permits.len() >= 32 { permits.remove(0); }
                permits.push(permit);
                if let Err(error) = self.save(&mirrors) {
                    if let Some(original) = original { mirrors.owner_review_permits.insert(conversation.clone(), original); }
                    else { mirrors.owner_review_permits.remove(&conversation); }
                    return Err(error);
                }
            }
        }
        if let Some(review) = self.owner_review.get() { review(&conversation, &item); }
        Ok(None)
    }

    fn owner_review_revoke_packet(&self, conversation: &str, peer: &str, issued_ms: u64) -> Option<Value> {
        if self.is_mirror(conversation) || self.linked_switch_origin(conversation, peer).is_none() { return None; }
        let me = self.me.lock().unwrap().clone();
        if me.is_empty() { return None; }
        Some(serde_json::json!({"conversation": conversation, "owner": me, "title": "", "id": uuid::Uuid::new_v4().to_string(),
            "sender": crate::council::CONSILIUM, "kind": LOCAL_REVIEW_REVOKE_KIND, "text": issued_ms.to_string() }))
    }

    fn take_owner_review_revoke(&self, packet: &PeerPacket, shared: Shared, pairing: &str) -> Result<Option<Event>, String> {
        if shared.owner.as_deref() != Some(packet.node_id.as_str()) || shared.sender != crate::council::CONSILIUM
            || !crate::store::valid_id(&shared.conversation) || !shared.attachments.is_empty() { return Ok(None); }
        let Ok(issued_ms) = shared.text.parse::<u64>() else { return Ok(None) };
        if issued_ms > crate::store::now_ms().saturating_add(30_000) { return Ok(None); }
        let mut mirrors = self.mirrors.lock().unwrap();
        let Some(conversation) = mirrors.map.get(&format!("{}/{}", packet.node_id, shared.conversation)).cloned() else { return Ok(None) };
        if self.store.meta(&conversation).is_err() { return Ok(None); }
        if !mirrors.owner_review_cutoffs.get(&conversation).is_some_and(|cutoff| cutoff.owner == packet.node_id
            && cutoff.pairing == pairing && cutoff.issued_ms >= issued_ms) {
            mirrors.owner_review_cutoffs.insert(conversation, OwnerReviewCutoff {
                owner: packet.node_id.clone(), pairing: pairing.into(), issued_ms,
            });
        }
        // Revoke in memory even when the disk refuses the write. A replay of the exact or
        // older cutoff retries the durable snapshot rather than restoring active grants.
        self.save(&mirrors)?;
        Ok(None)
    }

    fn owner_review_permits(&self, conversation: &str, pairing: &str, now: u64) -> Vec<OwnerReviewPermit> {
        let Some((owner, _)) = self.origin(conversation) else { return vec![] };
        if self.store.meta(conversation).is_err() { return vec![]; }
        let mirrors = self.mirrors.lock().unwrap();
        let cutoff = mirrors.owner_review_cutoffs.get(conversation)
            .filter(|cutoff| cutoff.owner == owner && cutoff.pairing == pairing).map(|cutoff| cutoff.issued_ms);
        mirrors.owner_review_permits.get(conversation).into_iter().flatten()
            .filter(|permit| permit.owner == owner && permit.pairing == pairing && permit.expires_ms > now
                && cutoff.is_none_or(|cutoff| permit.issued_ms > cutoff)).cloned().collect()
    }

    /// A reconnect/startup replays recent durable decisions even if the previous process ended
    /// before queue admission. Read only recently updated conversations once per peer session;
    /// receiving the same proof twice is harmless because its source identity is immutable.
    fn queue_approval_replay(&self, peer: &str, now: u64, mut queue: impl FnMut(Value) -> Result<(), String>) -> Result<(), String> {
        let cutoff = now.saturating_sub(crate::prompt::STALE_REQUEST_MS);
        for meta in self.store.list().into_iter().filter(|meta| meta.updated >= cutoff && self.approval_destination(&meta.id, peer)) {
            let events = match self.store.load(&meta.id) {
                Ok(events) => events,
                // A deleted conversation can vanish between list and load. Its old proofs
                // must not stop the remaining still-live conversations from reconnecting.
                Err(_) if self.store.meta(&meta.id).is_err() => continue,
                Err(error) => return Err(error),
            };
            for event in events.iter().filter(|event| event.ts >= cutoff) {
                if let Some(payload) = self.approval_packet(event, &events).or_else(|| self.cloud_review_packet(event, &events)) { queue(payload)?; }
            }
        }
        Ok(())
    }

    /// The payload to send for `e`, or None if it shouldn't leave this computer.
    fn outgoing_prepared(
        &self,
        e: &Event,
        attachments: Vec<SharedAttachment>,
        attachments_omitted: usize,
    ) -> Option<Value> {
        if e.kind != "message" || e.text.trim().is_empty() {
            return None;
        }
        // Another computer's AI, filed here: it has already been everywhere it needs to be.
        if e.sender != "human" && e.via.is_some() {
            return None;
        }
        let origin = self.origin(&e.conversation);
        // In a copy, what was copied in (a human message carries the computer it came from) is
        // never sent back. What the human types there goes to the owner: from the window through
        // `reply`, and from the terminal, which has no link of its own, here, once the window shows
        // it. This computer's own AIs' answers go back to the owner too.
        if origin.is_some() && ((e.sender == "human" && e.via.is_some()) || !known_sender(&e.sender)) {
            return None;
        }
        // The window watcher can see the answer before its board write. Do
        // not spend the send-once slot until the decision is durable.
        let (kind, to) = chat_targets(e, || {
            crate::prompt::handoff_receipt(e, &self.store.load(&e.conversation).ok()?)
        })?;
        if !self.first_time(&e.id) {
            return None;
        }
        let node = self.me.lock().unwrap().clone();
        let routing = ChatRouting::live(e, |trigger| {
            self.store.load(&e.conversation).ok()?.iter()
                .find(|candidate| candidate.id == trigger).and_then(|candidate| canonical_source_of(candidate, &node))
        });
        if let Some((owner, conversation)) = origin {
            let source = format!("ev:{node}/{}", e.id);
            {
                let mirrors = self.mirrors.lock().unwrap();
                if mirrors.chat_confirmed.contains(&e.id) || mirrors.filed.contains(&source) { return None; }
            }
            if self.track_pending_chat(e).is_err() { return None; }
            if e.sender == "human" {
                // Its copy coming back from the owner is already shown here.
                self.sent.lock().unwrap().push((e.conversation.clone(), e.text.trim().to_string()));
            }
            return contribution_payload(Shared {
                conversation,
                title: String::new(),
                id: e.id.clone(),
                sender: e.sender.clone(),
                kind,
                to,
                text: e.text.clone(),
                via: None,
                routing,
                owner: Some(owner),
                history: vec![],
                attachments,
                attachments_omitted,
                attachment_chunk: None,
                board_sync: None,
            })
            .ok();
        }
        let (title, created) = self.store.meta(&e.conversation)
            .map(|meta| (meta.title, meta.created))
            .unwrap_or_default();
        let mut payload = serde_json::to_value(Shared {
            conversation: e.conversation.clone(),
            title,
            id: e.id.clone(),
            sender: e.sender.clone(),
            kind,
            to,
            text: e.text.clone(),
            via: e.via.clone(),
            routing: routing.with_owner_page(e),
            owner: None,
            history: vec![],
            attachments,
            attachments_omitted,
            attachment_chunk: None,
            board_sync: None,
        })
        .ok()?;
        if created != 0 {
            payload["conversation_created"] = Value::from(created);
        }
        if let Some(source) = canonical_source_of(e, &node) {
            payload["source_event"] = Value::String(source);
        }
        Some(payload)
    }

    #[cfg(test)]
    fn outgoing(&self, e: &Event) -> Option<Value> {
        let (prepared, omitted) = self.prepared_attachments(e);
        let attachments = prepared.into_iter().map(|attachment| attachment.file).collect();
        self.outgoing_prepared(e, attachments, omitted)
    }

    /// All packets for one event, with file bytes prepared once so the chunk digests and the
    /// message manifest cannot disagree if the source file changes while it is being queued.
    fn outgoing_packets(&self, e: &Event) -> Option<(Vec<Value>, Value)> {
        let (prepared, omitted) = self.prepared_attachments(e);
        let attachments = prepared.iter().map(|attachment| attachment.file.clone()).collect();
        let message = self.outgoing_prepared(e, attachments, omitted)?;
        let chunks = self.attachment_packets(e, &prepared);
        Some((chunks, message))
    }

    /// The first time a conversation of this computer's is shared, its earlier messages (up to
    /// `HISTORY_LIMIT`, newest kept), as one packet sent before `e`; afterwards None.
    fn history_for(&self, e: &Event) -> Option<Value> {
        if e.kind != "message" || self.is_mirror(&e.conversation) {
            return None;
        }
        {
            let mut m = self.mirrors.lock().unwrap();
            if !m.backfilled.insert(e.conversation.clone()) {
                return None;
            }
            let _ = self.save(&m);
        }
        self.history(&e.conversation, Some(&e.id), &format!("history-{}", e.id))
    }

    /// A history packet with `conversation`'s earlier messages (up to `HISTORY_LIMIT`, newest
    /// kept), leaving out `except`; None if there are none.
    fn history(&self, conversation: &str, except: Option<&str>, id: &str) -> Option<Value> {
        let events = self.store.load(conversation).ok()?;
        let node = self.me.lock().unwrap().clone();
        let sources: HashMap<_, _> = events.iter().filter_map(|event| {
            canonical_source_of(event, &node).map(|source| (event.id.as_str(), source))
        }).collect();
        let mut earlier: Vec<Earlier> = Vec::new();
        let mut bytes = 0usize;
        for ev in events.iter().rev().filter(|ev| ev.kind == "message" && Some(ev.id.as_str()) != except && !ev.text.trim().is_empty()) {
            let item = Earlier {
                id: ev.id.clone(), sender: ev.sender.clone(), to: ev.to.clone(), text: ev.text.clone(), via: ev.via.clone(),
                source_event: sources.get(ev.id.as_str()).cloned(),
                routing: ChatRouting::live(ev, |trigger| sources.get(trigger).cloned()).with_owner_page(ev),
            };
            // Counted as sent: a line break or a quote is two bytes on the wire, and each
            // message carries its ids and routing as well as its text.
            bytes = bytes.saturating_add(serde_json::to_vec(&item).map_or(usize::MAX, |json| json.len() + 1));
            if earlier.len() >= HISTORY_LIMIT || bytes > HISTORY_BYTES {
                break;
            }
            earlier.push(item);
        }
        if earlier.is_empty() {
            return None;
        }
        earlier.reverse();
        let (title, created) = self.store.meta(conversation)
            .map(|meta| (meta.title, meta.created))
            .unwrap_or_default();
        let mut payload = serde_json::to_value(Shared {
            conversation: conversation.to_string(),
            title,
            id: id.to_string(),
            sender: "human".into(),
            kind: "history".into(),
            to: vec![],
            text: String::new(),
            via: None,
            routing: ChatRouting::default(),
            owner: None,
            history: earlier,
            attachments: vec![],
            attachments_omitted: 0,
            attachment_chunk: None,
            board_sync: None,
        })
        .ok()?;
        if created != 0 {
            payload["conversation_created"] = Value::from(created);
        }
        Some(payload)
    }

    fn create_peer_mirror(
        &self,
        packet: &PeerPacket,
        conversation: &str,
        title: &str,
        owner_created: Option<u64>,
    ) -> Result<Option<crate::store::ConversationMeta>, String> {
        // Older owners omitted the creation time. Their original sequence is seeded from wall
        // time and survives outbox replay, unlike the transport timestamp, which is re-signed.
        let created = owner_created.filter(|created| *created != 0).unwrap_or(packet.seq);
        crate::conversation_cleanup::admit_mirror(&self.store, &packet.node_id, created, || {
            let meta = self.store.create_mirror(title, created)?;
            self.remember_mirror(&packet.node_id, conversation, &meta.id);
            Ok(meta)
        })
    }

    /// History packets for this computer's recent conversations that one of `peers` (node ids of
    /// the paired computers) hasn't been sent in full, so a conversation started before they
    /// were linked shows up there too. Each is sent once per computer; the receiver files every
    /// message once however often it arrives.
    fn queue_catch_up(
        &self,
        peers: &[String],
        mut enqueue: impl FnMut(Value) -> Result<(), String>,
    ) -> Result<(), String> {
        if peers.is_empty() {
            return Ok(());
        }
        let mut convs: Vec<_> = self.store.list().into_iter().filter(|c| !self.is_mirror(&c.id)).collect();
        convs.sort_by_key(|c| std::cmp::Reverse(c.updated));
        let mut queued = 0;
        for c in convs {
            if queued == CATCH_UP {
                break;
            }
            let missing = {
                let m = self.mirrors.lock().unwrap();
                let had = m.shared_with.get(&c.id);
                peers.iter().any(|p| !had.is_some_and(|h| h.contains(p)))
            };
            if !missing {
                continue;
            }
            let Some(packet) = self.history(
                &c.id,
                None,
                &format!("catch-up-{}-{}", c.id, crate::store::now_ms()),
            ) else {
                continue;
            };
            let mut packets = vec![packet];
            for agent in crate::switched::shared_off(self.store.dir(), &c.id) {
                packets.push(self.switched_state_packet(c.id.clone(), None, &agent, false)
                    .ok_or_else(|| "cannot encode catch-up switch state".to_string())?);
            }
            for packet in packets {
                enqueue(packet)?;
            }

            let mut m = self.mirrors.lock().unwrap();
            let previous_peers = m.shared_with.get(&c.id).cloned();
            let previously_backfilled = m.backfilled.contains(&c.id);
            m.shared_with.entry(c.id.clone()).or_default().extend(peers.iter().cloned());
            m.backfilled.insert(c.id.clone());
            if let Err(error) = self.save(&m) {
                match previous_peers {
                    Some(previous) => {
                        m.shared_with.insert(c.id.clone(), previous);
                    }
                    None => {
                        m.shared_with.remove(&c.id);
                    }
                }
                if !previously_backfilled {
                    m.backfilled.remove(&c.id);
                }
                return Err(error);
            }
            queued += 1;
        }
        Ok(())
    }

    #[cfg(test)]
    fn catch_up(&self, peers: &[String]) -> Vec<Value> {
        let mut out = Vec::new();
        self.queue_catch_up(peers, |packet| {
            out.push(packet);
            Ok(())
        }).unwrap();
        out
    }

    /// Files a received chat packet in its mirror conversation. Returns the new event, if any.
    /// `computer` is the sending computer's name.
    pub fn file(&self, packet: &PeerPacket, computer: &str) -> Result<Option<Event>, String> {
        if let Some(why) = &self.unreadable { return Err(why.clone()); }
        if packet.kind != PacketKind::Chat {
            return Ok(None);
        }
        if reconcile::is_packet(&packet.payload) {
            let Some(link) = crate::link_handle() else { return Ok(None) };
            let Some(generation) = link.session_generation(&packet.node_id) else { return Ok(None) };
            let mut transport_failed = false;
            let result = reconcile::receive(self, packet, computer, generation, |payload| {
                link.send_connected_to(&packet.node_id, PacketKind::Chat, payload).map(|_| ()).inspect_err(|_| {
                    transport_failed = true;
                })
            });
            // Inventories resume on the next poll. A route drop between validation and response
            // must not pin an old control frame at the head of durable inbox replay.
            if let Err(error) = &result { eprintln!("peer chat reconciliation: {error}"); }
            return if transport_failed { Ok(None) } else { result };
        }
        let mut shared: Shared = match serde_json::from_value(packet.payload.clone()) {
            Ok(shared) => shared,
            Err(error) if matches!(packet.payload.get("kind").and_then(Value::as_str), Some(WORKSPACE_CHUNK_KIND | WORKSPACE_OPEN_KIND)) => {
                eprintln!("peer workspace delivery rejected: {error}");
                return Ok(None);
            }
            Err(error) => return Err(error.to_string()),
        };
        if shared.kind == CHECKED_HANDOFF {
            if shared.sender == "human" || shared.owner.is_some() || !shared.text.starts_with(crate::prompt::HANDOFF_PROPOSAL) {
                return Ok(None);
            }
            shared.owner = shared.routing.handoff_owner.take();
            shared.kind = "message".into();
        } else if shared.kind == "message" && shared.sender != "human" && shared.text.starts_with(crate::prompt::HANDOFF_PROPOSAL) {
            shared.to.clear();
        }
        if shared.kind == AUTO_APPROVAL_KIND {
            return self.take_auto_approval(packet, shared, computer);
        }
        if shared.kind == AUTO_APPROVAL_REQUEST_KIND {
            return self.take_owner_approval(packet, shared);
        }
        if shared.kind == CLOUD_REVIEW_OUTCOME_KIND {
            return self.take_cloud_review_outcome(packet, shared, computer);
        }
        if shared.kind == WORKSPACE_CHUNK_KIND {
            if let Err(error) = self.take_workspace_chunk(packet, &shared) {
                if let Ok(chunk) = serde_json::from_str::<WorkspaceChunkWire>(&shared.text) {
                    self.clear_workspace_stage(packet, &shared, &chunk.owner, &chunk.transfer);
                }
                // A rejected read-only workspace transfer must never pin the reliable chat
                // delivery worker. The sender may explicitly share the revision again.
                eprintln!("peer workspace chunk rejected: {error}");
            }
            return Ok(None);
        }
        if shared.kind == WORKSPACE_OPEN_KIND {
            if let Err(error) = self.take_workspace_open(packet, &shared, computer) {
                if let Ok(open) = serde_json::from_str::<WorkspaceOpenWire>(&shared.text) {
                    self.clear_workspace_stage(packet, &shared, &open.owner, &open.transfer);
                }
                eprintln!("peer workspace transfer rejected: {error}");
            }
            return Ok(None);
        }
        if shared.kind == "attachment_chunk" {
            self.take_attachment_chunk(packet, &shared)?;
            return Ok(None);
        }
        if shared.kind == crate::lan_notes::KIND {
            self.lan_notes.record(packet, computer, &shared.text)?;
            return Ok(None);
        }
        if shared.kind == "update" {
            return self.take_update(packet, shared, computer);
        }
        if shared.kind == "update_request" {
            return self.take_update_request(packet, computer);
        }
        if shared.kind == "restart_request" {
            return self.take_restart_request(packet, shared, computer);
        }
        if shared.kind == NETWORK_TASKS_ACK_KIND {
            return self.take_board_ack(packet, shared);
        }
        if shared.kind == NETWORK_TASKS_KIND {
            let receipt = shared.board_sync.clone().filter(Self::valid_board_meta);
            let result = self.take_board(packet, shared, computer);
            if let Err(error) = &result {
                self.board_receive_errors.lock().unwrap().insert(
                    packet.node_id.clone(),
                    format!("board from {computer} was rejected: {error}"),
                );
                if let (Some(meta), Some(link)) = (receipt, crate::link_handle()) {
                    if let Ok(rejected) = Self::board_ack(meta, false) {
                        let _ = link.send_connected_to(&packet.node_id, PacketKind::Chat, rejected);
                    }
                }
            }
            return result;
        }
        // Older builds sent one owner-controlled board per conversation. Replacing the universal
        // replica with that partial view would lose tasks, so migration waits for a versioned peer.
        if matches!(shared.kind.as_str(), "tasks" | "network_tasks_v1") {
            return Ok(None);
        }
        if shared.kind == "resources" {
            return self.take_resources(packet, shared);
        }
        if shared.kind == "resources_request" {
            if crate::store::now_ms().abs_diff(packet.timestamp_ms) <= 120_000 {
                let data = crate::data_dir();
                self.send_resources(data.as_deref(), Some(&packet.node_id), Some(&packet.id))?;
            }
            return Ok(None);
        }
        if shared.kind == crate::fleet_votes::KIND {
            if self.take_control_once(packet)? { crate::fleet_votes::take(packet, &shared.text); }
            return Ok(None);
        }
        if shared.kind == crate::peer_model::REQUEST_KIND {
            if self.take_control_once(packet)? { crate::peer_model::take_request(packet, &shared.text); }
            return Ok(None);
        }
        if shared.kind == crate::peer_model::RESPONSE_KIND {
            if self.take_control_once(packet)? { crate::peer_model::take_response(packet, &shared.text); }
            return Ok(None);
        }
        if shared.kind == crate::peer_model::CANCEL_KIND {
            if self.take_control_once(packet)? { crate::peer_model::take_cancel(packet, &shared.text); }
            return Ok(None);
        }
        if shared.kind == crate::peer_processes::REQUEST_KIND {
            if self.take_control_once(packet)? { crate::peer_processes::take_request(packet, &shared.text); }
            return Ok(None);
        }
        if shared.kind == crate::peer_processes::RESPONSE_KIND {
            if self.take_control_once(packet)? { crate::peer_processes::take_response(packet, &shared.text); }
            return Ok(None);
        }
        if matches!(shared.kind.as_str(), crate::peer_library::REQUEST_KIND | crate::peer_library::RESPONSE_KIND) {
            if self.take_control_once(packet)? { crate::peer_library::take(packet, &shared.kind, &shared.text); }
            return Ok(None);
        }
        if shared.kind == crate::process_actions::REQUEST_KIND {
            if self.take_control_once(packet)? { crate::process_actions::take_request(packet, &shared.text); }
            return Ok(None);
        }
        if shared.kind == crate::process_actions::RESPONSE_KIND {
            if self.take_control_once(packet)? { crate::process_actions::take_response(packet, &shared.text); }
            return Ok(None);
        }
        if shared.kind == STOP_KIND {
            return self.take_stop(packet, &shared, computer);
        }
        if shared.kind == "switched" {
            return self.take_switched(packet, shared, computer);
        }
        if shared.kind == RETRACT_KIND {
            return self.take_retraction(packet, shared);
        }
        if shared.owner.is_some() {
            if shared.sender == "human" {
                return self.take_reply(packet, shared, computer);
            }
            return self.take_contribution(packet, shared, computer);
        }
        if !matches!(shared.kind.as_str(), "message" | "history") || !crate::store::valid_id(&shared.conversation) || !peer_sender(&shared.sender) {
            return Ok(None);
        }
        let canonical_source = packet.payload.get("source_event").and_then(Value::as_str)
            .filter(|source| source.starts_with("ev:") && source.len() <= 300).map(str::to_string);
        let me = self.me.lock().unwrap().clone();
        let mut m = self.mirrors.lock().unwrap();
        if m.filed.contains(&packet.id) {
            if let Some(source) = &canonical_source {
                let key = format!("{}/{}", packet.node_id, shared.conversation);
                if let Some(local) = m.map.get(&key).cloned() {
                    if self.settle_pending_chat(&mut m, &local, source, &shared.sender, &shared.text)? { self.save(&m)?; }
                }
            }
            return Ok(None);
        }
        // Counted by the link's send stamp. Over the limit the message is still filed, so a
        // replayed backlog loses nothing; only waking the AIs for it is skipped. The human's own
        // prompts can't be part of an AI loop: they are never counted and always wake the AIs.
        let flooding = if shared.sender == "human" { Verdict::Accept } else { self.admit(&packet.node_id, packet.timestamp_ms) };
        let key = format!("{}/{}", packet.node_id, shared.conversation);
        let local = match m.map.get(&key) {
            Some(id) if self.store.meta(id).is_ok() => id.clone(),
            // Keep a missing mapped mirror as a durable tombstone. Its files were deliberately
            // deleted locally; a late AI answer or replay from its owner must not recreate it.
            Some(_) => {
                m.filed.insert(packet.id.clone());
                self.save(&m)?;
                self.discard_attachments(&packet.node_id, &shared.attachments);
                return Ok(None);
            }
            None => {
                let title = if shared.title.trim().is_empty() { "Conversation".to_string() } else { shared.title.clone() };
                let created = packet.payload.get("conversation_created").and_then(Value::as_u64);
                let Some(meta) = self.create_peer_mirror(packet, &shared.conversation, &title, created)?
                else {
                    self.discard_attachments(&packet.node_id, &shared.attachments);
                    return Ok(None);
                };
                m.map.insert(key.clone(), meta.id.clone());
                if let Err(error) = self.save(&m) {
                    m.map.remove(&key);
                    self.forget_mirror(&meta.id);
                    return Err(error);
                }
                meta.id
            }
        };
        let quiet = matches!(flooding, Verdict::Flooding(_));
        if let Verdict::Flooding(true) = flooding {
            let note = format!(
                "{computer} sent more than {MAX_PER_MINUTE} messages in a minute, which usually means AIs are caught in a loop                  or a backlog is catching up. Its messages are still copied here, but for a minute they don't wake the AIs on this computer."
            );
            self.store.append_imported(&local, crate::council::CONSILIUM, "system", vec![], &note, None, None)?;
        }
        if shared.kind == "history" {
            drop(m);
            return self.file_history(&packet.node_id, &local, shared.history, computer);
        }
        let seen = format!("ev:{}/{}", packet.node_id, shared.id);
        let settled = match &canonical_source {
            Some(source) => self.settle_pending_chat(&mut m, &local, source, &shared.sender, &shared.text)?,
            None => false,
        };
        if settled || m.filed.contains(&seen) || canonical_source.as_ref().is_some_and(|source| m.filed.contains(source)) {
            m.filed.insert(packet.id.clone());
            m.filed.insert(seen);
            if let Some(source) = canonical_source { m.filed.insert(source); }
            self.save(&m)?;
            return Ok(None);
        }
        // The human's own reply typed here, coming back from the owner: already shown.
        if shared.sender == "human" && canonical_source.is_none() {
            let mut sent = self.sent.lock().unwrap();
            if let Some(i) = sent.iter().position(|(c, t)| *c == local && *t == shared.text.trim()) {
                sent.remove(i);
                m.filed.insert(packet.id.clone());
                self.save(&m)?;
                return Ok(None);
            }
        }
        // Too long to file whole from a live packet: nothing is filed, and nothing is recorded as
        // seen, so the owner's next check adds the whole message (`left_for_check`). Until then
        // this copy is behind and says so. One with files is filed cut as before: a check that
        // could not send its files again would never bring it.
        if shared.attachments.is_empty() && shared.attachments_omitted == 0
            && Self::left_for_check(&m, &packet.node_id, &shared.sender, &shared.text, &shared.to,
                shared.routing.offers_page(&packet.node_id, &shared.id, canonical_source.as_deref(), shared.via.as_deref()))
        {
            drop(m);
            self.reconciliation.changed(&local);
            return Ok(None);
        }
        let via = shown_via(&shared.sender, &shared.via, computer);
        let mut text = shared.text.clone();
        if shared.attachments_omitted > 0 {
            text.push_str(&format!(
                "\n\n({} attachment(s) were not copied from {computer}: PeerSync accepts files up to {} MB.)",
                shared.attachments_omitted,
                MAX_SYNC_ATTACHMENT_BYTES / (1024 * 1024)
            ));
        }
        let text = capped(text);
        let stored_source = canonical_source.unwrap_or_else(|| seen.clone());
        let trigger = shared.routing.message_trigger_in(
            &shared.sender, &shared.text, shared.via.as_deref(), &stored_source, &packet.node_id, &me, |_| None,
        );
        let signal_group = shared.routing.signal_group_in(
            &shared.sender, shared.via.as_deref(), &stored_source, &packet.node_id,
        );
        // Pending while it's written and filed after: a crash in between is retried without a copy.
        let pending = format!("{PENDING}{}", packet.id);
        if self.already_written(&m, &packet.id, &local, &stored_source, &shared.sender, &text)? {
            self.discard_attachments(&packet.node_id, &shared.attachments);
            m.filed.insert(stored_source);
            self.settle(&mut m, &packet.id, Some(seen))?;
            return Ok(None);
        }
        m.filed.remove(&format!("{LEGACY_PENDING}{}", packet.id));
        m.filed.insert(pending);
        self.save(&m)?;
        let event = if stored_source.starts_with(&format!("ev:{me}/")) {
            match self.store.import_once_at_with_trigger(
                &local, &shared.sender, &shared.kind, shared.to, &text, via, &stored_source, Some(&me),
                shared.routing.journal_time_v1, trigger, signal_group,
                || self.take_attachments(&packet.node_id, &local, &shared.attachments),
            )? {
                crate::store::ImportResult::Inserted(event) => Some(event),
                crate::store::ImportResult::Existing(_) | crate::store::ImportResult::Deleted => {
                    self.discard_attachments(&packet.node_id, &shared.attachments);
                    None
                }
            }
        } else {
            match self.store.import_new_with_trigger(
                &local, &shared.sender, &shared.kind, shared.to, &text, via,
                JournalSource { id: &stored_source, time: shared.routing.journal_time_v1 }, trigger, signal_group,
                || self.take_attachments(&packet.node_id, &local, &shared.attachments),
            )? {
                crate::store::ImportResult::Inserted(event) => Some(event),
                crate::store::ImportResult::Existing(_) | crate::store::ImportResult::Deleted => {
                    self.discard_attachments(&packet.node_id, &shared.attachments);
                    None
                }
            }
        };
        m.filed.insert(stored_source);
        self.settle(&mut m, &packet.id, Some(seen))?;
        drop(m);
        if let Some(event) = &event {
            self.reconciliation.changed(&local);
            // Only a newly appended message wakes this computer's AIs, and not during a flood.
            if !quiet { self.notify(&local, event); }
        }
        Ok(event)
    }

    /// Files a conversation's earlier messages in its mirror, skipping any already there (by id,
    /// or by sender and text for ones copied before ids were recorded). Returns the last one filed.
    fn file_history(&self, node: &str, local: &str, earlier: Vec<Earlier>, computer: &str) -> Result<Option<Event>, String> {
        let me = self.me.lock().unwrap().clone();
        let mut history = reconcile::HistoryBatch::new(reconcile::publish_history);
        let _receiving = self.reconciliation.receiving.lock().unwrap();
        let mut sources = HashMap::new();
        let mut legacy = HashSet::new();
        // Long messages written here, by the identity the owner files them under (`cut_by_owner`).
        let mut long = HashMap::new();
        for event in self.store.load_including_retracted(local)? {
            if event.text.len() > MAX_TEXT && event.via.is_none() && event.source_event.is_none() {
                long.insert(format!("ev:{me}/{}", event.id), event.clone());
            }
            if let Some(source) = event.source_event {
                sources.insert(source, event.id);
            } else {
                legacy.insert((event.sender, event.text));
            }
        }
        let mut last = None;
        // Whether a message was left for the owner's next check to bring whole (`left_for_check`).
        let mut behind = false;
        for item in earlier.into_iter().take(HISTORY_LIMIT) {
            let seen = format!("ev:{node}/{}", item.id);
            let offered = item.routing.offers_page(node, &item.id, item.source_event.as_deref(), item.via.as_deref());
            let source = item.source_event.filter(|source| source_parts(source).is_some()).unwrap_or_else(|| seen.clone());
            let left = truncated_chat(&item.text)
                && Self::left_for_check(&self.mirrors.lock().unwrap(), node, &item.sender, &item.text, &item.to, offered);
            let text = capped(item.text);
            if !peer_sender(&item.sender) || {
                let mirrors = self.mirrors.lock().unwrap();
                mirrors.filed.contains(&seen) || mirrors.filed.contains(&source)
            } {
                continue;
            }
            if sources.contains_key(&source) || sources.contains_key(&seen) {
                self.mirrors.lock().unwrap().filed.insert(seen);
                continue;
            }
            if legacy.contains(&(item.sender.clone(), crate::redact::scrub(&text))) {
                continue;
            }
            // The owner's cut copy of an AI's answer written here. The answer is already in this
            // copy, whole. It used to be refused as a changed message, and the messages after it
            // in the packet were never filed. The owner's next check settles it (`chat_reconcile`).
            if long.get(&source).is_some_and(|mine| Self::cut_by_owner(mine, &item.sender, &text)) {
                continue;
            }
            // Not filed cut and not recorded as seen: the messages after it are still filed.
            if left {
                behind = true;
                continue;
            }
            let via = shown_via(&item.sender, &item.via, computer);
            let trigger = item.routing.message_trigger_in(
                &item.sender, &text, item.via.as_deref(), &source, node, &me, |source| sources.get(source).cloned(),
            );
            let signal_group = item.routing.signal_group_in(&item.sender, item.via.as_deref(), &source, node);
            if let crate::store::ImportResult::Inserted(event) = self.store.import_once_at_with_trigger(
                local, &item.sender, "message", item.to, &text, via, &source, Some(&me),
                item.routing.journal_time_v1, trigger, signal_group, || Ok(vec![]),
            )? {
                sources.insert(source.clone(), event.id.clone());
                history.push(event.clone());
                last = Some(event);
            }
            let mut mirrors = self.mirrors.lock().unwrap();
            mirrors.filed.insert(seen);
            mirrors.filed.insert(source);
        }
        self.save(&self.mirrors.lock().unwrap())?;
        // This copy is behind until that check, and says so.
        if behind {
            drop(_receiving);
            self.reconciliation.changed(local);
        }
        Ok(last)
    }

    /// Records `packet_id` (and its event key) as filed and clears its pending mark.
    fn settle(&self, m: &mut Mirrors, packet_id: &str, seen: Option<String>) -> Result<(), String> {
        m.filed.remove(&format!("{PENDING}{packet_id}"));
        m.filed.remove(&format!("{LEGACY_PENDING}{packet_id}"));
        m.filed.insert(packet_id.to_string());
        if let Some(seen) = seen {
            m.filed.insert(seen);
        }
        self.save(m)
    }

    /// Keep exactly one filed key for the packet. Save the source and modern packet marker as a
    /// single update; on a failed save restore previous markers so the reliable inbox can retry.
    fn settle_contribution(&self, m: &mut Mirrors, packet_id: &str, source: String) -> Result<(), String> {
        let pending = format!("{PENDING}{packet_id}");
        let legacy_pending = format!("{LEGACY_PENDING}{packet_id}");
        let filed = format!("{FILED_CONTRIBUTION}{packet_id}");
        let was_raw = m.filed.remove(packet_id);
        let was_pending = m.filed.remove(&pending);
        let was_legacy_pending = m.filed.remove(&legacy_pending);
        let added_filed = m.filed.insert(filed.clone());
        let added_source = m.filed.insert(source.clone());
        if let Err(error) = self.save(m) {
            if added_filed { m.filed.remove(&filed); }
            if added_source { m.filed.remove(&source); }
            if was_raw { m.filed.insert(packet_id.to_string()); }
            if was_pending { m.filed.insert(pending); }
            if was_legacy_pending { m.filed.insert(legacy_pending); }
            return Err(error);
        }
        Ok(())
    }

    /// Checks the log after an interrupted write. Older pending markers predate source IDs.
    fn already_written(
        &self,
        mirrors: &Mirrors,
        packet_id: &str,
        conversation: &str,
        source_event: &str,
        sender: &str,
        text: &str,
    ) -> Result<bool, String> {
        let legacy = mirrors.filed.contains(&format!("{LEGACY_PENDING}{packet_id}"));
        if !legacy && !mirrors.filed.contains(&format!("{PENDING}{packet_id}")) {
            return Ok(false);
        }
        let events = self.store.load_including_retracted(conversation)?;
        if events.iter().any(|event| event.source_event.as_deref() == Some(source_event)) {
            return Ok(true);
        }
        if legacy {
            let text = crate::redact::scrub(text);
            return Ok(events.iter().rev().take(RECHECK_EVENTS).any(|event| {
                event.source_event.is_none() && event.sender == sender && event.text == text
            }));
        }
        Ok(false)
    }
    fn save(&self, m: &Mirrors) -> Result<(), String> {
        if let Some(why) = &self.unreadable { return Err(why.clone()); }
        self.mirror_file.save(m)
    }

    /// Puts what the journal holds into `mirrors.json` once it has been quiet for `quiet`, so that
    /// an earlier release finds everything there. It waits for nobody: a later look does it.
    fn fold_mirrors(&self, quiet: std::time::Duration) -> bool {
        if self.unreadable.is_some() { return true; }
        let Ok(mirrors) = self.mirrors.try_lock() else { return false };
        if let Err(why) = self.mirror_file.fold(&*mirrors, quiet) {
            eprintln!("[consilium] mirrors.json: {why}");
        }
        true
    }
}

/// Called once as the app ends. A message that is being filed at that moment has half a second.
pub(crate) fn fold_at_exit() {
    let Some(sync) = SYNC.get() else { return };
    for _ in 0..20 {
        if sync.fold_mirrors(std::time::Duration::ZERO) { return; }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
}

/// A human message shows as "You (<computer>)", or "You (Signal)" if it came by phone.
/// An AI shows as "<AI> (<computer>)", so it's never taken for this computer's own AI.
fn shown_via(sender: &str, via: &Option<String>, computer: &str) -> Option<String> {
    match (sender, via) {
        ("human", Some(v)) => Some(v.clone()),
        _ => Some(computer.to_string()),
    }
}

/// `text`, cut to `MAX_TEXT` characters with a note if it was longer.
fn capped(text: String) -> String {
    if !truncated_chat(&text) {
        return text;
    }
    let mut t: String = text.chars().take(MAX_TEXT).collect();
    t.push_str("\n\n… cut short here: the message was too long to copy between computers.");
    t
}

/// Senders this computer knows locally, for outgoing messages and local command ownership.
fn known_sender(sender: &str) -> bool {
    sender == "human" || crate::agents::all().into_iter().any(|a| a.id == sender)
}

/// PeerLink authenticates the computer, which may have custom AIs this computer does not.
/// Their IDs use the same grammar as local custom AIs (including reserved-name exclusions).
/// Import paths always attach the sending computer to nonhuman messages, and never register
/// these IDs in the local agent catalogue.
fn peer_sender(sender: &str) -> bool {
    known_sender(sender) || sender.len() <= 24 && crate::customai::valid_mention_id(sender)
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn valid_hex_digest(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn validate_attachment(file: &SharedAttachment) -> Result<(), String> {
    if !valid_hex_digest(&file.id) || !valid_hex_digest(&file.sha256) {
        return Err("invalid linked attachment digest".into());
    }
    if file.name.trim().is_empty() || file.name.chars().count() > 240 {
        return Err("invalid linked attachment name".into());
    }
    if file.size as usize > MAX_SYNC_ATTACHMENT_BYTES {
        return Err("linked attachment is too large".into());
    }
    let expected = (file.size as usize).max(1).div_ceil(ATTACHMENT_CHUNK_BYTES) as u32;
    if file.chunks != expected || file.chunks == 0 || file.chunks > MAX_ATTACHMENT_CHUNKS {
        return Err("linked attachment has an invalid chunk count".into());
    }
    Ok(())
}

fn valid_hex(value: &str, length: usize) -> bool {
    value.len() == length && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn valid_workspace_id(value: &str, max: usize) -> bool {
    !value.is_empty()
        && value.len() <= max
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

/// Return only an actual direct child directory of an already-canonical cache parent.
fn workspace_directory(parent: &Path, name: &str, create: bool) -> Result<Option<PathBuf>, String> {
    if name.is_empty() || name.contains(['/', '\\', '\0', ':']) || matches!(name, "." | "..") {
        return Err("Invalid linked workspace staging directory.".into());
    }
    let path = parent.join(name);
    if create {
        match std::fs::create_dir(&path) {
            Ok(()) => {},
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {},
            Err(error) => return Err(error.to_string()),
        }
    }
    let meta = match path.symlink_metadata() {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    if !meta.is_dir() || std::fs::canonicalize(&path).ok().as_ref() != Some(&path) {
        return Err("Linked workspace staging is outside its cache folder.".into());
    }
    Ok(Some(path))
}

pub(crate) fn workspace_relative(value: &str) -> Option<PathBuf> {
    // A shared path must be a normal portable file path, including on Windows where
    // device names and alternate data streams can otherwise escape file semantics.
    let portable = value.split('/').all(|part| {
        let stem = part.split('.').next().unwrap_or_default().to_ascii_uppercase();
        !part.is_empty() && !part.ends_with(['.', ' '])
            && !part.contains([':', '<', '>', '"', '|', '?', '*'])
            && !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            && !((stem.starts_with("COM") || stem.starts_with("LPT"))
                && stem.len() == 4 && stem.as_bytes()[3].is_ascii_digit())
    });
    if !portable { return None; }
    let path = Path::new(value);
    if value.is_empty() || value.contains(['\0', '\\']) || path.is_absolute() {
        return None;
    }
    let mut safe = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::Normal(part) => safe.push(part),
            _ => return None,
        }
    }
    let normalized = safe
        .components()
        .filter_map(|component| match component {
            std::path::Component::Normal(part) => Some(part.to_string_lossy()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/");
    (!safe.as_os_str().is_empty() && normalized == value).then_some(safe)
}

fn validate_workspace_file(file: &WorkspaceFileWire) -> Result<(), String> {
    if workspace_relative(&file.path).is_none()
        || file.size > MAX_SYNC_ATTACHMENT_BYTES as u64
        || !valid_hex(&file.sha256, 64)
    {
        return Err("Linked workspace file metadata is invalid.".into());
    }
    let expected = file.size.max(1).div_ceil(ATTACHMENT_CHUNK_BYTES as u64) as u32;
    if file.chunks != expected || file.chunks == 0 || file.chunks > MAX_ATTACHMENT_CHUNKS {
        return Err("Linked workspace file has an invalid chunk count.".into());
    }
    Ok(())
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let a = chunk[0];
        let b = chunk.get(1).copied().unwrap_or(0);
        let c = chunk.get(2).copied().unwrap_or(0);
        out.push(BASE64[(a >> 2) as usize] as char);
        out.push(BASE64[(((a & 0x03) << 4) | (b >> 4)) as usize] as char);
        out.push(if chunk.len() > 1 {
            BASE64[(((b & 0x0f) << 2) | (c >> 6)) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 { BASE64[(c & 0x3f) as usize] as char } else { '=' });
    }
    out
}

fn base64_decode(value: &str) -> Option<Vec<u8>> {
    if !value.len().is_multiple_of(4) || !value.is_ascii() {
        return None;
    }
    let mut out = Vec::with_capacity(value.len() / 4 * 3);
    for (block_index, block) in value.as_bytes().chunks(4).enumerate() {
        let last = block_index + 1 == value.len() / 4;
        let decode = |byte| match byte {
            b'A'..=b'Z' => Some(byte - b'A'),
            b'a'..=b'z' => Some(byte - b'a' + 26),
            b'0'..=b'9' => Some(byte - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        };
        let (a, b) = (decode(block[0])?, decode(block[1])?);
        let c = if block[2] == b'=' { None } else { Some(decode(block[2])?) };
        let d = if block[3] == b'=' { None } else { Some(decode(block[3])?) };
        if (!last && (c.is_none() || d.is_none())) || (c.is_none() && d.is_some()) {
            return None;
        }
        out.push((a << 2) | (b >> 4));
        if let Some(c) = c {
            out.push((b << 4) | (c >> 2));
            if let Some(d) = d {
                out.push((c << 6) | d);
            }
        }
    }
    Some(out)
}

/// Starts syncing with `engine`'s store. Call once, after the link has opened.
pub fn init(engine: Arc<crate::engine::Engine>, link_dir: &Path) {
    let s = Sync::new(engine.store.clone(), link_dir);
    if let Some(link) = crate::link_handle() {
        *s.me.lock().unwrap() = link.node_id();
        // So "@claude-<this computer>" from another computer reaches this computer's Claude.
        crate::prompt::set_here(&link.status().name);
    }
    let relaying = engine.clone();
    let _ = s.relay.set(Box::new(move |conversation: &str, text: &str, targets: Vec<String>, computer: &str, source: JournalSource<'_>, attachments: Vec<crate::attach::Attachment>, trigger| {
        relaying.send_with_delivery_context(conversation, text, attachments, targets, 1, Some(computer), Some(source),
            crate::store::DeliveryContext { trigger, signal_group: None })
    }));
    let recovering = engine.clone();
    let _ = s.relay_recovery.set(Box::new(move |event: &Event| recovering.recover_peer_receipt_dispatch(event)));
    let waking = engine.clone();
    let _ = s.wake.set(Box::new(
        move |conversation: &str, e: &Event, may_start: &dyn Fn() -> bool| {
            waking.from_linked(conversation, e, may_start)
        },
    ));
    let approval_engine = engine.clone();
    let _ = s.owner_approval.set(Box::new(move |conversation, references| {
        approval_engine.approve_peer_requests(conversation, references);
    }));
    let reviewing = engine.clone();
    let _ = s.owner_review.set(Box::new(move |conversation, item| {
        let (engine, conversation, item) = (reviewing.clone(), conversation.to_owned(), item.clone());
        // Keep provider readiness probing out of the serial peer inbox handler.
        reviewing.spawn_task(Box::pin(async move { engine.review_peer_item(&conversation, &item); }));
    }));
    let switching = engine.clone();
    let _ = s.switch_changed.set(Box::new(move |conversation, agent, on| {
        switching.chat_switch_changed(conversation, agent, on);
    }));
    let stopping = engine.clone();
    let _ = s.stop_linked.set(Box::new(move |conversation| stopping.stop_from_linked(conversation)));
    let membership = engine.clone();
    let _ = s.switch_member.set(Box::new(move |agent| {
        crate::agents::by_id(agent).is_some() && membership.config.is_member(agent)
    }));
    let board_engine = engine.clone();
    let _ = s.board_change.set(Box::new(move || {
        board_engine.ui.task_board_changed();
        // A linked computer may have finished the last task: run the completion check here.
        board_engine.board_changed(None);
    }));
    let note_engine = engine.clone();
    let _ = s.sync_note.set(Box::new(move |conversation, note| {
        if let Err(error) = note_engine.note(conversation, note) {
            eprintln!("reconnect summary note: {error}");
        }
    }));
    // Sends conversations a linked computer doesn't have yet, now and whenever one is paired.
    let engine = engine.clone();
    let spawner = engine.clone();
    spawner.spawn_task(Box::pin(async move {
        let mut resource_peers = Vec::new();
        let mut approval_sessions = HashMap::new();
        let mut owner_approvals = HashMap::<String, OwnerApprovalSnapshot>::new();
        let mut approval_retries = HashMap::<(String, String), OwnerApprovalRetry>::new();
        let mut review_positions = HashMap::<(String, String), usize>::new();
        let mut advertised_models = Vec::new();
        let mut advertised_voices = Vec::new();
        let mut models_advertised_at = std::time::Instant::now();
        loop {
            if let (Some(s), Some(link)) = (SYNC.get(), crate::link_handle()) {
                if link.enabled() && link.has_peers() {
                    // The roll call: council members here that can answer right now.
                    let now = crate::store::now_ms();
                    let ready: Vec<String> = engine
                        .config
                        .regular()
                        .members
                        .into_iter()
                        .filter(|m| crate::agents::by_id(m).is_some_and(crate::agents::installed) && engine.bench.until(m, now).is_none())
                        .collect();
                    crate::link::set_council(ready);
                    let peers: Vec<String> = link.status().peers.into_iter().map(|p| p.node_id).collect();
                    let _ = s.queue_catch_up(&peers, |packet| {
                        link.send(PacketKind::Chat, packet).map(|_| ())
                    });
                    reconcile::poll(s, link);

                    // Capabilities are transient authenticated state. Re-advertise them after
                    // either app reconnects and whenever a local model is added or removed, so a
                    // saved remote host keeps working after restart without a manual UI scan.
                    let mut connected: Vec<String> = link
                        .status()
                        .peers
                        .into_iter()
                        .filter(|peer| peer.connected)
                        .map(|peer| peer.node_id)
                        .collect();
                    connected.sort();
                    for node in &connected {
                        if link.peer_queue_idle(node) {
                            if let Some(pairing) = link.pairing_binding(node) {
                                let _ = s.retry_linked_switches(node, &pairing, |payload| link.send_bound_chat(node, &pairing, payload, false).map(|_| ()));
                            }
                        }
                    }
                    if s.approval_replay_needed.swap(false, Ordering::AcqRel) { approval_sessions.clear(); }
                    approval_sessions.retain(|node, _| connected.contains(node));
                    let mut reconnected = false;
                    for node in &connected {
                        let Some(session) = link.session_generation(node) else { continue };
                        if approval_sessions.get(node) == Some(&session) { continue; }
                        if s.queue_approval_replay(node, now, |payload| link.send_to(node, PacketKind::Chat, payload).map(|_| ())).is_ok() {
                            approval_sessions.insert(node.clone(), session);
                            approval_retries.retain(|(_, peer), _| peer != node);
                            reconnected = true;
                        }
                    }
                    if reconnected {
                        // Connectivity has recovered: give persisted Auto-run chats a chance
                        // to resume eligible local work, under their saved settings/turn lease.
                        for meta in engine.store.list() {
                            engine.schedule_auto_run_recheck(&meta.id);
                        }
                    }
                    // Only the owner of an Auto-run conversation can offer a peer's exact
                    // pending requests for approval. Retry while connected, without changing
                    // the peer's saved setting or treating an intent as a decision receipt.
                    if !connected.is_empty() {
                        let auto_continue = engine.config.get().auto_continue;
                        let mut active = HashSet::new();
                        let mut pending_retries = HashSet::new();
                        for meta in engine.store.list().into_iter().filter(|meta| {
                            !s.is_mirror(&meta.id) && meta.updated >= now.saturating_sub(crate::prompt::STALE_REQUEST_MS)
                                && crate::auto_run::is_on(s.store.dir(), &meta.id)
                        }) {
                            active.insert(meta.id.clone());
                            let log_len = s.store.log_len(&meta.id);
                            let retracted = s.store.retracted(&meta.id);
                            if owner_approvals.get(&meta.id).is_none_or(|saved| {
                                saved.log_len != log_len || saved.updated != meta.updated || saved.retracted != retracted
                            }) {
                                let Ok(events) = s.store.load(&meta.id) else { owner_approvals.remove(&meta.id); continue };
                                let requests = crate::autocontinue::remote_approval_candidates(&events, now);
                                let reviews = remote_review_candidates(&events, &requests, now);
                                owner_approvals.insert(meta.id.clone(), OwnerApprovalSnapshot {
                                    log_len, updated: meta.updated, retracted, requests, reviews,
                                });
                            }
                            if let Some(saved) = owner_approvals.get(&meta.id).filter(|saved| s.store.log_len(&meta.id) == saved.log_len) {
                                let (requests, reviews) = saved.scheduled(auto_continue);
                                for node in &connected {
                                    let key = (meta.id.clone(), node.clone());
                                    let cursor = review_positions.get(&key).copied().unwrap_or(0);
                                    if let Some(payload) = reviews.and_then(|items| s.owner_review_packet(&meta.id, node, items, now, cursor)) {
                                        if let Some(pairing) = link.pairing_binding(node) {
                                            if link.send_bound_chat(node, &pairing, payload, true).is_ok() {
                                                review_positions.insert(key, cursor.wrapping_add(1));
                                            }
                                        }
                                    }
                                    if let Some(payload) = s.owner_approval_packet(&meta.id, node, requests, now) {
                                        let Some(references) = payload.get("text").and_then(Value::as_str).map(str::to_owned) else { continue };
                                        let key = (meta.id.clone(), node.clone());
                                        pending_retries.insert(key.clone());
                                        let previous = approval_retries.get(&key);
                                        if previous.is_some_and(|saved| saved.references == references && saved.retry_at > now) { continue; }
                                        if link.send_connected_to(node, PacketKind::Chat, payload).is_ok() {
                                            let retry = OwnerApprovalRetry::sent(references, now, previous);
                                            approval_retries.insert(key, retry);
                                        }
                                    }
                                }
                            }
                        }
                        owner_approvals.retain(|conversation, _| active.contains(conversation));
                        approval_retries.retain(|key, _| pending_retries.contains(key));
                        review_positions.retain(|(conversation, node), _| auto_continue && active.contains(conversation) && connected.contains(node));
                    } else { owner_approvals.clear(); approval_retries.clear(); review_positions.clear(); }
                    let _ = s.poll_board_sync(link);
                    let models = crate::customai::local_model_capabilities();
                    let voices = crate::voice_packs::local_voice_capabilities();
                    if (!connected.is_empty() && voices != advertised_voices)
                        || model_capabilities_need_advertisement(
                        &connected,
                        &resource_peers,
                        &models,
                        &advertised_models,
                        models_advertised_at.elapsed(),
                    ) {
                        let data = crate::data_dir();
                        let sent = connected.iter().all(|node| {
                            s.send_resources(data.as_deref(), Some(node), None).is_ok()
                        });
                        if sent {
                            resource_peers = connected;
                            advertised_models = models;
                            advertised_voices = voices;
                            models_advertised_at = std::time::Instant::now();
                        }
                    }
                } else {
                    resource_peers.clear();
                    approval_sessions.clear();
                    owner_approvals.clear();
                    approval_retries.clear();
                    review_positions.clear();
                    s.refresh_board_sessions(&[]);
                }
            }
            tokio::time::sleep(CATCH_UP_EVERY).await;
        }
    }));
    // Task pages continue shortly after transport acknowledgements, without rescanning chats or
    // queuing another large board page while a previous one is still pending on that peer.
    spawner.spawn_task(Box::pin(async move {
        loop {
            if let (Some(sync), Some(link)) = (SYNC.get(), crate::link_handle()) {
                // Give a newly connected chat the first idle slot before queuing a board page.
                reconcile::poll_new_sessions(sync, link);
                if link.enabled() && link.has_peers() {
                    let _ = sync.poll_board_sync(link);
                }
                // One worker publishes lifecycle changes in order, including a disconnect.
                reconcile::poll_reconnect_status(sync, link);
                let _ = tokio::task::spawn_blocking(move || sync.fold_mirrors(FOLD_QUIET)).await;
            }
            tokio::time::sleep(BOARD_POLL_EVERY).await;
        }
    }));
    // Closed before `SYNC` is set, so no live packet can be filed ahead of the replay.
    *REPLAY_GATE.0.lock().unwrap_or_else(|p| p.into_inner()) = ReplayState::Running;
    *REPLAYING.lock().unwrap_or_else(|p| p.into_inner()) = Some(HashSet::new());
    let _ = SYNC.set(s);
    // Files anything saved in the inbox but not filed before the last quit or crash. `init` runs
    // in the app's setup on the window's main thread, and a long-lived inbox can hold hundreds of
    // megabytes (422 MB froze the Windows window for five minutes after the 0.3.77 update), so
    // the replay runs on its own thread, started by `start_inbox_replay` once the app has
    // registered its deletion handler.
}

/// The startup replay's progress. While it runs, `receive` waits: live packets queue on the
/// delivery worker (already saved in the inbox) and are filed after it, in arrival order. So a
/// live deletion can't overtake the replayed message it deletes, and the replay never races a
/// live filing in the same conversation.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ReplayState {
    NotStarted,
    Running,
    Done,
}

static REPLAY_GATE: (Mutex<ReplayState>, std::sync::Condvar) =
    (Mutex::new(ReplayState::NotStarted), std::sync::Condvar::new());

/// Whether the startup replay is still running. The stall watchdog doesn't count packets queued
/// behind it as a stuck delivery worker.
pub fn inbox_replay_running() -> bool {
    *REPLAY_GATE.0.lock().unwrap_or_else(|p| p.into_inner()) == ReplayState::Running
}

fn wait_for_replay() {
    let mut state = REPLAY_GATE.0.lock().unwrap_or_else(|p| p.into_inner());
    while *state == ReplayState::Running {
        state = REPLAY_GATE.1.wait(state).unwrap_or_else(|p| p.into_inner());
    }
}

static REPLAY_NOTIFIER: OnceLock<Box<dyn Fn(Vec<String>) + Send + std::marker::Sync>> = OnceLock::new();

/// Called once when the startup replay has changed something, with the ids of the conversations
/// it changed (never the events, so a large recovery stays small on the window's main thread).
/// The window re-reads an affected open chat from disk.
pub fn set_replay_notifier(notify: Box<dyn Fn(Vec<String>) + Send + std::marker::Sync>) {
    let _ = REPLAY_NOTIFIER.set(notify);
}

/// The conversations the startup replay changed, once it has finished.
static REPLAY_DONE: OnceLock<Vec<String>> = OnceLock::new();

/// `None` while the startup replay is still running; afterwards the ids it changed. A window
/// whose listener was registered after the completion signal reads this instead.
pub fn inbox_replay_result() -> Option<Vec<String>> {
    REPLAY_DONE.get().cloned()
}

/// While the startup replay runs: the conversations it has changed (filed or deleted).
static REPLAYING: Mutex<Option<HashSet<String>>> = Mutex::new(None);

fn note_replayed(conversation: &str) {
    if let Some(touched) = REPLAYING.lock().unwrap_or_else(|p| p.into_inner()).as_mut() {
        touched.insert(conversation.to_string());
    }
}

/// Ends the replay when dropped, including after a panic: records the result, signals the
/// window, then lets the queued live packets through.
struct ReplayFinished;

impl Drop for ReplayFinished {
    fn drop(&mut self) {
        let touched = REPLAYING.lock().unwrap_or_else(|p| p.into_inner()).take().unwrap_or_default();
        let mut ids: Vec<String> = touched.into_iter().collect();
        ids.sort();
        // Recorded before signalling, so a window that checks after missing the signal sees it.
        let _ = REPLAY_DONE.set(ids.clone());
        if !ids.is_empty() {
            if let Some(notify) = REPLAY_NOTIFIER.get() {
                notify(ids);
            }
        }
        *REPLAY_GATE.0.lock().unwrap_or_else(|p| p.into_inner()) = ReplayState::Done;
        REPLAY_GATE.1.notify_all();
    }
}

/// Starts the startup inbox replay. Called after `on_retracted`, so a message the replay files
/// and then deletes still stops any turn and clears its unfinished tasks.
pub fn start_inbox_replay() {
    static STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if STARTED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let replay = std::thread::Builder::new().name("peer-inbox-replay".into()).spawn(replay_inbox);
    if let Err(e) = replay {
        eprintln!("peer sync: couldn't start the inbox replay thread ({e}); replaying inline");
        replay_inbox();
    }
}

fn replay_inbox() {
    let _finished = ReplayFinished;
    if let Some((s, link)) = SYNC.get().zip(crate::link_handle()) {
        let snapshot = link.inbox_snapshot();
        let mut failed = HashSet::new();
        for p in &snapshot.packets {
            match file_received(s, link, p) {
                Ok(Some(event)) => note_replayed(&event.conversation),
                Ok(None) => {}
                Err(_) => {
                    failed.insert(p.id.clone());
                }
            }
        }
        // Everything offered is filed (or had nothing to file): keep only failures and late arrivals.
        // The snapshot boundary avoids reading the large replayed prefix a second time.
        if let Err(error) = link.retain_inbox_snapshot(snapshot, &failed) {
            // The inbox is left intact; report it so a damaged record does not go unnoticed.
            eprintln!("peer inbox compaction skipped: {error}");
        }
    }
}

/// Whether `conversation` is a copy of another computer's. Signal leaves those alone: the
/// computer that owns the conversation already relays it.
/// Whether a chat payload is a session-scoped chat reconciliation frame.
pub(crate) fn is_reconcile_frame(payload: &serde_json::Value) -> bool {
    reconcile::is_packet(payload)
}

pub fn is_mirror(conversation: &str) -> bool {
    SYNC.get().is_some_and(|s| s.is_mirror(conversation))
}

/// Latest task-board synchronization failure, if any. Startup checks and the reconnect badge use
/// this instead of letting a malformed local record or transport error fail silently forever.
pub fn board_sync_error() -> Option<String> {
    let sync = SYNC.get()?;
    sync.board_error
        .lock()
        .unwrap()
        .clone()
        .or_else(|| sync.board_receive_errors.lock().unwrap().values().next().cloned())
        .or_else(|| sync.board_peer_errors.lock().unwrap().values().next().cloned())
}

pub(crate) fn mirror_owner(conversation: &str) -> Option<String> {
    SYNC.get()?.origin(conversation).map(|(owner, _)| owner)
}

/// Canonical conversation identity for transient peer progress, from the in-memory mirror map.
pub fn progress_origin(conversation: &str) -> Option<(String, String)> {
    SYNC.get()?.progress_origin(conversation)
}

/// Translates peer progress to this computer's conversation UUID, never guessing from raw UUIDs.
pub fn progress_conversation(sender: &str, owner: &str, conversation: &str) -> Option<String> {
    SYNC.get()?.progress_conversation(sender, owner, conversation)
}

/// Sends `e` to the paired computers if it belongs there. Never blocks on the network.
pub fn share(e: &Event) {
    let (Some(s), Some(link)) = (SYNC.get(), crate::link_handle()) else { return };
    if !link.enabled() || !link.has_peers() {
        return;
    }
    if crate::autocontinue::approval_refs(e).is_some() || crate::cloud_review::receipt(e).is_some_and(|receipt| completed_cloud_review(&receipt)) {
        let payload = s.store.load(&e.conversation).ok().and_then(|events| {
            s.approval_packet(e, &events).or_else(|| s.cloud_review_packet(e, &events))
        });
        if let Some(payload) = payload {
            let peers: Vec<_> = link.status().peers.into_iter().filter(|peer| s.approval_destination(&e.conversation, &peer.node_id)).collect();
            if peers.is_empty() || peers.iter().any(|peer| link.send_to(&peer.node_id, PacketKind::Chat, payload.clone()).is_err()) {
                s.approval_replay_needed.store(true, Ordering::Release);
            }
        } else { s.approval_replay_needed.store(true, Ordering::Release); }
        return;
    }
    if let Some(history) = s.history_for(e) {
        let _ = link.send(PacketKind::Chat, history);
        let _ = s.poll_board_sync(link);
        for agent in crate::switched::shared_off(s.store.dir(), &e.conversation) {
            if let Some(switched) = s.switched_packet(&e.conversation, &agent, false) {
                let _ = link.send(PacketKind::Chat, switched);
            }
        }
    }
    if let Some((attachments, payload)) = s.outgoing_packets(e) {
        s.reconciliation.changed(&e.conversation);
        // The durable link queue preserves order. Never queue a manifest unless every preceding
        // chunk was accepted, or the receiver would retain an incomplete message forever.
        let complete = attachments.into_iter().all(|chunk| link.send(PacketKind::Chat, chunk).is_ok());
        if !complete || link.send(PacketKind::Chat, payload).is_err() { s.retain_failed_chat(e); }
    }
}

/// Copies one open Project Workspace file and its bounded referenced assets to linked computers.
/// The peer receives an attachment-like read-only mirror; no project file is overwritten there.
pub fn share_workspace(conversation: &str, workspace: &Path, path: &str) -> Result<usize, String> {
    let (Some(sync), Some(link)) = (SYNC.get(), crate::link_handle()) else { return Ok(0) };
    if !link.enabled() || !link.has_peers() || path.starts_with(crate::project_workspace::LINKED_PREFIX) {
        return Ok(0);
    }
    let connected: HashSet<String> = link.connected_peer_ids().into_iter().collect();
    let (owner, canonical, targets) = if let Some((owner, canonical)) = sync.origin(conversation) {
        let targets = connected.contains(&owner).then_some(vec![owner.clone()]).unwrap_or_default();
        (owner, canonical, targets)
    } else {
        let owner = sync.me.lock().unwrap().clone();
        if owner.is_empty() || sync.store.meta(conversation).is_err() {
            return Ok(0);
        }
        let mirrors = sync.mirrors.lock().unwrap();
        let mut targets: Vec<String> = connected.into_iter().filter(|node| {
            mirrors.shared_with.get(conversation).is_some_and(|shared| shared.contains(node))
        }).collect();
        targets.sort();
        (owner, conversation.to_string(), targets)
    };
    if targets.is_empty() {
        return Ok(0);
    }
    let bundle = crate::project_workspace::sync_bundle(workspace, path)?;
    let packets = sync.workspace_packets(&canonical, &owner, &bundle)?;
    let mut sent = 0usize;
    for target in targets {
        for packet in &packets {
            link.send_connected_to(&target, PacketKind::Chat, packet.clone())?;
        }
        sent += 1;
    }
    Ok(sent)
}

/// Sends what the human typed in the mirror `conversation` to the computer that owns it, and
/// returns it as shown here. That computer answers, and so do this computer's AIs (see
/// `Engine::from_linked`), whose answers go back to it.
pub fn reply(conversation: &str, text: &str, targets: &[String]) -> Result<Event, String> {
    let s = SYNC.get().ok_or("linking isn't running")?;
    let link = crate::link_handle().filter(|l| l.enabled() && l.has_peers());
    let Some(link) = link else {
        return Err("This conversation belongs to another computer, which isn't linked right now. \
                    Turn linking on in Settings, or answer on that computer."
            .into());
    };
    let (event, payload) = s.reply(conversation, text, targets)?;
    if let Err(error) = link.send(PacketKind::Chat, payload) {
        s.retain_failed_chat(&event);
        return Err(error);
    }
    Ok(event)
}

/// Unlike a desktop reply, a completed local run must be recorded even during a link outage.
pub(crate) fn reply_with_command_receipt(
    conversation: &str, text: &str, targets: &[String], suggestion: &str,
) -> Result<Event, String> {
    let s = SYNC.get().ok_or("linking isn't running")?;
    let (event, payload) = s.reply_with_command_receipt(conversation, text, targets, suggestion)?;
    let owner = payload["owner"].as_str().unwrap_or_default().to_string();
    let link = crate::link_handle().filter(|link| link.enabled() && link.has_peers());
    if owner.is_empty() || !link.is_some_and(|link| link.send_to(&owner, PacketKind::Chat, payload).is_ok()) {
        s.retain_failed_chat(&event);
    }
    Ok(event)
}

/// Sends the one network task board after a local mutation. `conversation` remains in the API so
/// existing callers can identify where the human-facing status note originated.
pub fn share_board(_conversation: &str) {
    let (Some(s), Some(link)) = (SYNC.get(), crate::link_handle()) else {
        return;
    };
    if !link.enabled() || !link.has_peers() {
        return;
    }
    let _ = s.poll_board_sync(link);
}

/// Tells linked computers the human deleted `e` from `conversation`, so their copies go too.
pub fn share_retraction(conversation: &str, e: &Event) {
    let (Some(s), Some(link)) = (SYNC.get(), crate::link_handle()) else { return };
    if !link.enabled() || !link.has_peers() {
        return;
    }
    if let Some(packet) = s.retraction_packet(conversation, e) {
        let _ = link.send(PacketKind::Chat, packet);
    }
}

pub(crate) fn owner_review_permits(conversation: &str) -> Vec<crate::cloud_review::Item> {
    let Some((sync, link)) = SYNC.get().zip(crate::link_handle().filter(|link| link.enabled())) else { return vec![] };
    let Some((owner, _)) = sync.origin(conversation) else { return vec![] };
    if link.session_generation(&owner).is_none() { return vec![]; }
    let Some(pairing) = link.pairing_binding(&owner) else { return vec![] };
    sync.owner_review_permits(conversation, &pairing, crate::store::now_ms()).into_iter().map(|permit| permit.item).collect()
}

pub(crate) fn owner_review_authorized(conversation: &str, item: &crate::cloud_review::Item) -> bool {
    owner_review_permits(conversation).contains(item)
}

/// The local owner explicitly turned this chat's Auto-run off. Send a pairing-bound cutoff to
/// existing connected mirrors. Earlier grants expire even if a route prevents delivery.
pub(crate) fn revoke_owner_review(conversation: &str) {
    let Some((sync, link)) = SYNC.get().zip(crate::link_handle().filter(|link| link.enabled())) else { return };
    let now = crate::store::now_ms();
    for peer in link.status().peers.into_iter().filter(|peer| peer.connected) {
        if let Some(payload) = sync.owner_review_revoke_packet(conversation, &peer.node_id, now) {
            if let Some(pairing) = link.pairing_binding(&peer.node_id) {
                let _ = link.send_bound_chat(&peer.node_id, &pairing, payload, true);
            }
        }
    }
}

/// An authenticated peer's model is eligible only after it actually contributed to this chat
/// (or is currently reported working in it by that authenticated peer).
fn switch_peer_observed(s: &Sync, conversation: &str, peer: &crate::link::PeerView, agent: &str) -> bool {
    agent != "human" && peer_sender(agent) && s.linked_switch_origin(conversation, &peer.node_id).is_some()
        && (s.observed_switch_sender(conversation, &peer.node_id, agent)
            || peer.connected && peer.work_activities.iter().any(|activity| activity.conversation == conversation && activity.agent == agent)
            || s.linked_switch_states(conversation).iter().any(|state| state.node == peer.node_id && state.agent == agent))
}

pub fn linked_ai_switches(conversation: &str) -> Vec<LinkedSwitchView> {
    let Some(sync) = SYNC.get() else { return vec![] };
    sync.linked_switch_states(conversation).into_iter().map(|state| {
        let current = crate::link_handle().and_then(|link| link.pairing_binding(&state.node));
        let needs_new_request = state.pairing.is_none() || state.pairing != current;
        LinkedSwitchView { node: state.node, agent: state.agent, on: state.on, id: state.id,
            applied: state.applied, needs_new_request }
    }).collect()
}

/// A confirmed per-host switch supersedes the chat-wide default for that host. Avoid handing
/// a new task to a peer while a Stop is outstanding; execution still belongs to the peer.
pub(crate) fn linked_ai_enabled(conversation: &str, node: &str, agent: &str) -> Option<bool> {
    let sync = SYNC.get()?;
    let pairing = crate::link_handle()?.pairing_binding(node)?;
    let mirrors = sync.mirrors.lock().unwrap();
    let state = mirrors.linked_switches.get(conversation)?.iter().find(|state| state.node == node && state.agent == agent
        && state.pairing.as_deref() == Some(pairing.as_str()))?;
    match state.applied {
        Some(true) => Some(state.on),
        None if !state.on => Some(false),
        _ => None,
    }
}

pub fn set_linked_ai_on(conversation: &str, node: &str, agent: &str, on: bool) -> Result<(), String> {
    let s = SYNC.get().ok_or("Linking is unavailable")?;
    let link = crate::link_handle().filter(|link| link.enabled()).ok_or("Linking is disabled")?;
    if !link.status().peers.iter().any(|peer| peer.node_id == node && switch_peer_observed(s, conversation, peer, agent)) {
        return Err("No authenticated linked AI with that identity has worked in this conversation.".into());
    }
    let pairing = link.pairing_binding(node).ok_or("Pair the computer again before changing its chat switch.")?;
    s.begin_linked_switch(conversation, node, agent, on, &pairing, |node, payload| link.send_bound_chat(node, &pairing, payload, false).map(|_| ()))
}

/// Backward-compatible entry for callers that provide an agent id missing from the local
/// catalogue. Never guess between computers if more than one has used that id.
pub(crate) fn switch_observed_ai(conversation: &str, agent: &str, on: bool) -> Result<(), String> {
    let s = SYNC.get().ok_or("unknown AI")?;
    let link = crate::link_handle().filter(|link| link.enabled()).ok_or("unknown AI")?;
    let nodes: Vec<_> = link.status().peers.into_iter().filter(|peer| switch_peer_observed(s, conversation, peer, agent))
        .map(|peer| peer.node_id).collect();
    let [node] = nodes.as_slice() else { return Err("No unique authenticated linked AI; choose the computer explicitly.".into()) };
    set_linked_ai_on(conversation, node, agent, on)
}

/// How many linked computers' AIs may be working in `conversation` too.
pub fn linked_with(conversation: &str) -> usize {
    let (Some(s), Some(link)) = (SYNC.get(), crate::link_handle()) else { return 0 };
    if !link.enabled() || !link.has_peers() || s.stop_packet(conversation).is_none() { return 0; }
    link.status().peers.len()
}

/// Asks every linked computer with this conversation to stop its AIs there. Queued durably.
pub fn share_stop(conversation: &str) -> Result<(), String> {
    let (Some(s), Some(link)) = (SYNC.get(), crate::link_handle()) else { return Ok(()) };
    if !link.enabled() || !link.has_peers() { return Ok(()); }
    match s.stop_packet(conversation) {
        Some(payload) => link.send(PacketKind::Chat, payload).map(|_| ()),
        None => Ok(()),
    }
}

/// Sends an AI's switched on/off state in `conversation` to linked computers.
pub fn share_switched(conversation: &str, agent: &str, on: bool) {
    let (Some(s), Some(link)) = (SYNC.get(), crate::link_handle()) else { return };
    if !link.enabled() || !link.has_peers() {
        return;
    }
    if let Some(packet) = s.switched_packet(conversation, agent, on) {
        let _ = link.send(PacketKind::Chat, packet);
    }
}

/// Tells every linked computer that this one is installing `build` and restarting, so they update
/// too. Queued durably, so it still goes out after the restart if the app quits first.
pub fn announce_update(build: &crate::build_id::Build) {
    let Some(link) = crate::link_handle().filter(|l| l.enabled() && l.has_peers()) else { return };
    let payload = serde_json::to_value(Shared {
        conversation: String::new(),
        title: String::new(),
        id: uuid::Uuid::new_v4().to_string(),
        sender: "human".into(),
        kind: "update".into(),
        to: vec![],
        text: serde_json::to_string(build).unwrap_or_default(),
        via: None,
        routing: ChatRouting::default(),
        owner: None,
        history: vec![],
        attachments: vec![],
        attachments_omitted: 0,
        attachment_chunk: None,
        board_sync: None,
    });
    if let Ok(p) = payload {
        let _ = link.send(PacketKind::Chat, p);
    }
}

/// The Request Update button: asks every linked computer to update too. Queued durably, so it
/// still goes out if this computer restarts into its own update first. Returns how many linked
/// computers it was sent to.
pub fn request_update() -> Result<usize, String> {
    let Some(link) = crate::link_handle().filter(|l| l.enabled() && l.has_peers()) else { return Ok(0) };
    let payload = serde_json::to_value(Shared {
        conversation: String::new(),
        title: String::new(),
        id: uuid::Uuid::new_v4().to_string(),
        sender: "human".into(),
        kind: "update_request".into(),
        to: vec![],
        text: serde_json::to_string(&crate::build_id::Build::this()).unwrap_or_default(),
        via: None,
        routing: ChatRouting::default(),
        owner: None,
        history: vec![],
        attachments: vec![],
        attachments_omitted: 0,
        attachment_chunk: None,
        board_sync: None,
    })
    .map_err(|e| e.to_string())?;
    link.send(PacketKind::Chat, payload)?;
    Ok(link.status().peers.len())
}

/// Requests a restart of Consilium on linked computers (or a specific target). Returns how many linked
/// computers it was sent to.
pub fn request_restart(target: Option<&str>) -> Result<usize, String> {
    let Some(link) = crate::link_handle().filter(|l| l.enabled() && l.has_peers()) else { return Ok(0) };
    let payload = serde_json::to_value(Shared {
        conversation: String::new(),
        title: String::new(),
        id: uuid::Uuid::new_v4().to_string(),
        sender: "human".into(),
        kind: "restart_request".into(),
        to: vec![],
        text: target.unwrap_or("all").to_string(),
        via: None,
        routing: ChatRouting::default(),
        owner: None,
        history: vec![],
        attachments: vec![],
        attachments_omitted: 0,
        attachment_chunk: None,
        board_sync: None,
    })
    .map_err(|e| e.to_string())?;
    link.send(PacketKind::Chat, payload)?;
    Ok(link.status().peers.len())
}

/// These controls must retain the key that authorized them through durable redelivery.
pub(crate) fn is_pair_bound_control(packet: &PeerPacket) -> bool {
    packet.kind == PacketKind::Chat && (crate::conversation_cleanup::is_control(packet)
        || matches!(packet.payload.get("kind").and_then(Value::as_str), Some(
            LINKED_SWITCH_KIND | LINKED_SWITCH_OUTCOME_KIND | LOCAL_REVIEW_INTENT_KIND | LOCAL_REVIEW_REVOKE_KIND
            | crate::process_actions::REQUEST_KIND | crate::process_actions::RESPONSE_KIND)))
}

fn file_received(sync: &Sync, link: &crate::link::Link, packet: &PeerPacket) -> Result<Option<Event>, String> {
    if crate::conversation_cleanup::is_control(packet) {
        crate::conversation_cleanup::receive(&sync.store, link, packet)?;
        return Ok(None);
    }
    let computer = link.peer_name(&packet.node_id);
    if is_pair_bound_control(packet) {
        // A durable frame from a removed or replaced key is terminal, not an inbox failure.
        let Some(pairing) = link.packet_pairing_binding(packet) else { return Ok(None) };
        match packet.payload.get("kind").and_then(Value::as_str) {
            Some(LINKED_SWITCH_KIND) => {
                let shared = serde_json::from_value(packet.payload.clone()).map_err(|error| error.to_string())?;
                return sync.take_linked_switch(packet, shared, &computer, |node, payload| {
                    link.send_bound_chat(node, &pairing, payload, false).map(|_| ())
                });
            }
            Some(LOCAL_REVIEW_REVOKE_KIND) => {
                let Ok(shared) = serde_json::from_value(packet.payload.clone()) else { return Ok(None) };
                return sync.take_owner_review_revoke(packet, shared, &pairing);
            }
            Some(LOCAL_REVIEW_INTENT_KIND) => {
                let shared = serde_json::from_value(packet.payload.clone()).map_err(|error| error.to_string())?;
                return sync.take_owner_review(packet, shared, &pairing, crate::agents::is_local_id);
            }
            Some(LINKED_SWITCH_OUTCOME_KIND) => {
                let shared = serde_json::from_value(packet.payload.clone()).map_err(|error| error.to_string())?;
                return sync.take_linked_switch_outcome(packet, shared, &computer, &pairing);
            }
            _ => {}
        }
    }
    sync.file(packet, &computer)
}

/// Files a packet that just arrived from a paired computer.
pub fn receive(packet: &PeerPacket) -> Result<Option<Event>, String> {
    let Some((sync, link)) = SYNC.get().zip(crate::link_handle()) else { return Ok(None) };
    wait_for_replay();
    let result = file_received(sync, link, packet);
    if let Err(error) = &result {
        eprintln!("[consilium] not filed ({}): {error}", packet.id);
        // Told once in a run and without the reason, which can quote what was sent.
        if packet.kind == PacketKind::Chat && !is_pair_bound_control(packet) && sync.unreadable.is_none() {
            crate::saved::problem(&sync.path, "A message from a linked computer could not be added to its conversation. It is kept, and tried again when Consilium next starts.");
        }
    }
    // Retry failed durable cleanup and review revocation writes. Invalid/stale controls are
    // terminal; ordinary chat and renewable review intents keep their existing replay behavior.
    if crate::conversation_cleanup::is_control(packet) || (packet.kind == PacketKind::Chat
        && packet.payload.get("kind").and_then(Value::as_str) == Some(LOCAL_REVIEW_REVOKE_KIND)) {
        result
    } else { Ok(result.ok().flatten()) }
}

pub(crate) fn lan_notes() -> Result<Vec<crate::lan_notes::Note>, String> {
    SYNC.get().ok_or("Computer sync has not finished starting.")?.lan_notes.list()
}

pub(crate) fn send_lan_note(link: &crate::link::Link, node_id: &str, text: &str) -> Result<String, String> {
    let text = crate::lan_notes::note_text(text)?;
    let payload = serde_json::json!({
        "conversation": "", "title": "", "id": "", "sender": "human",
        "kind": crate::lan_notes::KIND, "text": text,
    });
    link.send_lan_note(node_id, payload)
}

/// Shares this computer's host resources with linked peers.
pub fn share_resources(target_path: Option<&Path>) -> Result<(), String> {
    if let Some(s) = SYNC.get() {
        s.share_resources(target_path)?;
    }
    Ok(())
}

/// Returns the newest host resources reported by each linked peer computer.
pub fn peer_resources() -> HashMap<String, crate::resources::HostResources> {
    SYNC.get().map(|s| s.peer_resources()).unwrap_or_default()
}

pub fn peer_resource_reports() -> HashMap<String, PeerResourceReport> {
    SYNC.get().map(|s| s.peer_resource_reports()).unwrap_or_default()
}

pub fn peer_model_capabilities() -> HashMap<String, Vec<crate::customai::ModelCapability>> {
    SYNC.get().map(|sync| sync.peer_model_capabilities()).unwrap_or_default()
}

pub(crate) fn peer_voice_capabilities() -> HashMap<String, Vec<crate::voice_packs::VoiceProfile>> {
    SYNC.get().map(|sync| sync.peer_voice_capabilities()).unwrap_or_default()
}

fn model_capabilities_need_advertisement(
    connected: &[String],
    previous_peers: &[String],
    models: &[crate::customai::ModelCapability],
    previous_models: &[crate::customai::ModelCapability],
    since_last: std::time::Duration,
) -> bool {
    !connected.is_empty()
        && (connected != previous_peers
            || models != previous_models
            || since_last >= MODEL_CAPABILITY_REFRESH)
}

fn valid_model_capability(capability: &crate::customai::ModelCapability) -> bool {
    let safe_agent = !capability.agent.is_empty() && capability.agent.len() <= 64
        && capability.agent.bytes().all(|byte| byte.is_ascii_alphanumeric());
    let safe_model = !capability.model.is_empty() && capability.model.len() <= 120
        && !capability.model.chars().any(|character| character.is_control() || character.is_whitespace());
    safe_agent && safe_model
        && matches!(capability.runner.as_str(), "ollama" | "lm-studio" | "openai-compatible")
}

#[cfg(test)]
#[path = "moved_answer_tests.rs"]
mod moved_answer_tests;

#[cfg(test)]
#[path = "peer_sync_save_cost_tests.rs"]
mod save_cost_tests;

#[cfg(test)]
#[path = "peer_sync_journal_tests.rs"]
mod journal_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn board_body(mut packet: Value) -> Value {
        packet["board_sync"] = Value::Null;
        packet
    }

    #[test]
    fn replayed_workspace_transfer_cleans_chunks_without_reopening_the_pane() {
        // This test opens a linked preview, which the default-project test would revoke.
        let _serial = crate::project_workspace::isolated_roots();
        let root = std::env::temp_dir().join(format!(
            "peer-workspace-replay-{}",
            uuid::Uuid::new_v4()
        ));
        let data = root.join("data");
        let link_dir = data.join("link");
        let store = Arc::new(Store::new(data.join("conversations")).unwrap());
        let sync = Sync::new(store.clone(), &link_dir);
        let local = store.create("Linked workspace replay").unwrap().id;
        let remote = uuid::Uuid::new_v4().to_string();
        sync.mirrors
            .lock()
            .unwrap()
            .map
            .insert(format!("peer-a/{remote}"), local.clone());

        let project = root.join("project");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join("notes.md"), "# Shared once").unwrap();
        let bundle = crate::project_workspace::sync_bundle(&project, "notes.md").unwrap();
        let transfer = bundle.revision[..32].to_string();
        let packets = sync.workspace_packets(&remote, "peer-a", &bundle).unwrap();
        let (open, chunks) = packets.split_last().unwrap();
        let incoming = |id: &str, payload: Value| PeerPacket {
            version: 1,
            id: id.into(),
            node_id: "peer-a".into(),
            timestamp_ms: 0,
            kind: PacketKind::Chat,
            seq: 0,
            payload,
            payload_sha256: String::new(),
            mac: String::new(),
        };

        let staged = link_dir.join("workspaces/staging/peer-a").join(format!("peer-a-{remote}-{transfer}"));
        let first_chunk = chunks.first().unwrap().clone();
        let mut unshared = first_chunk.clone();
        unshared["conversation"] = Value::String(uuid::Uuid::new_v4().to_string());
        assert!(sync.file(&incoming("unshared-chunk", unshared), "Other computer").is_ok());
        let mut agent = first_chunk.clone();
        agent["sender"] = Value::String("qwen".into());
        assert!(sync.file(&incoming("agent-chunk", agent), "Other computer").is_ok());
        assert!(!link_dir.join("workspaces/staging").exists());
        // A missing or malformed transfer must be consumed, not pin reliable inbox delivery.
        assert!(sync.file(&incoming("missing-open", open.clone()), "Other computer").is_ok());
        assert!(sync.file(&incoming("first-valid-chunk", first_chunk.clone()), "Other computer").is_ok());
        assert!(staged.exists());
        let mut bad_open = open.clone();
        let mut manifest: WorkspaceOpenWire = serde_json::from_str(bad_open["text"].as_str().unwrap()).unwrap();
        manifest.files[0].sha256 = "f".repeat(64);
        bad_open["text"] = Value::String(serde_json::to_string(&manifest).unwrap());
        assert!(sync.file(&incoming("invalid-open", bad_open), "Other computer").is_ok());
        assert!(!staged.exists(), "a rejected manifest removes its staged bytes");

        // Authenticated peers may stage at most eight incomplete revisions, and may finish
        // previously staged revisions even when the quota is full.
        for index in 0..=MAX_WORKSPACE_STAGES_PER_PEER {
            let mut packet = first_chunk.clone();
            let mut chunk: WorkspaceChunkWire = serde_json::from_str(packet["text"].as_str().unwrap()).unwrap();
            chunk.transfer = format!("{index:032x}");
            packet["text"] = Value::String(serde_json::to_string(&chunk).unwrap());
            assert!(sync.file(&incoming(&format!("quota-{index}"), packet), "Other computer").is_ok());
        }
        let peer_staging = staged.parent().unwrap();
        assert_eq!(std::fs::read_dir(peer_staging).unwrap().count(), MAX_WORKSPACE_STAGES_PER_PEER);
        // Fixture-only cleanup before proving a complete, fresh retry and immutable replay.
        for entry in std::fs::read_dir(peer_staging).unwrap() {
            std::fs::remove_dir_all(entry.unwrap().path()).unwrap();
        }

        for (index, payload) in chunks.iter().cloned().enumerate() {
            let packet = incoming(&format!("first-chunk-{index}"), payload.clone());
            let shared: Shared = serde_json::from_value(payload).unwrap();
            sync.take_workspace_chunk(&packet, &shared).unwrap();
        }
        let first_packet = incoming("first-open", open.clone());
        let first_open: Shared = serde_json::from_value(open.clone()).unwrap();
        assert!(sync
            .take_workspace_open(&first_packet, &first_open, "Other computer")
            .unwrap());

        for (index, payload) in chunks.iter().cloned().enumerate() {
            let packet = incoming(&format!("replay-chunk-{index}"), payload.clone());
            let shared: Shared = serde_json::from_value(payload).unwrap();
            sync.take_workspace_chunk(&packet, &shared).unwrap();
        }
        assert!(staged.exists(), "replayed chunks are staged until their manifest arrives");
        let replay_packet = incoming("replay-open", open.clone());
        let replay_open: Shared = serde_json::from_value(open.clone()).unwrap();
        assert!(!sync
            .take_workspace_open(&replay_packet, &replay_open, "Other computer")
            .unwrap());
        assert!(!staged.exists(), "the replayed manifest clears its redundant staged chunks");
        assert!(crate::project_workspace::preview_linked(&data, &store, &local, &format!("@linked/{transfer}/notes.md")).is_ok());

        let cached = link_dir.join("workspaces/mirrors").join(&local).join(&transfer).join("files/notes.md");
        std::fs::write(&cached, "damaged mirror").unwrap();
        for (index, payload) in chunks.iter().cloned().enumerate() {
            let packet = incoming(&format!("repair-chunk-{index}"), payload.clone());
            let shared: Shared = serde_json::from_value(payload).unwrap();
            sync.take_workspace_chunk(&packet, &shared).unwrap();
        }
        let repair_packet = incoming("repair-open", open.clone());
        assert!(sync.take_workspace_open(&repair_packet, &first_open, "Other computer").unwrap());
        assert_eq!(std::fs::read_to_string(cached).unwrap(), "# Shared once");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn workspace_wire_paths_are_portable() {
        for invalid in ["../a", "/a", "a//b", "a/./b", "a\\b", "COM1.txt", "folder/NUL", "a:stream", "a. "] {
            assert!(workspace_relative(invalid).is_none(), "accepted {invalid}");
        }
        assert!(workspace_relative("folder/notes.md").is_some());
    }

    /// Makes every save of `path` fail, on any system, until the returned function is called: a
    /// file cannot take a folder's place.
    fn block_saving(path: &Path) -> impl FnOnce() + use<> {
        let (path, held) = (path.to_path_buf(), path.with_extension("held"));
        std::fs::rename(&path, &held).unwrap();
        std::fs::create_dir(&path).unwrap();
        move || {
            std::fs::remove_dir(&path).unwrap();
            std::fs::rename(&held, &path).unwrap();
        }
    }

    #[test]
    fn unchanged_mirror_state_does_not_rewrite_its_snapshot() {
        let root = std::env::temp_dir().join(format!("peer-mirror-save-cache-{}", uuid::Uuid::new_v4()));
        let sync = Sync::new(Arc::new(Store::new(root.join("conversations")).unwrap()), &root);
        {
            let mut mirrors = sync.mirrors.lock().unwrap();
            mirrors.filed.insert("first".into());
            sync.save(&mirrors).unwrap();
        }
        let blocked = block_saving(&sync.path);
        {
            let mirrors = sync.mirrors.lock().unwrap();
            sync.save(&mirrors).expect("an unchanged snapshot must not touch the filesystem");
        }
        {
            let mut mirrors = sync.mirrors.lock().unwrap();
            mirrors.filed.insert("second".into());
            assert!(sync.save(&mirrors).is_err(), "a changed snapshot still performs a durable write");
        }
        blocked();
        {
            let mirrors = sync.mirrors.lock().unwrap();
            sync.save(&mirrors).unwrap();
        }
        let reopened = Sync::new(sync.store.clone(), &root);
        assert!(reopened.mirrors.lock().unwrap().filed.contains("second"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_human_mirror_file_reaches_the_owner_journal_and_prompt_once_across_restart() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        for fail_after_append in [false, true] {
            let root = std::env::temp_dir().join(format!("peer-human-file-{}", uuid::Uuid::new_v4()));
            let owner_dir = root.join("owner");
            let mirror_dir = root.join("mirror");
            let owner_store = Arc::new(Store::new(owner_dir.join("conversations")).unwrap());
            let owner = Sync::new(owner_store.clone(), &owner_dir);
            let mirror = Sync::new(Arc::new(Store::new(mirror_dir.join("conversations")).unwrap()), &mirror_dir);
            *owner.me.lock().unwrap() = "owner-node".into();
            *mirror.me.lock().unwrap() = "mirror-node".into();
            let conversation = owner_store.create("Linked human files").unwrap().id;
            let seed = owner_store.append(&conversation, "human", "message", vec![], "Begin").unwrap();
            let first = mirror.file(&packet("owner-node", "seed", owner.outgoing(&seed).unwrap()), "Mac").unwrap().unwrap();
            let bytes = b"Native file contents for the owner's AI prompt";
            let attachment = crate::attach::save(&mirror.store.files_dir(&first.conversation), "brief.txt", bytes).unwrap();
            let reply = mirror.store.append_with_attachments(&first.conversation, vec!["gpt".into()], "Read this file", vec![attachment]).unwrap();
            let (chunks, payload) = mirror.outgoing_packets(&reply).unwrap();
            let wakes = Arc::new(AtomicUsize::new(0));
            let called = wakes.clone();
            let written = owner_store.clone();
            let _ = owner.relay.set(Box::new(move |id, text, to, computer, source, files, _trigger| {
                assert_eq!(files.len(), 1);
                assert!(crate::attach::for_transcript(&files).contains("Native file contents for the owner's AI prompt"));
                let event = written.append_with_attachments_via_source(id, to, text, files, Some(computer), Some(source.id))?;
                assert_eq!(written.load(id)?.last().unwrap().attachments, event.attachments, "the file is durable before the council is woken");
                called.fetch_add(1, Ordering::SeqCst);
                if fail_after_append { return Err("injected failure after attached journal write".into()); }
                Ok(event)
            }));
            let message = packet("mirror-node", "human-file", payload);
            assert!(owner.file(&message, "PC").is_err(), "a manifest cannot wake the council before all bytes arrive");
            assert_eq!(wakes.load(Ordering::SeqCst), 0);
            for (number, chunk) in chunks.iter().cloned().enumerate() {
                owner.file(&packet("mirror-node", &format!("file-chunk-{number}"), chunk), "PC").unwrap();
            }
            let result = owner.file(&message, "PC");
            assert_eq!(result.is_err(), fail_after_append);
            let source = format!("ev:mirror-node/{}", reply.id);
            let events = owner_store.load(&conversation).unwrap();
            let saved = events.iter().find(|event| event.source_event.as_deref() == Some(source.as_str())).unwrap();
            assert_eq!(saved.attachments.len(), 1);
            assert_eq!(std::fs::read(&saved.attachments[0].path).unwrap(), bytes);
            let saved_path = saved.attachments[0].path.clone();
            assert_eq!(wakes.load(Ordering::SeqCst), 1);
            assert_eq!(std::fs::read_dir(owner_store.files_dir(&conversation)).unwrap().count(), 1);

            let restarted = Sync::new(owner_store.clone(), &owner_dir);
            *restarted.me.lock().unwrap() = "owner-node".into();
            // Replayed chunks can be discarded using completion proof, without creating a new
            // saved file; post-append recovery validates the journal's original file instead.
            for (number, chunk) in chunks.into_iter().enumerate() {
                restarted.file(&packet("mirror-node", &format!("replayed-chunk-{number}"), chunk), "PC").unwrap();
            }
            assert!(restarted.file(&message, "PC").unwrap().is_none());
            assert!(restarted.file(&message, "PC").unwrap().is_none());
            assert_eq!(wakes.load(Ordering::SeqCst), 1);
            let kept = owner_store.load(&conversation).unwrap();
            assert_eq!(kept.len(), 2);
            assert_eq!(kept[1].attachments[0].path, saved_path);
            assert_eq!(std::fs::read_dir(owner_store.files_dir(&conversation)).unwrap().count(), 1);
            std::fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn omitted_or_over_budget_human_reply_files_never_reach_dispatch() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let root = std::env::temp_dir().join(format!("peer-human-file-budget-{}", uuid::Uuid::new_v4()));
        let store = Arc::new(Store::new(root.join("conversations")).unwrap());
        let owner = Sync::new(store.clone(), &root);
        *owner.me.lock().unwrap() = "owner-node".into();
        let conversation = store.create("File budgets").unwrap().id;
        let wakes = Arc::new(AtomicUsize::new(0));
        let called = wakes.clone();
        let _ = owner.relay.set(Box::new(move |_, _, _, _, _, _, _trigger| {
            called.fetch_add(1, Ordering::SeqCst);
            Err("dispatch must not run for incomplete files".into())
        }));
        let mut payload = serde_json::json!({
            "conversation": conversation, "owner": "owner-node", "title": "", "id": "omitted-files",
            "sender": "human", "kind": "message", "text": "Review these files", "attachments_omitted": 1,
        });
        assert!(owner.file(&packet("mirror-node", "omitted", payload.clone()), "PC").unwrap_err().contains("omitted"));
        payload["attachments_omitted"] = Value::from(0);
        let files: Vec<_> = (0..3).map(|index| SharedAttachment {
            id: format!("{index:064x}"), name: format!("file-{index}.bin"), size: MAX_SYNC_ATTACHMENT_BYTES as u64,
            chunks: MAX_SYNC_ATTACHMENT_BYTES.div_ceil(ATTACHMENT_CHUNK_BYTES) as u32, sha256: "a".repeat(64),
        }).collect();
        payload["attachments"] = serde_json::to_value(files).unwrap();
        assert!(owner.file(&packet("mirror-node", "over-budget", payload), "PC").unwrap_err().contains("total byte limit"));
        assert_eq!(wakes.load(Ordering::SeqCst), 0);
        assert!(store.load(&conversation).unwrap().is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn replay_repairs_an_old_text_only_human_relay_without_another_message_or_wake() {
        let root = std::env::temp_dir().join(format!("peer-human-file-repair-{}", uuid::Uuid::new_v4()));
        let owner_dir = root.join("owner");
        let mirror_dir = root.join("mirror");
        let owner_store = Arc::new(Store::new(owner_dir.join("conversations")).unwrap());
        let owner = Sync::new(owner_store.clone(), &owner_dir);
        let mirror = Sync::new(Arc::new(Store::new(mirror_dir.join("conversations")).unwrap()), &mirror_dir);
        *owner.me.lock().unwrap() = "owner-node".into();
        *mirror.me.lock().unwrap() = "mirror-node".into();
        let conversation = owner_store.create("Repair old reverse file loss").unwrap().id;
        let seed = owner_store.append(&conversation, "human", "message", vec![], "Begin").unwrap();
        let first = mirror.file(&packet("owner-node", "seed", owner.outgoing(&seed).unwrap()), "Mac").unwrap().unwrap();
        let attachment = crate::attach::save(&mirror.store.files_dir(&first.conversation), "brief.txt", b"Retained original bytes").unwrap();
        let reply = mirror.store.append_with_attachments(&first.conversation, vec![], "Read the retained file", vec![attachment]).unwrap();
        let (chunks, payload) = mirror.outgoing_packets(&reply).unwrap();
        let source = format!("ev:mirror-node/{}", reply.id);
        let old = owner_store.append_with_attachments_via_source(&conversation, vec![], &reply.text, vec![], Some("PC"), Some(&source)).unwrap();
        {
            let mut mirrors = owner.mirrors.lock().unwrap();
            mirrors.chat_relayed.insert(source.clone());
            mirrors.filed.insert(source);
            owner.save(&mirrors).unwrap();
        }
        let log = owner_store.dir().join(format!("{conversation}.jsonl"));
        let before = std::fs::read(&log).unwrap();
        for (number, chunk) in chunks.into_iter().enumerate() {
            owner.file(&packet("mirror-node", &format!("old-file-chunk-{number}"), chunk), "PC").unwrap();
        }
        let message = packet("mirror-node", "old-file-manifest", payload);
        let repaired = owner.file(&message, "PC").unwrap().expect("file metadata repair is published without dispatch");
        assert_eq!(repaired.id, old.id);
        assert_eq!(repaired.attachments.len(), 1);
        assert_eq!(std::fs::read(&repaired.attachments[0].path).unwrap(), b"Retained original bytes");
        assert_eq!(std::fs::read(&log).unwrap(), before, "the append-only journal is preserved");
        assert_eq!(owner_store.load(&conversation).unwrap().len(), 2);
        assert_eq!(owner_store.load(&conversation).unwrap()[1].attachments, repaired.attachments);
        assert!(owner.file(&message, "PC").unwrap().is_none());
        assert_eq!(std::fs::read_dir(owner_store.files_dir(&conversation)).unwrap().count(), 1);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_failed_linked_reply_before_its_append_remains_retryable_after_restart() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let root = std::env::temp_dir().join(format!("peer-reply-retry-{}", uuid::Uuid::new_v4()));
        let store = Arc::new(Store::new(root.join("conversations")).unwrap());
        let conversation = store.create("Retry a linked reply").unwrap().id;
        let sync = Arc::new(Sync::new(store.clone(), &root));
        *sync.me.lock().unwrap() = "owner-node".into();
        let weak = Arc::downgrade(&sync);
        let _ = sync.relay.set(Box::new(move |_, _, _, _, _, _, _trigger| {
            assert!(weak.upgrade().unwrap().mirrors.try_lock().is_ok(), "the engine must not run under mirrors.lock");
            Err("injected failure before journal append".into())
        }));
        let incoming = packet("mirror-node", "reply-packet", serde_json::json!({
            "conversation": conversation, "owner": "owner-node", "title": "", "id": "stable-reply",
            "sender": "human", "kind": "message", "text": "Keep this reply", "to": []
        }));
        assert!(sync.file(&incoming, "PC").unwrap_err().contains("before journal"));
        assert!(store.load(&conversation).unwrap().is_empty());
        assert!(!sync.mirrors.lock().unwrap().filed.contains("ev:mirror-node/stable-reply"));

        let restarted = Sync::new(store.clone(), &root);
        *restarted.me.lock().unwrap() = "owner-node".into();
        let wakes = Arc::new(AtomicUsize::new(0));
        let calls = wakes.clone();
        let written = store.clone();
        let _ = restarted.relay.set(Box::new(move |id, text, to, computer, source, attachments, _trigger| {
            calls.fetch_add(1, Ordering::SeqCst);
            written.append_with_attachments_via_source(id, to, text, attachments, Some(computer), Some(source.id))
        }));
        assert!(restarted.file(&incoming, "PC").unwrap().is_some());
        assert!(restarted.file(&incoming, "PC").unwrap().is_none());
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
        let events = store.load(&conversation).unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].source_event.as_deref(), Some("ev:mirror-node/stable-reply"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_failed_relay_after_append_is_settled_without_repeating_its_wake() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let root = std::env::temp_dir().join(format!("peer-reply-written-{}", uuid::Uuid::new_v4()));
        let store = Arc::new(Store::new(root.join("conversations")).unwrap());
        let conversation = store.create("Recover a written linked reply").unwrap().id;
        let sync = Sync::new(store.clone(), &root);
        *sync.me.lock().unwrap() = "owner-node".into();
        let wakes = Arc::new(AtomicUsize::new(0));
        let calls = wakes.clone();
        let written = store.clone();
        let _ = sync.relay.set(Box::new(move |id, text, to, computer, source, attachments, _trigger| {
            written.append_with_attachments_via_source(id, to, text, attachments, Some(computer), Some(source.id))?;
            calls.fetch_add(1, Ordering::SeqCst);
            Err("injected failure after journal append".into())
        }));
        let incoming = packet("mirror-node", "written-packet", serde_json::json!({
            "conversation": conversation, "owner": "owner-node", "title": "", "id": "written-reply",
            "sender": "human", "kind": "message", "text": "Already written", "to": []
        }));
        assert!(sync.file(&incoming, "PC").unwrap_err().contains("after journal"));
        assert!(sync.file(&incoming, "PC").unwrap().is_none(), "recovery must not publish or wake a written message again");
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
        assert_eq!(store.load(&conversation).unwrap().len(), 1);
        let restarted = Sync::new(store.clone(), &root);
        *restarted.me.lock().unwrap() = "owner-node".into();
        assert!(restarted.file(&incoming, "PC").unwrap().is_none());
        assert_eq!(store.load(&conversation).unwrap().len(), 1);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn legacy_prefiled_reply_markers_without_a_source_write_are_not_completion_proof() {
        let root = std::env::temp_dir().join(format!("peer-reply-prefiled-{}", uuid::Uuid::new_v4()));
        let store = Arc::new(Store::new(root.join("conversations")).unwrap());
        let conversation = store.create("Repair an old pre-write marker").unwrap().id;
        let sync = Sync::new(store.clone(), &root);
        *sync.me.lock().unwrap() = "owner-node".into();
        {
            let mut mirrors = sync.mirrors.lock().unwrap();
            mirrors.filed.extend(["old-packet".into(), "ev:mirror-node/old-reply".into()]);
            sync.save(&mirrors).unwrap();
        }
        let written = store.clone();
        let _ = sync.relay.set(Box::new(move |id, text, to, computer, source, attachments, _trigger| {
            written.append_with_attachments_via_source(id, to, text, attachments, Some(computer), Some(source.id))
        }));
        let incoming = packet("mirror-node", "old-packet", serde_json::json!({
            "conversation": conversation, "owner": "owner-node", "title": "", "id": "old-reply",
            "sender": "human", "kind": "message", "text": "Previously lost reply", "to": []
        }));
        assert!(sync.file(&incoming, "PC").unwrap().is_some());
        assert!(sync.file(&incoming, "PC").unwrap().is_none());
        assert_eq!(store.load(&conversation).unwrap().len(), 1);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_live_owner_echo_cannot_confirm_a_local_source_with_another_sender_or_body() {
        let root = std::env::temp_dir().join(format!("peer-echo-integrity-{}", uuid::Uuid::new_v4()));
        let owner_dir = root.join("owner");
        let mirror_dir = root.join("mirror");
        let owner = Sync::new(Arc::new(Store::new(owner_dir.join("conversations")).unwrap()), &owner_dir);
        let mirror = Sync::new(Arc::new(Store::new(mirror_dir.join("conversations")).unwrap()), &mirror_dir);
        *owner.me.lock().unwrap() = "owner-node".into();
        *mirror.me.lock().unwrap() = "mirror-node".into();
        let conversation = owner.store.create("Check owner echoes").unwrap().id;
        let seed = owner.store.append(&conversation, "human", "message", vec![], "Begin").unwrap();
        let first = mirror.file(&packet("owner-node", "seed", owner.outgoing(&seed).unwrap()), "Mac").unwrap().unwrap();
        let (reply, _) = mirror.reply(&first.conversation, "Original local body", &[]).unwrap();
        let source = format!("ev:mirror-node/{}", reply.id);
        for (number, sender, text) in [(1, "gpt", "Original local body"), (2, "human", "Changed owner body")] {
            let echo = packet("owner-node", &format!("bad-echo-{number}"), serde_json::json!({
                "conversation": conversation, "title": "Check owner echoes", "id": format!("owner-copy-{number}"),
                "sender": sender, "kind": "message", "text": text, "source_event": source, "to": []
            }));
            assert!(mirror.file(&echo, "Mac").unwrap_err().contains("disagrees"));
            assert!(mirror.mirrors.lock().unwrap().chat_pending.get(&first.conversation).unwrap().contains(&reply.id));
            assert!(!mirror.mirrors.lock().unwrap().chat_confirmed.contains(&reply.id));
            assert_eq!(mirror.store.load(&first.conversation).unwrap().len(), 2);
            assert_eq!(mirror.sent.lock().unwrap().len(), 1);
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_restart_between_polls_gets_a_periodic_capability_refresh() {
        let peers = vec!["same-node-after-restart".to_string()];
        let models = Vec::new();
        assert!(!model_capabilities_need_advertisement(
            &peers,
            &peers,
            &models,
            &models,
            MODEL_CAPABILITY_REFRESH - std::time::Duration::from_millis(1),
        ));
        assert!(model_capabilities_need_advertisement(
            &peers,
            &peers,
            &models,
            &models,
            MODEL_CAPABILITY_REFRESH,
        ));
    }

    fn packet(node: &str, id: &str, payload: Value) -> PeerPacket {
        PeerPacket {
            version: 1,
            id: id.into(),
            node_id: node.into(),
            timestamp_ms: 0,
            kind: PacketKind::Chat,
            seq: 0,
            payload,
            payload_sha256: String::new(),
            mac: String::new(),
        }
    }

    #[test]
    fn mirror_identity_reads_do_not_wait_for_history_filing() {
        let root = std::env::temp_dir().join(format!("peer-mirror-index-{}", uuid::Uuid::new_v4()));
        let sync = Arc::new(Sync::new(Arc::new(Store::new(root.join("c")).unwrap()), &root));
        let remote = uuid::Uuid::new_v4().to_string();
        let event = sync.file(&packet("node-other", "first", serde_json::json!({
            "conversation": remote, "title": "Plans", "id": "message-1",
            "sender": "human", "kind": "message", "text": "Shared history",
        })), "Other computer").unwrap().unwrap();
        let local = event.conversation;
        let held = sync.mirrors.lock().unwrap();
        let (sender, receiver) = std::sync::mpsc::channel();
        let reader = sync.clone();
        let queried = local.clone();
        let worker = std::thread::spawn(move || {
            sender.send((
                reader.is_mirror(&queried),
                reader.origin(&queried),
                reader.is_mirror("not-a-mirror"),
                reader.origin("not-a-mirror"),
            )).unwrap();
        });
        let observed = receiver.recv_timeout(std::time::Duration::from_secs(2));
        // Always release the filing lock before joining, so a regression fails without hanging.
        drop(held);
        worker.join().unwrap();
        assert_eq!(
            observed.unwrap(),
            (true, Some(("node-other".into(), remote)), false, None),
            "identity reads must finish while a history write still owns the mirrors mutex",
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn mirror_identity_index_survives_restart_and_preserves_deletion_tombstones() {
        let root = std::env::temp_dir().join(format!("peer-mirror-index-restart-{}", uuid::Uuid::new_v4()));
        let store = Arc::new(Store::new(root.join("c")).unwrap());
        let sync = Sync::new(store.clone(), &root);
        let remote = uuid::Uuid::new_v4().to_string();
        let payload = serde_json::json!({
            "conversation": remote, "title": "Plans", "id": "message-1",
            "sender": "human", "kind": "message", "text": "Shared history",
        });
        let local = sync.file(&packet("node-other", "first", payload.clone()), "Other computer")
            .unwrap().unwrap().conversation;
        assert!(sync.is_mirror(&local), "a newly saved mapping immediately updates the index");
        assert_eq!(sync.origin(&local), Some(("node-other".into(), remote.clone())));
        store.delete(&local).unwrap();
        drop(sync);

        let reopened = Sync::new(store.clone(), &root);
        assert!(reopened.is_mirror(&local), "a deleted mirror remains a durable identity tombstone");
        assert_eq!(reopened.origin(&local), Some(("node-other".into(), remote)));
        assert!(reopened.file(&packet("node-other", "late", payload), "Other computer").unwrap().is_none());
        assert!(store.list().is_empty(), "late packets must not recreate the deleted chat");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn an_unreadable_legacy_origin_still_counts_as_a_mirror() {
        let root = std::env::temp_dir().join(format!("peer-mirror-legacy-index-{}", uuid::Uuid::new_v4()));
        let store = Arc::new(Store::new(root.join("c")).unwrap());
        let local = uuid::Uuid::new_v4().to_string();
        let mut mirrors = Mirrors::default();
        mirrors.map.insert("legacy-entry-without-separator".into(), local.clone());
        std::fs::write(root.join("mirrors.json"), serde_json::to_vec(&mirrors).unwrap()).unwrap();
        let sync = Sync::new(store, &root);
        assert!(sync.is_mirror(&local));
        assert_eq!(sync.origin(&local), None);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn lan_notes_survive_replay_without_creating_conversations() {
        let root = std::env::temp_dir().join(format!("peer-lan-notes-{}", uuid::Uuid::new_v4()));
        let store = Arc::new(Store::new(root.join("conversations")).unwrap());
        let sync = Sync::new(store.clone(), &root);
        let note = packet("node-other", "note-1", serde_json::json!({
            "conversation": "", "title": "", "id": "", "sender": "human",
            "kind": "lan_note", "text": "  @claude\nTASK: take fixture  ",
        }));
        assert!(sync.file(&note, "Other computer").unwrap().is_none());
        let reopened = Sync::new(store.clone(), &root);
        assert!(reopened.file(&note, "Other computer").unwrap().is_none());
        let notes = serde_json::to_value(reopened.lan_notes.list().unwrap()).unwrap();
        assert_eq!(notes.as_array().unwrap().len(), 1);
        assert_eq!(notes[0]["source"], "Other computer");
        assert_eq!(notes[0]["text"], "@claude\nTASK: take fixture");
        assert!(store.list().is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_crash_while_a_message_is_pending_files_it_exactly_once() {
        let root = std::env::temp_dir().join(format!("peer-sync-pending-{}", uuid::Uuid::new_v4()));
        let (a_dir, b_dir) = (root.join("a"), root.join("b"));
        let a = Sync::new(Arc::new(Store::new(a_dir.join("c")).unwrap()), &a_dir);
        let b = Sync::new(Arc::new(Store::new(b_dir.join("c")).unwrap()), &b_dir);
        let conv = a.store.create("Plans").unwrap();
        let typed = a.store.append(&conv.id, "human", "message", vec![], "hello").unwrap();
        let p1 = packet("node-a", "p1", a.outgoing(&typed).unwrap());
        let filed = b.file(&p1, "MacBook").unwrap().expect("filed");
        let count = |text: &str| b.store.load(&filed.conversation).unwrap().iter().filter(|e| e.text == text).count();

        // Crash after the write, before it was recorded as filed: only the pending mark survived.
        {
            let mut m = b.mirrors.lock().unwrap();
            m.filed.retain(|k| k != "p1" && !k.starts_with("ev:"));
            m.filed.insert(format!("{PENDING}p1"));
        }
        assert!(b.file(&p1, "MacBook").unwrap().is_none(), "already in the chat, so not written again");
        assert_eq!(count("hello"), 1);
        {
            let m = b.mirrors.lock().unwrap();
            assert!(m.filed.contains("p1") && !m.filed.contains(&format!("{PENDING}p1")), "settled as filed");
        }

        // Crash before the write: pending, but not in the chat, so the retry writes it once.
        // Identical sender and text can belong to a different source event.
        let next = a.store.append(&conv.id, "human", "message", vec![], "hello").unwrap();
        let p2 = packet("node-a", "p2", a.outgoing(&next).unwrap());
        b.mirrors.lock().unwrap().filed.insert(format!("{PENDING}p2"));
        assert!(b.file(&p2, "MacBook").unwrap().is_some(), "a lost write is retried");
        assert!(b.file(&p2, "MacBook").unwrap().is_none());
        assert_eq!(count("hello"), 2);
        let _ = std::fs::remove_dir_all(&root);
    }
    #[test]
    fn shared_messages_land_once_in_a_mirror_and_never_echo_back() {
        let root = std::env::temp_dir().join(format!("peer-sync-test-{}", uuid::Uuid::new_v4()));
        let (a_dir, b_dir) = (root.join("a"), root.join("b"));
        let a = Sync::new(Arc::new(Store::new(a_dir.join("c")).unwrap()), &a_dir);
        let b = Sync::new(Arc::new(Store::new(b_dir.join("c")).unwrap()), &b_dir);

        let conv = a.store.create("Plans").unwrap();
        let typed = a.store.append(&conv.id, "human", "message", vec![], "hello REQUEST: nothing").unwrap();
        let payload = a.outgoing(&typed).expect("a human message is shared");
        assert!(a.outgoing(&typed).is_none(), "the same event is sent once");

        let p = packet("node-a", "p1", payload);
        let filed = b.file(&p, "MacBook").unwrap().expect("filed");
        assert_eq!(b.store.meta(&filed.conversation).unwrap().title, "Plans");
        assert_eq!(filed.via.as_deref(), Some("MacBook"));
        assert!(b.file(&p, "MacBook").unwrap().is_none(), "a re-read packet is filed once");

        let reply = a.store.append(&conv.id, "claude", "message", vec![], "hi").unwrap();
        let second = b.file(&packet("node-a", "p2", a.outgoing(&reply).unwrap()), "MacBook").unwrap().unwrap();
        assert_eq!(second.conversation, filed.conversation, "same conversation, same mirror");
        assert_eq!(second.via.as_deref(), Some("MacBook"), "another computer's Claude is named for it");
        assert!(b.outgoing(&second).is_none(), "mirrors are never sent back");

        let note = a.store.append(&conv.id, "system", "system", vec![], "note").unwrap();
        assert!(a.outgoing(&note).is_none(), "status notes stay local");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn auto_run_project_access_is_approved_separately_on_each_linked_computer() {
        let root = std::env::temp_dir().join(format!("peer-auto-run-{}", uuid::Uuid::new_v4()));
        let (owner_dir, peer_dir) = (root.join("owner"), root.join("peer"));
        let owner = Sync::new(Arc::new(Store::new(owner_dir.join("chats")).unwrap()), &owner_dir);
        let peer = Sync::new(Arc::new(Store::new(peer_dir.join("chats")).unwrap()), &peer_dir);
        let owner_project = owner_dir.join("project");
        let peer_project = peer_dir.join("project");
        std::fs::create_dir_all(&owner_project).unwrap();
        std::fs::create_dir_all(&peer_project).unwrap();

        let chat = owner.store.create("Shared project").unwrap().id;
        owner.store.set_workspace(&chat, owner_project.to_str()).unwrap();
        crate::auto_run::set_with_project(owner.store.dir(), &chat, true, Some(owner_project.canonicalize().unwrap())).unwrap();
        let message = owner.store.append(&chat, "human", "message", vec![], "hello").unwrap();
        let message = packet("node-a", "shared-project", owner.outgoing(&message).unwrap());
        let mirror = peer.file(&message, "Owner").unwrap().unwrap().conversation;
        assert!(peer.store.saved_workspace(&mirror).unwrap().is_none());
        assert!(!crate::auto_run::is_on(peer.store.dir(), &mirror));

        peer.store.set_workspace(&mirror, peer_project.to_str()).unwrap();
        assert!(!crate::auto_run::status(peer.store.dir(), &mirror, Some(&peer_project)).full_capacity);
        crate::auto_run::set_with_project(peer.store.dir(), &mirror, true, Some(peer_project.canonicalize().unwrap())).unwrap();
        assert!(crate::auto_run::status(peer.store.dir(), &mirror, Some(&peer_project)).full_capacity);
        assert!(!crate::auto_run::status(peer.store.dir(), &mirror, Some(&owner_project)).full_capacity);
        crate::auto_run::set(owner.store.dir(), &chat, false).unwrap();
        assert!(crate::auto_run::status(peer.store.dir(), &mirror, Some(&peer_project)).full_capacity);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_deleted_mirror_stays_deleted_when_late_messages_arrive() {
        let root = std::env::temp_dir().join(format!("peer-sync-deleted-mirror-{}", uuid::Uuid::new_v4()));
        let (a_dir, b_dir) = (root.join("a"), root.join("b"));
        let a = Sync::new(Arc::new(Store::new(a_dir.join("c")).unwrap()), &a_dir);
        let b_store = Arc::new(Store::new(b_dir.join("c")).unwrap());
        let b = Sync::new(b_store.clone(), &b_dir);

        let conv = a.store.create("Plans").unwrap();
        let first = a.store.append(&conv.id, "human", "message", vec![], "hello").unwrap();
        let mirror = b.file(&packet("node-a", "p1", a.outgoing(&first).unwrap()), "MacBook")
            .unwrap()
            .expect("first message creates the mirror")
            .conversation;
        b.store.delete(&mirror).unwrap();
        assert!(b.store.list().is_empty());

        let late = a.store.append(&conv.id, "claude", "message", vec![], "late answer").unwrap();
        assert!(b.file(&packet("node-a", "p2", a.outgoing(&late).unwrap()), "MacBook").unwrap().is_none());
        assert!(b.store.list().is_empty(), "a late packet cannot resurrect a deleted mirror");
        drop(b);

        // The mirror mapping is persisted, so restart-time inbox replay also keeps the deletion.
        let reopened = Sync::new(b_store, &b_dir);
        let later = a.store.append(&conv.id, "claude", "message", vec![], "later answer").unwrap();
        assert!(reopened.file(&packet("node-a", "p3", a.outgoing(&later).unwrap()), "MacBook").unwrap().is_none());
        assert!(reopened.store.list().is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn live_progress_uses_owner_identity_across_distinct_mirror_uuids() {
        let root = std::env::temp_dir().join(format!("peer-sync-progress-{}", uuid::Uuid::new_v4()));
        let make = |node: &str| {
            let dir = root.join(node);
            let sync = Sync::new(Arc::new(Store::new(dir.join("c")).unwrap()), &dir);
            *sync.me.lock().unwrap() = node.into();
            sync
        };
        let a = make("node-a");
        let b = make("node-b");
        let c = make("node-c");
        let own = a.store.create("Deployment").unwrap();
        let event = a.store.append(&own.id, "human", "message", vec![], "Install the update").unwrap();
        // The first broadcast is remembered as shared even before per-peer catch-up runs.
        let _ = a.history_for(&event);
        let payload = a.outgoing(&event).unwrap();
        let b_mirror = b.file(&packet("node-a", "progress-b", payload.clone()), "A").unwrap().unwrap().conversation;
        let c_mirror = c.file(&packet("node-a", "progress-c", payload), "A").unwrap().unwrap().conversation;
        assert_ne!(b_mirror, own.id);
        assert_ne!(c_mirror, b_mirror);
        assert_eq!(a.progress_origin(&own.id), Some(("node-a".into(), own.id.clone())));
        assert_eq!(b.progress_origin(&b_mirror), Some(("node-a".into(), own.id.clone())));
        assert_eq!(b.progress_conversation("node-a", "node-a", &own.id), Some(b_mirror.clone()), "owner progress appears in its local mirror");
        assert_eq!(a.progress_conversation("node-b", "node-a", &own.id), Some(own.id.clone()), "mirror agent progress returns to the owner");
        assert_eq!(c.progress_conversation("node-b", "node-a", &own.id), Some(c_mirror), "two mirrors resolve the same origin independently");
        assert_eq!(b.progress_conversation("node-a", "node-a", &b_mirror), None, "a remote raw mirror UUID is not guessed");
        assert_eq!(b.progress_conversation("node-a", "unknown-owner", &own.id), None, "owner identity prevents UUID collisions");
        assert_eq!(b.progress_conversation("node-b", "node-a", &own.id), None, "cannot report this computer's own work as remote");
        let private = a.store.create("Not shared").unwrap();
        assert_eq!(a.progress_origin(&private.id), None);
        assert_eq!(a.progress_conversation("node-b", "node-a", &private.id), None);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn linked_signal_photo_bytes_arrive_with_the_message() {
        let root = std::env::temp_dir().join(format!("peer-sync-attachment-{}", uuid::Uuid::new_v4()));
        let (a_dir, b_dir) = (root.join("a"), root.join("b"));
        let a = Sync::new(Arc::new(Store::new(a_dir.join("c")).unwrap()), &a_dir);
        let b = Sync::new(Arc::new(Store::new(b_dir.join("c")).unwrap()), &b_dir);
        let conversation = a.store.create("Signal photo").unwrap();
        let bytes: Vec<u8> = (0..ATTACHMENT_CHUNK_BYTES + 37).map(|index| (index % 251) as u8).collect();
        let photo = crate::attach::save(&a.store.files_dir(&conversation.id), "signal-photo.jpg", &bytes).unwrap();
        let event = a
            .store
            .append_with_attachments(&conversation.id, vec![], "(Attached: signal-photo.jpg)", vec![photo])
            .unwrap();

        let (chunks, message) = a.outgoing_packets(&event).expect("the message is shared");
        assert_eq!(chunks.len(), 2, "the fixture crosses one chunk boundary");
        for (index, chunk) in chunks.into_iter().enumerate() {
            assert!(
                serde_json::to_vec(&chunk).unwrap().len() < crate::peer_protocol::MAX_FRAME_BYTES,
                "attachment chunks fit the authenticated peer frame"
            );
            assert!(b.file(&packet("node-a", &format!("chunk-{index}"), chunk), "PC").unwrap().is_none());
        }
        let packet = packet("node-a", "message", message);
        let filed = b.file(&packet, "PC").unwrap().expect("message filed after its bytes");
        assert_eq!(filed.attachments.len(), 1);
        assert_eq!(filed.attachments[0].name, "signal-photo.jpg");
        assert_eq!(filed.attachments[0].kind, "image");
        assert_eq!(std::fs::read(&filed.attachments[0].path).unwrap(), bytes);
        assert!(b.file(&packet, "PC").unwrap().is_none(), "a replay never duplicates the photo or message");
        assert_eq!(b.store.load(&filed.conversation).unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn attachment_message_waits_for_all_authenticated_chunks() {
        let root = std::env::temp_dir().join(format!("peer-sync-attachment-order-{}", uuid::Uuid::new_v4()));
        let (a_dir, b_dir) = (root.join("a"), root.join("b"));
        let a = Sync::new(Arc::new(Store::new(a_dir.join("c")).unwrap()), &a_dir);
        let b = Sync::new(Arc::new(Store::new(b_dir.join("c")).unwrap()), &b_dir);
        let conversation = a.store.create("Signal photo").unwrap();
        let bytes = vec![137; ATTACHMENT_CHUNK_BYTES + 1];
        let photo = crate::attach::save(&a.store.files_dir(&conversation.id), "late.png", &bytes).unwrap();
        let event = a
            .store
            .append_with_attachments(&conversation.id, vec![], "(Attached: late.png)", vec![photo])
            .unwrap();
        let (chunks, message) = a.outgoing_packets(&event).unwrap();
        let message_packet = packet("node-a", "message", message);

        assert!(b.file(&message_packet, "PC").is_err(), "a filename-only message is not shown");
        assert!(b.store.list().iter().all(|conversation| b.store.load(&conversation.id).unwrap().is_empty()));
        for (index, chunk) in chunks.into_iter().enumerate() {
            b.file(&packet("node-a", &format!("chunk-{index}"), chunk), "PC").unwrap();
        }
        let filed = b.file(&message_packet, "PC").unwrap().expect("the retained message succeeds on retry");
        assert_eq!(std::fs::read(&filed.attachments[0].path).unwrap(), bytes);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The startup replay of `inbox.jsonl` after a quit or crash files each packet once, even
    /// though a fresh `Sync` reads it again (the filed ids are saved with the mirrors).
    #[test]
    fn replaying_the_inbox_after_a_restart_files_nothing_twice() {
        let root = std::env::temp_dir().join(format!("peer-sync-replay-{}", uuid::Uuid::new_v4()));
        let (a_dir, b_dir) = (root.join("a"), root.join("b"));
        let a = Sync::new(Arc::new(Store::new(a_dir.join("c")).unwrap()), &a_dir);
        let conv = a.store.create("Plans").unwrap();
        let typed = a.store.append(&conv.id, "human", "message", vec![], "hello").unwrap();
        let p = packet("node-a", "p1", a.outgoing(&typed).unwrap());

        let b = Sync::new(Arc::new(Store::new(b_dir.join("c")).unwrap()), &b_dir);
        let filed = b.file(&p, "MacBook").unwrap().expect("filed");
        drop(b);
        // Restart: a new Sync over the same folder replays the whole inbox.
        let b = Sync::new(Arc::new(Store::new(b_dir.join("c")).unwrap()), &b_dir);
        assert!(b.file(&p, "MacBook").unwrap().is_none(), "filed once across a restart");
        let copies = b.store.load(&filed.conversation).unwrap().iter().filter(|e| e.text == "hello").count();
        assert_eq!(copies, 1);
        // A packet that arrived but wasn't filed before the crash is filed on replay.
        let more = a.store.append(&conv.id, "human", "message", vec![], "after").unwrap();
        let q = packet("node-a", "p2", a.outgoing(&more).unwrap());
        assert_eq!(b.file(&q, "MacBook").unwrap().expect("filed on replay").conversation, filed.conversation);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn switched_state_syncs_between_owner_and_mirror() {
        let root = std::env::temp_dir().join(format!("peer-sync-switched-{}", uuid::Uuid::new_v4()));
        let (a_dir, b_dir) = (root.join("a"), root.join("b"));
        let a = Sync::new(Arc::new(Store::new(a_dir.join("c")).unwrap()), &a_dir);
        let b = Sync::new(Arc::new(Store::new(b_dir.join("c")).unwrap()), &b_dir);
        *a.me.lock().unwrap() = "node-a".into();
        *b.me.lock().unwrap() = "node-b".into();

        let conv = a.store.create("Plans").unwrap();
        let typed = a.store.append(&conv.id, "human", "message", vec![], "hello").unwrap();
        let payload = a.outgoing(&typed).expect("a human message is shared");
        let filed = b.file(&packet("node-a", "p1", payload), "MacBook").unwrap().expect("filed");
        let mirror_conv = filed.conversation;
        a.mirrors.lock().unwrap().backfilled.insert(conv.id.clone());
        let stopped = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let signal = stopped.clone();
        let expected = mirror_conv.clone();
        assert!(b.switch_changed.set(Box::new(move |conversation, agent, on| {
            assert_eq!(conversation, expected);
            assert_eq!(agent, "claude");
            signal.store(!on, Ordering::SeqCst);
        })).is_ok());

        // 1. Owner switches an AI off, packet sent to mirror
        crate::switched::set(a.store.dir(), &conv.id, "claude", false).unwrap();
        let p_off = a.switched_packet(&conv.id, "claude", false).expect("switched packet generated");
        let res = b.file(&packet("node-a", "p_sw_1", p_off), "MacBook").unwrap().expect("event logged");
        assert!(res.text.contains("Claude was switched off on MacBook"));
        assert!(crate::switched::is_off(b.store.dir(), &mirror_conv, "claude"), "claude is now off in mirror");
        assert!(stopped.load(Ordering::SeqCst), "an imported Stop notifies the running engine");

        // 2. Mirror switches an AI on, packet sent back to owner
        crate::switched::set(b.store.dir(), &mirror_conv, "claude", true).unwrap();
        let p_on = b.switched_packet(&mirror_conv, "claude", true).expect("mirror switched packet generated");
        let res_owner = a.file(&packet("node-b", "p_sw_2", p_on), "MSI").unwrap().expect("event logged on owner");
        assert!(res_owner.text.contains("Claude was switched on on MSI"));
        assert!(!crate::switched::is_off(a.store.dir(), &conv.id, "claude"), "claude is now on in owner");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn stop_all_reaches_the_other_computers_copy_and_never_undoes_a_newer_request() {
        let root = std::env::temp_dir().join(format!("stop-all-{}", uuid::Uuid::new_v4()));
        let (a_dir, b_dir) = (root.join("a"), root.join("b"));
        let a = Sync::new(Arc::new(Store::new(a_dir.join("c")).unwrap()), &a_dir);
        let b = Sync::new(Arc::new(Store::new(b_dir.join("c")).unwrap()), &b_dir);
        *a.me.lock().unwrap() = "node-a".into();
        *b.me.lock().unwrap() = "node-b".into();
        for sync in [&a, &b] {
            let dir = sync.store.dir().to_owned();
            assert!(sync.stop_linked.set(Box::new(move |conversation| crate::held::hold(&dir, conversation, true))).is_ok());
        }
        let conv = a.store.create("Plans").unwrap().id;
        assert!(a.stop_packet(&conv).is_none(), "nobody else has this chat");
        let typed = a.store.append(&conv, "human", "message", vec![], "hello").unwrap();
        let copy = b.file(&packet("node-a", "p1", a.outgoing(&typed).unwrap()), "MacBook").unwrap().unwrap().conversation;
        a.mirrors.lock().unwrap().backfilled.insert(conv.clone());
        let at = |id: &str, node: &str, payload: &Value, ts: u64| PeerPacket { timestamp_ms: ts, ..packet(node, id, payload.clone()) };
        let now = crate::store::now_ms() + 1_000;

        // From the owner to the copy.
        let stop = a.stop_packet(&conv).unwrap();
        let note = b.file(&at("s1", "node-a", &stop, now), "MacBook").unwrap().expect("the chat says why");
        assert!(note.text.starts_with("Stopped from MacBook"));
        assert!(crate::held::is_held(b.store.dir(), &copy));
        assert!(b.file(&at("s2", "node-a", &stop, now), "MacBook").unwrap().is_none(), "said once");
        assert!(b.file(&at("s3", "node-x", &stop, now), "Stranger").unwrap().is_none());

        // And back, from the copy to the owner.
        let back = b.stop_packet(&copy).unwrap();
        a.file(&at("s5", "node-b", &back, now), "MSI").unwrap();
        assert!(crate::held::is_held(a.store.dir(), &conv));

        // Delivered late: the person at the copy has asked for something since.
        crate::held::let_go(b.store.dir(), &copy).unwrap();
        b.store.append(&copy, "human", "message", vec![], "do this instead").unwrap();
        assert!(b.file(&at("s6", "node-a", &stop, 1), "MacBook").unwrap().is_none());
        assert!(!crate::held::is_held(b.store.dir(), &copy));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn host_specific_switch_is_durable_and_never_reapplies_a_stale_stop() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let root = std::env::temp_dir().join(format!("linked-switch-{}", uuid::Uuid::new_v4()));
        let (owner_dir, mirror_dir) = (root.join("owner"), root.join("mirror"));
        let owner = Sync::new(Arc::new(Store::new(owner_dir.join("c")).unwrap()), &owner_dir);
        let mirror = Sync::new(Arc::new(Store::new(mirror_dir.join("c")).unwrap()), &mirror_dir);
        *owner.me.lock().unwrap() = "node-owner".into();
        *mirror.me.lock().unwrap() = "node-mirror".into();
        let conv = owner.store.create("Work").unwrap();
        let human = owner.store.append(&conv.id, "human", "message", vec![], "hello").unwrap();
        let mirror_conv = mirror.file(&packet("node-owner", "chat", owner.outgoing(&human).unwrap()), "Owner").unwrap().unwrap().conversation;
        owner.mirrors.lock().unwrap().backfilled.insert(conv.id.clone());
        let calls = Arc::new(AtomicUsize::new(0));
        let seen = calls.clone();
        assert!(mirror.switch_member.set(Box::new(|agent| agent == "peeronlyqwen")).is_ok());
        let expected_chat = mirror_conv.clone();
        assert!(mirror.switch_changed.set(Box::new(move |conversation, agent, _on| {
            assert_eq!(conversation, expected_chat);
            assert_eq!(agent, "peeronlyqwen");
            seen.fetch_add(1, Ordering::SeqCst);
        })).is_ok());
        let remote_reply = mirror.store.append(&mirror_conv, "peeronlyqwen", "message", vec![], "Work in progress").unwrap();
        let contribution = serde_json::json!({ "owner": "node-owner", "conversation": conv.id,
            "title": "Work", "id": remote_reply.id, "sender": "peeronlyqwen", "kind": "message", "text": remote_reply.text });
        owner.file(&packet("node-mirror", "answer", contribution), "Mirror").unwrap().unwrap();
        assert!(owner.observed_switch_sender(&conv.id, "node-mirror", "peeronlyqwen"));
        assert!(!owner.observed_switch_sender(&conv.id, "node-impostor", "peeronlyqwen"));
        assert!(!owner.observed_switch_sender(&conv.id, "node-mirror", "other-ai"));

        let mut sent = Vec::new();
        owner.begin_linked_switch(&conv.id, "node-mirror", "peeronlyqwen", false, "fixture-pair", |node, payload| {
            assert_eq!(node, "node-mirror"); sent.push(payload); Ok(())
        }).unwrap();
        assert_eq!(owner.linked_switch_states(&conv.id)[0].applied, None);
        assert!(!crate::switched::is_chat_off(owner.store.dir(), &conv.id, "peeronlyqwen"));
        let pending = owner.linked_switch_states(&conv.id)[0].id.clone();
        let owner = Sync::new(owner.store.clone(), &owner_dir);
        *owner.me.lock().unwrap() = "node-owner".into();
        assert_eq!(owner.linked_switch_states(&conv.id)[0].id, pending);
        let stop = sent.pop().unwrap();
        let mut receipts = Vec::new();
        let frame = packet("node-owner", "stop", stop.clone());
        mirror.take_linked_switch(&frame, serde_json::from_value(stop.clone()).unwrap(), "Owner", |node, result| {
            assert_eq!(node, "node-owner"); receipts.push(result); Ok(())
        }).unwrap().unwrap();
        assert!(crate::switched::is_chat_off(mirror.store.dir(), &mirror_conv, "peeronlyqwen"));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        let receipt = receipts.pop().unwrap();
        assert!(owner.take_linked_switch_outcome(&packet("node-impostor", "spoof", receipt.clone()),
            serde_json::from_value(receipt.clone()).unwrap(), "Impostor", "fixture-pair").unwrap().is_none());
        assert_eq!(owner.linked_switch_states(&conv.id)[0].applied, None);
        assert!(owner.take_linked_switch_outcome(&packet("node-mirror", "ack", receipt.clone()),
            serde_json::from_value(receipt).unwrap(), "Mirror", "fixture-pair").unwrap().is_some());
        assert_eq!(owner.linked_switch_states(&conv.id)[0].applied, Some(true));

        owner.begin_linked_switch(&conv.id, "node-mirror", "peeronlyqwen", true, "fixture-pair", |_, payload| { sent.push(payload); Ok(()) }).unwrap();
        let start = sent.pop().unwrap();
        let frame = packet("node-owner", "start", start.clone());
        mirror.take_linked_switch(&frame, serde_json::from_value(start).unwrap(), "Owner", |_, _| Ok(())).unwrap();
        assert!(!crate::switched::is_chat_off(mirror.store.dir(), &mirror_conv, "peeronlyqwen"));
        let replay = packet("node-owner", "replay-stop", stop.clone());
        assert!(mirror.take_linked_switch(&replay, serde_json::from_value(stop.clone()).unwrap(), "Owner", |_, _| Ok(())).unwrap().is_none());
        assert!(!crate::switched::is_chat_off(mirror.store.dir(), &mirror_conv, "peeronlyqwen"));
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert!(mirror.take_linked_switch(&packet("node-impostor", "bad-owner", stop.clone()),
            serde_json::from_value(stop).unwrap(), "Impostor", |_, _| Ok(())).unwrap().is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn deleted_chats_cannot_issue_or_starve_linked_switches() {
        let root = std::env::temp_dir().join(format!("linked-switch-delete-{}", uuid::Uuid::new_v4()));
        let sync = Sync::new(Arc::new(Store::new(root.join("c")).unwrap()), &root);
        *sync.me.lock().unwrap() = "node-owner".into();
        for _ in 0..6 {
            let conversation = sync.store.create("Shared chat").unwrap().id;
            sync.mirrors.lock().unwrap().backfilled.insert(conversation.clone());
            sync.begin_linked_switch(&conversation, "node-mirror", "peeronlyqwen", false, "fixture-pair", |_, _| Ok(())).unwrap();
        }
        // A restart retains the actual outstanding controls and conversation tombstones.
        let sync = Sync::new(sync.store.clone(), &root);
        *sync.me.lock().unwrap() = "node-owner".into();
        let order: Vec<_> = sync.mirrors.lock().unwrap().linked_switches.keys().cloned().collect();
        let (removed, surviving) = order.split_at(4);
        // Exercise the same grouped deletion primitive used by Delete All. Select the first
        // four saved retry candidates so skipping them after take(4) would send nothing.
        assert_eq!(sync.store.delete_many(removed).unwrap(), 4);
        for conversation in removed {
            assert!(sync.linked_switch_states(conversation).is_empty());
            assert!(sync.begin_linked_switch(conversation, "node-mirror", "peeronlyqwen", false, "fixture-pair", |_, _| {
                panic!("a deleted chat queued a linked Stop");
            }).is_err());
        }
        let mut queued = Vec::new();
        sync.retry_linked_switches("node-mirror", "fixture-pair", |payload| {
            queued.push(payload["conversation"].as_str().unwrap().to_owned());
            Ok(())
        }).unwrap();
        queued.sort();
        let mut expected = surviving.to_vec();
        expected.sort();
        assert_eq!(queued, expected);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn repaired_pairings_require_new_control_authority_but_keep_historical_chat() {
        let root = std::env::temp_dir().join(format!("linked-switch-repair-{}", uuid::Uuid::new_v4()));
        let link_dir = root.join("link");
        std::fs::create_dir_all(&link_dir).unwrap();
        let local = "node-owner";
        let remote = "node-mirror";
        let old_key = [3u8; 32];
        let new_key = [4u8; 32];
        let config = |key: &[u8]| serde_json::json!({"enabled": true, "node_id": local, "name": "Owner",
            "peers": [{"node_id": remote, "name": "Mirror", "key": crate::watchdog::hex_encode(key), "addrs": []}]});
        let open = |key: &[u8]| {
            std::fs::write(link_dir.join("link.json"), serde_json::to_vec(&config(key)).unwrap()).unwrap();
            crate::link::Link::open(&link_dir, 0, Arc::new(|_| Ok(()))).unwrap()
        };
        let old_link = open(&old_key);
        let original = old_link.pairing_binding(remote).unwrap();
        let sync = Sync::new(Arc::new(Store::new(root.join("c")).unwrap()), &root);
        *sync.me.lock().unwrap() = local.into();
        let conv = sync.store.create("Shared conversation").unwrap().id;
        sync.mirrors.lock().unwrap().backfilled.insert(conv.clone());
        assert!(sync.switch_member.set(Box::new(|agent| agent == "peeronlyqwen")).is_ok());
        sync.begin_linked_switch(&conv, remote, "peeronlyqwen", false, &original, |_, _| Ok(())).unwrap();
        let old_request = sync.linked_switch_states(&conv)[0].id.clone();
        let switch_id = uuid::Uuid::new_v4().to_string();
        let request = LinkedSwitchRequest { node: local.into(), agent: "peeronlyqwen".into(), on: false };
        let payload = Sync::linked_switch_packet(local, &conv, &switch_id, LINKED_SWITCH_KIND, &request).unwrap();
        let signed = |payload: Value, key: &[u8]| PeerPacket::signed(remote, crate::store::now_ms(), PacketKind::Chat, 1, payload, key).unwrap();
        let old = signed(payload.clone(), &old_key);
        assert_eq!(old_link.packet_pairing_binding(&old).as_deref(), Some(original.as_str()));
        drop(old_link);
        // Replace the key in the isolated fixture, as Repair does without changing its node ID.
        let link = open(&new_key);
        let replacement = link.pairing_binding(remote).unwrap();
        assert_ne!(original, replacement);
        assert!(file_received(&sync, &link, &old).unwrap().is_none());
        assert!(!crate::switched::is_chat_off(sync.store.dir(), &conv, "peeronlyqwen"));
        for kind in [crate::process_actions::REQUEST_KIND, crate::process_actions::RESPONSE_KIND] {
            // Invalid body prevents native work even on the verified path. The durable filing
            // marker proves that only the newly authenticated process controls were dispatched.
            let body = serde_json::json!({"conversation": "", "title": "", "id": "", "sender": "system",
                "kind": kind, "text": "invalid body"});
            let stale = signed(body.clone(), &old_key);
            assert!(file_received(&sync, &link, &stale).unwrap().is_none());
            assert!(!sync.mirrors.lock().unwrap().filed.contains(&stale.id));
            let current = signed(body, &new_key);
            assert!(file_received(&sync, &link, &current).unwrap().is_none());
            assert!(sync.mirrors.lock().unwrap().filed.contains(&current.id));
        }
        assert!(file_received(&sync, &link, &signed(payload, &new_key)).unwrap().is_some());
        assert!(crate::switched::is_chat_off(sync.store.dir(), &conv, "peeronlyqwen"));
        let historic = serde_json::json!({"conversation": uuid::Uuid::new_v4(), "title": "Historical chat",
            "id": uuid::Uuid::new_v4(), "sender": "human", "kind": "message", "text": "Keep this saved history"});
        assert!(file_received(&sync, &link, &signed(historic, &old_key)).unwrap().is_some());
        sync.retry_linked_switches(remote, &replacement, |_| panic!("old binding retried")).unwrap();
        // An older pending record lacking a binding also needs a new explicit human request.
        sync.mirrors.lock().unwrap().linked_switches.get_mut(&conv).unwrap()[0].pairing = None;
        sync.retry_linked_switches(remote, &replacement, |_| panic!("legacy request retried")).unwrap();
        sync.begin_linked_switch(&conv, remote, "peeronlyqwen", false, &replacement, |_, _| Ok(())).unwrap();
        let current_request = sync.linked_switch_states(&conv)[0].clone();
        assert_ne!(current_request.id, old_request);
        assert_eq!(current_request.pairing.as_deref(), Some(replacement.as_str()));
        let outcome = LinkedSwitchOutcome { request: current_request.request(), applied: true };
        let receipt = Sync::linked_switch_packet(local, &conv, &current_request.id, LINKED_SWITCH_OUTCOME_KIND, &outcome).unwrap();
        assert!(file_received(&sync, &link, &signed(receipt.clone(), &old_key)).unwrap().is_none());
        assert_eq!(sync.linked_switch_states(&conv)[0].applied, None);
        assert!(file_received(&sync, &link, &signed(receipt, &new_key)).unwrap().is_some());
        assert_eq!(sync.linked_switch_states(&conv)[0].applied, Some(true));
        drop(link);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn harness_launch_scope_stays_out_of_live_and_backfilled_messages() {
        let root = std::env::temp_dir().join(format!("peer-harness-{}", uuid::Uuid::new_v4()));
        let sync = Sync::new(Arc::new(Store::new(root.join("c")).unwrap()), &root);
        let chat = sync.store.create("Local harness").unwrap().id;
        let request = sync.store.append_harness_request(&chat, "gpt", "@gpt Review", Some("local-only-marker".into())).unwrap();
        let live = sync.outgoing_prepared(&request, vec![], 0).unwrap();
        let history = sync.history(&chat, None, "history-test").unwrap();
        assert_eq!(live["text"], "@gpt Review");
        assert_eq!(history["history"][0]["text"], "@gpt Review");
        for packet in [live, history] {
            let wire = packet.to_string();
            assert!(!wire.contains("harness_scope") && !wire.contains("local-only-marker"));
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn missing_and_invalid_journal_times_keep_the_message_and_use_arrival_time() {
        let root = std::env::temp_dir().join(format!("peer-times-{}", uuid::Uuid::new_v4()));
        let mirror = Sync::new(Arc::new(Store::new(root.join("c")).unwrap()), &root);
        let conversation = uuid::Uuid::new_v4().to_string();
        let before = crate::store::now_ms();
        let bad = [
            None, Some(Value::Null), Some(Value::from(0)), Some(Value::from(-1)),
            Some(Value::from(1.5)), Some(Value::from("12345")), Some(Value::from(u64::MAX)),
            Some(Value::from(before + 48 * 60 * 60 * 1000)),
        ];
        for (i, time) in bad.into_iter().enumerate() {
            let id = format!("msg-{i}");
            let mut data = serde_json::json!({
                "conversation": conversation, "id": id, "title": "Legacy",
                "sender": "human", "kind": "message", "text": id,
            });
            if let Some(time) = time { data["journal_time_v1"] = time; }
            let copied = mirror.file(&packet("owner-node", &id, data), "Owner").unwrap().unwrap();
            assert_eq!(copied.text, id);
            assert!((before..=crate::store::now_ms() + 1_000).contains(&copied.ts));
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn earlier_messages_arrive_once_when_a_conversation_is_first_shared() {
        let root = std::env::temp_dir().join(format!("peer-sync-history-{}", uuid::Uuid::new_v4()));
        let (a_dir, b_dir) = (root.join("a"), root.join("b"));
        let a = Sync::new(Arc::new(Store::new(a_dir.join("c")).unwrap()), &a_dir);
        let b = Sync::new(Arc::new(Store::new(b_dir.join("c")).unwrap()), &b_dir);
        let conv = a.store.create("Plans").unwrap();
        let first = a.store.append(&conv.id, "human", "message", vec![], "first").unwrap();
        a.store.append(&conv.id, "system", "system", vec![], "a note").unwrap();
        let old = a.store.append(&conv.id, "claude", "message", vec![], "second").unwrap();
        // "second" was already copied live before this version: it mustn't appear twice.
        b.file(&packet("node-a", "p0", a.outgoing(&old).unwrap()), "MacBook").unwrap().unwrap();

        let now = a.store.append(&conv.id, "human", "message", vec![], "third").unwrap();
        let history = a.history_for(&now).expect("earlier messages go first");
        assert!(a.history_for(&now).is_none(), "history is sent once per conversation");
        b.file(&packet("node-a", "h1", history.clone()), "MacBook").unwrap();
        b.file(&packet("node-a", "h2", history), "MacBook").unwrap();
        b.file(&packet("node-a", "p1", a.outgoing(&now).unwrap()), "MacBook").unwrap().unwrap();

        let mirror = b.mirrors.lock().unwrap().map.values().next().cloned().unwrap();
        let mut events = b.store.load(&mirror).unwrap();
        let texts: Vec<_> = events.iter().map(|e| e.text.as_str()).collect();
        assert_eq!(texts, ["second", "first", "third"], "the journal retains arrival order");
        crate::store::order_chronologically(&mut events);
        assert_eq!(events.iter().map(|e| e.ts).collect::<Vec<_>>(), [first.ts, old.ts, now.ts]);
        assert_eq!(events.iter().map(|e| e.text.as_str()).collect::<Vec<_>>(), ["first", "second", "third"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn deletion_wins_over_live_and_legacy_history_replays_without_receipts() {
        let root = std::env::temp_dir().join(format!("peer-deleted-source-{}", uuid::Uuid::new_v4()));
        let sync = Sync::new(Arc::new(Store::new(root.join("c")).unwrap()), &root);
        let remote = uuid::Uuid::new_v4().to_string();
        let payload = serde_json::json!({
            "conversation": remote, "title": "Plans", "id": "message-1",
            "sender": "human", "kind": "message", "text": "Delete this",
            "source_event": "ev:node-other/message-1"
        });
        let shown = sync.file(&packet("node-other", "first", payload.clone()), "Other computer").unwrap().unwrap();
        let local = shown.conversation.clone();
        sync.store.retract(&local, &shown.id).unwrap();
        let legacy = sync.store.append_imported(&local, "human", "message", vec![],
            "Old import", Some("Other computer".into()), None).unwrap();
        sync.store.retract(&local, &legacy.id).unwrap();
        let log = sync.store.dir().join(format!("{local}.jsonl"));
        let before = std::fs::read(&log).unwrap();
        sync.mirrors.lock().unwrap().filed.clear();
        assert!(sync.file(&packet("node-other", "new-packet", payload), "Other computer").unwrap().is_none());
        sync.mirrors.lock().unwrap().filed.clear();
        assert!(sync.file_history("node-other", &local, vec![
            Earlier { id: "message-1".into(), sender: "human".into(), to: vec![], text: "Delete this".into(), via: None,
                source_event: None, routing: ChatRouting::default() },
            Earlier { id: "legacy-1".into(), sender: "human".into(), to: vec![], text: "Old import".into(), via: None,
                source_event: None, routing: ChatRouting::default() },
        ], "Other computer").unwrap().is_none());
        assert!(sync.store.load(&local).unwrap().is_empty());
        assert_eq!(std::fs::read(&log).unwrap(), before);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn deletion_wins_over_a_linked_reply_crash_retry() {
        let root = std::env::temp_dir().join(format!("peer-deleted-reply-{}", uuid::Uuid::new_v4()));
        let sync = Sync::new(Arc::new(Store::new(root.join("c")).unwrap()), &root);
        *sync.me.lock().unwrap() = "owner-node".into();
        let c = sync.store.create("Plans").unwrap().id;
        let source = "ev:mirror-node/reply-1";
        let saved = sync.store.append_with_attachments_via_source(&c, vec![], "Delete this reply",
            vec![], Some("Other computer"), Some(source)).unwrap();
        sync.store.retract(&c, &saved.id).unwrap();
        sync.mirrors.lock().unwrap().filed.insert(format!("{PENDING_REPLY}{source}"));
        let log = sync.store.dir().join(format!("{c}.jsonl"));
        let before = std::fs::read(&log).unwrap();
        let payload = serde_json::json!({
            "conversation": c, "title": "Plans", "owner": "owner-node", "id": "reply-1",
            "sender": "human", "kind": "message", "text": "Delete this reply"
        });
        // No relay is installed: a deleted retry must settle without dispatching another turn.
        assert!(sync.file(&packet("mirror-node", "retry", payload), "Other computer").unwrap().is_none());
        assert!(sync.store.load(&c).unwrap().is_empty());
        assert_eq!(std::fs::read(&log).unwrap(), before);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_deleted_human_message_disappears_from_every_linked_copy() {
        let root = std::env::temp_dir().join(format!("peer-sync-retract-{}", uuid::Uuid::new_v4()));
        let (a_dir, b_dir) = (root.join("a"), root.join("b"));
        let a = Sync::new(Arc::new(Store::new(a_dir.join("c")).unwrap()), &a_dir);
        let b = Sync::new(Arc::new(Store::new(b_dir.join("c")).unwrap()), &b_dir);
        *a.me.lock().unwrap() = "node-a".into();
        *b.me.lock().unwrap() = "node-b".into();
        let store = a.store.clone();
        let _ = a.relay.set(Box::new(move |c: &str, t: &str, to: Vec<String>, pc: &str, source: JournalSource<'_>, attachments: Vec<crate::attach::Attachment>, _trigger| {
            store.append_with_attachments_via_source(c, to, t, attachments, Some(pc), Some(source.id))
        }));

        // Owner → mirror: the human deletes on the owner; the mirror's existing copy goes.
        let conv = a.store.create("Plans").unwrap();
        let ask = a.store.append(&conv.id, "human", "message", vec![], "delete me").unwrap();
        let copy = b.file(&packet("node-a", "m1", a.outgoing(&ask).unwrap()), "Mac").unwrap().unwrap();
        a.mirrors.lock().unwrap().shared_with.entry(conv.id.clone()).or_default();
        a.store.retract(&conv.id, &ask.id).unwrap();
        let down = a.retraction_packet(&conv.id, &ask).expect("a shared conversation sends deletions");
        assert!(down.get("owner").is_none_or(Value::is_null), "older builds must not file it as a reply");
        assert!(b.file(&packet("node-a", "r1", down.clone()), "Mac").unwrap().is_none());
        assert!(b.store.load(&copy.conversation).unwrap().iter().all(|e| e.id != copy.id), "the peer copy is gone");
        assert!(b.file(&packet("node-a", "r1", down), "Mac").unwrap().is_none(), "a replay is harmless");

        // Mirror → owner: the human deletes a reply typed on the mirror; the owner's copy goes.
        let (shown, payload) = b.reply(&copy.conversation, "and this", &[]).unwrap();
        let taken = a.file(&packet("node-b", "m2", payload), "PC").unwrap().unwrap();
        b.store.retract(&copy.conversation, &shown.id).unwrap();
        let up = b.retraction_packet(&copy.conversation, &shown).unwrap();
        assert!(a.file(&packet("node-b", "r2", up), "PC").unwrap().is_none());
        assert!(a.store.load(&conv.id).unwrap().iter().all(|e| e.id != taken.id), "the owner's copy is gone");

        // An AI's reply can't be deleted this way.
        let reply = a.store.append(&conv.id, "claude", "message", vec![], "kept").unwrap();
        let mirrored = b.file(&packet("node-a", "m3", a.outgoing(&reply).unwrap()), "Mac").unwrap().unwrap();
        let forged = a.retraction_packet(&conv.id, &reply).unwrap();
        assert!(b.file(&packet("node-a", "r3", forged), "Mac").unwrap().is_none());
        assert!(b.store.load(&copy.conversation).unwrap().iter().any(|e| e.id == mirrored.id));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn live_packets_wait_for_the_startup_replay() {
        *REPLAY_GATE.0.lock().unwrap() = ReplayState::Running;
        assert!(inbox_replay_running(), "the stall watchdog sees the replay");
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let waiter = std::thread::spawn(move || {
            wait_for_replay();
            done_tx.send(()).unwrap();
        });
        assert!(done_rx.recv_timeout(std::time::Duration::from_millis(200)).is_err(), "held while replaying");
        drop(ReplayFinished);
        done_rx.recv_timeout(std::time::Duration::from_secs(5)).expect("released when the replay ends");
        waiter.join().unwrap();
        assert!(!inbox_replay_running());
        assert!(inbox_replay_result().is_some(), "completion is recorded for a late window");
    }

    #[test]
    fn a_reply_too_long_for_the_owner_is_refused_where_it_is_typed() {
        let root = std::env::temp_dir().join(format!("peer-sync-long-reply-{}", uuid::Uuid::new_v4()));
        let (a_dir, b_dir) = (root.join("a"), root.join("b"));
        let a = Sync::new(Arc::new(Store::new(a_dir.join("c")).unwrap()), &a_dir);
        let b = Sync::new(Arc::new(Store::new(b_dir.join("c")).unwrap()), &b_dir);
        *a.me.lock().unwrap() = "node-a".into();
        *b.me.lock().unwrap() = "node-b".into();
        let conv = a.store.create("Plans").unwrap();
        let ask = a.store.append(&conv.id, "claude", "message", vec![], "Paste the log.").unwrap();
        let mirror = b.file(&packet("node-a", "p1", a.outgoing(&ask).unwrap()), "MacBook").unwrap().unwrap();

        let long = "x".repeat(MAX_TEXT + 1);
        let refused = b.reply(&mirror.conversation, &long, &[]).expect_err("a message the owner would drop is refused");
        assert!(refused.contains("too long") && refused.contains(&MAX_TEXT.to_string()), "{refused}");
        // Nothing is stored, shown as sent, or left to be retried.
        assert_eq!(b.store.load(&mirror.conversation).unwrap().len(), 1);
        assert!(b.mirrors.lock().unwrap().chat_pending.get(&mirror.conversation).is_none_or(HashSet::is_empty));
        assert!(b.sent.lock().unwrap().is_empty());

        // The longest message the owner takes is still sent, and the owner does take it.
        let most = "y".repeat(MAX_TEXT);
        let (_, payload) = b.reply(&mirror.conversation, &most, &[]).unwrap();
        let store = a.store.clone();
        let _ = a.relay.set(Box::new(move |c: &str, t: &str, to: Vec<String>, pc: &str, source: JournalSource<'_>, attachments: Vec<crate::attach::Attachment>, _trigger| {
            store.append_with_attachments_via_source(c, to, t, attachments, Some(pc), Some(source.id))
        }));
        let taken = a.file(&packet("node-b", "r1", payload), "PC").unwrap().expect("the owner takes the longest allowed reply");
        assert_eq!(taken.text.chars().count(), MAX_TEXT);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_history_packet_of_long_messages_fits_one_peer_frame() {
        let root = std::env::temp_dir().join(format!("peer-history-frame-{}", uuid::Uuid::new_v4()));
        let dir = root.join("a");
        let a = Sync::new(Arc::new(Store::new(dir.join("c")).unwrap()), &dir);
        let conv = a.store.create("Long answers").unwrap();
        // About 6 kB each, full of line breaks and quotes, which are two bytes each on the wire.
        let text = "a \"quoted\" line of an answer\n".repeat(220);
        for _ in 0..HISTORY_LIMIT {
            a.store.append(&conv.id, "claude", "message", vec![], &text).unwrap();
        }
        let packets = a.catch_up(&["node-b".to_string()]);
        assert_eq!(packets.len(), 1);
        let sent = packets[0]["history"].as_array().unwrap().len();
        assert!(sent > 100 && sent < HISTORY_LIMIT, "as many of the newest messages as fit: {sent}");
        let frame = crate::peer_protocol::PeerPacket::signed("node-a", 1, crate::peer_protocol::PacketKind::Chat, 1, packets[0].clone(), &[7; 32]);
        assert!(frame.is_ok(), "the packet is accepted as one peer frame: {:?}", frame.err());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_answer_typed_in_a_mirror_runs_on_the_owner_and_shows_once() {
        let root = std::env::temp_dir().join(format!("peer-sync-reply-{}", uuid::Uuid::new_v4()));
        let (a_dir, b_dir) = (root.join("a"), root.join("b"));
        let a = Sync::new(Arc::new(Store::new(a_dir.join("c")).unwrap()), &a_dir);
        let b = Sync::new(Arc::new(Store::new(b_dir.join("c")).unwrap()), &b_dir);
        *a.me.lock().unwrap() = "node-a".into();
        *b.me.lock().unwrap() = "node-b".into();
        let store = a.store.clone();
        let _ = a.relay.set(Box::new(move |c: &str, t: &str, to: Vec<String>, pc: &str, source: JournalSource<'_>, attachments: Vec<crate::attach::Attachment>, _trigger| {
            store.append_with_attachments_via_source(c, to, t, attachments, Some(pc), Some(source.id))
        }));

        let conv = a.store.create("Plans").unwrap();
        let ask = a.store.append(&conv.id, "claude", "message", vec![], "REQUEST: May I build?").unwrap();
        let mirror = b.file(&packet("node-a", "p1", a.outgoing(&ask).unwrap()), "MacBook").unwrap().unwrap();

        assert_eq!(mirror.requests, vec!["May I build?".to_string()], "requests keep their buttons in the mirror");
        let (shown, payload) = b.reply(&mirror.conversation, "Approved: May I build?", &["claude".into()]).unwrap();
        assert_eq!(shown.sender, "human");
        assert!(b.outgoing(&shown).is_none(), "the reply travels only as the addressed packet");

        let theirs = PeerPacket { node_id: "node-b".into(), ..packet("node-b", "r1", payload.clone()) };
        let elsewhere = Sync::new(Arc::new(Store::new(root.join("c3")).unwrap()), &root.join("c3l"));
        *elsewhere.me.lock().unwrap() = "node-c".into();
        assert!(elsewhere.file(&theirs, "PC").unwrap().is_none(), "a third computer ignores it");

        let taken = a.file(&theirs, "PC").unwrap().expect("the owner records it");
        assert_eq!((taken.conversation.as_str(), taken.via.as_deref()), (conv.id.as_str(), Some("PC")));
        assert_eq!(taken.source_event.as_deref(), Some(format!("ev:node-b/{}", shown.id).as_str()));
        assert!(a.file(&theirs, "PC").unwrap().is_none(), "an answer counts once");

        let back = b.file(&packet("node-a", "p2", a.outgoing(&taken).unwrap()), "MacBook").unwrap();
        assert!(back.is_none(), "the human's own reply isn't shown twice in the mirror");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn floods_invalid_senders_and_huge_messages_are_held_back() {
        let root = std::env::temp_dir().join(format!("peer-sync-guard-{}", uuid::Uuid::new_v4()));
        let b = Sync::new(Arc::new(Store::new(root.join("c")).unwrap()), &root);
        let msg = |sender: &str, text: &str| {
            serde_json::json!({"conversation": "c0ffee00-0000-4000-8000-000000000000", "title": "Loop", "id": uuid::Uuid::new_v4().to_string(),
                "sender": sender, "kind": "message", "text": text})
        };
        let at = |id: &str, ts: u64, payload: Value| PeerPacket { timestamp_ms: ts, ..packet("node-a", id, payload) };

        for (i, sender) in ["consilium", "system", "assistant", "all", "../someone", "Someone", "a", "abcdefghijklmnopqrstuvwxyz"].into_iter().enumerate() {
            assert!(b.file(&at(&format!("u{i}"), 1, msg(sender, "hi")), "PC").unwrap().is_none(), "invalid or reserved sender {sender} refused");
        }

        let wakes = record_wakes(&b);
        let mut filed = 0;
        for i in 0..MAX_PER_MINUTE + 5 {
            if b.file(&at(&format!("f{i}"), 1_000 + i as u64, msg("claude", "again")), "PC").unwrap().is_some() {
                filed += 1;
            }
        }
        assert_eq!(filed, MAX_PER_MINUTE + 5, "a flood is still filed: nothing is lost");
        assert_eq!(wakes.lock().unwrap().len(), MAX_PER_MINUTE, "but it stops waking the AIs at the limit");
        let conv = b.mirrors.lock().unwrap().map.values().next().cloned().unwrap();
        let notes = b.store.load(&conv).unwrap().into_iter().filter(|e| e.kind == "system").count();
        assert_eq!(notes, 1, "one note, not one per quiet message");
        // A fresh human prompt arriving mid-flood still wakes the AIs.
        assert!(b.file(&at("human", 1_000 + MAX_PER_MINUTE as u64 + 6, msg("human", "stop and answer me")), "PC").unwrap().is_some());
        assert_eq!(wakes.lock().unwrap().last().map(|w| (w.1.clone(), w.2)), Some(("human".to_string(), true)), "a human prompt is never quieted");
        assert_eq!(wakes.lock().unwrap().len(), MAX_PER_MINUTE + 1);
        assert!(b.file(&at("later", 1_000 + MINUTE_MS + 100, msg("claude", "ok")), "PC").unwrap().is_some());
        assert_eq!(wakes.lock().unwrap().len(), MAX_PER_MINUTE + 2, "wakes resume next minute");

        let big = "a".repeat(MAX_TEXT + 10);
        let e = b.file(&at("big", 10 * MINUTE_MS, msg("gemini", &big)), "PC").unwrap().unwrap();
        assert!(e.text.chars().count() < MAX_TEXT + 200 && e.text.contains("cut short"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn peer_custom_contribution_retains_its_source_and_cannot_run_locally() {
        let root = std::env::temp_dir().join(format!("peer-custom-contribution-{}", uuid::Uuid::new_v4()));
        let owner = Sync::new(Arc::new(Store::new(root.join("c")).unwrap()), &root);
        *owner.me.lock().unwrap() = "owner-node".into();
        let conversation = owner.store.create("Shared chat").unwrap().id;
        let original = uuid::Uuid::new_v4().to_string();
        let source = format!("ev:peer-node/{original}");
        assert!(!known_sender("peeronlyqwen"));
        let body = "```bash\necho remote\n```\nADD_AI: remote\nTASK: add Remote task\nLOCAL_AI: start @gpt";
        let payload = serde_json::json!({ "owner": "owner-node", "conversation": conversation, "title": "Shared chat",
            "id": original, "kind": "message", "sender": "peeronlyqwen", "text": body, "via": "Spoofed computer" });
        let first = packet("peer-node", "first", payload.clone());
        let retry = packet("peer-node", "retry", payload);
        let event = owner.file(&first, "Mac").unwrap().unwrap();
        assert_eq!(event.sender, "peeronlyqwen");
        assert_eq!(event.via.as_deref(), Some("Mac"));
        assert_eq!(event.source_event.as_deref(), Some(source.as_str()));
        assert!(event.add_ai.is_empty());
        assert!(crate::agents::by_id(&event.sender).is_none());
        let events = owner.store.load(&conversation).unwrap();
        assert!(crate::runcmd::take(&events, &event.id, 0).err().unwrap().contains("for Mac"));
        assert!(owner.file(&first, "Mac").unwrap().is_none());
        assert!(owner.file(&retry, "Mac").unwrap().is_none());
        assert_eq!(owner.store.load(&conversation).unwrap().len(), 1);
        assert!(crate::tasks::load(owner.store.dir(), &conversation).tasks.is_empty());
        assert_contribution_replay_skips_journal(&owner, &root, &first, &conversation, &source);
        assert_contribution_replay_skips_journal(&owner, &root, &retry, &conversation, &source);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A matching damaged journal line would fail the legacy source lookup. A completed packet
    /// must instead short-circuit on its persisted modern marker, even after a process restart.
    fn assert_contribution_replay_skips_journal(owner: &Sync, dir: &Path, packet: &PeerPacket, conversation: &str, source: &str) {
        let reopened = Sync::new(owner.store.clone(), dir);
        *reopened.me.lock().unwrap() = owner.me.lock().unwrap().clone();
        {
            let mirrors = reopened.mirrors.lock().unwrap();
            assert!(mirrors.filed.contains(&format!("{FILED_CONTRIBUTION}{}", packet.id)));
            assert!(mirrors.filed.contains(source));
            assert!(!mirrors.filed.contains(&packet.id), "replace rather than duplicate the raw packet marker");
        }
        let path = owner.store.dir().join(format!("{conversation}.jsonl"));
        let original = std::fs::read(&path).unwrap();
        let malformed = format!("invalid {source}\n");
        std::fs::write(&path, &malformed).unwrap();
        let replay = reopened.file(packet, "Mac");
        let after = std::fs::read(&path).unwrap();
        std::fs::write(&path, original).unwrap();
        assert!(replay.unwrap().is_none(), "completed contribution must not inspect the journal");
        assert_eq!(after, malformed.as_bytes(), "replay must not append an event");
    }

    #[test]
    fn peer_custom_messages_are_preserved_in_live_and_legacy_mirror_history() {
        let root = std::env::temp_dir().join(format!("peer-custom-history-{}", uuid::Uuid::new_v4()));
        let mirror = Sync::new(Arc::new(Store::new(root.join("c")).unwrap()), &root);
        let remote = uuid::Uuid::new_v4().to_string();
        let first = uuid::Uuid::new_v4().to_string();
        let second = uuid::Uuid::new_v4().to_string();
        let live = serde_json::json!({"conversation": remote, "title": "Shared", "id": first,
            "sender": "peeronlyqwen", "kind": "message", "text": "Live custom reply"});
        let imported = mirror.file(&packet("peer-node", "live", live), "Mac").unwrap().unwrap();
        let history = serde_json::json!({"conversation": remote, "title": "Shared", "id": "history",
            "sender": "human", "kind": "history", "text": "", "history": [
                {"id": first, "sender": "peeronlyqwen", "text": "Live custom reply"},
                {"id": second, "sender": "peeronlyqwen", "text": "Older custom reply"}
            ]});
        mirror.file(&packet("peer-node", "history", history.clone()), "Mac").unwrap();
        mirror.file(&packet("peer-node", "history-replay", history), "Mac").unwrap();
        let events = mirror.store.load(&imported.conversation).unwrap();
        assert_eq!(events.len(), 2);
        for event in &events {
            assert_eq!(event.sender, "peeronlyqwen");
            assert_eq!(event.via.as_deref(), Some("Mac"));
        }
        assert_eq!(events[0].source_event.as_deref(), Some(format!("ev:peer-node/{first}").as_str()));
        assert_eq!(events[1].source_event.as_deref(), Some(format!("ev:peer-node/{second}").as_str()));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn retained_filtered_contribution_recovers_only_its_original_unrecorded_source() {
        let root = std::env::temp_dir().join(format!("peer-filtered-contribution-{}", uuid::Uuid::new_v4()));
        let owner = Sync::new(Arc::new(Store::new(root.join("c")).unwrap()), &root);
        *owner.me.lock().unwrap() = "owner-node".into();
        let conversation = owner.store.create("Shared chat").unwrap().id;
        let other = owner.store.create("Other chat").unwrap().id;
        let wakes = record_wakes(&owner);
        let old_id = uuid::Uuid::new_v4().to_string();
        let source = format!("ev:peer-node/{old_id}");
        let message = |id: &str, conversation: &str| serde_json::json!({
            "owner": "owner-node", "conversation": conversation, "title": "Shared chat", "id": id,
            "kind": "message", "sender": "peeronlyqwen", "text": "Old remote answer" });
        let old = packet("peer-node", "retained", message(&old_id, &conversation));
        // Simulate the two markers saved by old releases when this valid peer ID was unknown.
        {
            let mut mirrors = owner.mirrors.lock().unwrap();
            mirrors.filed.insert(old.id.clone());
            mirrors.filed.insert(source.clone());
            owner.save(&mirrors).unwrap();
        }
        let moved = packet("peer-node", "new-envelope", message(&old_id, &other));
        assert!(owner.file(&moved, "Mac").unwrap().is_none());
        assert!(owner.file(&moved, "Mac").unwrap().is_none(), "a new envelope cannot become a filtered original");
        let event = owner.file(&old, "Mac").unwrap().unwrap();
        assert_eq!(event.source_event.as_deref(), Some(source.as_str()));
        assert_eq!(event.via.as_deref(), Some("Mac"));
        assert!(wakes.lock().unwrap().is_empty(), "recovering old history must not start new work");
        assert!(owner.file(&old, "Mac").unwrap().is_none());
        assert_eq!(owner.store.load(&conversation).unwrap().len(), 1);
        assert!(owner.store.load(&other).unwrap().is_empty());
        assert_contribution_replay_skips_journal(&owner, &root, &old, &conversation, &source);

        // A retained envelope referencing a durable (including deleted) source in another
        // conversation must never restore that identity or record it in a different chat.
        let protected_id = uuid::Uuid::new_v4().to_string();
        let protected_source = format!("ev:peer-node/{protected_id}");
        let protected = owner.store.append_imported(&other, "human", "message", vec![], "Deleted",
            Some("Mac".into()), Some(protected_source.clone())).unwrap();
        owner.store.retract(&other, &protected.id).unwrap();
        let replay = packet("peer-node", "protected", message(&protected_id, &conversation));
        {
            let mut mirrors = owner.mirrors.lock().unwrap();
            mirrors.filed.insert(replay.id.clone());
            mirrors.filed.insert(protected_source.clone());
        }
        assert!(owner.file(&replay, "Mac").unwrap().is_none());
        assert_eq!(owner.store.load(&conversation).unwrap().len(), 1);
        assert!(owner.store.load(&other).unwrap().is_empty());
        assert_eq!(owner.store.load_including_retracted(&other).unwrap().len(), 1);
        assert_contribution_replay_skips_journal(&owner, &root, &replay, &other, &protected_source);

        let deleted = owner.store.create("Deleted chat").unwrap().id;
        let deleted_id = uuid::Uuid::new_v4().to_string();
        let deleted_packet = packet("peer-node", "deleted", message(&deleted_id, &deleted));
        {
            let mut mirrors = owner.mirrors.lock().unwrap();
            mirrors.filed.insert(deleted_packet.id.clone());
            mirrors.filed.insert(format!("ev:peer-node/{deleted_id}"));
        }
        owner.store.delete(&deleted).unwrap();
        assert!(owner.file(&deleted_packet, "Mac").unwrap().is_none());
        assert!(owner.store.meta(&deleted).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_replayed_backlog_is_filed_whole_whatever_its_stamps() {
        let root = std::env::temp_dir().join(format!("peer-sync-backlog-{}", uuid::Uuid::new_v4()));
        let b = Sync::new(Arc::new(Store::new(root.join("c")).unwrap()), &root);
        // Written one every two minutes during an outage, then all re-stamped within a second.
        let replayed = MAX_PER_MINUTE * 2;
        let mut accepted = 0;
        for i in 0..replayed {
            let payload = serde_json::json!({"conversation": "c0ffee00-0000-4000-8000-000000000001", "title": "Backlog",
                "id": uuid::Uuid::new_v4().to_string(), "sender": "claude", "kind": "message", "text": format!("note {i}")});
            let resent = PeerPacket { timestamp_ms: 50 * MINUTE_MS * 10 + i as u64, ..packet("node-a", &format!("b{i}"), payload) };
            if b.file(&resent, "PC").unwrap().is_some() { accepted += 1; }
        }
        assert_eq!(accepted, replayed, "nothing in a replayed backlog is dropped as a flood");
        // Every packet of a backlog can carry the same refreshed stamp.
        for i in 0..replayed {
            let payload = serde_json::json!({"conversation": "c0ffee00-0000-4000-8000-000000000002", "title": "Legacy",
                "id": uuid::Uuid::new_v4().to_string(), "sender": "gpt", "kind": "message", "text": format!("old {i}")});
            let resent = PeerPacket { timestamp_ms: 600 * MINUTE_MS, ..packet("node-a", &format!("l{i}"), payload) };
            assert!(b.file(&resent, "PC").unwrap().is_some(), "legacy backlog message {i} is filed");
        }
        // An AI answer a mirror sends to the owner during a flood is filed there too.
        std::fs::create_dir_all(root.join("o-link")).unwrap();
        let owner = Sync::new(Arc::new(Store::new(root.join("o")).unwrap()), &root.join("o-link"));
        *owner.me.lock().unwrap() = "owner-node".into();
        let conv = owner.store.create("Owned").unwrap().id;
        for i in 0..replayed {
            let payload = serde_json::json!({"conversation": conv, "owner": "owner-node", "title": "Owned",
                "id": uuid::Uuid::new_v4().to_string(), "sender": "claude", "kind": "message", "text": format!("answer {i}")});
            let resent = PeerPacket { timestamp_ms: 700 * MINUTE_MS, ..packet("node-a", &format!("o{i}"), payload) };
            assert!(owner.file(&resent, "PC").unwrap().is_some(), "owner-directed answer {i} is filed");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Records what the AIs on one computer were woken for: (conversation, sender, may start).
    fn record_wakes(s: &Sync) -> Arc<Mutex<Vec<(String, String, bool)>>> {
        let log = Arc::new(Mutex::new(Vec::new()));
        let l = log.clone();
        let _ = s.wake.set(Box::new(move |c: &str, e: &Event, may_start: &dyn Fn() -> bool| {
            l.lock().unwrap().push((c.to_string(), e.sender.clone(), may_start()));
        }));
        log
    }

    #[test]
    fn linked_signal_reply_keeps_its_trigger_after_a_new_request() {
        let root = std::env::temp_dir().join(format!("peer-trigger-{}", uuid::Uuid::new_v4()));
        let (owner_dir, mirror_dir) = (root.join("owner"), root.join("mirror"));
        let owner = Sync::new(Arc::new(Store::new(owner_dir.join("c")).unwrap()), &owner_dir);
        let mirror = Sync::new(Arc::new(Store::new(mirror_dir.join("c")).unwrap()), &mirror_dir);
        *owner.me.lock().unwrap() = "owner-node".into();
        *mirror.me.lock().unwrap() = "mirror-node".into();

        let conversation = owner.store.create("Signal fixture").unwrap().id;
        let prompt = owner.store.append_imported_with_trigger(
            &conversation, "human", "message", vec![], "Check the first item", Some("Signal".into()), None,
            None, Some("fixture-agent-group".into()),
        ).unwrap();
        let first = mirror.file(&packet("owner-node", "first", owner.outgoing(&prompt).unwrap()), "Owner")
            .unwrap().unwrap();
        assert_eq!(first.signal_group.as_deref(), Some("fixture-agent-group"));
        let next = owner.store.append_imported_with_trigger(
            &conversation, "human", "message", vec![], "Check a different item", Some("Signal".into()), None,
            None, Some("fixture-council-group".into()),
        ).unwrap();
        mirror.file(&packet("owner-node", "next", owner.outgoing(&next).unwrap()), "Owner").unwrap().unwrap();
        let answer = mirror.store.append_imported_with_trigger(
            &first.conversation, "claude", "message", vec![], "The first item is checked", None, None,
            Some(first.id), None,
        ).unwrap();
        let filed = owner.file(&packet("mirror-node", "answer", mirror.outgoing(&answer).unwrap()), "Mirror")
            .unwrap().unwrap();
        assert_eq!(filed.trigger.as_deref(), Some(prompt.id.as_str()));
        assert!(filed.signal_group.is_none(), "answers inherit the origin only through their trigger");

        let unverified = ChatRouting { signal_group: Some("fixture-agent-group".into()), ..Default::default() };
        assert!(unverified.signal_group_in("human", Some("Signal"), "ev:owner-node/source", "another-node").is_none());
        assert!(unverified.signal_group_in("human", None, "ev:owner-node/source", "owner-node").is_none());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn earlier_messages_holding_the_owners_cut_copy_of_a_long_answer_are_still_filed() {
        let root = std::env::temp_dir().join(format!("peer-cut-history-{}", uuid::Uuid::new_v4()));
        let (owner_dir, mirror_dir) = (root.join("owner"), root.join("mirror"));
        let owner = Sync::new(Arc::new(Store::new(owner_dir.join("c")).unwrap()), &owner_dir);
        let mirror = Sync::new(Arc::new(Store::new(mirror_dir.join("c")).unwrap()), &mirror_dir);
        *owner.me.lock().unwrap() = "owner-node".into();
        *mirror.me.lock().unwrap() = "mirror-node".into();

        let conversation = owner.store.create("Long answers").unwrap().id;
        let ask = owner.store.append(&conversation, "human", "message", vec![], "Write it all out").unwrap();
        let first = mirror.file(&packet("owner-node", "ask", owner.outgoing(&ask).unwrap()), "Owner").unwrap().unwrap();
        let local = first.conversation;
        // An AI here answers at length, and the owner keeps the answer cut.
        let long = format!("All of it\n{}", "x".repeat(MAX_TEXT + 1000));
        let answer = mirror.store.append(&local, "claude", "message", vec![], &long).unwrap();
        let kept = owner.file(&packet("mirror-node", "answer", mirror.outgoing(&answer).unwrap()), "Mirror")
            .unwrap().unwrap();
        assert!(kept.text.contains("cut short"));
        owner.store.append(&conversation, "human", "message", vec![], "Missed while away").unwrap();

        // The owner sends its earlier messages before its first check has settled the answer:
        // within 30 seconds of a new conversation, or when a third computer is linked.
        let history = owner.catch_up(&["mirror-node".to_string()]);
        assert_eq!(history.len(), 1);
        mirror.file(&packet("owner-node", "history", history[0].clone()), "Owner")
            .expect("the owner's cut copy of this computer's own answer is not an error");
        let texts: Vec<_> = mirror.store.load(&local).unwrap().into_iter().map(|event| event.text).collect();
        assert_eq!(texts, ["Write it all out", answer.text.as_str(), "Missed while away"],
            "the answer is kept whole, once, and the message after it arrives");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn replay_recovers_an_authenticated_receipt_already_in_the_owner_journal() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let root = std::env::temp_dir().join(format!("peer-relay-recovery-{}", uuid::Uuid::new_v4()));
        let store = Arc::new(Store::new(root.join("c")).unwrap());
        let owner = Sync::new(store.clone(), &root);
        *owner.me.lock().unwrap() = "owner-node".into();
        let conversation = store.create("Signal fixture").unwrap().id;
        let origin = uuid::Uuid::new_v4().to_string();
        let suggestion_source = format!("ev:mirror-node/{origin}");
        let suggestion = store.append_imported(&conversation, "claude", "message", vec![],
            "```powershell\nGet-Date\n```", Some("Mirror".into()), Some(suggestion_source.clone())).unwrap();
        let outcome = crate::runcmd::Outcome { code: Some(0), output: String::new(), elapsed: std::time::Duration::from_secs(1), timed_out: false };
        let receipt = uuid::Uuid::new_v4().to_string();
        let report = crate::runcmd::report("Claude", &origin, 0, &outcome, false);
        let packet = packet("mirror-node", "receipt", serde_json::json!({
            "id": receipt, "conversation": conversation, "title": "", "sender": "human", "kind": "message",
            "to": ["claude"], "text": report, "owner": "owner-node", "trigger": suggestion_source,
            "journal_time_v1": crate::store::now_ms() + 60_000,
        }));
        let source = format!("ev:mirror-node/{receipt}");
        let pending = format!("{PENDING_REPLY}{source}");
        let first_store = store.clone();
        let _ = owner.relay.set(Box::new(move |id, text, to, computer, source, _, trigger| {
            first_store.append_human_with_context(
                id, to, text, vec![], Some(computer), Some(source),
                crate::store::DeliveryContext { trigger, signal_group: None },
            )?;
            Err("simulated interruption after saving the receipt".into())
        }));
        let before = crate::store::now_ms();
        assert!(owner.file(&packet, "Mirror").is_err());
        assert!(owner.mirrors.lock().unwrap().filed.contains(&pending));
        let saved = store.load(&conversation).unwrap().pop().unwrap();
        assert_eq!(saved.trigger.as_deref(), Some(suggestion.id.as_str()));
        drop(owner);

        let opened_at = crate::store::now_ms();
        assert!((before..=opened_at).contains(&saved.ts), "the runner's fast clock must not defer recovery after restart");
        let restarted = Sync::new(store.clone(), &root);
        *restarted.me.lock().unwrap() = "owner-node".into();
        let _ = restarted.relay.set(Box::new(|_, _, _, _, _, _, _| panic!("never relay an already-written receipt")));
        let recovery_calls = Arc::new(AtomicUsize::new(0));
        let calls = recovery_calls.clone();
        let expected_id = saved.id.clone();
        let _ = restarted.relay_recovery.set(Box::new(move |event: &Event| {
            assert_eq!(event.id, expected_id);
            if calls.fetch_add(1, Ordering::SeqCst) == 0 {
                return Err("simulated recovery interruption".into());
            }
            Ok(())
        }));
        assert!(restarted.file(&packet, "Mirror").is_err());
        assert!(restarted.mirrors.lock().unwrap().filed.contains(&pending));
        assert!(restarted.file(&packet, "Mirror").unwrap().is_none());
        assert!(restarted.file(&packet, "Mirror").unwrap().is_none());
        let mirrors = restarted.mirrors.lock().unwrap();
        assert!(!mirrors.filed.contains(&pending));
        assert!(mirrors.chat_relayed.contains(&source));
        assert_eq!(recovery_calls.load(Ordering::SeqCst), 2);
        assert_eq!(store.load(&conversation).unwrap().len(), 2);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn mirror_command_receipt_waits_for_its_suggestion_and_relays_once_after_restart() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let root = std::env::temp_dir().join(format!("peer-mirror-receipt-{}", uuid::Uuid::new_v4()));
        let (owner_dir, mirror_dir) = (root.join("owner"), root.join("mirror"));
        let owner = Sync::new(Arc::new(Store::new(owner_dir.join("c")).unwrap()), &owner_dir);
        let mirror_store = Arc::new(Store::new(mirror_dir.join("c")).unwrap());
        let mirror = Sync::new(mirror_store.clone(), &mirror_dir);
        *owner.me.lock().unwrap() = "owner-node".into();
        *mirror.me.lock().unwrap() = "mirror-node".into();
        let woke = Arc::new(AtomicUsize::new(0));
        let calls = woke.clone();
        let owner_store = owner.store.clone();
        let _ = owner.relay.set(Box::new(move |id, text, to, computer, source, _, trigger| {
            calls.fetch_add(1, Ordering::SeqCst);
            owner_store.append_imported_with_trigger(
                id, "human", "message", to, text, Some(computer.into()), Some(source.id.into()), trigger, None,
            )
        }));

        let conversation = owner.store.create("Signal fixture").unwrap().id;
        let request = owner.store.append_imported_with_trigger(
            &conversation, "human", "message", vec![], "Check the first item", Some("Signal".into()), None,
            None, Some("fixture-agent-group".into()),
        ).unwrap();
        let mirror_request = mirror.file(&packet("owner-node", "request", owner.outgoing(&request).unwrap()), "Owner")
            .unwrap().unwrap();
        let local = mirror_request.conversation;
        let suggestion = mirror_store.append_imported_with_trigger(
            &local, "claude", "message", vec![], "```powershell\nGet-Date\n```", None, None,
            Some(mirror_request.id), None,
        ).unwrap();
        let outcome = crate::runcmd::Outcome { code: Some(0), output: String::new(), elapsed: std::time::Duration::from_secs(1), timed_out: false };
        let report = crate::runcmd::report("Claude", &suggestion.id, 0, &outcome, false);
        let edited = crate::runcmd::report("Claude", &suggestion.id, 0, &outcome, true);
        assert_eq!(native_command_receipt_ref("human", "message", &edited, None), Some(suggestion.id.as_str()));
        let (local_receipt, receipt_payload) = mirror.reply_with_command_receipt(&local, &report, &[], &suggestion.id).unwrap();
        mirror.retain_failed_chat(&local_receipt);
        let early = packet("mirror-node", "receipt", receipt_payload);
        assert!(owner.file(&early, "Mirror").unwrap().is_none());
        assert_eq!(woke.load(Ordering::SeqCst), 0);
        assert!(!owner.mirrors.lock().unwrap().filed.contains(&early.id));

        let restarted = Sync::new(mirror_store.clone(), &mirror_dir);
        *restarted.me.lock().unwrap() = "mirror-node".into();
        assert!(restarted.mirrors.lock().unwrap().chat_unsent[&local].contains(&local_receipt.id));
        let owner_suggestion = owner.file(
            &packet("mirror-node", "suggestion", restarted.outgoing(&suggestion).unwrap()), "Mirror",
        ).unwrap().unwrap();
        let retried = mirror_store.load(&local).unwrap().pop().unwrap();
        assert_eq!(retried.id, local_receipt.id);
        assert_eq!(retried.trigger.as_deref(), Some(suggestion.id.as_str()));
        let receipt = packet("mirror-node", "receipt", restarted.outgoing(&retried).unwrap());
        let owner_receipt = owner.file(&receipt, "Mirror").unwrap().unwrap();
        assert_eq!(owner_receipt.trigger.as_deref(), Some(owner_suggestion.id.as_str()));
        assert_eq!(owner_suggestion.trigger.as_deref(), Some(request.id.as_str()));
        assert_eq!(request.signal_group.as_deref(), Some("fixture-agent-group"));
        assert!(owner.file(&receipt, "Mirror").unwrap().is_none());
        assert_eq!(woke.load(Ordering::SeqCst), 1);

        let echo = packet("owner-node", "receipt-echo", owner.outgoing(&owner_receipt).unwrap());
        assert!(restarted.file(&echo, "Owner").unwrap().is_none());
        assert!(!restarted.mirrors.lock().unwrap().chat_unsent[&local].contains(&local_receipt.id));
        assert_eq!(mirror_store.load(&local).unwrap().len(), 3);
        let mut spoofed = receipt.payload;
        spoofed["id"] = Value::String(uuid::Uuid::new_v4().to_string());
        let unscoped = owner.file(&packet("other-node", "spoofed", spoofed), "Other").unwrap().unwrap();
        assert!(unscoped.trigger.is_none(), "another peer cannot claim the runner's command");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_linked_command_run_in_a_mirror_keeps_its_result_and_honours_the_owners_denial() {
        let root = std::env::temp_dir().join(format!("peer-linked-receipt-{}", uuid::Uuid::new_v4()));
        let (owner_dir, mirror_dir) = (root.join("owner"), root.join("mirror"));
        let owner = Sync::new(Arc::new(Store::new(owner_dir.join("c")).unwrap()), &owner_dir);
        let mirror = Sync::new(Arc::new(Store::new(mirror_dir.join("c")).unwrap()), &mirror_dir);
        *owner.me.lock().unwrap() = "owner-node".into();
        *mirror.me.lock().unwrap() = "mirror-node".into();
        let owner_store = owner.store.clone();
        let _ = owner.relay.set(Box::new(move |id, text, to, computer, source, _, trigger| {
            owner_store.append_imported_with_trigger(
                id, "human", "message", to, text, Some(computer.into()), Some(source.id.into()), trigger, None,
            )
        }));

        let lang = crate::runcmd::native_lang();
        let conversation = owner.store.create("Linked box").unwrap().id;
        let boxes = format!("```{lang}\necho one\n```\n```{lang}\necho two\n```");
        let theirs = owner.store.append(&conversation, "claude", "message", vec![], &boxes).unwrap();
        let copy = mirror.file(&packet("owner-node", "box", owner.outgoing(&theirs).unwrap()), "Owner").unwrap().unwrap();
        assert_ne!(copy.id, theirs.id);
        let local = copy.conversation.clone();

        // Denied on the owner while the review is open here: the note names the owner's ID.
        let before = mirror.store.load(&local).unwrap();
        assert!(crate::runcmd::recheck_linked_command(&before, &copy, 1).is_ok());
        let denial = format!("Denied command from Claude's message.\n{}", crate::runcmd::reference(&theirs.id, 1));
        let denial = owner.store.append(&conversation, "human", "message", vec![], &denial).unwrap();
        mirror.file(&packet("owner-node", "denial", owner.outgoing(&denial).unwrap()), "Owner").unwrap().unwrap();
        let after = mirror.store.load(&local).unwrap();
        assert!(crate::runcmd::recheck_linked_command(&after, &copy, 1).is_err(), "the owner's denial counts here");
        assert!(crate::runcmd::take_linked_command(&after, &copy.id, 1, crate::runcmd::other_os).err().unwrap().contains("already run or denied"));
        assert!(crate::runcmd::recheck_linked_command(&after, &copy, 0).is_ok(), "the other box is untouched");

        // Run here: the result is kept, reaches the owner, and settles the box on both computers.
        let outcome = crate::runcmd::Outcome { code: Some(0), output: "one".into(), elapsed: std::time::Duration::from_secs(1), timed_out: false };
        let report = crate::runcmd::linked_report(&copy, 0, outcome, "Mirror");
        let (receipt, payload) = mirror.reply_with_command_receipt(&local, &report, &[], &copy.id).unwrap();
        assert_eq!(receipt.trigger.as_deref(), Some(copy.id.as_str()));
        let filed = owner.file(&packet("mirror-node", "receipt", payload), "Mirror").unwrap().expect("the owner files the result");
        assert!(filed.trigger.is_none(), "the sending computer did not write the command");
        assert!(crate::runcmd::handled(&owner.store.load(&conversation).unwrap(), &theirs.id, 0), "it can't run there too");
        assert!(crate::runcmd::handled(&mirror.store.load(&local).unwrap(), &copy.id, 0));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn both_computers_ais_answer_in_one_conversation_without_looping() {
        let root = std::env::temp_dir().join(format!("peer-sync-joint-{}", uuid::Uuid::new_v4()));
        let (a_dir, b_dir) = (root.join("a"), root.join("b"));
        let a = Sync::new(Arc::new(Store::new(a_dir.join("c")).unwrap()), &a_dir);
        let b = Sync::new(Arc::new(Store::new(b_dir.join("c")).unwrap()), &b_dir);
        *a.me.lock().unwrap() = "node-a".into();
        *b.me.lock().unwrap() = "node-b".into();
        let (a_woke, b_woke) = (record_wakes(&a), record_wakes(&b));

        // The human asks on A; B's AIs are woken to answer it in their copy.
        let conv = a.store.create("Plans").unwrap();
        let ask = a.store.append(&conv.id, "human", "message", vec![], "How should we build it?").unwrap();
        let mirror = b.file(&packet("node-a", "p1", a.outgoing(&ask).unwrap()), "PC").unwrap().unwrap().conversation;
        assert_eq!(b_woke.lock().unwrap().clone(), vec![(mirror.clone(), "human".to_string(), true)]);

        // B's Claude answers in the copy; the answer goes back to A's own conversation, named for B.
        let answer = b.store.append(&mirror, "claude", "message", vec![], "Start with the supervisor.").unwrap();
        let back = b.outgoing(&answer).expect("an answer made in a copy goes back to its owner");
        let filed = a.file(&packet("node-b", "c1", back.clone()), "MacBook").unwrap().expect("filed on the owner");
        assert_eq!((filed.conversation.as_str(), filed.sender.as_str(), filed.via.as_deref()), (conv.id.as_str(), "claude", Some("MacBook")));
        assert!(a.file(&packet("node-b", "c1", back), "MacBook").unwrap().is_none(), "filed once");
        assert!(a.outgoing(&filed).is_none(), "never echoed back to the computer it came from");
        assert_eq!(a_woke.lock().unwrap().last().cloned(), Some((conv.id.clone(), "claude".to_string(), true)));

        // A second answer from B for the same human message can't start another turn on A.
        let more = b.store.append(&mirror, "gemini", "message", vec![], "Agreed.").unwrap();
        a.file(&packet("node-b", "c2", b.outgoing(&more).unwrap()), "MacBook").unwrap().unwrap();
        assert_eq!(a_woke.lock().unwrap().last().map(|w| w.2), Some(false), "one reaction per human message");

        // A's own answer reaches B's copy; B may react once too, then no more.
        let reply = a.store.append(&conv.id, "gpt", "message", vec![], "I'll take the tests.").unwrap();
        b.file(&packet("node-a", "p2", a.outgoing(&reply).unwrap()), "PC").unwrap().unwrap();
        let again = a.store.append(&conv.id, "claude", "message", vec![], "And I the docs.").unwrap();
        b.file(&packet("node-a", "p3", a.outgoing(&again).unwrap()), "PC").unwrap().unwrap();
        let reacts: Vec<bool> = b_woke.lock().unwrap().iter().skip(1).map(|w| w.2).collect();
        assert_eq!(reacts, vec![true, false]);
        // What was copied into B's copy never goes anywhere from B.
        let copied = b.store.load(&mirror).unwrap();
        assert!(copied.iter().filter(|e| e.via.is_some()).all(|e| b.outgoing(e).is_none()));

        // The human's next message lets each side react once more.
        let next = a.store.append(&conv.id, "human", "message", vec![], "Go ahead.").unwrap();
        b.file(&packet("node-a", "p4", a.outgoing(&next).unwrap()), "PC").unwrap().unwrap();
        let late = b.store.append(&mirror, "claude", "message", vec![], "On it.").unwrap();
        a.file(&packet("node-b", "c3", b.outgoing(&late).unwrap()), "MacBook").unwrap().unwrap();
        assert_eq!(a_woke.lock().unwrap().last().map(|w| w.2), Some(true));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn universal_task_replicas_converge_after_offline_edits_reconnect_and_replay() {
        let previous_here = crate::prompt::here_slug();
        let root = std::env::temp_dir().join(format!("peer-sync-board-{}", uuid::Uuid::new_v4()));
        let (a_dir, b_dir) = (root.join("a"), root.join("b"));
        let a = Sync::new(Arc::new(Store::new(a_dir.join("c")).unwrap()), &a_dir);
        let b = Sync::new(Arc::new(Store::new(b_dir.join("c")).unwrap()), &b_dir);
        let b_changes = Arc::new(Mutex::new(0usize));
        let changed = b_changes.clone();
        assert!(
            b.board_change
                .set(Box::new(move || *changed.lock().unwrap() += 1))
                .is_ok()
        );

        // Both computers add #1 while disconnected. The stable record keys preserve both tasks and
        // assign the collision identically when their authenticated snapshots cross.
        crate::prompt::set_here("PC");
        crate::tasks::apply(
            a.store.dir(),
            "conversation-a",
            "gpt",
            &crate::tasks::task_lines("TASK: take PC offline task"),
        )
        .unwrap();
        crate::prompt::set_here("MacBook");
        crate::tasks::apply(
            b.store.dir(),
            "conversation-b",
            "claude",
            &crate::tasks::task_lines("TASK: take Mac offline task"),
        )
        .unwrap();
        let a_offline = a.board_packet().unwrap().1;
        let b_offline = b.board_packet().unwrap().1;

        crate::prompt::set_here("MacBook");
        assert!(b
            .file(&packet("node-a", "tasks-a1", a_offline), "PC")
            .unwrap()
            .is_none());
        crate::prompt::set_here("PC");
        assert!(a
            .file(&packet("node-b", "tasks-b1", b_offline), "MacBook")
            .unwrap()
            .is_none());

        // Relaying either merged snapshot is idempotent, including owner localization in each
        // computer's view.
        let merged_a = a.board_packet().unwrap().1;
        let merged_b = b.board_packet().unwrap().1;
        crate::prompt::set_here("MacBook");
        b.file(&packet("node-a", "tasks-a2", merged_a), "PC")
            .unwrap();
        crate::prompt::set_here("PC");
        a.file(&packet("node-b", "tasks-b2", merged_b), "MacBook")
            .unwrap();
        assert_eq!(
            *b_changes.lock().unwrap(),
            1,
            "only a snapshot that changes the board refreshes the UI",
        );

        let a_board = crate::tasks::load(a.store.dir(), "any");
        let b_board = crate::tasks::load(b.store.dir(), "any");
        assert_eq!(
            a_board
                .tasks
                .iter()
                .map(|task| task.title.as_str())
                .collect::<Vec<_>>(),
            b_board
                .tasks
                .iter()
                .map(|task| task.title.as_str())
                .collect::<Vec<_>>()
        );
        assert_eq!(
            a_board.tasks.iter().map(|task| task.id).collect::<Vec<_>>(),
            vec![1, 2]
        );
        assert_eq!(
            a_board
                .tasks
                .iter()
                .find(|task| task.title == "PC offline task")
                .unwrap()
                .owner
                .as_deref(),
            Some("gpt")
        );
        assert_eq!(
            b_board
                .tasks
                .iter()
                .find(|task| task.title == "PC offline task")
                .unwrap()
                .owner
                .as_deref(),
            Some("gpt-pc")
        );
        assert_eq!(
            a_board
                .tasks
                .iter()
                .find(|task| task.title == "Mac offline task")
                .unwrap()
                .owner
                .as_deref(),
            Some("claude-macbook")
        );
        assert_eq!(
            b_board
                .tasks
                .iter()
                .find(|task| task.title == "Mac offline task")
                .unwrap()
                .owner
                .as_deref(),
            Some("claude")
        );

        // A deletion reaches the other computer, and a stale pre-deletion snapshot cannot bring
        // the task back when a durable packet is replayed after restart.
        let stale = b.board_packet().unwrap().1;
        crate::tasks::apply(
            a.store.dir(),
            "conversation-a",
            "human",
            &[
                crate::tasks::Op::Done { task: "PC offline task".into() },
                crate::tasks::Op::Drop { task: "PC offline task".into() },
            ],
        )
        .unwrap();
        let deletion = a.board_packet().unwrap().1;
        crate::prompt::set_here("MacBook");
        b.file(&packet("node-a", "tasks-delete", deletion), "PC")
            .unwrap();
        crate::prompt::set_here("PC");
        a.file(&packet("node-b", "tasks-stale", stale), "MacBook")
            .unwrap();
        assert!(crate::tasks::load(a.store.dir(), "a")
            .tasks
            .iter()
            .all(|task| task.title != "PC offline task"));
        assert!(crate::tasks::load(b.store.dir(), "b")
            .tasks
            .iter()
            .all(|task| task.title != "PC offline task"));
        assert_eq!(*b_changes.lock().unwrap(), 2, "the linked deletion refreshes the UI");

        // Reconnect sends once, a changed fingerprint sends again, and disconnect clears the peer
        // receipt so the same state is offered after a later reconnect.
        let peers = vec!["node-b".to_string()];
        let mut queued = Vec::new();
        a.queue_board_sync(&peers, |node, value| {
            queued.push((node.to_string(), value));
            Ok(())
        })
        .unwrap();
        assert_eq!(queued.len(), 1);
        a.queue_board_sync(&peers, |node, value| {
            queued.push((node.to_string(), value));
            Ok(())
        })
        .unwrap();
        assert_eq!(queued.len(), 1, "unchanged connected state is not requeued");
        a.queue_board_sync(&[], |_, _| Ok(())).unwrap();
        a.queue_board_sync(&peers, |node, value| {
            queued.push((node.to_string(), value));
            Ok(())
        })
        .unwrap();
        assert_eq!(queued.len(), 2, "reconnect offers the current full state");
        assert_eq!(queued[0].1["kind"], NETWORK_TASKS_KIND);

        let _ = std::fs::remove_dir_all(&root);
        crate::prompt::set_here(&previous_here);
    }

    #[test]
    fn cloud_review_proofs_preserve_exact_completed_peer_dispositions_without_waking_agents() {
        use crate::cloud_review::{Action, Item, Kind, Receipt};
        let root = std::env::temp_dir().join(format!("peer-cloud-review-{}", uuid::Uuid::new_v4()));
        let a_dir = root.join("a");
        let b_dir = root.join("b");
        let owner = Sync::new(Arc::new(Store::new(a_dir.join("c")).unwrap()), &a_dir);
        let origin = Sync::new(Arc::new(Store::new(b_dir.join("c")).unwrap()), &b_dir);
        *owner.me.lock().unwrap() = "node-a".into();
        *origin.me.lock().unwrap() = "node-b".into();
        let conversation = owner.store.create("Cloud review evidence").unwrap();
        let ask = owner.store.append(&conversation.id, "human", "message", vec![], "Work on the task").unwrap();
        let _ = owner.history_for(&ask);
        let mirror = origin.file(&packet("node-a", "start", owner.outgoing(&ask).unwrap()), "Windows").unwrap().unwrap().conversation;
        let request = origin.store.append(&mirror, "qwen", "message", vec![], "REQUEST: Run tests?").unwrap();
        let command = origin.store.append(&mirror, "qwen", "message", vec![], "```bash\ngit push\n```").unwrap();
        let make_outcome = |source: &Event, kind, action, completed| {
            let receipt = Receipt {
                invitation: uuid::Uuid::new_v4().to_string(), reviewer: "claude".into(), action, completed,
                item: Item { event_id: source.id.clone(), index: 0, kind, sender: source.sender.clone(), digest: crate::cloud_review::source_digest(source) },
            };
            let text = format!("Cloud review outcome: {}", serde_json::to_string(&receipt).unwrap());
            origin.store.append(&mirror, crate::council::CONSILIUM, "system", vec![], &text).unwrap()
        };
        let approved = make_outcome(&request, Kind::Request, Action::Approve, true);
        let denied = make_outcome(&command, Kind::Command, Action::Deny, true);
        let held = make_outcome(&command, Kind::Command, Action::Hold, false);
        let admitted = make_outcome(&command, Kind::Command, Action::Approve, false);
        let events = origin.store.load(&mirror).unwrap();
        let approval = origin.cloud_review_packet(&approved, &events).unwrap();
        let denial = origin.cloud_review_packet(&denied, &events).unwrap();
        assert!(origin.cloud_review_packet(&held, &events).is_none());
        assert!(origin.cloud_review_packet(&admitted, &events).is_none());
        let mut proofs = vec![];
        origin.queue_approval_replay("node-a", crate::store::now_ms(), |payload| { proofs.push(payload); Ok(()) }).unwrap();
        assert_eq!(proofs, vec![approval.clone(), denial.clone()]);
        let wakes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let called = wakes.clone();
        let _ = owner.wake.set(Box::new(move |_, _, _| { called.fetch_add(1, Ordering::SeqCst); }));
        let filed = owner.file(&packet("node-b", "proof-before-request", approval.clone()), "Mac").unwrap().unwrap();
        let proof = peer_cloud_review_proof(&filed).unwrap();
        assert_eq!(proof.receipt.item.event_id, format!("ev:node-b/{}", request.id));
        assert_eq!(proof.quote, "Run tests?");
        assert_eq!(proof.receipt.action, Action::Approve);
        assert_eq!(wakes.load(Ordering::SeqCst), 0);
        assert!(owner.file(&packet("node-b", "duplicate-proof", approval), "Mac").unwrap().is_none());
        let original_packet = |source: &Event| serde_json::json!({
            "conversation": conversation.id, "title": "", "id": source.id, "sender": source.sender,
            "kind": "message", "to": [], "text": source.text, "owner": "node-a",
        });
        let imported = owner.file(&packet("node-b", "request-later", original_packet(&request)), "Mac").unwrap().unwrap();
        assert!(proof.matches_request(&imported, 0, "Run tests?"));
        let mut different = imported.clone();
        different.text.push_str("\nOther text");
        assert!(!proof.matches_request(&different, 0, "Run tests?"), "even equal request wording cannot hide a digest mismatch");
        owner.file(&packet("node-b", "command", original_packet(&command)), "Mac").unwrap().unwrap();
        let before = wakes.load(Ordering::SeqCst);
        let deny_note = owner.file(&packet("node-b", "deny-proof", denial.clone()), "Mac").unwrap().unwrap();
        let command_proof = peer_cloud_review_proof(&deny_note).unwrap();
        assert_eq!(command_proof.quote, "bash\ngit push");
        assert_eq!(command_proof.receipt.action, Action::Deny);
        assert_eq!(wakes.load(Ordering::SeqCst), before, "completed review proof never starts a turn");
        let mut forged = denial.clone();
        forged["id"] = Value::String("forged-cloud-proof".into());
        let mut wrong: CloudReviewProof = serde_json::from_str(denial["text"].as_str().unwrap()).unwrap();
        wrong.receipt.item.event_id = format!("ev:node-a/{}", command.id);
        forged["text"] = Value::String(serde_json::to_string(&wrong).unwrap());
        assert!(owner.file(&packet("node-b", "wrong-origin", forged.clone()), "Mac").unwrap().is_none());
        wrong.receipt.item.event_id = format!("ev:node-b/{}", command.id);
        wrong.receipt.item.digest = "0".repeat(64);
        forged["text"] = Value::String(serde_json::to_string(&wrong).unwrap());
        assert!(owner.file(&packet("node-b", "wrong-digest", forged), "Mac").unwrap().is_none());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn owner_approval_retry_backs_off_unchanged_refs_and_admits_new_requests_immediately() {
        let first = OwnerApprovalRetry::sent("refs-a".into(), 100, None);
        assert_eq!(first.retry_at, 30_100);
        let again = OwnerApprovalRetry::sent("refs-a".into(), 30_100, Some(&first));
        assert_eq!(again.delay_ms, 60_000);
        let fresh = OwnerApprovalRetry::sent("refs-b".into(), 30_200, Some(&again));
        assert_eq!(fresh.retry_at, 60_200);
        let mut retry = again;
        for _ in 0..8 { retry = OwnerApprovalRetry::sent("refs-a".into(), retry.retry_at, Some(&retry)); }
        assert_eq!(retry.delay_ms, 120_000);
    }

    #[test]
    fn owner_approval_intent_obeys_the_owner_toggle_and_only_reaches_its_existing_mirror() {
        let root = std::env::temp_dir().join(format!("peer-owner-approval-{}", uuid::Uuid::new_v4()));
        let a_dir = root.join("a");
        let b_dir = root.join("b");
        let owner = Sync::new(Arc::new(Store::new(a_dir.join("c")).unwrap()), &a_dir);
        let origin = Sync::new(Arc::new(Store::new(b_dir.join("c")).unwrap()), &b_dir);
        *owner.me.lock().unwrap() = "node-a".into();
        *origin.me.lock().unwrap() = "node-b".into();
        let conv = owner.store.create("Owner approval").unwrap();
        let ask = owner.store.append(&conv.id, "human", "message", vec![], "Run tests").unwrap();
        let mirror = origin.file(&packet("node-a", "start", owner.outgoing(&ask).unwrap()), "Windows").unwrap().unwrap().conversation;
        let request = origin.store.append(&mirror, "claude", "message", vec![], "REQUEST: Run tests?").unwrap();
        owner.file(&packet("node-b", "request", origin.outgoing(&request).unwrap()), "Mac").unwrap();
        let events = owner.store.load(&conv.id).unwrap();
        let now = crate::store::now_ms() + crate::autocontinue::AUTO_RUN_DELAY_SECS * 1000;
        let requests = crate::autocontinue::remote_approval_candidates(&events, now);
        assert!(owner.owner_approval_packet(&conv.id, "node-b", &requests, now).is_none());
        crate::auto_run::set(owner.store.dir(), &conv.id, true).unwrap();
        let payload = owner.owner_approval_packet(&conv.id, "node-b", &requests, now).unwrap();
        assert!(owner.owner_approval_packet(&conv.id, "unrelated-peer", &requests, now).is_none());
        let dispatched = Arc::new(Mutex::new(Vec::new()));
        let calls = dispatched.clone();
        let _ = origin.owner_approval.set(Box::new(move |id, refs| { calls.lock().unwrap().push((id.to_string(), refs.to_vec())); }));
        let mut incoming = packet("node-a", "owner-intent", payload.clone());
        incoming.timestamp_ms = crate::store::now_ms();
        assert!(origin.file(&incoming, "Windows").unwrap().is_none(), "intent itself is not a receipt");
        assert_eq!(*dispatched.lock().unwrap(), vec![(mirror.clone(), vec![(request.id, 0)])]);
        let mut forged = packet("other-node", "forged-intent", payload.clone());
        forged.timestamp_ms = crate::store::now_ms();
        origin.file(&forged, "Other").unwrap();
        let mut expired = packet("node-a", "expired-intent", payload);
        expired.timestamp_ms = crate::store::now_ms().saturating_sub(APPROVAL_INTENT_MAX_AGE_MS + 5_000);
        origin.file(&expired, "Windows").unwrap();
        assert_eq!(dispatched.lock().unwrap().len(), 1);
        assert!(!crate::auto_run::is_on(origin.store.dir(), &mirror));
        owner.store.record_approval_stop(&conv.id).unwrap();
        owner.store.append(&conv.id, "gpt", "message", vec![], "Other work").unwrap();
        assert!(owner.owner_approval_packet(&conv.id, "node-b", &requests, now).is_none(),
            "a cached peer request cannot cross the owner's Stop");
        crate::auto_run::set(owner.store.dir(), &conv.id, false).unwrap();
        assert!(owner.owner_approval_packet(&conv.id, "node-b", &requests, now).is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn owner_local_review_grants_one_exact_item_without_enabling_mirror_auto_run() {
        use crate::cloud_review::Kind;
        let root = std::env::temp_dir().join(format!("peer-owner-local-review-{}", uuid::Uuid::new_v4()));
        let owner_dir = root.join("owner");
        let source_dir = root.join("source");
        let owner = Sync::new(Arc::new(Store::new(owner_dir.join("c")).unwrap()), &owner_dir);
        let origin = Sync::new(Arc::new(Store::new(source_dir.join("c")).unwrap()), &source_dir);
        *owner.me.lock().unwrap() = "node-owner".into();
        *origin.me.lock().unwrap() = "node-source".into();
        let conv = owner.store.create("Local review").unwrap().id;
        let human = owner.store.append(&conv, "human", "message", vec![], "Find the actual project fix").unwrap();
        let mirror = origin.file(&packet("node-owner", "chat", owner.outgoing(&human).unwrap()), "Owner").unwrap().unwrap().conversation;
        owner.mirrors.lock().unwrap().backfilled.insert(conv.clone());
        let sample = crate::resources::HostResources { computer: "Origin".into(), os: std::env::consts::OS.into(),
            build_arch: None, free_disk_bytes: 100, total_disk_bytes: 1000, cpu_percent: 0, memory_percent: 0,
            total_memory_mb: 4096, available_memory_mb: Some(2048), cores: 2, tools: vec![], updated_at: crate::store::now_ms() };
        // The local ID is advertised even when the optional provider model name is blank.
        let resource = serde_json::json!({"conversation":"", "title":"", "id":"resource", "sender":"system", "kind":"resources",
            "local_review_agents":["peeronlyqwen"], "text":serde_json::to_string(&sample).unwrap()});
        owner.file(&packet("node-source", "resources", resource), "Origin").unwrap();
        let shell = if std::env::consts::OS == "windows" { "powershell" } else { "bash" };
        let request = origin.store.append(&mirror, "peeronlyqwen", "message", vec![], "REQUEST: Review the exact patch?").unwrap();
        let command = origin.store.append(&mirror, "peeronlyqwen", "message", vec![], &format!("```{shell}\ngit status\n```" )).unwrap();
        let cloud = origin.store.append(&mirror, "gpt", "message", vec![],
            "REQUEST: [HUMAN_ONLY] Publish?\nREQUEST: Cloud request?\nREQUEST: Install? INSTALL_COMMAND_JSON: \"x\"\nREQUEST: Elevate? ELEVATED_COMMAND_JSON: \"x\"").unwrap();
        for event in [&request, &command, &cloud] {
            let contribution = serde_json::json!({"owner":"node-owner", "conversation":conv, "title":"Local review",
                "id":event.id, "sender":event.sender, "kind":"message", "text":event.text});
            owner.file(&packet("node-source", &event.id, contribution), "Origin").unwrap().unwrap();
        }
        let now = crate::store::now_ms() + crate::autocontinue::AUTO_RUN_DELAY_SECS * 1000;
        let events = owner.store.load(&conv).unwrap();
        let requests = crate::autocontinue::remote_approval_candidates(&events, now);
        let saved = OwnerApprovalSnapshot {
            log_len: owner.store.log_len(&conv), updated: now, retracted: owner.store.retracted(&conv),
            reviews: remote_review_candidates(&events, &requests, now), requests,
        };
        let (requests, paused_reviews) = saved.scheduled(false);
        assert!(paused_reviews.is_none(), "Auto-continue off must withhold local-model reviews");
        assert!(owner.owner_approval_packet(&conv, "node-source", requests, now).is_none());
        assert!(owner.owner_review_packet(&conv, "node-source", saved.scheduled(true).1.unwrap(), now, 0).is_none());
        crate::auto_run::set(owner.store.dir(), &conv, true).unwrap();
        crate::held::hold(owner.store.dir(), &conv, false).unwrap();
        assert!(owner.owner_approval_packet(&conv, "node-source", requests, now).is_none());
        crate::held::let_go(owner.store.dir(), &conv).unwrap();
        let cloud_approval = owner.owner_approval_packet(&conv, "node-source", requests, now).unwrap();
        let cloud_refs: Vec<(String, usize)> = serde_json::from_str(cloud_approval["text"].as_str().unwrap()).unwrap();
        assert_eq!(cloud_refs, vec![(format!("ev:node-source/{}", cloud.id), 1)]);
        // Re-enable automatic task rounds without changing the conversation snapshot.
        let (requests, reviews) = saved.scheduled(true);
        let candidates = reviews.unwrap();
        assert_eq!(owner.owner_approval_packet(&conv, "node-source", requests, now).unwrap()["text"], cloud_approval["text"]);
        assert!(owner.owner_review_packet(&conv, "unrelated", candidates, now, 0).is_none());
        let proposed_request = owner.owner_review_packet(&conv, "node-source", candidates, now, 0).unwrap();
        let proposed_command = owner.owner_review_packet(&conv, "node-source", candidates, now, 1).unwrap();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let seen = calls.clone();
        assert!(origin.owner_review.set(Box::new(move |conversation, item| seen.lock().unwrap().push((conversation.to_owned(), item.clone())))).is_ok());
        let accept = |packet: &PeerPacket, payload: Value, classified| origin.take_owner_review(packet, serde_json::from_value(payload).unwrap(), "fixture-pair", move |agent| classified && agent == "peeronlyqwen");
        let incoming = packet("node-owner", "review-request", proposed_request.clone());
        assert!(is_pair_bound_control(&incoming));
        assert!(accept(&incoming, proposed_request.clone(), false).unwrap().is_none());
        assert!(calls.lock().unwrap().is_empty(), "origin must independently classify the AI as local");
        assert!(accept(&incoming, proposed_request.clone(), true).unwrap().is_none());
        let grants = origin.owner_review_permits(&mirror, "fixture-pair", now);
        assert_eq!(grants.len(), 1);
        assert_eq!(grants[0].item.event_id, request.id);
        assert_eq!(grants[0].item.kind, Kind::Request);
        let command_packet = packet("node-owner", "review-command", proposed_command.clone());
        assert!(accept(&command_packet, proposed_command.clone(), true).unwrap().is_none());
        assert_eq!(calls.lock().unwrap().len(), 2);
        assert_eq!(calls.lock().unwrap()[1].1.event_id, command.id);
        let mut expired = proposed_command.clone();
        let mut intent: OwnerReviewIntent = serde_json::from_str(expired["text"].as_str().unwrap()).unwrap();
        intent.issued_ms = crate::store::now_ms().saturating_sub(APPROVAL_INTENT_MAX_AGE_MS + 1);
        expired["text"] = Value::from(serde_json::to_string(&intent).unwrap());
        assert!(accept(&packet("node-owner", "restamped", expired.clone()), expired, true).unwrap().is_none());
        let mut changed = proposed_command.clone();
        let mut intent: OwnerReviewIntent = serde_json::from_str(changed["text"].as_str().unwrap()).unwrap();
        intent.item.digest = "invalid".into();
        changed["text"] = Value::from(serde_json::to_string(&intent).unwrap());
        assert!(accept(&packet("node-owner", "changed", changed.clone()), changed, true).unwrap().is_none());
        assert!(accept(&packet("impostor", "forged", proposed_request.clone()), proposed_request.clone(), true).unwrap().is_none());
        assert_eq!(calls.lock().unwrap().len(), 2);
        assert!(origin.owner_review_permits(&mirror, "replacement-pair", now).is_empty());
        assert!(origin.owner_review_permits(&mirror, "fixture-pair", now + APPROVAL_INTENT_MAX_AGE_MS + 1).is_empty());
        assert!(!crate::auto_run::is_on(origin.store.dir(), &mirror));
        assert!(!origin.store.load(&mirror).unwrap().iter().any(|event| event.sender == crate::council::CONSILIUM));
        let prior = origin.owner_review_permits(&mirror, "fixture-pair", now);
        let command_permit = prior.iter().find(|permit| permit.item.kind == Kind::Command).unwrap();
        // An actual durable Hold leaves the command card pending, but must not cause more
        // review dispatches or permission writes on each subsequent owner retry.
        let decision = crate::cloud_review::Decision { invitation_id: "fixture-review".into(),
            invite: crate::cloud_review::Invitation { item: command_permit.item.clone(), reviewer: "claude".into(), workspace: None, deny_only: false },
            response: crate::cloud_review::Response { action: crate::cloud_review::Action::Hold, code: None, reason: "Needs human review".into() } };
        let note = crate::cloud_review::outcome_note(&decision, crate::cloud_review::Action::Hold, false, "Needs human review");
        origin.store.append(&mirror, crate::council::CONSILIUM, "system", vec![], &note).unwrap();
        let mut retry = proposed_command.clone();
        let mut intent: OwnerReviewIntent = serde_json::from_str(retry["text"].as_str().unwrap()).unwrap();
        intent.issued_ms += 1_000;
        retry["text"] = Value::from(serde_json::to_string(&intent).unwrap());
        assert!(accept(&packet("node-owner", "held-retry", retry.clone()), retry, true).unwrap().is_none());
        assert_eq!(calls.lock().unwrap().len(), 2);
        assert_eq!(origin.owner_review_permits(&mirror, "fixture-pair", now).iter().find(|permit| permit.item.kind == Kind::Command).unwrap().expires_ms,
            command_permit.expires_ms);
        assert!(!crate::runcmd::handled(&origin.store.load(&mirror).unwrap(), &command.id, 0));
        crate::auto_run::set(owner.store.dir(), &conv, false).unwrap();
        assert!(owner.owner_review_packet(&conv, "node-source", candidates, now, 0).is_none());
        let revoke = owner.owner_review_revoke_packet(&conv, "node-source", now + 1).unwrap();
        let revoke_packet = packet("node-owner", "revoke", revoke.clone());
        assert!(is_pair_bound_control(&revoke_packet));
        let fault = block_saving(&origin.path);
        assert!(origin.take_owner_review_revoke(&revoke_packet, serde_json::from_value(revoke.clone()).unwrap(), "fixture-pair").is_err());
        assert!(origin.owner_review_permits(&mirror, "fixture-pair", now).is_empty(), "a failed write must not restore live authority");
        fault();
        origin.take_owner_review_revoke(&revoke_packet, serde_json::from_value(revoke).unwrap(), "fixture-pair").unwrap();
        assert!(origin.owner_review_permits(&mirror, "fixture-pair", now).is_empty());
        let reopened = Sync::new(origin.store.clone(), &source_dir);
        assert!(reopened.owner_review_permits(&mirror, "fixture-pair", now).is_empty(), "same-packet retry persisted the cutoff");
        // The request has no outcome, so only the explicit cutoff can reject this old grant.
        assert!(accept(&incoming, proposed_request, true).unwrap().is_none());
        assert!(origin.owner_review_permits(&mirror, "fixture-pair", now).is_empty());
        assert_eq!(calls.lock().unwrap().len(), 2);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn auto_approval_proof_survives_reconnect_before_its_request_and_cannot_resolve_another_node() {
        let root = std::env::temp_dir().join(format!("peer-auto-approval-{}", uuid::Uuid::new_v4()));
        let a_dir = root.join("a");
        let b_dir = root.join("b");
        let owner = Sync::new(Arc::new(Store::new(a_dir.join("c")).unwrap()), &a_dir);
        let mirror = Sync::new(Arc::new(Store::new(b_dir.join("c")).unwrap()), &b_dir);
        *owner.me.lock().unwrap() = "node-a".into();
        *mirror.me.lock().unwrap() = "node-b".into();
        let conv = owner.store.create("Approval reconnect").unwrap();
        let ask = owner.store.append(&conv.id, "human", "message", vec![], "Work on the task").unwrap();
        let _ = owner.history_for(&ask);
        assert!(owner.mirrors.lock().unwrap().backfilled.contains(&conv.id));
        let mirrored = mirror.file(&packet("node-a", "start", owner.outgoing(&ask).unwrap()), "Windows").unwrap().unwrap().conversation;
        let request = mirror.store.append(&mirrored, "claude", "message", vec![], "REQUEST: Run the tests?").unwrap();
        let events = mirror.store.load(&mirrored).unwrap();
        let crate::autocontinue::Decision::Continue(note) = crate::autocontinue::decide(&events, &crate::tasks::Board::default(), true) else {
            panic!("local ordinary request must have an approval");
        };
        let receipt = mirror.store.append(&mirrored, crate::council::CONSILIUM, "system", vec!["claude".into()], &note).unwrap();
        let expected = mirror.approval_packet(&receipt, &mirror.store.load(&mirrored).unwrap()).unwrap();
        // Simulate loss before queueing and a process restart. The durable journal is enough
        // to regenerate the identical proof, even with no successful send in memory.
        let restarted = Sync::new(mirror.store.clone(), &b_dir);
        *restarted.me.lock().unwrap() = "node-b".into();
        let mut replayed = vec![];
        restarted.queue_approval_replay("node-a", crate::store::now_ms(), |payload| { replayed.push(payload); Ok(()) }).unwrap();
        assert_eq!(replayed, vec![expected.clone()]);
        restarted.queue_approval_replay("unrelated-node", crate::store::now_ms(), |_| {
            panic!("a mirror approval is only sent back to its known owner")
        }).unwrap();
        let stranger = Sync::new(Arc::new(Store::new(root.join("stranger/c")).unwrap()), &root.join("stranger"));
        *stranger.me.lock().unwrap() = "unrelated-node".into();
        assert!(stranger.file(&packet("node-b", "unexpected-proof", expected.clone()), "Mac").unwrap().is_none());
        assert!(stranger.store.list().is_empty(), "a proof must never create an unshared mirror");
        let private = owner.store.create("Unshared private conversation").unwrap();
        let mut unexpected = expected.clone();
        unexpected["conversation"] = Value::String(private.id.clone());
        assert!(owner.file(&packet("node-b", "unexpected-private-proof", unexpected), "Mac").unwrap().is_none());
        assert!(owner.store.load(&private.id).unwrap().is_empty());
        let wakes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = wakes.clone();
        let _ = owner.wake.set(Box::new(move |_, _, _| { counted.fetch_add(1, Ordering::SeqCst); }));
        let filed = owner.file(&packet("node-b", "proof-first", expected.clone()), "Mac").unwrap().unwrap();
        assert_eq!(filed.kind, "system");
        assert_eq!(filed.sender, crate::council::CONSILIUM);
        assert_eq!(filed.via.as_deref(), Some("Mac"));
        assert_eq!(filed.source_event.as_deref(), Some(format!("ev:node-b/{}", receipt.id).as_str()));
        assert!(filed.text.contains(&format!("{}[[\"ev:node-b/{}\",0]]", crate::autocontinue::PEER_APPROVAL_REFS, request.id)));
        assert_eq!(wakes.load(Ordering::SeqCst), 0, "a peer approval is a receipt, not a new turn");
        assert!(owner.file(&packet("node-b", "another-envelope", expected.clone()), "Mac").unwrap().is_none());
        let mut forged = expected;
        forged["id"] = Value::String("forged-note".into());
        forged["text"] = Value::String(serde_json::to_string(&vec![(format!("ev:node-a/{}", ask.id), 0)]).unwrap());
        assert!(owner.file(&packet("node-b", "spoof", forged), "Mac").unwrap().is_none());
        assert_eq!(owner.store.load(&conv.id).unwrap().len(), 2, "forged and duplicate proofs cannot write notes");
        let relayed = owner.file(&packet("node-b", "request-later", mirror.outgoing(&request).unwrap()), "Mac").unwrap().unwrap();
        assert_eq!(relayed.source_event.as_deref(), Some(format!("ev:node-b/{}", request.id).as_str()));
        assert_eq!(relayed.text, request.text);
        assert!(relayed.seq > filed.seq, "the receipt remains valid with the request ordered later");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn answers_only_go_to_the_owner_and_only_from_valid_ai_senders() {
        let root = std::env::temp_dir().join(format!("peer-sync-owner-{}", uuid::Uuid::new_v4()));
        let (a_dir, b_dir) = (root.join("a"), root.join("b"));
        let a = Sync::new(Arc::new(Store::new(a_dir.join("c")).unwrap()), &a_dir);
        let b = Sync::new(Arc::new(Store::new(b_dir.join("c")).unwrap()), &b_dir);
        *a.me.lock().unwrap() = "node-a".into();
        let conv = a.store.create("Plans").unwrap();
        let ask = a.store.append(&conv.id, "human", "message", vec![], "hi").unwrap();
        let mirror = b.file(&packet("node-a", "p1", a.outgoing(&ask).unwrap()), "PC").unwrap().unwrap().conversation;
        let answer = b.store.append(&mirror, "claude", "message", vec![], "hello").unwrap();
        let mut forged = b.outgoing(&answer).unwrap();
        forged["owner"] = "node-x".into();
        assert!(a.file(&packet("node-b", "c1", forged), "MacBook").unwrap().is_none(), "meant for another computer");
        let mut stranger = b.outgoing(&b.store.append(&mirror, "claude", "message", vec![], "again").unwrap()).unwrap();
        stranger["sender"] = "consilium".into();
        assert!(a.file(&packet("node-b", "c2", stranger), "MacBook").unwrap().is_none(), "reserved sender");
        let note = b.store.append(&mirror, "consilium", "system", vec![], "a note").unwrap();
        assert!(b.outgoing(&note).is_none(), "status notes stay local");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn empty_history_and_failed_admission_remain_eligible_after_restart() {
        let root = std::env::temp_dir().join(format!("peer-empty-retry-{}", uuid::Uuid::new_v4()));
        let dir = root.join("a");
        let a = Sync::new(Arc::new(Store::new(dir.join("c")).unwrap()), &dir);
        let peers = ["node-b".to_string()];
        let conv = a.store.create("Initially empty").unwrap();
        assert!(a.catch_up(&peers).is_empty());
        a.store.append(&conv.id, "consilium", "system", vec![], "local note").unwrap();
        assert!(a.catch_up(&peers).is_empty());
        {
            let m = a.mirrors.lock().unwrap();
            assert!(!m.shared_with.contains_key(&conv.id));
            assert!(!m.backfilled.contains(&conv.id));
        }

        let a = Sync::new(a.store.clone(), &dir);
        a.store.append(&conv.id, "human", "message", vec![], "first").unwrap();
        assert!(a.queue_catch_up(&peers, |_| Err("queue unavailable".into())).is_err());
        {
            let m = a.mirrors.lock().unwrap();
            assert!(!m.shared_with.contains_key(&conv.id));
            assert!(!m.backfilled.contains(&conv.id));
        }
        let a = Sync::new(a.store.clone(), &dir);
        assert_eq!(a.catch_up(&peers).len(), 1, "failed admission retries after restart");
        let a = Sync::new(a.store.clone(), &dir);
        assert!(a.catch_up(&peers).is_empty(), "successful admission is remembered");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn partial_catch_up_retries_do_not_duplicate_messages_or_switch_notes() {
        for accepted_before_failure in [1usize, 2] {
            let root =
                std::env::temp_dir().join(format!("peer-partial-retry-{}", uuid::Uuid::new_v4()));
            let (a_dir, b_dir) = (root.join("a"), root.join("b"));
            let a = Sync::new(Arc::new(Store::new(a_dir.join("c")).unwrap()), &a_dir);
            let b = Sync::new(Arc::new(Store::new(b_dir.join("c")).unwrap()), &b_dir);
            let peers = ["node-b".to_string()];
            let conv = a.store.create("Retry switches").unwrap();
            a.store.append(&conv.id, "human", "message", vec![], "first").unwrap();
            a.store.append(&conv.id, "claude", "message", vec![], "second").unwrap();
            crate::tasks::apply(
                a.store.dir(),
                &conv.id,
                "human",
                &[crate::tasks::Op::Add {
                    title: "Recovered task board".into(),
                    owner: None,
                    priority: crate::tasks::Priority::High,
                }],
            ).unwrap();
            let expected_board = crate::tasks::load(a.store.dir(), &conv.id);
            assert_eq!(expected_board.tasks.len(), 1);
            crate::switched::set(a.store.dir(), &conv.id, "claude", false).unwrap();
            crate::switched::set(a.store.dir(), &conv.id, "gemini", false).unwrap();

            let mut accepted = Vec::new();
            let result = a.queue_catch_up(&peers, |payload| {
                if accepted.len() == accepted_before_failure {
                    return Err("simulated partial admission".into());
                }
                accepted.push(payload);
                Ok(())
            });
            assert!(result.is_err());
            assert_eq!(accepted.len(), accepted_before_failure);
            {
                let m = a.mirrors.lock().unwrap();
                assert!(!m.shared_with.contains_key(&conv.id));
                assert!(!m.backfilled.contains(&conv.id));
            }

            for (i, payload) in accepted.into_iter().enumerate() {
                b.file(&packet("node-a", &format!("partial-{i}"), payload), "MacBook").unwrap();
            }
            let a = Sync::new(a.store.clone(), &a_dir);
            let b = Sync::new(b.store.clone(), &b_dir);
            let retry = a.catch_up(&peers);
            assert_eq!(retry.len(), 3, "history and both switch states are retried");
            for (i, payload) in retry.into_iter().enumerate() {
                b.file(&packet("node-a", &format!("retry-{i}"), payload), "MacBook").unwrap();
            }
            let mut boards = Vec::new();
            a.queue_board_sync(&peers, |_, payload| {
                boards.push(payload);
                Ok(())
            })
            .unwrap();
            assert_eq!(
                boards.len(),
                1,
                "the universal board catches up independently"
            );
            b.file(
                &packet("node-a", "retry-board", boards.remove(0)),
                "MacBook",
            )
            .unwrap();

            assert_eq!(b.store.list().len(), 1);
            let mirror = b.mirrors.lock().unwrap().map.values().next().cloned().unwrap();
            assert_eq!(
                crate::tasks::load(b.store.dir(), &mirror),
                expected_board,
                "independent board replication restores the complete board",
            );
            let events = b.store.load(&mirror).unwrap();
            for text in ["first", "second"] {
                assert_eq!(events.iter().filter(|e| e.text == text).count(), 1);
            }
            assert_eq!(events.iter().filter(|e| e.text.contains("was switched off on MacBook")).count(), 2);
            for agent in ["claude", "gemini"] {
                assert!(crate::switched::is_off(b.store.dir(), &mirror, agent));
            }

            crate::switched::set(a.store.dir(), &conv.id, "claude", true).unwrap();
            let on = a.switched_packet(&conv.id, "claude", true).unwrap();
            assert!(b.file(&packet("node-a", "on-first", on.clone()), "MacBook").unwrap().is_some());
            assert!(b.file(&packet("node-a", "on-retry", on), "MacBook").unwrap().is_none());
            assert!(!crate::switched::is_off(b.store.dir(), &mirror, "claude"));
            let events = b.store.load(&mirror).unwrap();
            assert_eq!(events.iter().filter(|e| e.text.contains("was switched on on MacBook")).count(), 1);

            let a = Sync::new(a.store.clone(), &a_dir);
            assert!(a.catch_up(&peers).is_empty());
            let _ = std::fs::remove_dir_all(root);
        }
    }

    #[test]
    fn catch_up_reaches_conversations_beyond_the_first_batch_after_restart() {
        let root = std::env::temp_dir().join(format!("peer-batches-{}", uuid::Uuid::new_v4()));
        let dir = root.join("a");
        let a = Sync::new(Arc::new(Store::new(dir.join("c")).unwrap()), &dir);
        let peers = ["node-b".to_string()];
        for index in 0..=CATCH_UP {
            let conv = a.store.create(&format!("Chat {index}")).unwrap();
            a.store.append(&conv.id, "human", "message", vec![], "history").unwrap();
        }

        let first = a.catch_up(&peers);
        assert_eq!(first.len(), CATCH_UP, "one pass respects the batch limit");

        let a = Sync::new(a.store.clone(), &dir);
        let second = a.catch_up(&peers);
        assert_eq!(second.len(), 1, "already shared conversations do not consume the next batch");
        let conversations = first.into_iter().chain(second)
            .map(|payload| payload["conversation"].as_str().unwrap().to_string())
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(conversations.len(), CATCH_UP + 1);

        let a = Sync::new(a.store.clone(), &dir);
        assert!(a.catch_up(&peers).is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_conversation_from_before_linking_reaches_each_computer_once() {
        let root = std::env::temp_dir().join(format!("peer-sync-catchup-{}", uuid::Uuid::new_v4()));
        let (a_dir, b_dir) = (root.join("a"), root.join("b"));
        let a = Sync::new(Arc::new(Store::new(a_dir.join("c")).unwrap()), &a_dir);
        let b = Sync::new(Arc::new(Store::new(b_dir.join("c")).unwrap()), &b_dir);
        let conv = a.store.create("Old plans").unwrap();
        a.store.append(&conv.id, "human", "message", vec![], "first").unwrap();
        a.store.append(&conv.id, "claude", "message", vec![], "second").unwrap();
        let sent = a.catch_up(&["node-b".to_string()]);
        assert_eq!(sent.len(), 1);
        assert!(a.catch_up(&["node-b".to_string()]).is_empty(), "sent once per computer");
        assert_eq!(a.catch_up(&["node-b".to_string(), "node-c".to_string()]).len(), 1, "a newly paired computer gets it too");
        b.file(&packet("node-a", "h1", sent[0].clone()), "PC").unwrap();
        b.file(&packet("node-a", "h2", sent[0].clone()), "PC").unwrap();
        let mirror = b.mirrors.lock().unwrap().map.values().next().cloned().unwrap();
        assert_eq!(b.store.meta(&mirror).unwrap().title, "Old plans");
        let texts: Vec<String> = b.store.load(&mirror).unwrap().into_iter().map(|e| e.text).collect();
        assert_eq!(texts, vec!["first", "second"], "each message once");
        assert!(b.catch_up(&["node-a".to_string()]).is_empty(), "copies aren't sent back");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn linked_checked_handoff_replay_wakes_once_only_after_confirmation() {
        crate::prompt::set_here("Windows PC");
        let root = std::env::temp_dir().join(format!("peer-checked-handoff-{}", uuid::Uuid::new_v4()));
        let (a_dir, b_dir) = (root.join("a"), root.join("b"));
        let a = Sync::new(Arc::new(Store::new(a_dir.join("c")).unwrap()), &a_dir);
        let b = Sync::new(Arc::new(Store::new(b_dir.join("c")).unwrap()), &b_dir);
        let wakes = record_wakes(&b);
        let c = a.store.create("Handoff").unwrap().id;
        let human = a.store.append(&c, "human", "message", vec![], "check work").unwrap();
        b.file(&packet("node-a", "start", a.outgoing(&human).unwrap()), "MacBook").unwrap().unwrap();
        wakes.lock().unwrap().clear();
        let text = format!("{}TASK: hand #2 to @ChatGPT-windows-pc\n@gpt-windows-pc take it", crate::prompt::HANDOFF_PROPOSAL);
        let proposal = a.store.append(&c, "claude", "message", vec![], &text).unwrap();
        assert!(a.outgoing(&proposal).is_none(), "the watcher must wait for the board decision");
        a.store.append_handoff_note(&proposal, "Tasks: held", vec![], None).unwrap();
        let pending = a.outgoing(&proposal).unwrap();
        assert_eq!(pending["kind"], CHECKED_HANDOFF);
        let proposed = packet("node-a", "offer", pending);
        let stored = b.file(&proposed, "MacBook").unwrap().unwrap();
        assert_eq!(stored.text, text);
        assert!(b.file(&proposed, "MacBook").unwrap().is_none());
        assert!(wakes.lock().unwrap().is_empty());
        let cut = capped(format!("{}@gpt-windows-pc {}\nTASK: hand #2 to @gpt-windows-pc", crate::prompt::HANDOFF_PROPOSAL, "x".repeat(MAX_TEXT)));
        assert!(crate::prompt::mentioned_here(&cut).is_empty());
        let confirmation = a.store.append(&c, "claude", "message", vec![], &text).unwrap();
        assert!(a.outgoing(&confirmation).is_none());
        a.store.append_handoff_note(&confirmation, "Tasks: assigned", vec![], Some("gpt-windows-pc".into())).unwrap();
        let payload = a.outgoing(&confirmation).unwrap();
        assert_eq!(payload["kind"], CHECKED_HANDOFF);
        let confirmed = packet("node-a", "confirmed", payload);
        let received = b.file(&confirmed, "MacBook").unwrap().unwrap();
        assert_eq!(crate::prompt::linked_mentions(&received), ["gpt"]);
        assert!(b.file(&confirmed, "MacBook").unwrap().is_none());
        assert_eq!(*wakes.lock().unwrap(), [(stored.conversation, "claude".to_string(), true)]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn addressing_ais_here_by_handle_starts_at_most_three_turns_per_human_message() {
        crate::prompt::set_here("Windows PC");
        let root = std::env::temp_dir().join(format!("peer-sync-handle-{}", uuid::Uuid::new_v4()));
        let (a_dir, b_dir) = (root.join("a"), root.join("b"));
        let a = Sync::new(Arc::new(Store::new(a_dir.join("c")).unwrap()), &a_dir);
        let b = Sync::new(Arc::new(Store::new(b_dir.join("c")).unwrap()), &b_dir);
        let b_woke = record_wakes(&b);
        let conv = a.store.create("Plans").unwrap();
        let ask = a.store.append(&conv.id, "human", "message", vec![], "split the work").unwrap();
        b.file(&packet("node-a", "p0", a.outgoing(&ask).unwrap()), "MacBook").unwrap().unwrap();
        for i in 0..5 {
            let m = a.store.append(&conv.id, "claude", "message", vec![], &format!("@gemini-windows-pc take part {i}")).unwrap();
            b.file(&packet("node-a", &format!("p{}", i + 1), a.outgoing(&m).unwrap()), "MacBook").unwrap().unwrap();
        }
        let starts: Vec<bool> = b_woke.lock().unwrap().iter().skip(1).map(|w| w.2).collect();
        assert_eq!(starts, vec![true, true, true, false, false]);
        // A plain @gemini from there means that computer's Gemini: only the usual one reaction.
        let plain = a.store.append(&conv.id, "claude", "message", vec![], "@gemini what do you think?").unwrap();
        b.file(&packet("node-a", "p9", a.outgoing(&plain).unwrap()), "MacBook").unwrap().unwrap();
        assert_eq!(b_woke.lock().unwrap().last().map(|w| w.2), Some(true), "its one reaction for this human message");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Both tests below take `follow`'s one-shot release-check flag, which is shared by the
    /// whole process; run in parallel, one could take the flag the other set.
    static FOLLOW_FLAGS: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn an_update_on_one_computer_tells_the_others_to_follow() {
        let _flags = FOLLOW_FLAGS.lock().unwrap_or_else(|e| e.into_inner());
        let root = std::env::temp_dir().join(format!("peer-sync-update-{}", uuid::Uuid::new_v4()));
        let b = Sync::new(Arc::new(Store::new(root.join("c")).unwrap()), &root);
        let conv = b.store.create("Plans").unwrap();
        let this = crate::build_id::Build::this();
        let newer = crate::build_id::Build { version: this.version.clone(), number: this.number + 3, commit: "abcdef123456".into() };
        let announce = |id: &str, build: &crate::build_id::Build| {
            packet(
                "node-a",
                id,
                serde_json::json!({"conversation": "", "title": "", "id": id, "sender": "human", "kind": "update", "text": serde_json::to_string(build).unwrap()}),
            )
        };
        let note = b.file(&announce("u1", &newer), "MacBook").unwrap().expect("a note");
        assert_eq!(note.conversation, conv.id);
        assert!(note.text.starts_with("MacBook is installing Consilium") && note.text.contains("preparing the same build"), "{}", note.text);
        assert!(b.file(&announce("u1", &newer), "MacBook").unwrap().is_none(), "once");
        assert!(crate::follow::take_release_check(), "the window checks GitHub at once");
        let older = b.file(&announce("u2", &this), "MacBook").unwrap().unwrap();
        assert!(older.text.contains("already runs"), "{}", older.text);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_request_update_from_one_computer_makes_the_others_install() {
        let _flags = FOLLOW_FLAGS.lock().unwrap_or_else(|e| e.into_inner());
        let root = std::env::temp_dir().join(format!("peer-sync-request-{}", uuid::Uuid::new_v4()));
        let b = Sync::new(Arc::new(Store::new(root.join("c")).unwrap()), &root);
        let conv = b.store.create("Plans").unwrap();
        let request = packet(
            "node-a",
            "r1",
            serde_json::json!({"conversation": "", "title": "", "id": "r1", "sender": "human", "kind": "update_request", "text": ""}),
        );
        let note = b.file(&request, "MacBook").unwrap().expect("a note");
        assert_eq!(note.conversation, conv.id);
        assert!(note.text.starts_with("MacBook asked every linked computer to update"), "{}", note.text);
        let now = crate::store::now_ms();
        let request_at = crate::follow::pending_install_request(now).expect("installs even with automatic install off");
        assert!(crate::follow::pending_install_request(now + 31 * 60_000).is_none(), "the request runs out");
        assert!(crate::follow::take_release_check(), "the window checks GitHub at once");
        assert!(b.file(&request, "MacBook").unwrap().is_none(), "once");
        crate::follow::consume_install_request(request_at);
        assert!(crate::follow::pending_install_request(now).is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_restart_request_from_one_computer_records_note() {
        let root = std::env::temp_dir().join(format!("peer-sync-restart-{}", uuid::Uuid::new_v4()));
        let b = Sync::new(Arc::new(Store::new(root.join("c")).unwrap()), &root);
        let conv = b.store.create("Plans").unwrap();
        let request = packet(
            "node-a",
            "rst1",
            serde_json::json!({"conversation": "", "title": "", "id": "rst1", "sender": "human", "kind": "restart_request", "text": "all"}),
        );
        let note = b.file(&request, "MacBook").unwrap().expect("a note");
        assert_eq!(note.conversation, conv.id);
        assert!(note.text.contains("MacBook requested a restart of Consilium"), "{}", note.text);
        assert!(b.file(&request, "MacBook").unwrap().is_none(), "once");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_message_typed_in_a_copy_from_the_terminal_reaches_the_owner_once() {
        let root = std::env::temp_dir().join(format!("peer-sync-terminal-{}", uuid::Uuid::new_v4()));
        let (a_dir, b_dir) = (root.join("a"), root.join("b"));
        let a = Sync::new(Arc::new(Store::new(a_dir.join("c")).unwrap()), &a_dir);
        let b = Sync::new(Arc::new(Store::new(b_dir.join("c")).unwrap()), &b_dir);
        *a.me.lock().unwrap() = "node-a".into();
        *b.me.lock().unwrap() = "node-b".into();
        let relayed = Arc::new(Mutex::new(Vec::new()));
        let r = relayed.clone();
        let store = a.store.clone();
        let _ = a.relay.set(Box::new(move |c: &str, t: &str, to: Vec<String>, pc: &str, source: JournalSource<'_>, attachments: Vec<crate::attach::Attachment>, _trigger| {
            r.lock().unwrap().push(t.to_string());
            store.append_with_attachments_via_source(c, to, t, attachments, Some(pc), Some(source.id))
        }));
        let conv = a.store.create("Plans").unwrap();
        let ask = a.store.append(&conv.id, "human", "message", vec![], "hello").unwrap();
        let mirror = b.file(&packet("node-a", "p1", a.outgoing(&ask).unwrap()), "MacBook").unwrap().unwrap();
        assert!(b.outgoing(&mirror).is_none(), "what was copied in isn't sent back");

        // The terminal writes straight into the copy; the window then shows it and it is sent.
        let typed = b.store.append(&mirror.conversation, "human", "message", vec![], "please update").unwrap();
        let payload = b.outgoing(&typed).expect("sent to the owner");
        assert!(b.outgoing(&typed).is_none(), "once");
        a.file(&packet("node-b", "r1", payload), "PC").unwrap().unwrap();
        assert_eq!(relayed.lock().unwrap().clone(), vec!["please update".to_string()], "the owner records it and runs its turn");

        // Typed in the window instead: `reply` sends it, and showing it doesn't send it again.
        let (shown, _) = b.reply(&mirror.conversation, "and restart", &[]).unwrap();
        assert!(b.outgoing(&shown).is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn linked_computers_share_and_record_host_resources() {
        let root = std::env::temp_dir().join(format!("peer-sync-res-{}", uuid::Uuid::new_v4()));
        let b = Sync::new(Arc::new(Store::new(root.join("c")).unwrap()), &root);
        let sample = crate::resources::HostResources {
            computer: "MSI-AGENT47".into(),
            os: "windows".into(),
            build_arch: Some("aarch64".into()),
            free_disk_bytes: 15 * 1024 * 1024 * 1024,
            total_disk_bytes: 1024 * 1024 * 1024 * 1024,
            cpu_percent: 18,
            memory_percent: 32,
            total_memory_mb: 16384,
            available_memory_mb: Some(11000),
            cores: 16,
            tools: vec!["cargo".into(), "git".into(), "ggml-rpc-server".into()],
            updated_at: 100000,
        };
        let packet = packet(
            "node-windows",
            "res1",
            serde_json::json!({
                "conversation": "",
                "title": "",
                "id": "res1",
                "sender": "system",
                "kind": "resources",
                "model_capabilities": [
                    { "agent": "qwen", "model": "Qwen/Qwen2.5:3b", "runner": "ollama" },
                    { "agent": "unsafe agent", "model": "bad", "runner": "shell" }
                ],
                "voice_capabilities": [
                    { "id": "piper/lessac", "name": "Lessac", "lang": "en-US" },
                    { "id": "bad id", "name": "Unusable", "lang": "en" }
                ],
                "text": serde_json::to_string(&sample).unwrap(),
            }),
        );
        let res = b.file(&packet, "MSI-AGENT47").unwrap();
        assert!(res.is_none());
        let mut second = packet.clone();
        second.id = "res2".into();
        second.node_id = "node-second".into();
        second.payload["resource_request_id"] = serde_json::json!("memory-request-1");
        b.file(&second, "MSI-AGENT47").unwrap();
        let recorded = b.peer_resources();
        assert_eq!(recorded.len(), 2);
        assert_eq!(recorded.get("node-windows"), Some(&sample));
        assert_eq!(recorded.get("node-second"), Some(&sample));
        let capabilities = b.peer_model_capabilities();
        assert_eq!(capabilities["node-windows"], vec![crate::customai::ModelCapability {
            agent: "qwen".into(), model: "Qwen/Qwen2.5:3b".into(), runner: "ollama".into(),
        }]);
        assert_eq!(b.peer_voice_capabilities()["node-windows"], vec![crate::voice_packs::VoiceProfile {
            id: "piper/lessac".into(), name: "Lessac".into(), lang: "en-US".into(),
        }]);
        second.id = "resources-no-voices".into();
        second.payload["voice_capabilities"] = serde_json::json!([]);
        b.file(&second, "MSI-AGENT47").unwrap();
        assert!(b.peer_voice_capabilities()["node-second"].is_empty());
        *b.me.lock().unwrap() = "owner-node".into();
        let conversation = b.store.create("Linked local capability filtering").unwrap();
        crate::auto_run::set(b.store.dir(), &conversation.id, true).unwrap();
        let now = crate::store::now_ms();
        let ts = now.saturating_sub(crate::autocontinue::AUTO_RUN_DELAY_SECS * 1000);
        let requests = vec![
            crate::autocontinue::RemoteApprovalRequest { source: "ev:node-windows/qwen-request".into(), sender: "qwen".into(), index: 0, ts, seq: 1 },
            crate::autocontinue::RemoteApprovalRequest { source: "ev:node-windows/claude-request".into(), sender: "claude".into(), index: 0, ts, seq: 2 },
        ];
        let intent = b.owner_approval_packet(&conversation.id, "node-windows", &requests, now).unwrap();
        assert_eq!(intent["text"].as_str(), Some("[[\"ev:node-windows/claude-request\",0]]"));
        let reports = b.peer_resource_reports();
        assert!(!reports["node-windows"].supports_request_id);
        assert!(reports["node-second"].supports_request_id);
        assert_eq!(reports["node-second"].request_id.as_deref(), Some("memory-request-1"));
        second.id = "res3".into();
        second.payload["resource_request_id"] = Value::Null;
        b.file(&second, "MSI-AGENT47").unwrap();
        let reports = b.peer_resource_reports();
        assert!(reports["node-second"].supports_request_id);
        assert!(reports["node-second"].request_id.is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn remote_process_control_packets_record_replay_once() {
        let root = std::env::temp_dir().join(format!("peer-sync-proc-{}", uuid::Uuid::new_v4()));
        let sync = Sync::new(Arc::new(Store::new(root.join("c")).unwrap()), &root);
        let request_id = uuid::Uuid::new_v4().to_string();
        let req_packet = packet(
            "node-windows",
            "proc-req-1",
            serde_json::json!({
                "conversation": "",
                "title": "",
                "id": "proc-req-1",
                "sender": "system",
                "kind": crate::peer_processes::REQUEST_KIND,
                "to": [],
                "text": serde_json::json!({ "request_id": request_id }).to_string(),
            }),
        );
        assert!(sync.file(&req_packet, "MSI-AGENT47").unwrap().is_none());
        assert!(sync.mirrors.lock().unwrap().filed.contains("proc-req-1"));
        assert!(sync.file(&req_packet, "MSI-AGENT47").unwrap().is_none());

        let resp_packet = packet(
            "node-windows",
            "proc-resp-1",
            serde_json::json!({
                "conversation": "",
                "title": "",
                "id": "proc-resp-1",
                "sender": "system",
                "kind": crate::peer_processes::RESPONSE_KIND,
                "to": [],
                "text": serde_json::json!({
                    "request_id": request_id,
                    "error": "unavailable",
                }).to_string(),
            }),
        );
        assert!(sync.file(&resp_packet, "MSI-AGENT47").unwrap().is_none());
        assert!(sync.mirrors.lock().unwrap().filed.contains("proc-resp-1"));

        // Process actions use the same durable replay gate, never ordinary chat routing.
        let action_packet = packet(
            "node-windows",
            "proc-action-1",
            serde_json::json!({
                "conversation": "",
                "title": "",
                "id": "proc-action-1",
                "sender": "system",
                "kind": crate::process_actions::REQUEST_KIND,
                "to": [],
                "text": serde_json::json!({
                    "request_id": uuid::Uuid::new_v4().to_string(),
                    "requested_at_ms": crate::store::now_ms(),
                    "operation": { "action": "stop", "identity": {
                        "pid": 42, "name": "Synthetic", "start_time_secs": 1, "token": "synthetic"
                    } }
                }).to_string(),
            }),
        );
        assert!(sync.file(&action_packet, "MSI-AGENT47").unwrap().is_none());
        assert!(sync.mirrors.lock().unwrap().filed.contains("proc-action-1"));
        assert!(sync.file(&action_packet, "MSI-AGENT47").unwrap().is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    fn large_task_replica() -> (PathBuf, Sync, Sync) {
        let root = std::env::temp_dir().join(format!("peer-large-board-{}", uuid::Uuid::new_v4()));
        let a = Sync::new(Arc::new(Store::new(root.join("a/conversations")).unwrap()), &root.join("a"));
        let b = Sync::new(Arc::new(Store::new(root.join("b/conversations")).unwrap()), &root.join("b"));
        let ops: Vec<_> = (0..400).map(|number| crate::tasks::Op::Add {
            title: format!("Retained work {number}"), owner: None, priority: crate::tasks::Priority::Normal,
        }).collect();
        crate::tasks::apply(a.store.dir(), "any", "human", &ops).unwrap();
        (root, a, b)
    }

    #[test]
    fn busy_chat_traffic_cannot_starve_task_board_pages() {
        let mut waiting = HashMap::new();
        let start = std::time::Instant::now();
        assert!(!board_page_ready(&mut waiting, "node-b", 1, false, start));
        assert!(!board_page_ready(
            &mut waiting,
            "node-b",
            1,
            false,
            start + BOARD_STARVATION - std::time::Duration::from_millis(1),
        ));
        assert!(board_page_ready(
            &mut waiting,
            "node-b",
            1,
            false,
            start + BOARD_STARVATION,
        ));
        assert!(!board_page_ready(
            &mut waiting,
            "node-b",
            1,
            false,
            start + BOARD_STARVATION + std::time::Duration::from_secs(1),
        ));
        assert!(board_page_ready(&mut waiting, "node-b", 1, true, start));
        assert!(waiting.is_empty(), "an empty transport queue resets the starvation timer");
        assert!(!board_page_ready(
            &mut waiting,
            "node-b",
            2,
            false,
            start + BOARD_STARVATION * 3,
        ));
    }

    #[test]
    fn task_board_session_changes_reoffer_complete_and_partial_cycles() {
        let (root, a, _) = large_task_replica();
        let peers = ["node-b".to_string()];
        let first_session = [("node-b".to_string(), 1)];
        let next_session = [("node-b".to_string(), 2)];
        let encoded = a.board_packets().unwrap();
        assert_eq!(encoded.packets.len(), 2);
        a.refresh_board_sessions(&first_session);
        for _ in 0..encoded.packets.len() {
            a.queue_board_sync(&peers, |_, _| Ok(())).unwrap();
        }
        assert_eq!(a.board_sent.lock().unwrap().get("node-b"), Some(&encoded.fingerprint));
        a.refresh_board_sessions(&first_session);
        a.queue_board_sync(&peers, |_, _| panic!("unchanged session already received this fingerprint")).unwrap();

        // A reconnect need not be observed as offline to invalidate the completed receipt.
        a.refresh_board_sessions(&next_session);
        assert!(!a.board_sent.lock().unwrap().contains_key("node-b"));
        a.queue_board_sync(&peers, |_, value| {
            assert_eq!(board_body(value), encoded.packets[0]); Ok(())
        }).unwrap();
        a.refresh_board_sessions(&next_session);
        a.queue_board_sync(&peers, |_, value| {
            assert_eq!(board_body(value), encoded.packets[1], "unchanged session keeps partial progress"); Ok(())
        }).unwrap();

        a.refresh_board_sessions(&[]);
        assert!(a.board_sessions.lock().unwrap().is_empty());
        assert!(a.board_sent.lock().unwrap().is_empty());
        a.refresh_board_sessions(&next_session);
        a.queue_board_sync(&peers, |_, value| {
            assert_eq!(board_body(value), encoded.packets[0]); Ok(())
        }).unwrap();
        let third_session = [("node-b".to_string(), 3)];
        a.refresh_board_sessions(&third_session);
        a.queue_board_sync(&peers, |_, value| {
            assert_eq!(board_body(value), encoded.packets[0], "partial transfer restarts at page zero after reconnect"); Ok(())
        }).unwrap();

        // Process restart also replays from zero; repeated chunks merge idempotently.
        let restarted = Sync::new(a.store.clone(), &root.join("a"));
        restarted.refresh_board_sessions(&third_session);
        restarted.queue_board_sync(&peers, |_, value| {
            let value = board_body(value);
            let mut expected = encoded.packets[0].clone();
            assert_ne!(value["id"], expected["id"], "restart allocates a fresh transport envelope");
            expected["id"] = value["id"].clone();
            assert_eq!(value, expected, "stable task records replay the same first page"); Ok(())
        }).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn task_board_old_session_admission_cannot_complete_a_new_sessions_cycle() {
        let (root, a, _) = large_task_replica();
        let peers = ["node-b".to_string()];
        a.refresh_board_sessions(&[("node-b".to_string(), 1)]);
        a.queue_board_sync(&peers, |_, _| {
            // Model reconnect while transport persistence is in flight. The new cycle has the
            // same fingerprint and next index, so those fields alone cannot fence completion.
            a.refresh_board_sessions(&[("node-b".to_string(), 2)]);
            assert!(a.queue_board_sync(&peers, |_, _| Err("new session admission failed".into())).is_err());
            Ok(())
        }).unwrap();
        let transfers = a.board_transfers.lock().unwrap();
        assert_eq!(transfers["node-b"].session, Some(2));
        assert_eq!(transfers["node-b"].next, 0, "old admission cannot skip the new cycle's first page");
        assert!(!transfers["node-b"].admitting);
        drop(transfers);
        assert!(!a.board_sent.lock().unwrap().contains_key("node-b"));
        let encoded = a.board_packets().unwrap();
        a.queue_board_sync(&peers, |_, value| {
            assert_eq!(board_body(value), encoded.packets[0]); Ok(())
        }).unwrap();
        a.queue_board_sync(&peers, |_, value| {
            assert_eq!(board_body(value), encoded.packets[1]); Ok(())
        }).unwrap();
        assert_eq!(a.board_sent.lock().unwrap().get("node-b"), Some(&encoded.fingerprint));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn task_chunks_wait_for_ready_peers_resume_failed_admission_and_mark_only_complete_cycles() {
        let (root, a, b) = large_task_replica();
        let peers = ["node-b".to_string()];
        let encoded = a.board_packets().unwrap();
        assert_eq!(encoded.packets.len(), 2);
        assert!(a.board_packet().is_none(), "a multi-page board must never be mistaken for its first page");
        let mut admitted = Vec::new();
        a.queue_board_sync_ready(&peers, |_| true, |_, value| {
            assert!(a.board_transfers.try_lock().is_ok(), "transport I/O does not hold transfer state");
            assert!(serde_json::to_vec(&value).unwrap().len() <= BOARD_PACKET_BYTES);
            admitted.push(value); Ok(())
        }).unwrap();
        assert_eq!(admitted.len(), 1, "only one page is admitted before an acknowledgement");
        assert!(!a.board_sent.lock().unwrap().contains_key("node-b"));
        a.queue_board_sync_ready(&peers, |_| false, |_, _| panic!("the prior packet is still queued")).unwrap();
        let mut failed = None;
        assert!(a.queue_board_sync_ready(&peers, |_| true, |_, value| {
            failed = Some(value); Err("simulated outbox admission failure".into())
        }).is_err());
        assert!(!a.board_sent.lock().unwrap().contains_key("node-b"));
        a.queue_board_sync_ready(&peers, |_| true, |_, value| {
            assert_eq!(Some(&value), failed.as_ref(), "retry resumes the failed page instead of restarting at page zero");
            admitted.push(value); Ok(())
        }).unwrap();
        assert_eq!(a.board_sent.lock().unwrap().get("node-b"), Some(&encoded.fingerprint));
        assert!(!a.board_transfers.lock().unwrap().contains_key("node-b"));
        a.queue_board_sync_ready(&peers, |_| true, |_, _| panic!("the complete fingerprint is already admitted")).unwrap();
        assert!(a.board_acked.lock().unwrap().get("node-b").is_none(), "transport admission alone is not sync completion");
        let receipt_meta: BoardSyncMeta = serde_json::from_value(
            admitted.last().unwrap()["board_sync"].clone(),
        ).unwrap();
        let receipt = Sync::board_ack(receipt_meta, true).unwrap();
        a.file(&packet("node-b", "board-receipt", receipt), "PC").unwrap();
        assert_eq!(
            a.board_acked.lock().unwrap().get("node-b"),
            a.board_cycles.lock().unwrap().get("node-b"),
            "only the peer's saved-merge receipt completes the task-board cycle",
        );
        for (index, value) in admitted.iter().chain(admitted.iter()).enumerate() {
            b.file(&packet("node-a", &format!("chunk-{index}"), value.clone()), "PC").unwrap();
        }
        assert_eq!(crate::tasks::load(b.store.dir(), "after-reconnect").tasks.len(), 400);
        assert_eq!(crate::tasks::snapshot(a.store.dir()).unwrap(), crate::tasks::snapshot(b.store.dir()).unwrap());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_rejected_task_board_cycle_is_visible_and_retried_with_a_new_identity() {
        let (root, a, _) = large_task_replica();
        let peers = ["node-b".to_string()];
        let mut admitted = Vec::new();
        let page_count = a.board_packets().unwrap().packets.len();
        for _ in 0..page_count {
            a.queue_board_sync(&peers, |_, value| { admitted.push(value); Ok(()) }).unwrap();
        }
        let rejected_meta: BoardSyncMeta = serde_json::from_value(
            admitted.last().unwrap()["board_sync"].clone(),
        ).unwrap();
        let rejected_cycle = rejected_meta.cycle.clone();
        let rejection = Sync::board_ack(rejected_meta, false).unwrap();
        a.file(&packet("node-b", "board-rejected", rejection), "PC").unwrap();
        assert_eq!(
            a.board_peer_errors.lock().unwrap().get("node-b").map(String::as_str),
            Some(NETWORK_TASKS_REJECTED),
        );
        assert!(!a.board_sent.lock().unwrap().contains_key("node-b"));
        assert!(!a.board_cycles.lock().unwrap().contains_key("node-b"));

        let mut retried = None;
        a.queue_board_sync(&peers, |_, value| { retried = Some(value); Ok(()) }).unwrap();
        let retried_meta: BoardSyncMeta = serde_json::from_value(
            retried.unwrap()["board_sync"].clone(),
        ).unwrap();
        assert_ne!(retried_meta.cycle, rejected_cycle);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_mutation_during_a_task_transfer_finishes_the_fixed_cycle_then_sends_the_latest_state() {
        let (root, a, b) = large_task_replica();
        let peers = ["node-b".to_string()];
        let previous = a.board_packets().unwrap().fingerprint;
        let mut admitted = Vec::new();
        a.queue_board_sync(&peers, |_, value| { admitted.push(value); Ok(()) }).unwrap();
        crate::tasks::apply(a.store.dir(), "other-chat", "human", &[crate::tasks::Op::Add {
            title: "New work while the old pages drain".into(), owner: None, priority: crate::tasks::Priority::High,
        }]).unwrap();
        let latest = a.board_packets().unwrap();
        assert_ne!(previous, latest.fingerprint);
        a.queue_board_sync(&peers, |_, value| { admitted.push(value); Ok(()) }).unwrap();
        assert_eq!(a.board_sent.lock().unwrap().get("node-b"), Some(&previous));
        for _ in 0..latest.packets.len() {
            a.queue_board_sync(&peers, |_, value| { admitted.push(value); Ok(()) }).unwrap();
        }
        assert_eq!(a.board_sent.lock().unwrap().get("node-b"), Some(&latest.fingerprint));
        for (index, value) in admitted.into_iter().enumerate() {
            b.file(&packet("node-a", &format!("changed-chunk-{index}"), value), "PC").unwrap();
        }
        assert_eq!(crate::tasks::load(b.store.dir(), "any").tasks.len(), 401);
        assert!(crate::tasks::load(b.store.dir(), "any").tasks.iter().any(|task| task.title == "New work while the old pages drain"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn task_chunk_budget_includes_escaped_json_in_the_shared_wrapper() {
        let root = std::env::temp_dir().join(format!("peer-escaped-board-{}", uuid::Uuid::new_v4()));
        let sync = Sync::new(Arc::new(Store::new(root.join("conversations")).unwrap()), &root);
        let ops: Vec<_> = (1..=200).flat_map(|number| [
            crate::tasks::Op::Add { title: format!("{number}{}", "\"".repeat(130)), owner: None, priority: crate::tasks::Priority::Normal },
            crate::tasks::Op::Block { task: format!("#{number}"), note: Some("\"\\\u{0001}".repeat(40)) },
        ]).collect();
        crate::tasks::apply(sync.store.dir(), "any", "human", &ops).unwrap();
        let encoded = sync.board_packets().unwrap();
        assert!(encoded.packets.len() > 1, "the byte budget splits even a single 200-task board");
        let mut count = 0;
        for packet in encoded.packets.iter() {
            assert!(serde_json::to_vec(packet).unwrap().len() <= BOARD_PACKET_BYTES);
            let body: Value = serde_json::from_str(packet["text"].as_str().unwrap()).unwrap();
            count += body["tasks"].as_array().unwrap().len();
        }
        assert_eq!(count, 200, "chunking retains every escaped record");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn legacy_v1_cannot_remove_work_and_v2_completed_deletions_still_converge() {
        let root = std::env::temp_dir().join(format!("peer-task-version-fence-{}", uuid::Uuid::new_v4()));
        let a = Sync::new(Arc::new(Store::new(root.join("a/conversations")).unwrap()), &root.join("a"));
        let b = Sync::new(Arc::new(Store::new(root.join("b/conversations")).unwrap()), &root.join("b"));
        crate::tasks::apply(a.store.dir(), "any", "human", &[crate::tasks::Op::Add {
            title: "Preserve unfinished work".into(), owner: None, priority: crate::tasks::Priority::Normal,
        }]).unwrap();
        let initial = a.board_packet().unwrap().1;
        b.file(&packet("node-a", "v2-initial", initial.clone()), "PC").unwrap();
        let mut old = initial;
        old["kind"] = Value::String("network_tasks_v1".into());
        let mut old_body: Value = serde_json::from_str(old["text"].as_str().unwrap()).unwrap();
        let record = old_body["tasks"].as_array_mut().unwrap().remove(0);
        old_body["tombstones"] = serde_json::json!([{
            "key": record["key"], "preferred_id": record["task"]["id"],
            "revision": {"counter": 999, "replica": "old-peer"},
        }]);
        old["text"] = Value::String(serde_json::to_string(&old_body).unwrap());
        assert!(b.file(&packet("node-a", "unsafe-v1", old), "PC").unwrap().is_none());
        assert_eq!(crate::tasks::load(b.store.dir(), "any").tasks.len(), 1);
        crate::tasks::apply(a.store.dir(), "any", "human", &[
            crate::tasks::Op::Done { task: "#1".into() },
            crate::tasks::Op::Drop { task: "#1".into() },
        ]).unwrap();
        let completed = a.board_packet().unwrap().1;
        assert_eq!(completed["kind"], "network_tasks_v2");
        b.file(&packet("node-a", "v2-completed", completed), "PC").unwrap();
        assert!(crate::tasks::load(b.store.dir(), "any").tasks.is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }
}
