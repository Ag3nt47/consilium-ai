//! Direct link between this computer and the user's other paired computers (Mac, Windows, Linux).
//!
//! * Pairing: the host shows a one-time 6-digit code; the joiner types it. SPAKE2 turns the code
//!   into a shared key, so an eavesdropper learns nothing and an active attacker gets one guess per
//!   attempt. A code expires after 5 minutes or 3 wrong tries.
//! * Transport: TCP on port 8470, one JSON object per line. After pairing every frame is sealed
//!   with ChaCha20-Poly1305 and every packet is an HMAC-authenticated `PeerPacket`; sessions start
//!   with a fresh challenge in both directions, so a recorded session can't be replayed.
//! * Delivery: durable packets go through the crash-safe `ReplayLedger`, are appended (fsynced)
//!   to `inbox.jsonl` and only then acknowledged, so nothing is lost or taken in twice.
//!   Unacknowledged outgoing packets are kept in `outbox.json`, survive a restart, and are
//!   re-sent, re-stamped, on reconnect. Linked searches keep the normal acknowledgements and
//!   replay IDs, but their questions and answers only queue in memory.
//! * A whole pairing handshake must finish within `PAIR_TIMEOUT`, so a stalled stranger can't hold
//!   the code. Learned routes are limited to private-LAN / Tailscale addresses on the link port.
//! * Health: a heartbeat every 3 s; a silent link is dropped after 10 s and redialled from 2 s,
//!   backing off to 30 s.
//! * Routes: each side advertises every local address (cable, Wi-Fi, Tailscale). The dialler tries
//!   them all at once and keeps the one that answers first, so the fastest working route wins and
//!   a failed route falls back to the next on the following attempt.

use crate::conversation_cleanup::CleanupTarget;
use crate::peer_protocol::{PacketKind, PeerPacket, ReplayDisposition, ReplayLedger};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use spake2::{Ed25519Group, Identity, Password, Spake2};
use std::collections::{HashMap, VecDeque};
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::{IpAddr, Ipv6Addr, SocketAddr, SocketAddrV6};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpSocket, TcpStream};
use tokio::sync::{mpsc, oneshot, Notify};
use tokio_util::sync::CancellationToken;

#[path = "link_discovery.rs"]
mod discovery;

#[path = "link_probe_status.rs"]
mod probe_status;

#[path = "link_compute_routes.rs"]
mod compute_routes;

#[path = "link_hybrid.rs"]
pub(crate) mod hybrid;

#[cfg(windows)]
#[path = "link_wired_failback.rs"]
mod wired_failback;

pub const PORT: u16 = 8470;
const HEARTBEAT: Duration = Duration::from_millis(1500);
const DEAD_AFTER_MS: u64 = 4_000;
const SIGNAL_REPORT_TTL: Duration = Duration::from_millis(DEAD_AFTER_MS);
const BLUETOOTH_ADVERTISEMENT_TTL: Duration = Duration::from_millis(DEAD_AFTER_MS);
const SESSION_WRITE_IDLE: Duration = Duration::from_millis(DEAD_AFTER_MS);
const RETRY_MIN: Duration = Duration::from_millis(1000);
const RETRY_MAX: Duration = Duration::from_secs(30);
const CONNECT_TIMEOUT: Duration = Duration::from_millis(1500);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
const PAIR_TIMEOUT: Duration = Duration::from_secs(10);
const PAIR_TTL_MS: u64 = 5 * 60 * 1000;
const PAIR_ATTEMPTS: u32 = 3;
const LINE_LIMIT: usize = 3 * 1024 * 1024;
/// Reliable packets queued per paired computer before new sends are refused. Session-scoped
/// chat sync frames are dropped at each new session, so this holds real messages, task pages
/// and files: room for a long outage or a newly paired computer's catch-up.
const OUTBOX_LIMIT: usize = 5000;
/// Unacknowledged reliable packets allowed on the wire per session; each ack releases the next.
const SEND_WINDOW: usize = 64;
/// If no ack arrives for this long, the in-flight set is cleared and the oldest packets resent.
const WINDOW_STALL_MS: u64 = 30_000;
const TRIAL_CHUNK_BYTES: usize = 8 * 1024;
const TRIAL_CHUNKS: usize = 4;
const TRIAL_INTERVAL: Duration = Duration::from_millis(75);
const BLUETOOTH_CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const AI_STATUS_FRAME_LIMIT: u64 = 16 * 1024;
/// Radio recovery is deliberately slower than route redial. A disabled radio
/// gets a bounded enable attempt while ordinary PeerLink authentication keeps
/// retrying; flapping hardware never creates a hot loop.
const RADIO_RECOVERY_COOLDOWN: Duration = Duration::from_secs(30);
#[cfg(any(windows, test))]
const WIRED_LOSS_DEBOUNCE: Duration = Duration::from_secs(5);

#[cfg(any(windows, test))]
#[derive(Default)]
struct WiredLoss {
    saw_carrier: bool,
    down_since: Option<Instant>,
}

#[cfg(any(windows, test))]
impl WiredLoss {
    fn observe(&mut self, connected: Option<bool>, now: Instant) -> bool {
        match connected {
            Some(true) => {
                self.saw_carrier = true;
                self.down_since = None;
            }
            Some(false) if self.saw_carrier => {
                return now.duration_since(*self.down_since.get_or_insert(now)) >= WIRED_LOSS_DEBOUNCE;
            }
            _ => self.down_since = None,
        }
        false
    }
}

/// The authenticated protocol consumes bytes independently of the physical transport.
pub trait LinkIo: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> LinkIo for T {}
pub type LinkStream = Box<dyn LinkIo>;
type LinkReadHalf = tokio::io::ReadHalf<LinkStream>;
type LinkWriteHalf = tokio::io::WriteHalf<LinkStream>;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RouteEvidence {
    Tcp { local_addr: SocketAddr, remote_addr: SocketAddr, local_interface: Option<String> },
    BluetoothRfcomm { local_adapter: String, remote_device: String, service_uuid: String, channel: u8 },
}

pub struct LinkConnection {
    pub stream: LinkStream,
    pub evidence: RouteEvidence,
}

impl LinkConnection {
    fn tcp(stream: TcpStream) -> Result<Self, String> {
        let _ = stream.set_nodelay(true);
        let local_addr = stream.local_addr().map_err(|error| error.to_string())?;
        let remote_addr = stream.peer_addr().map_err(|error| error.to_string())?;
        let local_interface = if_addrs::get_if_addrs().ok().and_then(|interfaces| interface_name(&interfaces, local_addr.ip()));
        Ok(Self { stream: Box::new(stream), evidence: RouteEvidence::Tcp { local_addr, remote_addr, local_interface } })
    }
}

impl RouteEvidence {
    fn local_addr(&self) -> Option<SocketAddr> {
        match self { Self::Tcp { local_addr, .. } => Some(*local_addr), Self::BluetoothRfcomm { .. } => None }
    }

    fn remote_addr(&self) -> Option<SocketAddr> {
        match self { Self::Tcp { remote_addr, .. } => Some(*remote_addr), Self::BluetoothRfcomm { .. } => None }
    }

    fn local_interface(&self) -> Option<String> {
        match self {
            Self::Tcp { local_interface, .. } => local_interface.clone(),
            Self::BluetoothRfcomm { local_adapter, .. } => Some(format!("Bluetooth RFCOMM ({local_adapter})")),
        }
    }

    fn local_identity(&self) -> Option<String> {
        match self {
            Self::Tcp { local_interface, .. } => local_interface.as_ref().map(|name| format!("tcp:{name}")),
            Self::BluetoothRfcomm { local_adapter, .. } => Some(format!("rfcomm:{local_adapter}")),
        }
    }

    fn remote_endpoint(&self) -> String {
        match self {
            Self::Tcp { remote_addr, .. } => remote_addr.to_string(),
            Self::BluetoothRfcomm { remote_device, .. } => format!("rfcomm://{}", remote_device.to_ascii_uppercase()),
        }
    }
}

/// Fixed service, strict address, and no persisted RFCOMM channel numbers.
pub(crate) fn bluetooth_address(endpoint: &str) -> Option<String> {
    crate::bluetooth::device_address(endpoint)
}

#[derive(Deserialize)]
pub struct TransferPath {
    #[serde(default)]
    source: Option<IpAddr>,
    endpoint: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct TransferReceipt {
    sha256: String,
    bytes: usize,
    #[serde(default)]
    receiver_ip: Option<IpAddr>,
    #[serde(default)]
    receiver_interface: Option<String>,
    #[serde(default)]
    route_evidence: Option<RouteEvidence>,
    received_ms: u64,
    clock_id: String,
}

#[derive(Debug, Serialize)]
pub struct TransferResult {
    source: Option<ProbeSource>,
    endpoint: String,
    route_evidence: Option<RouteEvidence>,
    receipts: Vec<TransferReceipt>,
    median_probe_ms: Option<u64>,
    error: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct TransferTrial {
    paths: Vec<TransferResult>,
    overlap_ms: Option<u64>,
    distinct_receiver_interfaces: bool,
    compute_routes: compute_routes::ComputeRoutes,
}

fn verified_receiver_interface(path: &TransferResult) -> Option<String> {
    if path.error.is_some() || path.receipts.len() != TRIAL_CHUNKS {
        return None;
    }
    let first = receipt_interface(&path.receipts[0])?;
    path.receipts.iter().all(|receipt| receipt_interface(receipt).as_ref() == Some(&first))
        .then_some(first)
}

fn distinct_receiver_interfaces(paths: &[TransferResult]) -> bool {
    let mut interfaces = std::collections::HashSet::new();
    paths.len() >= 2 && paths.iter().all(|path| verified_receiver_interface(path).is_some_and(|name| interfaces.insert(name)))
}

fn transfer_overlap(paths: &[TransferResult]) -> Option<u64> {
    let clock_id = &paths.first()?.receipts.first()?.clock_id;
    let mut latest_start = 0;
    let mut earliest_end = u64::MAX;
    for path in paths {
        if path.receipts.len() != TRIAL_CHUNKS || path.receipts.iter().any(|receipt| receipt.clock_id != *clock_id) {
            return None;
        }
        latest_start = latest_start.max(path.receipts.first()?.received_ms);
        earliest_end = earliest_end.min(path.receipts.last()?.received_ms);
    }
    earliest_end.checked_sub(latest_start).filter(|ms| {
        *ms > 0 && paths.len() >= 2 && paths.iter().all(|path| {
            path.receipts.iter().any(|receipt| (latest_start..=earliest_end).contains(&receipt.received_ms))
        })
    })
}

fn receipt_interface(receipt: &TransferReceipt) -> Option<String> {
    receipt.route_evidence.as_ref().and_then(RouteEvidence::local_identity)
        .or_else(|| receipt.receiver_interface.as_ref().map(|name| format!("tcp:{name}")))
}

fn transfer_receipt(payload: &str, evidence: &RouteEvidence) -> Result<TransferReceipt, String> {
    if payload.len() != TRIAL_CHUNK_BYTES || !payload.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("invalid transfer chunk".into());
    }
    static CLOCK: OnceLock<(Instant, String)> = OnceLock::new();
    let (started, clock_id) = CLOCK.get_or_init(|| (Instant::now(), random_hex(16)));
    let received_ms = started.elapsed().as_millis() as u64;
    let receiver_ip = evidence.local_addr().map(|address| address.ip().to_canonical());
    let receiver_interface = evidence.local_interface();
    Ok(TransferReceipt {
        sha256: hex(&Sha256::digest(payload.as_bytes())),
        bytes: payload.len(),
        receiver_ip,
        receiver_interface,
        route_evidence: Some(evidence.clone()),
        received_ms,
        clock_id: clock_id.clone(),
    })
}

fn receipt_matches_path(receipt: &TransferReceipt, evidence: &RouteEvidence, source: Option<&ProbeSource>) -> bool {
    match evidence {
        RouteEvidence::Tcp { local_addr, remote_addr, .. } => {
            source.is_some_and(|source| source.address.to_canonical() == local_addr.ip().to_canonical())
                && receipt.receiver_ip == Some(remote_addr.ip().to_canonical())
                && receipt.route_evidence.as_ref().is_none_or(|receiver| match receiver {
                    RouteEvidence::Tcp { local_addr, .. } => local_addr.ip().to_canonical() == remote_addr.ip().to_canonical(),
                    _ => false,
                })
        }
        RouteEvidence::BluetoothRfcomm { local_adapter: sender_adapter, remote_device: receiver_device, service_uuid, channel } => {
            source.is_none() && receipt.receiver_ip.is_none()
                && service_uuid.eq_ignore_ascii_case(crate::bluetooth::SERVICE_UUID)
                && receipt.route_evidence.as_ref().is_some_and(|receiver| match receiver {
                    RouteEvidence::BluetoothRfcomm { local_adapter, remote_device, service_uuid: receiver_uuid, channel: receiver_channel } => {
                        local_adapter.eq_ignore_ascii_case(receiver_device) && remote_device.eq_ignore_ascii_case(sender_adapter)
                            && receiver_uuid.eq_ignore_ascii_case(service_uuid) && receiver_channel == channel
                    }
                    _ => false,
                })
        }
    }
}

fn selected_endpoints(peer: &Peer, endpoints: &[String]) -> Result<Vec<String>, String> {
    if endpoints.len() > 12 || endpoints.iter().any(|endpoint| !peer.addrs.contains(endpoint)) {
        return Err("Choose saved endpoints for this linked computer".into());
    }
    Ok(peer.addrs.iter().filter(|endpoint| endpoints.is_empty() || endpoints.contains(endpoint)).take(12).cloned().collect())
}

/// Whether this computer's Signal connection is running, shared with linked computers in each
/// heartbeat so they can agree which one answers a phone message.
static SIGNAL_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// When the human last sent a message from this computer's own window (ms since the epoch).
static LOCAL_ACTIVE_MS: AtomicU64 = AtomicU64::new(0);

/// What this computer's AIs are doing right now, shared in each heartbeat: (turn id, label such
/// as "Claude in Plans"). Entries are removed by [`WorkingGuard`] when the answer ends.
static WORKING: Mutex<Vec<(u64, String)>> = Mutex::new(Vec::new());
static WORKING_SEQ: AtomicU64 = AtomicU64::new(1);
/// The latest git summary of the project folder an AI here worked in (see `prompt::git_summary`).
static GIT_SUMMARY: Mutex<Option<String>> = Mutex::new(None);
const STATUS_ITEMS: usize = 8;
const STATUS_CHARS: usize = 120;
const WORK_ACTIVITY_ITEMS: usize = 16;
const WORK_ACTIVITY_TTL: Duration = Duration::from_millis(DEAD_AFTER_MS);

/// The AI handshake. For each linked computer (node id): which of its AIs the AIs here have read
/// and then answered, as their AI -> our AIs (see `Link::acknowledge`). Shared in heartbeats, so
/// each side can show a check once AIs on both computers have heard each other.
static READ: Mutex<std::collections::BTreeMap<String, std::collections::BTreeMap<String, std::collections::BTreeSet<String>>>> =
    Mutex::new(std::collections::BTreeMap::new());
/// This computer's council members that are ready to answer, for the roll call in each heartbeat.
static COUNCIL: Mutex<Vec<String>> = Mutex::new(Vec::new());
pub(crate) const MAX_ROLL: usize = 16;

/// Records which council members here are ready to answer (installed, not out of usage).
pub fn set_council(ids: Vec<String>) {
    *COUNCIL.lock().unwrap() = ids.into_iter().take(MAX_ROLL).collect();
}

/// What the AIs here have read of `node_id`'s AIs, for its heartbeat: {their AI: [our AIs]}.
fn read_for(node_id: &str) -> Value {
    READ.lock().unwrap().get(node_id).map(|m| json!(m)).unwrap_or_else(|| json!({}))
}

#[derive(Serialize)]
struct LocalAiReport {
    council: Vec<String>,
    read: Value,
}

fn local_ai_report(node_id: &str) -> LocalAiReport {
    // Do not retain COUNCIL while taking READ: handshake reads them in the
    // opposite order. Both heartbeats and isolated probes use this snapshot.
    let council = COUNCIL.lock().unwrap().clone();
    let read = read_for(node_id);
    LocalAiReport { council, read }
}

fn read_ai_receipts(value: Option<&Value>) -> std::collections::BTreeMap<String, Vec<String>> {
    value.and_then(Value::as_object).map(|map|
        map.iter()
            .filter(|(ours, _)| crate::agents::all().iter().any(|ai| ai.id == ours.as_str()))
            .take(MAX_ROLL)
            .map(|(ours, theirs)| (ours.clone(), theirs.as_array().map(|ais| known_ais(ais.iter())).unwrap_or_default()))
            .collect()
    ).unwrap_or_default()
}

/// Known AI ids from another computer's list, so nothing odd reaches the screen.
fn known_ais<'a>(items: impl Iterator<Item = &'a Value>) -> Vec<String> {
    let known: Vec<&str> = crate::agents::all().into_iter().map(|a| a.id).collect();
    items.filter_map(Value::as_str).filter(|s| known.contains(s)).map(str::to_string).take(MAX_ROLL).collect()
}

/// One AI's side of the handshake with a linked computer.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct AiHandshake {
    pub ai: String,
    /// "here" for this computer's AI, "there" for the linked computer's.
    pub side: String,
    /// How AIs on the other computer address it, e.g. "@claude-lukes-mbp".
    pub handle: String,
    /// It has read a message from an AI on the other computer and answered.
    pub reads: bool,
    /// An AI on the other computer has read one of its messages and answered.
    pub read: bool,
}

/// Marks one AI answer as in progress on this computer until the returned guard is dropped.
pub fn working(label: &str) -> WorkingGuard {
    let id = WORKING_SEQ.fetch_add(1, Ordering::SeqCst);
    WORKING.lock().unwrap().push((id, clean_status(label)));
    WorkingGuard(id)
}

pub struct WorkingGuard(u64);

impl Drop for WorkingGuard {
    fn drop(&mut self) {
        if let Ok(mut w) = WORKING.lock() {
            w.retain(|(id, _)| *id != self.0);
        }
    }
}

/// Records the project folder's git summary to show on linked computers.
pub fn set_git_summary(summary: Option<String>) {
    *GIT_SUMMARY.lock().unwrap() = summary.map(|s| clean_status(&s));
}

/// One short line from another computer, safe to show: no control characters, bounded length.
fn clean_status(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(STATUS_CHARS).collect::<String>().trim().to_string()
}

/// Reads a peer's heartbeat activity list, keeping at most a few short, clean lines.
fn read_activity(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(clean_status).filter(|s| !s.is_empty()).take(STATUS_ITEMS).collect())
        .unwrap_or_default()
}

fn work_progress() -> &'static crate::live_turns::LiveTurns {
    static WORK_PROGRESS: OnceLock<crate::live_turns::LiveTurns> = OnceLock::new();
    WORK_PROGRESS.get_or_init(crate::live_turns::LiveTurns::default)
}

/// Keeps live progress in heartbeats without adding messages to the conversation journal.
pub fn note_turn(turn: &crate::engine::TurnState) {
    work_progress().turn(turn);
}

pub fn note_activity(activity: &crate::engine::AgentActivity) {
    work_progress().activity(activity);
}

fn clean_work_text(value: &str) -> String {
    clean_status(&crate::redact::scrub(value).split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Selects only public activity fields, bounds every string, and ignores malformed plan counts.
/// Unknown additional fields (including provider output or reasoning) never cross into the UI.
fn read_work_activities(value: Option<&Value>) -> Vec<crate::engine::AgentActivity> {
    let Some(items) = value.and_then(Value::as_array) else { return vec![] };
    let id = |value: &Value| -> Option<String> {
        let id = value.as_str()?;
        (!id.is_empty() && id.len() <= 128 && id.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')))
            .then(|| id.to_string())
    };
    let mut read: Vec<crate::engine::AgentActivity> = Vec::new();
    for value in items.iter().take(WORK_ACTIVITY_ITEMS * 4) {
        let Some((conversation, agent, started_at, updated_at)) = (|| Some((
            id(&value["conversation"])?, id(&value["agent"])?,
            value["started_at"].as_u64()?, value["updated_at"].as_u64()?,
        )))() else { continue };
        let text = |key: &str| clean_work_text(value[key].as_str().unwrap_or_default());
        let progress = (|| {
            let plan = &value["progress"];
            let completed = plan["completed"].as_u64()?;
            let total = plan["total"].as_u64()?;
            if total == 0 || total > 10_000 || completed > total { return None; }
            Some(crate::agents::PlanProgress {
                completed: completed as usize,
                total: total as usize,
                current_task: plan["current_task"].as_str().map(clean_work_text).filter(|task| !task.is_empty()),
            })
        })();
        let activity = crate::engine::AgentActivity {
            conversation, agent, kind: text("kind"), label: text("label"), detail: text("detail"),
            started_at, updated_at, progress,
        };
        if let Some(previous) = read.iter_mut().find(|a| a.conversation == activity.conversation && a.agent == activity.agent) {
            if activity.updated_at >= previous.updated_at { *previous = activity; }
        } else if read.len() < WORK_ACTIVITY_ITEMS {
            read.push(activity);
        }
    }
    read
}

fn local_work_activities() -> Vec<Value> {
    // Apply the same field and redaction bounds on output as on input.
    let value = serde_json::to_value(work_progress().activities(WORK_ACTIVITY_ITEMS)).ok();
    read_work_activities(value.as_ref()).into_iter().filter_map(|mut activity| {
        let (owner, conversation) = crate::peer_sync::progress_origin(&activity.conversation)?;
        activity.conversation = conversation;
        let mut value = serde_json::to_value(activity).ok()?;
        value["conversation_owner"] = json!(owner);
        Some(value)
    }).collect()
}

/// Heartbeats use the owner's conversation identity; only the receiving side can translate it
/// to its local mirror UUID. Unknown origins are ignored, rather than shown in a coincident UUID.
fn mapped_work_activities(
    value: Option<&Value>,
    resolve: impl Fn(&str, &str) -> Option<String>,
) -> Vec<crate::engine::AgentActivity> {
    let Some(items) = value.and_then(Value::as_array) else { return vec![] };
    let mapped: Vec<Value> = items.iter().take(WORK_ACTIVITY_ITEMS * 4).filter_map(|value| {
        let owner = value["conversation_owner"].as_str()?;
        let conversation = value["conversation"].as_str()?;
        if owner.is_empty() || owner.len() > 128 || conversation.is_empty() || conversation.len() > 128
            || !owner.bytes().chain(conversation.bytes()).all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        { return None; }
        let local = resolve(owner, conversation)?;
        Some(json!({
            "conversation": local, "agent": value["agent"], "kind": value["kind"],
            "label": value["label"], "detail": value["detail"],
            "started_at": value["started_at"], "updated_at": value["updated_at"],
            "progress": value["progress"],
        }))
    }).collect();
    read_work_activities(Some(&Value::Array(mapped)))
}

/// Records whether Signal is running on this computer.
pub fn set_signal_on(on: bool) {
    SIGNAL_ON.store(on, Ordering::SeqCst);
}

/// Whether the Signal session on this computer is connected right now.
pub fn signal_on() -> bool {
    SIGNAL_ON.load(Ordering::SeqCst)
}

/// Records that the human just used this computer directly.
pub fn note_local_activity() {
    LOCAL_ACTIVE_MS.store(now_ms(), Ordering::SeqCst);
}

fn local_activity() -> Vec<String> {
    WORKING.lock().unwrap().iter().map(|(_, l)| l.clone()).take(STATUS_ITEMS).collect()
}

/// One computer that can answer Signal: (node ID, last time the human used it).
pub type SignalCandidate<'a> = (&'a str, u64);

/// A unique, stable nickname for paired computer `node_id` among `peers` (node id, name).
pub fn nickname(node_id: &str, peers: &[(String, String)]) -> String {
    let clean = |n: &str| -> String {
        let n: String = n.chars().filter(|c| !c.is_control() && !matches!(c, '[' | ']' | '(' | ')')).take(40).collect();
        n.trim().to_string()
    };
    let name = peers.iter().find(|(id, _)| id == node_id).map(|(_, n)| clean(n)).unwrap_or_default();
    let tag: String = node_id.chars().filter(|c| c.is_ascii_alphanumeric()).take(4).collect();
    if name.is_empty() {
        return format!("linked computer · {tag}");
    }
    let shared = peers.iter().any(|(id, n)| id != node_id && clean(n).eq_ignore_ascii_case(&name));
    if shared { format!("{name} · {tag}") } else { name }
}

/// Whether this computer should answer a phone message, given the other linked computers that
/// are connected right now and running Signal. Every linked computer receives each message, so
/// exactly one must answer: the one the human used most recently, and on a tie the lowest node
/// ID. Every computer applies the same rule to the same heartbeat facts, so they agree.
pub fn answers_signal(me: SignalCandidate, others: &[SignalCandidate]) -> bool {
    others.iter().all(|&(id, active)| {
        if id == me.0 {
            return true;
        }
        me.1 > active || (me.1 == active && me.0 < id)
    })
}
/// `answers_signal` over the connected, Signal-running peers in `peers`.
fn answers_signal_from(cfg: &LinkConfig, peers: &HashMap<String, PeerState>) -> bool {
    let fresh = now_ms().saturating_sub(DEAD_AFTER_MS);
    let others: Vec<SignalCandidate> = peers
        .iter()
        .filter(|(_, s)| s.tx.is_some() && s.signal_on && s.last_seen_ms >= fresh)
        .map(|(id, s)| (id.as_str(), s.active_ms))
        .collect();
    answers_signal((cfg.node_id.as_str(), LOCAL_ACTIVE_MS.load(Ordering::SeqCst)), &others)
}
/// The higher node id dials too once its peer has been unreachable this long.
const BACKUP_DIAL_AFTER_MS: u64 = 2_500;
const PAIR_ID: &[u8] = b"consilium-link-pair-v1";

pub type Handler = Arc<dyn Fn(&PeerPacket) -> Result<(), String> + Send + Sync>;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Peer {
    pub node_id: String,
    pub name: String,
    /// Hex-encoded 32-byte link key. Never leaves this computer's config file.
    key: String,
    pub addrs: Vec<String>,
}

fn has_disconnected_saved_peer(peers: &[Peer], states: &HashMap<String, PeerState>) -> bool {
    peers
        .iter()
        .any(|peer| !states.get(&peer.node_id).is_some_and(|state| state.tx.is_some()))
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct LinkConfig {
    pub enabled: bool,
    pub node_id: String,
    pub name: String,
    pub peers: Vec<Peer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    backup_wifi: Option<crate::wifi::BackupWifiProfile>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PeerView {
    pub node_id: String,
    pub name: String,
    pub connected: bool,
    pub supports_lan_notes: bool,
    /// Whether the current session has the post-quantum layer (see `hybrid`).
    pub hybrid: bool,
    pub route: Option<String>,
    pub local_interface: Option<String>,
    pub route_evidence: Option<RouteEvidence>,
    pub rtt_ms: Option<u64>,
    pub last_seen_ms: Option<u64>,
    pub queued: usize,
    pub rejected: u64,
    pub last_rejection: Option<String>,
    pub peer_clock_gap_ms: Option<i64>,
    /// What the AIs on that computer are answering right now, e.g. "Claude in Plans".
    pub activity: Vec<String>,
    /// Conversation-scoped live task/plan progress from the peer's current heartbeat.
    pub work_activities: Vec<crate::engine::AgentActivity>,
    /// Its project folder's git state, e.g. "consilium-ai · main · 2 changed".
    pub git: Option<String>,
    /// The Consilium build it runs, so updates can be kept in step (see `follow`).
    pub build: Option<crate::build_id::Build>,
    /// Every AI on both computers, and whether it has heard and been heard by the other side.
    pub handshake: Vec<AiHandshake>,
    /// All known candidate routes (wired Ethernet, Wi-Fi, direct cable) for failover.
    pub addrs: Vec<String>,
}

/// The handshake between this computer (named `me`) and the linked computer `node_id` (named
/// `name`), from what each side reports. Empty while it isn't connected.
fn handshake(node_id: &str, name: &str, me: &str, s: Option<&PeerState>) -> Vec<AiHandshake> {
    let Some(s) = s else { return vec![] };
    let read = READ.lock().unwrap();
    let ours_read: std::collections::BTreeMap<String, std::collections::BTreeSet<String>> = read.get(node_id).cloned().unwrap_or_default();
    let mut out = Vec::new();
    for ai in COUNCIL.lock().unwrap().iter() {
        out.push(AiHandshake {
            ai: ai.clone(),
            side: "here".into(),
            handle: crate::prompt::handle(ai, me),
            reads: ours_read.values().any(|by| by.contains(ai)),
            read: s.read_ours.get(ai).is_some_and(|by| !by.is_empty()),
        });
    }
    for ai in &s.council {
        out.push(AiHandshake {
            ai: ai.clone(),
            side: "there".into(),
            handle: crate::prompt::handle(ai, name),
            reads: s.read_ours.values().any(|by| by.contains(ai)),
            read: ours_read.get(ai).is_some_and(|by| !by.is_empty()),
        });
    }
    out
}

#[derive(Debug, Clone, Serialize)]
pub struct LinkStatus {
    pub enabled: bool,
    pub node_id: String,
    pub name: String,
    pub port: u16,
    pub addrs: Vec<String>,
    pub pairing_code_expires_ms: Option<u64>,
    pub peers: Vec<PeerView>,
    pub error: Option<String>,
    /// Chat packets durably received and waiting for the local conversation store/UI worker.
    pub sync_pending: usize,
    /// How long the oldest pending chat packet has waited. Zero when the worker is caught up.
    pub sync_oldest_ms: u64,
    /// The build this computer runs, and what it is doing to match the others (see `follow`).
    pub build: crate::build_id::Build,
    pub follow: crate::follow::Status,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouteTest {
    pub addr: String,
    pub kind: String,
    pub reachable: bool,
    pub rtt_ms: Option<u64>,
    /// Elapsed time from dial to authenticated reply on this endpoint.
    pub authenticated_ms: Option<u64>,
    pub local_ip: Option<std::net::IpAddr>,
    pub local_interface: Option<String>,
    #[serde(default)]
    pub route_evidence: Option<RouteEvidence>,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbeSource {
    pub address: IpAddr,
    pub interface: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerTestReport {
    pub node_id: String,
    pub name: String,
    pub connected: bool,
    pub active_route: Option<String>,
    pub handshake_ok: bool,
    pub rtt_ms: Option<u64>,
    pub routes: Vec<RouteTest>,
    pub source: Option<ProbeSource>,
    pub queued_outgoing: usize,
    pub summary: String,
}

#[derive(Debug, Serialize)]
pub struct AiHandshakeTestReport {
    pub handshake: Vec<AiHandshake>,
    pub route: String,
    pub route_evidence: Option<RouteEvidence>,
    pub restored: Option<RouteSwitch>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PairingCode {
    pub code: String,
    pub expires_ms: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
enum Wire {
    Challenge { nonce: String },
    PairStart { node_id: String, name: String, port: u16, spake: String },
    PairConfirm { mac: String },
    Sealed { from: String, n: String, c: String },
    /// Only in a session that agreed on it (see `hybrid`).
    Hybrid { c: String },
}

#[derive(Clone, Copy)]
enum ProbeRequest<'a> {
    Route,
    Transfer(&'a str),
    AiStatus,
}

struct Pending {
    code: String,
    expires_ms: u64,
    failures: u32,
    busy: bool,
}

enum SessionAdmission {
    Reconnect { generation: u64, _pending: oneshot::Sender<()> },
    #[cfg(any(windows, test))]
    WiredFailback { generation: u64 },
}

impl SessionAdmission {
    fn allows(&self, state: Option<&PeerState>) -> bool {
        let Some(state) = state else { return false };
        match self {
            Self::Reconnect { generation, .. } => state.generation == *generation && state.tx.is_none(),
            #[cfg(any(windows, test))]
            // The peer can close Wi-Fi after replying on Ethernet, before we publish the
            // replacement. Ordinary closure preserves the generation. Stop advances it.
            Self::WiredFailback { generation } => state.generation == *generation,
        }
    }
}

#[derive(Default)]
struct PeerState {
    tx: Option<mpsc::UnboundedSender<String>>,
    session_cancel: Option<CancellationToken>,
    generation: u64,
    route: Option<String>,
    local_interface: Option<String>,
    local_addr: Option<SocketAddr>,
    route_evidence: Option<RouteEvidence>,
    rtt_ms: Option<u64>,
    last_seen_ms: u64,
    down_since_ms: u64,
    outbox: VecDeque<PeerPacket>,
    supports_lan_notes: bool,
    supports_voice_frames: bool,
    /// Whether the current session has the post-quantum layer.
    hybrid: bool,
    cleanup_clock: Option<CleanupClock>,
    /// From the peer's latest heartbeat: Signal is running there, and when it was last used.
    signal_on: bool,
    /// A separate clock: unrelated authenticated traffic cannot renew Signal readiness.
    signal_report: Option<SignalReport>,
    /// Pairing may use only the radio explicitly advertised on this live session.
    bluetooth_advertisement: Option<BluetoothAdvertisement>,
    /// Only an automatic startup diagnostic may own this child. Native publication preempts it.
    startup_stress: Option<Arc<CancellationToken>>,
    active_ms: u64,
    activity: Vec<String>,
    work_activities: Vec<crate::engine::AgentActivity>,
    work_reported: Option<Instant>,
    /// The peer's latest `busy` field and when its signed heartbeat arrived (see `hivemind_status`).
    busy_report: Option<(crate::hivemind_status::State, Instant)>,
    busy_report_seq: Option<(u64, u64)>,
    busy_report_sent: Option<(u64, u64)>,
    git: Option<String>,
    /// The build it runs (see `build_id`), from its latest heartbeat.
    build: Option<crate::build_id::Build>,
    /// Its council members ready to answer, and which of ours they have read: our AI -> theirs.
    council: Vec<String>,
    read_ours: std::collections::BTreeMap<String, Vec<String>>,
    ai_reports: u64,
    /// Authenticated packets received on the current session, used to verify a route switch.
    packets_in: u64,
    route_updates: u64,
    /// Frames that failed `validate` (clock, version, MAC...), kept so the failure is visible.
    rejected: u64,
    last_reject: Option<String>,
    reject_generation: u64,
    /// Peer packet timestamp minus our clock at the last rejection; positive means the peer is ahead.
    clock_gap_ms: Option<i64>,
    /// Acks removed packets since the last save; the heartbeat tick saves at most once per beat.
    outbox_dirty: bool,
    /// Outbox packet ids sent on this session and not yet acknowledged (at most `SEND_WINDOW`).
    in_flight: std::collections::HashSet<String>,
    /// When the window last moved (session start, an ack, or a stall reset).
    window_moved_ms: u64,
    /// Set while outbox saves keep failing, so the error is logged once per streak.
    outbox_save_failing: bool,
}

impl PeerState {
    /// Drops queued chat reconciliation frames left from an earlier session. They answer one
    /// session's probe, and the receiver ignores them once that session ends, so replaying them
    /// only fills the reliable queue: a stalled link once filled all 2000 slots with them and
    /// then refused every new chat. A new session starts its reconciliation over.
    fn drop_stale_reconcile_frames(&mut self) -> usize {
        let before = self.outbox.len();
        self.outbox.retain(|p| p.kind != PacketKind::Chat || !crate::peer_sync::is_reconcile_frame(&p.payload));
        let dropped = before - self.outbox.len();
        if dropped > 0 { self.outbox_dirty = true; }
        dropped
    }

    /// Sends the oldest outbox packets not yet in flight, re-stamped so they are still fresh,
    /// until `SEND_WINDOW` await acks. Bounds how far a heartbeat can sit behind replayed
    /// frames when the peer reads slowly (#1666).
    fn fill_window(&mut self, me: &str, key: &[u8], tx: &mpsc::UnboundedSender<String>) {
        // Repairing a pairing can replace its key without recreating the durable queue.
        // Never give an old control new authority by re-signing it with the replacement key.
        let before = self.outbox.len();
        self.outbox.retain(|packet| !(crate::peer_sync::is_pair_bound_control(packet) || crate::peer_library::is_exchange(packet))
            || packet.validate(me, key, packet.timestamp_ms).is_ok());
        if self.outbox.len() != before {
            self.outbox_dirty = true;
            self.in_flight.retain(|id| self.outbox.iter().any(|packet| packet.id == *id));
        }
        for p in self.outbox.iter() {
            if self.in_flight.len() >= SEND_WINDOW { break; }
            if self.in_flight.contains(&p.id) { continue; }
            if let Ok(line) = p.resigned(now_ms(), key).and_then(|p| seal(me, key, &p)) {
                if tx.send(line).is_err() { break; }
                self.in_flight.insert(p.id.clone());
            }
        }
    }
    /// Returns true the first time this reason is seen in this session, so the caller logs it once.
    fn record_rejection(&mut self, generation: u64, reason: &str, gap_ms: i64) -> bool {
        if self.generation != generation { return false; }
        self.rejected = self.rejected.saturating_add(1);
        self.clock_gap_ms = Some(gap_ms);
        let first = self.reject_generation != generation || self.last_reject.as_deref() != Some(reason);
        self.reject_generation = generation;
        self.last_reject = Some(reason.to_string());
        first
    }
    fn record_work_activities(&mut self, generation: u64, activities: Vec<crate::engine::AgentActivity>, received: Instant) {
        if self.generation != generation || self.tx.is_none() { return; }
        self.work_activities = activities;
        self.work_reported = Some(received);
    }

    /// Only a current-generation heartbeat on a live session counts; one without the field (an
    /// older build) clears the report, so that peer reads as unknown rather than idle.
    fn record_busy_report(
        &mut self,
        generation: u64,
        seq: u64,
        sent_ms: u64,
        payload: &Value,
        received: Instant,
        received_ms: u64,
    ) {
        if self.generation != generation || self.tx.is_none() {
            return;
        }
        if self.busy_report_seq.is_some_and(|(session, previous)| {
            session == generation && seq <= previous
        }) {
            return;
        }
        // Signed timestamps retain their ordering across reconnects.
        if self.busy_report_sent.is_some_and(|(session, previous)| {
            sent_ms < previous || (session != generation && sent_ms == previous)
        }) {
            return;
        }
        self.busy_report_seq = Some((generation, seq));
        if sent_ms <= received_ms {
            self.busy_report_sent = Some((generation, sent_ms));
        }
        self.busy_report = received_ms.checked_sub(sent_ms)
            .and_then(|transit_ms| {
                transit_ms.checked_add(payload.get("busy_age_ms")?.as_u64()?)
            })
            .map(Duration::from_millis)
            .filter(|age| *age <= crate::hivemind_status::PEER_FRESH)
            .and_then(|age| received.checked_sub(age))
            .zip(crate::hivemind_status::State::parse(payload.get("busy")))
            .map(|(sent, state)| (state, sent));
    }

    fn visible_work_activities(&self, now: Instant) -> Vec<crate::engine::AgentActivity> {
        if self.tx.is_some() && self.work_reported.is_some_and(|received| now.saturating_duration_since(received) <= WORK_ACTIVITY_TTL) {
            self.work_activities.clone()
        } else {
            vec![]
        }
    }

    fn record_ai_report(&mut self, payload: &Value) -> bool {
        self.council = payload.get("council").and_then(Value::as_array).map(|ais| known_ais(ais.iter())).unwrap_or_default();
        self.read_ours = read_ai_receipts(payload.get("read"));
        let valid = payload.get("council").is_some_and(Value::is_array)
            && payload.get("read").is_some_and(Value::is_object);
        if valid { self.ai_reports = self.ai_reports.wrapping_add(1); }
        valid
    }

    fn record_bluetooth_advertisement(&mut self, generation: u64, payload: &Value, received: Instant) {
        if self.generation != generation || self.tx.is_none() {
            return;
        }
        self.bluetooth_advertisement = advertised_bluetooth_address(payload)
            .map(|address| BluetoothAdvertisement { generation, received, address });
    }

    fn reset_signal_report(&mut self) {
        self.signal_report = None;
    }

    fn record_signal_report(&mut self, generation: u64, payload: &Value, received: Instant) {
        if self.generation != generation || self.tx.is_none() {
            return;
        }
        self.signal_report = match (payload.get("ping").and_then(Value::as_u64), payload.get("signal").and_then(Value::as_bool)) {
            (Some(_), Some(healthy)) => Some(SignalReport { generation, received, healthy }),
            _ => None,
        };
    }

    /// Only the current socket can prove that its route is alive.
    fn record_packet(&mut self, generation: u64, received_ms: u64) -> bool {
        if self.generation != generation || self.tx.is_none() {
            return false;
        }
        self.last_seen_ms = received_ms;
        self.packets_in += 1;
        true
    }
}

struct SignalReport {
    generation: u64,
    received: Instant,
    healthy: bool,
}

struct BluetoothAdvertisement {
    generation: u64,
    received: Instant,
    address: String,
}

/// Deliberately separate from persisted candidate routes. A saved or manually
/// entered address cannot authorize an operating-system pairing request.
fn advertised_bluetooth_address(payload: &Value) -> Option<String> {
    payload.get("ping")?.as_u64()?;
    let addresses = payload.get("addrs")?.as_array()?;
    if addresses.len() > 12 { return None; }
    let mut radio = None;
    for value in addresses {
        let endpoint = value.as_str()?;
        if let Some(address) = bluetooth_address(endpoint) {
            if radio.as_ref().is_some_and(|previous| previous != &address) { return None; }
            radio = Some(address);
        } else if endpoint.starts_with("rfcomm:") {
            return None;
        }
    }
    radio
}

#[derive(Clone)]
struct BluetoothPairingBinding {
    node_id: String,
    key: String,
    generation: u64,
    address: String,
}

pub(crate) struct BluetoothPairingTarget {
    pub node_id: String,
    pub name: String,
    pub address: String,
    pub valid: Arc<dyn Fn() -> bool + Send + Sync>,
}

#[derive(Debug, Serialize)]
pub struct SignalRelayPeer {
    node_id: String,
    name: String,
}

/// Readiness reported by a trusted peer, not a local daemon probe or a delivery receipt.
#[derive(Debug, Serialize)]
pub struct SignalRelayStatus {
    state: &'static str,
    peer: Option<SignalRelayPeer>,
    candidate_count: usize,
    valid_for_ms: u64,
    local_direct_active: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SignalRelayReadiness<'a> {
    Unavailable,
    Available(&'a str),
    Multiple,
}

impl SignalRelayStatus {
    /// Consume immediately: the remaining report lease is measured when the snapshot is queried.
    pub(crate) fn readiness(&self) -> SignalRelayReadiness<'_> {
        if self.valid_for_ms == 0 {
            return SignalRelayReadiness::Unavailable;
        }
        match (self.state, self.peer.as_ref()) {
            ("available", Some(peer)) => SignalRelayReadiness::Available(&peer.name),
            ("multiple", _) => SignalRelayReadiness::Multiple,
            _ => SignalRelayReadiness::Unavailable,
        }
    }
}

struct Inner {
    cfg_path: PathBuf,
    outbox_path: PathBuf,
    inbox_path: PathBuf,
    cfg: Mutex<LinkConfig>,
    ledger: ReplayLedger,
    inbox_write: Mutex<()>,
    /// Held from `ledger.begin` through dispatch. Without it, a route that won P1's commit could
    /// still be about to dispatch it while an overlapping route commits and dispatches P2 first.
    receive_order: Mutex<()>,
    pending: Mutex<Option<Pending>>,
    peers: Mutex<HashMap<String, PeerState>>,
    delivery: std::sync::mpsc::Sender<PeerPacket>,
    delivery_progress: Arc<DeliveryProgress>,
    port: u16,
    seq: AtomicU64,
    running: Mutex<Option<CancellationToken>>,
    // Single-flight across startup, reconnect retries and overlapping service generations.
    radio_recovery: tokio::sync::Mutex<Option<Instant>>,
    #[cfg(windows)]
    backup_wifi: tokio::sync::watch::Sender<Option<crate::wifi::BackupWifiProfile>>,
    #[cfg(windows)]
    wifi_fallback: Arc<tokio::sync::Mutex<()>>,
    /// Counts link starts; changed under the `running` lock so readers see it with the token.
    run: AtomicU64,
    error: Mutex<Option<String>>,
    wake_dial: Notify,
    stress_test_lock: Arc<tokio::sync::Mutex<()>>,
    discovery: Mutex<Option<Arc<discovery::Discovery>>>,
    local_addresses: Mutex<LocalAddressCache>,
    #[cfg(test)]
    test_discovery_hints: Mutex<Option<Vec<String>>>,
}

/// Progress is separate from the network session. Filing a chat can touch the filesystem and the
/// window; it must never hold up authenticated heartbeats or acknowledgements on that session.
#[derive(Default)]
struct DeliveryProgress {
    pending: AtomicUsize,
    oldest_ms: AtomicU64,
    completed_ms: AtomicU64,
}

impl DeliveryProgress {
    fn queued(&self, now: u64) {
        if self.pending.fetch_add(1, Ordering::SeqCst) == 0 {
            self.oldest_ms.store(now, Ordering::SeqCst);
        }
    }

    fn completed(&self, now: u64) {
        let before = self.pending.fetch_sub(1, Ordering::SeqCst);
        debug_assert!(before > 0);
        self.completed_ms.store(now, Ordering::SeqCst);
        // If more work is queued, start a fresh bound from this completed item. This is
        // conservative: it gives the next item a full watchdog interval instead of restarting
        // the app because one large preceding message took most of that interval.
        self.oldest_ms.store(if before <= 1 { 0 } else { now }, Ordering::SeqCst);
    }

    fn cancelled(&self) {
        let before = self.pending.fetch_sub(1, Ordering::SeqCst);
        debug_assert!(before > 0);
        if before <= 1 {
            self.oldest_ms.store(0, Ordering::SeqCst);
        }
    }

    fn health(&self, now: u64) -> DeliveryHealth {
        let pending = self.pending.load(Ordering::SeqCst);
        let oldest = self.oldest_ms.load(Ordering::SeqCst);
        DeliveryHealth {
            pending,
            oldest_age_ms: if pending == 0 || oldest == 0 { 0 } else { now.saturating_sub(oldest) },
            last_completed_ms: self.completed_ms.load(Ordering::SeqCst),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeliveryHealth {
    pub pending: usize,
    pub oldest_age_ms: u64,
    pub last_completed_ms: u64,
}

/// One stable prefix of the durable inbox. Packets that arrive after `through` are compacted
/// separately, so startup replay never has to read the old multi-megabyte prefix a second time.
pub(crate) struct InboxSnapshot {
    pub(crate) packets: Vec<PeerPacket>,
    through: u64,
    error: Option<String>,
}

#[derive(Clone)]
pub struct Link(Arc<Inner>);

/// Manual controls may select every transport; unattended checks stay on IP.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum StressOrigin { Manual, StartupIpOnly }

impl StressOrigin {
    fn eligible_routes(self, routes: &[String]) -> Vec<String> {
        routes.iter().filter(|address| self == Self::Manual || bluetooth_address(address).is_none()).cloned().collect()
    }
}

struct StartupStressScope { link: Link, node_id: String, stop: Arc<CancellationToken> }

impl Drop for StartupStressScope {
    fn drop(&mut self) {
        let mut states = self.link.0.peers.lock().unwrap();
        let Some(state) = states.get_mut(&self.node_id) else { return };
        if state.startup_stress.as_ref().is_some_and(|current| Arc::ptr_eq(current, &self.stop)) {
            // The restored TCP session may still use this child. Dropping
            // the diagnostic registration must not cancel that session.
            state.startup_stress = None;
        }
    }
}

impl Link {
    /// Opens (creating if needed) the link state in `dir`. Nothing listens until `start`.
    pub fn open(dir: &Path, port: u16, handler: Handler) -> Result<Self, String> {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let cfg_path = dir.join("link.json");
        let mut cfg: LinkConfig = match std::fs::read(&cfg_path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("link.json: {e}"))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => LinkConfig::default(),
            // Any other error may pass. Starting new here would forget every paired computer.
            Err(e) => return Err(format!("link.json: {e}")),
        };
        if cfg.node_id.is_empty() {
            cfg.node_id = format!("node-{}", &uuid::Uuid::new_v4().simple().to_string()[..16]);
        }
        if cfg.name.is_empty() {
            cfg.name = computer_name();
        }
        write_private(&cfg_path, &serde_json::to_vec_pretty(&cfg).map_err(|e| e.to_string())?)?;
        let outbox_path = dir.join("outbox.json");
        let saved: HashMap<String, Vec<PeerPacket>> = match std::fs::read(&outbox_path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("outbox.json: {e}"))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => HashMap::new(),
            Err(e) => return Err(format!("outbox.json: {e}")),
        };
        let peers = saved
            .into_iter()
            .filter(|(id, _)| cfg.peers.iter().any(|p| &p.node_id == id))
            .map(|(id, mut q)| {
                // Older versions saved searches. Never replay a previous process's query or answer.
                let before = q.len();
                q.retain(|packet| !crate::peer_library::is_exchange(packet));
                (id, PeerState { outbox_dirty: q.len() != before, outbox: q.into(), ..Default::default() })
            })
            .collect();
        let (delivery, received) = std::sync::mpsc::channel::<PeerPacket>();
        let delivery_progress = Arc::new(DeliveryProgress::default());
        let worker_progress = delivery_progress.clone();
        std::thread::Builder::new()
            .name("consilium-peer-sync".into())
            .spawn(move || {
                while let Ok(packet) = received.recv() {
                    // One malformed packet or UI callback must not kill the delivery worker and
                    // strand every later chat. Durable packets are already in inbox.jsonl and
                    // can recover on the next start. A search can be asked again.
                    let mut failures = 0u32;
                    loop {
                        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| handler(&packet)));
                        let error = match result {
                            Ok(Ok(())) => break,
                            Ok(Err(error)) => error,
                            Err(_) => "local delivery panicked".into(),
                        };
                        failures += 1;
                        if failures == 1 || failures.is_multiple_of(15) {
                            eprintln!("peer sync: {error}; retrying durable packet ({failures})");
                        }
                        // Keep it pending. The sync guard restarts the app if this cannot recover
                        // within a minute, and startup replay then offers the durable packet again.
                        std::thread::sleep(Duration::from_secs(1));
                    }
                    worker_progress.completed(now_ms());
                }
            })
            .map_err(|error| format!("couldn't start the peer-sync delivery worker: {error}"))?;
        Ok(Link(Arc::new(Inner {
            outbox_path,
            inbox_path: dir.join("inbox.jsonl"),
            ledger: ReplayLedger::new(dir.join("sync_ledger.jsonl")),
            inbox_write: Mutex::new(()),
            receive_order: Mutex::new(()),
            cfg_path,
            #[cfg(windows)]
            backup_wifi: tokio::sync::watch::channel(cfg.backup_wifi.clone()).0,
            cfg: Mutex::new(cfg),
            pending: Mutex::new(None),
            peers: Mutex::new(peers),
            delivery,
            delivery_progress,
            port,
            seq: AtomicU64::new(now_ms()),
            running: Mutex::new(None),
            radio_recovery: tokio::sync::Mutex::new(None),
            #[cfg(windows)]
            wifi_fallback: Arc::new(tokio::sync::Mutex::new(())),
            run: AtomicU64::new(0),
            error: Mutex::new(None),
            wake_dial: Notify::new(),
            stress_test_lock: Arc::new(tokio::sync::Mutex::new(())),
            discovery: Mutex::new(None),
            local_addresses: Mutex::new(LocalAddressCache::default()),
            #[cfg(test)]
            test_discovery_hints: Mutex::new(None),
        })))
    }

    pub fn enabled(&self) -> bool {
        self.0.cfg.lock().unwrap().enabled
    }

    pub(crate) fn backup_wifi(&self) -> Option<crate::wifi::BackupWifiProfile> {
        self.0.cfg.lock().unwrap().backup_wifi.clone()
    }

    pub(crate) fn set_backup_wifi(
        &self,
        profile: Option<crate::wifi::BackupWifiProfile>,
    ) -> Result<(), String> {
        let mut cfg = self.0.cfg.lock().unwrap();
        if cfg.backup_wifi == profile {
            return Ok(());
        }
        let mut updated = cfg.clone();
        updated.backup_wifi = profile;
        self.save(&updated)?;
        *cfg = updated;
        #[cfg(windows)]
        let _ = self.0.backup_wifi.send_replace(cfg.backup_wifi.clone());
        Ok(())
    }

    /// The watchdog can still check the atomic delivery counters while a link lock is busy.
    pub(crate) fn enabled_for_watchdog(&self) -> bool {
        self.0.cfg.try_lock().map_or(true, |cfg| cfg.enabled)
    }

    /// Turns the link on or off and remembers the choice.
    pub fn set_enabled(&self, on: bool) -> Result<(), String> {
        {
            let mut cfg = self.0.cfg.lock().unwrap();
            cfg.enabled = on;
            self.save(&cfg)?;
        }
        if on {
            self.start();
        } else {
            self.stop();
        }
        Ok(())
    }

    /// Starts listening and dialling paired computers. Idempotent.
    pub fn start(&self) {
        let Some(token) = self.begin_start() else {
            return;
        };
        self.start_services(token);
    }

    /// On application startup, restore opted-in radios before publishing
    /// listeners and discovery. Authentication still decides whether a route
    /// is connected; a powered interface alone is never treated as success.
    pub async fn start_with_radio_recovery(&self) {
        let Some(token) = self.begin_start() else {
            return;
        };
        if !cfg!(test) {
            let peers = self.0.cfg.lock().unwrap().peers.clone();
            let needs_recovery = {
                let states = self.0.peers.lock().unwrap();
                has_disconnected_saved_peer(&peers, &states)
            };
            if needs_recovery {
                let recovering = self.clone();
                let permission = token.clone();
                let mut recovery = tokio::spawn(async move { recovering.recover_radios(permission).await });
                // OS permission/hardware operations may take longer than startup. Keep the
                // single-flight worker running, but do not strand listeners and route redial.
                tokio::select! {
                    _ = token.cancelled() => {},
                    _ = tokio::time::timeout(Duration::from_secs(10), &mut recovery) => {},
                }
            }
        }
        if !token.is_cancelled() {
            self.start_services(token);
        }
    }

    fn begin_start(&self) -> Option<CancellationToken> {
        let token = {
            let mut running = self.0.running.lock().unwrap();
            if running.is_some() {
                return None;
            }
            let token = CancellationToken::new();
            *running = Some(token.clone());
            self.0.run.fetch_add(1, Ordering::SeqCst);
            token
        };
        Some(token)
    }

    fn start_services(&self, token: CancellationToken) {
        // Bind now, so a pairing code is only shown once the other computer can actually reach us.
        // Tests listen on loopback only: every rebuilt test binary that listened on all interfaces
        // made the macOS firewall (and Windows Defender) ask the user to allow incoming connections.
        let host = if cfg!(test) { "127.0.0.1" } else { "0.0.0.0" };
        let bound = std::net::TcpListener::bind((host, self.0.port))
            .and_then(|l| l.set_nonblocking(true).map(|_| l))
            .and_then(TcpListener::from_std);
        match bound {
            Ok(listener) => {
                *self.0.error.lock().unwrap() = None;
                let me = self.clone();
                let t = token.clone();
                tokio::spawn(async move { me.listen(listener, t).await });
                if !cfg!(test) {
                    // An IPv6-only socket leaves the IPv4 listener in charge of IPv4 on every OS.
                    let ipv6 = bind_ipv6_listener(self.0.port).ok();
                    let mut discovery = self.0.discovery.lock().unwrap();
                    if !token.is_cancelled() {
                        let v6 = ipv6.is_some();
                        *self.0.local_addresses.lock().unwrap() = LocalAddressCache {
                            ipv6: v6, snapshot: None,
                        };
                        if let Some(listener) = ipv6 {
                            tokio::spawn(self.clone().listen(listener, token.clone()));
                        }
                        *discovery = discovery::Discovery::publish(self.0.port, v6).ok().map(Arc::new);
                    }
                }
            }
            Err(e) => {
                *self.0.error.lock().unwrap() = Some(format!("couldn't open port {}: {e}", self.0.port));
            }
        }
        if !cfg!(test) {
            let (accepted, mut incoming) = mpsc::channel(8);
            let listener_token = token.clone();
            tokio::spawn(async move { let _ = crate::bluetooth::listen(accepted, listener_token).await; });
            let me = self.clone();
            let listener_token = token.clone();
            tokio::spawn(async move {
                loop {
                    let connection = tokio::select! {
                        _ = listener_token.cancelled() => break,
                        connection = incoming.recv() => match connection { Some(connection) => connection, None => break },
                    };
                    let (me, token) = (me.clone(), listener_token.clone());
                    tokio::spawn(async move { let _ = me.accept_connection(connection, token).await; });
                }
            });
        }
        #[cfg(windows)]
        if !cfg!(test) {
            tokio::spawn(self.clone().supervise_wifi_fallback(token.clone()));
        }
        let me = self.clone();
        tokio::spawn(async move { me.supervise(token).await });
    }

    pub fn stop(&self) {
        if let Some(token) = self.0.running.lock().unwrap().take() {
            token.cancel();
        }
        if let Some(discovery) = self.0.discovery.lock().unwrap().take() {
            discovery.stop();
        }
        *self.0.local_addresses.lock().unwrap() = LocalAddressCache::default();
        for state in self.0.peers.lock().unwrap().values_mut() {
            state.tx = None;
            state.session_cancel = None;
            state.generation += 1;
            state.reset_signal_report();
            state.bluetooth_advertisement = None;
        }
    }

    /// Automatic alerts use service discovery. A manual scan also checks for older peers.
    pub async fn discover(&self, include_legacy: bool) -> Result<Vec<String>, String> {
        #[cfg(test)]
        if !include_legacy {
            if let Some(hints) = self.0.test_discovery_hints.lock().unwrap().clone() {
                return Ok(hints);
            }
        }
        let discovery = self.0.discovery.lock().unwrap().clone();
        let announced = async {
            match discovery {
                Some(discovery) => discovery.browse(self.0.port).await,
                None => Vec::new(),
            }
        };
        if !include_legacy {
            return Ok(announced.await);
        }
        let (mut addresses, legacy) = tokio::join!(announced, discover_lan(self.0.port));
        if !addresses.is_empty() {
            addresses.extend(legacy.unwrap_or_default());
        } else {
            addresses = legacy?;
        }
        addresses.sort_unstable();
        addresses.dedup();
        Ok(addresses)
    }

    /// Whether this computer should answer the phone message that just arrived. True when the
    /// link is off or no connected linked computer is running Signal.
    pub fn answers_signal(&self) -> bool {
        let cfg = self.0.cfg.lock().unwrap().clone();
        if !cfg.enabled {
            return true;
        }
        let peers = self.0.peers.lock().unwrap();
        answers_signal_from(&cfg, &peers)
    }

    pub fn signal_relay_status(&self) -> SignalRelayStatus {
        self.signal_relay_status_at(Instant::now())
    }

    /// Resolve only a saved, authenticated peer. The worker owns the native
    /// enable epoch and rechecks this lease before accepting human confirmation.
    pub(crate) fn bluetooth_pairing_target(&self, node_id: &str) -> Result<BluetoothPairingTarget, String> {
        if !crate::bluetooth::is_enabled() {
            return Err("Enable native Bluetooth in Consilium first.".into());
        }
        let (binding, name) = self.bluetooth_pairing_binding_at(node_id, Instant::now())?;
        let target = BluetoothPairingTarget {
            node_id: binding.node_id.clone(), name, address: binding.address.clone(),
            valid: {
                let link = self.clone();
                Arc::new(move || crate::bluetooth::is_enabled()
                    && link.bluetooth_pairing_is_current_at(&binding, Instant::now()))
            },
        };
        Ok(target)
    }

    fn bluetooth_pairing_binding_at(&self, node_id: &str, now: Instant) -> Result<(BluetoothPairingBinding, String), String> {
        let cfg = self.0.cfg.lock().unwrap().clone();
        if !cfg.enabled || self.0.running.lock().unwrap().as_ref().is_none_or(CancellationToken::is_cancelled) {
            return Err("Keep the computer link enabled and connected while pairing Bluetooth.".into());
        }
        let peer = cfg.peers.iter().find(|peer| peer.node_id == node_id)
            .ok_or("Choose a saved PeerLink computer before pairing Bluetooth.")?;
        if peer_key(peer).is_err() {
            return Err("This computer's saved PeerLink trust needs to be repaired before pairing Bluetooth.".into());
        }
        let states = self.0.peers.lock().unwrap();
        let state = states.get(node_id).filter(|state|
            state.tx.as_ref().is_some_and(|tx| !tx.is_closed())
                && state.session_cancel.as_ref().is_some_and(|token| !token.is_cancelled()))
            .ok_or("Keep this saved computer connected over Ethernet or Wi-Fi while pairing Bluetooth.")?;
        let advertisement = state.bluetooth_advertisement.as_ref().filter(|advertisement|
            advertisement.generation == state.generation
                && now.checked_duration_since(advertisement.received).is_some_and(|age| age < BLUETOOTH_ADVERTISEMENT_TTL))
            .ok_or("Waiting for this computer's fresh Bluetooth announcement. Enable Consilium Bluetooth on the Mac and keep its computer link connected.")?;
        Ok((BluetoothPairingBinding {
            node_id: peer.node_id.clone(), key: peer.key.clone(), generation: state.generation,
            address: advertisement.address.clone(),
        }, peer.name.clone()))
    }

    fn bluetooth_pairing_is_current_at(&self, binding: &BluetoothPairingBinding, now: Instant) -> bool {
        self.bluetooth_pairing_binding_at(&binding.node_id, now).is_ok_and(|(current, _)|
            current.key == binding.key && current.generation == binding.generation && current.address == binding.address)
    }

    fn signal_relay_status_at(&self, now: Instant) -> SignalRelayStatus {
        self.signal_reports_at(now).0
    }

    /// The healthy relay status and the connected computers (node ID, name) whose current session
    /// sent a fresh Signal report saying Signal is down there, both sampled at the same instant.
    /// Separate from `signal_relay_status`, which exposes only healthy relays, so the startup check
    /// can tell "the other computer reports Signal down" from "no report yet".
    pub(crate) fn signal_report_snapshot(&self) -> (SignalRelayStatus, Vec<(String, String)>) {
        self.signal_reports_at(Instant::now())
    }

    #[cfg(test)]
    fn signal_down_reports_at(&self, now: Instant) -> Vec<(String, String)> {
        self.signal_reports_at(now).1
    }

    /// Healthy relays and "Signal down" reports, read from one config/running/peers snapshot so a
    /// heartbeat landing mid-read cannot make the two halves disagree.
    fn signal_reports_at(&self, now: Instant) -> (SignalRelayStatus, Vec<(String, String)>) {
        let cfg = self.0.cfg.lock().unwrap().clone();
        let running = self.0.running.lock().unwrap().clone();
        let mut result = SignalRelayStatus {
            state: "unavailable",
            peer: None,
            candidate_count: 0,
            valid_for_ms: 0,
            local_direct_active: signal_on(),
        };
        if !cfg.enabled || running.as_ref().is_none_or(CancellationToken::is_cancelled) {
            return (result, vec![]);
        }
        let states = self.0.peers.lock().unwrap();
        let mut candidates = Vec::new();
        let mut down = Vec::new();
        for peer in &cfg.peers {
            let Some(state) = states.get(&peer.node_id) else { continue };
            if state.tx.as_ref().is_none_or(mpsc::UnboundedSender::is_closed)
                || state.session_cancel.as_ref().is_none_or(CancellationToken::is_cancelled)
            {
                continue;
            }
            let Some(report) = state.signal_report.as_ref() else { continue };
            let Some(age) = now.checked_duration_since(report.received) else { continue };
            if report.generation != state.generation || age > SIGNAL_REPORT_TTL {
                continue;
            }
            if report.healthy {
                candidates.push((peer, SIGNAL_REPORT_TTL.saturating_sub(age)));
            } else {
                down.push((peer.node_id.clone(), peer.name.clone()));
            }
        }
        result.candidate_count = candidates.len();
        if let [(peer, remaining)] = candidates.as_slice() {
            result.state = "available";
            result.peer = Some(SignalRelayPeer { node_id: peer.node_id.clone(), name: peer.name.clone() });
            result.valid_for_ms = remaining.as_millis() as u64;
        } else if candidates.len() > 1 {
            result.state = "multiple";
            result.valid_for_ms = candidates.iter().map(|(_, remaining)| remaining.as_millis() as u64).min().unwrap_or(0);
        }
        (result, down)
    }

    /// The hive mind as Signal reports it: whether the link is on, this computer's name, and
    /// each paired computer's nickname and whether it is connected right now.
    pub(crate) fn hive_snapshot(&self) -> crate::signal_hive::Snapshot {
        self.hive_snapshot_and_responder().0
    }

    /// The hive snapshot and whether this computer answers Signal, read under the same locks,
    /// so a switch-off or handover can't land between the two readings.
    pub(crate) fn hive_snapshot_and_responder(&self) -> (crate::signal_hive::Snapshot, bool) {
        self.hive_reading(|| {})
    }

    /// The running token is read first. A switch-off (or off-and-on) landing after that read
    /// cancels it, so the check after the peers are read reports the link off instead of pairing
    /// "link on" with sessions `stop()` already cleared. The config and peer sessions are then
    /// read together under the config-to-peers lock order `unpair` uses, so an unpair can't land
    /// between them and leave a removed computer listed as disconnected. `between` lets tests
    /// land a switch-off or unpair right after the token read.
    fn hive_reading(&self, between: impl FnOnce()) -> (crate::signal_hive::Snapshot, bool) {
        let (token, run) = {
            let running = self.0.running.lock().unwrap();
            (running.clone().filter(|token| !token.is_cancelled()), self.0.run.load(Ordering::SeqCst))
        };
        between();
        let (mut snap, mut answers) = {
            let cfg = self.0.cfg.lock().unwrap();
            let states = self.0.peers.lock().unwrap();
            Self::hive_reading_from(&cfg, &states, token.is_some(), run)
        };
        let still_on = token.as_ref().is_some_and(|token| !token.is_cancelled()) && self.0.cfg.lock().unwrap().enabled;
        if snap.enabled && !still_on {
            snap.enabled = false;
            answers = true;
        }
        (snap, answers)
    }

    fn hive_reading_from(
        cfg: &LinkConfig,
        states: &HashMap<String, PeerState>,
        running: bool,
        run: u64,
    ) -> (crate::signal_hive::Snapshot, bool) {
        let answers = !cfg.enabled || answers_signal_from(cfg, states);
        let named: Vec<(String, String)> = cfg.peers.iter().map(|p| (p.node_id.clone(), p.name.clone())).collect();
        let snap = crate::signal_hive::Snapshot {
            enabled: cfg.enabled && running,
            me: cfg.name.clone(),
            members: cfg
                .peers
                .iter()
                .map(|peer| crate::signal_hive::Member {
                    id: peer.node_id.clone(),
                    name: nickname(&peer.node_id, &named),
                    connected: states.get(&peer.node_id).is_some_and(|state| state.tx.is_some()),
                    queued: states.get(&peer.node_id).map_or(0, |state| state.outbox.len()),
                })
                .collect(),
            queue_limit: OUTBOX_LIMIT,
            run,
        };
        (snap, answers)
    }

    /// Capture ID, generation and queue depth together without building a UI status report.
    pub(crate) fn connected_sessions(&self) -> Vec<(String, u64, usize)> {
        let cfg = self.0.cfg.lock().unwrap();
        let states = self.0.peers.lock().unwrap();
        cfg.peers.iter().filter_map(|p| {
            let state = states.get(&p.node_id)?;
            state.tx.as_ref()?;
            Some((p.node_id.clone(), state.generation, state.outbox.len()))
        }).collect()
    }

    pub(crate) fn connected_peer_ids(&self) -> Vec<String> {
        let cfg = self.0.cfg.lock().unwrap();
        let states = self.0.peers.lock().unwrap();
        cfg.peers
            .iter()
            .filter(|peer| states.get(&peer.node_id).is_some_and(|state| state.tx.is_some()))
            .map(|peer| peer.node_id.clone())
            .collect()
    }

    /// Progress of the serialized local chat-filing worker. Network receipt and acknowledgement
    /// stay independent, so a slow disk/UI callback cannot make the authenticated link look dead.
    pub fn delivery_health(&self, now: u64) -> DeliveryHealth {
        self.0.delivery_progress.health(now)
    }

    /// Drops sessions which still claim to be connected despite receiving no authenticated frame
    /// for `stale_after_ms`. The normal supervisor immediately redials saved routes. This is a
    /// last-resort guard for a wedged session task; an ordinary outage is already disconnected and
    /// therefore is not touched here.
    pub fn repair_stale_sessions(&self, now: u64, stale_after_ms: u64) -> Vec<String> {
        let names: HashMap<String, String> = match self.0.cfg.try_lock() {
            Ok(cfg) => cfg.peers.iter().map(|peer| (peer.node_id.clone(), peer.name.clone())).collect(),
            Err(_) => return vec![],
        };
        let mut repaired = Vec::new();
        {
            let Ok(mut states) = self.0.peers.try_lock() else { return vec![] };
            for (id, state) in states.iter_mut() {
                if state.tx.is_none() || state.last_seen_ms == 0 || now.saturating_sub(state.last_seen_ms) <= stale_after_ms {
                    continue;
                }
                if let Some(session) = state.session_cancel.take() {
                    session.cancel();
                }
                state.tx = None;
                state.generation = state.generation.wrapping_add(1);
                state.down_since_ms = now;
                state.reset_signal_report();
                state.bluetooth_advertisement = None;
                repaired.push(names.get(id).cloned().unwrap_or_else(|| id.clone()));
            }
        }
        if !repaired.is_empty() {
            self.0.wake_dial.notify_waiters();
        }
        repaired
    }

    /// Each known peer's busy report, for `hivemind_status`.
    pub fn hivemind_peers(&self) -> Vec<crate::hivemind_status::Peer> {
        // Start from every paired computer (not just the in-memory map), so one that has not
        // connected since launch reads as unknown instead of being left out.
        // The cfg lock is released before the peers lock is taken (status() takes them in the same order).
        let (enabled, paired) = {
            let cfg = self.0.cfg.lock().unwrap();
            let paired: Vec<String> = cfg.peers.iter().map(|p| p.node_id.clone()).collect();
            (cfg.enabled, paired)
        };
        let map = self.0.peers.lock().unwrap();
        paired.into_iter().map(|node| {
            let state = map.get(&node);
            crate::hivemind_status::Peer {
                connected: enabled && state.is_some_and(|s| s.tx.is_some()),
                report: state.and_then(|s| s.busy_report),
                node,
            }
        }).collect()
    }

    // A short snapshot coalesces UI reads and concurrent heartbeat writers. A handshake,
    // explicit refresh or interface change check always samples the current adapters.
    fn local_addrs(&self, fresh: bool) -> Vec<String> {
        let port = self.0.port;
        let mut out = self.0.local_addresses.lock().unwrap()
            .get(Instant::now(), fresh, |ipv6| sample_local_ip_addrs(port, ipv6));
        if let Some(endpoint) = crate::bluetooth::local_endpoint().filter(|a| bluetooth_address(a).is_some()) {
            out.insert(0, endpoint);
            out.truncate(8);
        }
        out
    }

    pub fn status(&self) -> LinkStatus {
        let addrs = self.local_addrs(false);
        let cfg = self.0.cfg.lock().unwrap().clone();
        let peers = self.0.peers.lock().unwrap();
        let pending = self.0.pending.lock().unwrap();
        let delivery = self.delivery_health(now_ms());
        LinkStatus {
            build: crate::build_id::Build::this(),
            follow: crate::follow::status(),
            enabled: cfg.enabled,
            node_id: cfg.node_id.clone(),
            name: cfg.name.clone(),
            port: self.0.port,
            addrs,
            pairing_code_expires_ms: pending
                .as_ref()
                .filter(|p| p.expires_ms > now_ms())
                .map(|p| p.expires_ms),
            peers: cfg
                .peers
                .iter()
                .map(|p| {
                    let s = peers.get(&p.node_id);
                    PeerView {
                        node_id: p.node_id.clone(),
                        name: p.name.clone(),
                        connected: s.is_some_and(|s| s.tx.is_some()),
                        supports_lan_notes: s.is_some_and(|s| s.tx.is_some() && s.supports_lan_notes),
                        hybrid: s.is_some_and(|s| s.tx.is_some() && s.hybrid),
                        route: s.and_then(|s| s.tx.as_ref().and(s.route.clone())),
                        local_interface: s.filter(|s| s.tx.is_some()).and_then(|s| s.local_interface.clone()),
                        route_evidence: s.filter(|s| s.tx.is_some()).and_then(|s| s.route_evidence.clone()),
                        rtt_ms: s.filter(|s| s.tx.is_some()).and_then(|s| s.rtt_ms),
                        last_seen_ms: s.map(|s| s.last_seen_ms).filter(|&t| t > 0),
                        queued: s.map_or(0, |s| s.outbox.len()), rejected: s.map_or(0, |s| s.rejected), last_rejection: s.and_then(|s| s.last_reject.clone()), peer_clock_gap_ms: s.and_then(|s| s.clock_gap_ms),
                        // Only while connected: an old heartbeat's activity would be stale.
                        activity: s.filter(|s| s.tx.is_some()).map(|s| s.activity.clone()).unwrap_or_default(),
                        work_activities: s.map(|s| s.visible_work_activities(Instant::now())).unwrap_or_default(),
                        git: s.and_then(|s| s.git.clone()),
                        build: s.and_then(|s| s.build.clone()),
                        handshake: handshake(&p.node_id, &p.name, &cfg.name, s.filter(|s| s.tx.is_some())),
                        addrs: p.addrs.clone(),
                    }
                })
                .collect(),
            error: self.0.error.lock().unwrap().clone(),
            sync_pending: delivery.pending,
            sync_oldest_ms: delivery.oldest_age_ms,
        }
    }

    fn dispatch(&self, packet: PeerPacket) {
        self.0.delivery_progress.queued(now_ms());
        if self.0.delivery.send(packet).is_err() {
            self.0.delivery_progress.cancelled();
        }
    }

    /// Shows a fresh one-time pairing code and turns the link on so the other computer can reach
    /// this one. Any earlier code stops working.
    pub fn begin_pairing(&self) -> Result<PairingCode, String> {
        let code = format!("{:06}", uuid::Uuid::new_v4().as_u128() % 1_000_000);
        let expires_ms = now_ms() + PAIR_TTL_MS;
        *self.0.pending.lock().unwrap() =
            Some(Pending { code: code.clone(), expires_ms, failures: 0, busy: false });
        self.set_enabled(true)?;
        Ok(PairingCode { code, expires_ms })
    }

    pub fn cancel_pairing(&self) {
        *self.0.pending.lock().unwrap() = None;
    }

    /// Pairs with the computer showing `code` at `address` (host or host:port).
    pub async fn join(&self, address: &str, code: &str) -> Result<PeerView, String> {
        let code = code.trim().replace([' ', '-'], "");
        if code.len() != 6 || !code.chars().all(|c| c.is_ascii_digit()) {
            return Err("the pairing code is the 6 digits shown on the other computer".into());
        }
        let addr = with_port(address.trim(), PORT);
        let stream = tokio::time::timeout(HANDSHAKE_TIMEOUT, TcpStream::connect(&addr))
            .await
            .map_err(|_| format!("couldn't reach {addr}: no answer"))?
            .map_err(|e| format!("couldn't reach {addr}: {e}"))?;
        let peer = tokio::time::timeout(HANDSHAKE_TIMEOUT, self.pair_as_joiner(stream, &code))
            .await
            .map_err(|_| "pairing timed out".to_string())??;
        let mut peer = peer;
        if !peer.addrs.contains(&addr) {
            peer.addrs.insert(0, addr);
        }
        self.remember(peer.clone())?;
        self.set_enabled(true)?;
        Ok(self.status().peers.into_iter().find(|p| p.node_id == peer.node_id).expect("just paired"))
    }

    pub fn unpair(&self, node_id: &str) -> Result<(), String> {
        let mut cfg = self.0.cfg.lock().unwrap();
        cfg.peers.retain(|p| p.node_id != node_id);
        self.save(&cfg)?;
        let mut states = self.0.peers.lock().unwrap();
        if let Some(mut s) = states.remove(node_id) {
            if let Some(session) = s.session_cancel.take() {
                session.cancel();
            }
            s.tx = None;
        }
        self.persist_outbox(&states)
    }

    /// Registers an IP endpoint or the fixed native RFCOMM service for a paired computer.
    pub fn add_peer_route(&self, node_id: &str, address: &str) -> Result<Vec<String>, String> {
        let address = address.trim();
        let addr = if let Some(address) = bluetooth_address(address) {
            format!("rfcomm://{address}")
        } else {
            let addr = with_port(address, PORT);
            let parsed = addr.parse::<SocketAddr>().map_err(|e| format!("invalid address: {e}"))?;
            if !route_socket_allowed(parsed) {
                return Err("only local LAN, direct cable/Bluetooth, or Tailscale addresses are allowed".into());
            }
            parsed.to_string()
        };
        let mut cfg = self.0.cfg.lock().unwrap();
        let peer = cfg
            .peers
            .iter_mut()
            .find(|p| p.node_id == node_id)
            .ok_or_else(|| format!("computer {node_id} not found"))?;
        let should_save = if !peer.addrs.contains(&addr) {
            peer.addrs.push(addr);
            true
        } else {
            false
        };
        let addrs = peer.addrs.clone();
        if should_save {
            let snapshot = cfg.clone();
            self.save(&snapshot)?;
        }
        drop(cfg);
        self.0.wake_dial.notify_waiters();
        Ok(addrs)
    }

    /// Re-evaluates local interfaces, broadcasts current reachable endpoints in a heartbeat, and wakes the dialer.
    pub fn refresh_routes(&self, node_id: &str) -> Result<Vec<String>, String> {
        let (me, _) = self.me();
        let work_activities = local_work_activities();
        let key = {
            let cfg = self.0.cfg.lock().unwrap();
            let peer = cfg
                .peers
                .iter()
                .find(|p| p.node_id == node_id)
                .ok_or_else(|| format!("computer {node_id} not found"))?;
            peer_key(peer)?
        };
        let states = self.0.peers.lock().unwrap();
        if let Some(s) = states.get(node_id) {
            if let Some(tx) = &s.tx {
                let ai = local_ai_report(node_id);
                let sent_ms = now_ms();
                let (busy, busy_age_ms) = crate::hivemind_status::local_wire();
                let ping = PeerPacket::signed(
                    &me,
                    sent_ms,
                    PacketKind::Heartbeat,
                    self.0.seq.fetch_add(1, Ordering::SeqCst),
                    json!({
                        "ping": now_ms(),
                        "signal": SIGNAL_ON.load(Ordering::SeqCst),
                        "active": LOCAL_ACTIVE_MS.load(Ordering::SeqCst),
                        "working": local_activity(), "busy": busy, "busy_age_ms": busy_age_ms,
                        "work_activities": work_activities,
                        "git": GIT_SUMMARY.lock().unwrap().clone(),
                        "build": crate::build_id::Build::this(),
                        "council": ai.council,
                        "read": ai.read,
                        "mesh": crate::mesh::heartbeat(),
                        "addrs": self.local_addrs(true),
                    }),
                    &key,
                );
                if let Ok(line) = ping.and_then(|p| seal(&me, &key, &p)) {
                    let _ = tx.send(line);
                }
            }
        }
        drop(states);
        self.0.wake_dial.notify_waiters();
        let cfg = self.0.cfg.lock().unwrap();
        let addrs = cfg.peers.iter().find(|p| p.node_id == node_id).map(|p| p.addrs.clone()).unwrap_or_default();
        Ok(addrs)
    }

    /// The communication stress test: for each connected computer, moves the live link onto each
    /// of its routes in turn (the others are left out, as if they had failed), proves each with a
    /// packet received over it, and finally returns the link to the fastest route. A route that
    /// doesn't connect, or carries nothing, fails and the test moves on.
    pub async fn stress_test(&self, node_id: Option<&str>, sources: &[IpAddr]) -> Result<Vec<StressReport>, String> {
        self.stress_test_selected(node_id, sources, &[]).await
    }

    pub async fn stress_test_selected(&self, node_id: Option<&str>, sources: &[IpAddr], endpoints: &[String]) -> Result<Vec<StressReport>, String> {
        self.stress_test_with_origin(node_id, sources, endpoints, StressOrigin::Manual).await
    }

    pub(crate) async fn startup_stress_test(&self) -> Result<Vec<StressReport>, String> {
        self.stress_test_with_origin(None, &[], &[], StressOrigin::StartupIpOnly).await
    }

    fn startup_stress_scope(&self, node_id: &str, parent: &CancellationToken) -> Option<StartupStressScope> {
        let mut states = self.0.peers.lock().unwrap();
        let state = states.get_mut(node_id)?;
        if parent.is_cancelled() || state.tx.as_ref().is_none_or(mpsc::UnboundedSender::is_closed)
            || matches!(state.route_evidence.as_ref(), Some(RouteEvidence::BluetoothRfcomm { .. })) {
            return None;
        }
        let stop = Arc::new(parent.child_token());
        state.startup_stress = Some(stop.clone());
        Some(StartupStressScope { link: self.clone(), node_id: node_id.into(), stop })
    }

    async fn stress_test_with_origin(&self, node_id: Option<&str>, sources: &[IpAddr], endpoints: &[String], origin: StressOrigin) -> Result<Vec<StressReport>, String> {
        let _run = self.0.stress_test_lock.try_lock().map_err(|_| "A communication stress test is already running")?;
        let token = self.0.running.lock().unwrap().clone().ok_or("linking is off")?;
        if !sources.is_empty() {
            let interfaces = if_addrs::get_if_addrs().map_err(|error| error.to_string())?;
            for &source in sources {
                validate_probe_source(&interfaces, source)?;
            }
        }
        let peers = match node_id {
            Some(id) => {
                let peer = self.peer(id).ok_or("Linked computer not found")?;
                if peer.addrs.is_empty() {
                    return Err("The selected computer has no configured endpoints".into());
                }
                vec![peer]
            }
            None => self.0.cfg.lock().unwrap().peers.clone(),
        };
        let mut out = Vec::new();
        'peer: for peer in peers.into_iter().filter(|p| !p.addrs.is_empty()) {
            let connected = self.0.peers.lock().unwrap().get(&peer.node_id).is_some_and(|s| s.tx.is_some());
            if !connected {
                let computer = self.peer_name(&peer.node_id);
                out.push(StressReport { node_id: peer.node_id, computer, routes: vec![], restored: None });
                continue;
            }
            let scope = if origin == StressOrigin::StartupIpOnly {
                let Some(scope) = self.startup_stress_scope(&peer.node_id, &token) else { continue };
                Some(scope)
            } else { None };
            let operation = scope.as_ref().map_or_else(|| token.clone(), |scope| scope.stop.as_ref().clone());
            let updates = self.0.peers.lock().unwrap().get(&peer.node_id).map_or(0, |s| s.route_updates);
            // Wait briefly for the peer's next authenticated interface advertisement.
            let deadline = tokio::time::Instant::now() + HEARTBEAT + Duration::from_millis(500);
            while tokio::time::Instant::now() < deadline {
                if self.0.peers.lock().unwrap().get(&peer.node_id)
                    .is_none_or(|s| s.tx.is_none() || s.route_updates != updates)
                {
                    break;
                }
                tokio::select! {
                    _ = operation.cancelled() => {
                        if origin == StressOrigin::StartupIpOnly { continue 'peer; }
                        return Err("The direct link was turned off".into());
                    },
                    _ = tokio::time::sleep(Duration::from_millis(100)) => {}
                }
            }
            let Some(peer) = self.peer(&peer.node_id) else { continue };
            let selected = origin.eligible_routes(&selected_endpoints(&peer, endpoints)?);
            let restore_routes = origin.eligible_routes(&peer.addrs);
            if origin == StressOrigin::StartupIpOnly && (selected.is_empty() || restore_routes.is_empty()) { continue; }
            let mut routes = Vec::new();
            if sources.is_empty() {
                for addr in &selected {
                    if origin == StressOrigin::StartupIpOnly && operation.is_cancelled() { continue 'peer; }
                    routes.push(self.switch_to(&peer, std::slice::from_ref(addr), None, &operation).await);
                }
            } else {
                for &source in sources {
                    routes.push(self.switch_to(&peer, &selected, Some(source), &operation).await);
                }
            }
            // A native session that arrived meanwhile owns the live route;
            // neither the pending IP attempt nor restoration may replace it.
            if origin == StressOrigin::StartupIpOnly && operation.is_cancelled() { continue; }
            let restored = self.switch_to(&peer, &restore_routes, None, &operation).await;
            if origin == StressOrigin::StartupIpOnly && operation.is_cancelled() { continue; }
            out.push(StressReport {
                computer: self.peer_name(&peer.node_id),
                node_id: peer.node_id,
                routes,
                restored: Some(restored),
            });
        }
        Ok(out)
    }

    /// Moves the live link with `peer` onto the fastest of `addrs`, and waits for a packet over it.
    async fn switch_to(&self, peer: &Peer, addrs: &[String], source: Option<IpAddr>, token: &CancellationToken) -> RouteSwitch {
        let label = addrs.first().cloned().unwrap_or_default();
        let generation = self.0.peers.lock().unwrap().get(&peer.node_id).map_or(0, |s| s.generation);
        let started = std::time::Instant::now();
        let switch_timeout = if addrs.iter().any(|address| bluetooth_address(address).is_some()) {
            BLUETOOTH_CONNECT_TIMEOUT + HANDSHAKE_TIMEOUT + HEARTBEAT + Duration::from_secs(2)
        } else { STRESS_SWITCH_TIMEOUT };
        let attempt = token.child_token();
        let cleanup = attempt.clone().drop_guard();
        let spawn_dial = || {
            let (me, p, a, t) = (self.clone(), peer.clone(), addrs.to_vec(), attempt.clone());
            tokio::spawn(async move { me.dial_on(p, &a, source, t, None).await })
        };
        let mut dial = spawn_dial();
        let mut switched_at: Option<(String, u64, u64, u64)> = None;
        let fail = |addr: String, detail: String| RouteSwitch { kind: route_kind(&addr).into(), addr, ok: false, ms: None, requested_source: source, local_interface: None, local_addr: None, route_evidence: None, detail };
        while started.elapsed() < switch_timeout {
            tokio::select! {
                _ = attempt.cancelled() => return fail(label, "the direct link was turned off".into()),
                _ = tokio::time::sleep(Duration::from_millis(100)) => {}
            }
            let (route, packets, session_generation, interface, local_addr, route_evidence) = {
                let states = self.0.peers.lock().unwrap();
                let Some(s) = states.get(&peer.node_id) else { continue };
                // Only a session over one of the routes under test counts. The other computer may
                // dial in meanwhile, and that session's route is its own outgoing port: crediting
                // it passed a dead route, or reported the working one under the wrong address.
                if s.generation <= generation || s.tx.is_none() ||
                    source.is_some_and(|ip| s.local_addr.is_none_or(|addr| addr.ip().to_canonical() != ip.to_canonical())) {
                    (None, 0, s.generation, None, None, None)
                } else {
                    (s.route.clone().filter(|r| addrs.contains(r)), s.packets_in, s.generation, s.local_interface.clone(), s.local_addr, s.route_evidence.clone())
                }
            };
            if let Some(route) = route {
                match &switched_at {
                    Some((r, before, ms, observed_generation)) if *observed_generation == session_generation && packets > *before => {
                        let _ = cleanup.disarm();
                        return RouteSwitch {
                            kind: route_kind(r).into(),
                            addr: r.clone(),
                            ok: true,
                            ms: Some(*ms),
                            requested_source: source,
                            local_interface: interface,
                            local_addr,
                            route_evidence,
                            detail: format!("switched in {ms} ms, traffic confirmed after {} ms", started.elapsed().as_millis()),
                        };
                    }
                    Some((_, _, _, observed_generation)) if *observed_generation == session_generation => {}
                    _ => switched_at = Some((route, packets, started.elapsed().as_millis() as u64, session_generation)),
                }
            } else {
                switched_at = None;
            }
            if dial.is_finished() && switched_at.is_none() {
                match (&mut dial).await {
                    // The session came up and ended before it was seen: the other computer dialed
                    // in at the same moment and replaced it. The route answered, so dial it again.
                    Ok(Ok(())) => dial = spawn_dial(),
                    Ok(Err(e)) => return fail(label, e),
                    Err(_) => return fail(label, "the connection closed".into()),
                }
            }
        }
        // A late test dial must not replace the route selected by the next attempt.
        attempt.cancel();
        match switched_at {
            Some((r, _, _, _)) => fail(r, "connected, but nothing came back over it".into()),
            None => fail(label, "timed out".into()),
        }
    }

    /// Rechecks the live peer's council and read receipts without sending an AI prompt.
    pub async fn test_ai_handshake(&self, node_id: &str) -> Result<Vec<AiHandshake>, String> {
        let peer = self.peer(node_id).ok_or("Linked computer not found")?;
        let (_, mine) = self.me();
        let (generation, reports) = {
            let states = self.0.peers.lock().unwrap();
            let state = states.get(node_id).filter(|state| state.tx.is_some()).ok_or("The linked computer is offline")?;
            (state.generation, state.ai_reports)
        };
        let deadline = tokio::time::Instant::now() + HEARTBEAT * 2 + Duration::from_millis(500);
        loop {
            {
                let states = self.0.peers.lock().unwrap();
                let state = states.get(node_id)
                    .filter(|state| state.tx.is_some() && state.generation == generation)
                    .ok_or("The connection changed during the AI handshake test. Try again.")?;
                if state.ai_reports != reports {
                    return Ok(handshake(node_id, &peer.name, &mine, Some(state)));
                }
            }
            if tokio::time::Instant::now() >= deadline {
                return Err("No fresh AI handshake report arrived. Check that the linked computer supports AI status.".into());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    pub async fn test_ai_handshake_selected(&self, node_id: &str, endpoint: Option<&str>, source: Option<IpAddr>) -> Result<AiHandshakeTestReport, String> {
        let peer = self.peer(node_id).ok_or("Linked computer not found")?;
        if let Some(endpoint) = endpoint {
            selected_endpoints(&peer, &[endpoint.to_string()])?;
            if bluetooth_address(endpoint).is_some() && source.is_some() {
                return Err("Native Bluetooth has no IP source address".into());
            }
            if let Some(address) = source {
                let interfaces = if_addrs::get_if_addrs().map_err(|_| "Could not read local adapters for the AI status query.")?;
                validate_probe_source(&interfaces, address)?;
            }
            let token = self.0.running.lock().unwrap().clone().filter(|token| !token.is_cancelled()).ok_or("linking is off")?;
            let key = peer_key(&peer)?;
            let budget = connect_timeout(endpoint) + HANDSHAKE_TIMEOUT;
            // This independent control request can run beside payload trials
            // and calculations. It never publishes a session or restores one.
            return tokio::select! {
                biased;
                _ = token.cancelled() => Err("The AI status query was cancelled because the computer link stopped.".into()),
                result = tokio::time::timeout(budget, async {
                    let connection = connect_endpoint(endpoint, source).await
                        .map_err(|error| probe_status::connection_failure(bluetooth_address(endpoint).is_some(), Some(&error)))?;
                    self.probe_ai_handshake(&peer, &key, connection, endpoint).await
                }) => result.unwrap_or_else(|_| Err("The selected-route AI status query timed out. The main session was left in place.".into())),
            };
        }
        if source.is_some() {
            return Err("Choose a saved endpoint to test a local source. The active-session AI check uses its current adapter.".into());
        }
        let _run = self.0.stress_test_lock.try_lock().map_err(|_| "A communication test is already running")?;
        let (generation, route, route_evidence) = {
            let states = self.0.peers.lock().unwrap();
            let state = states.get(node_id).filter(|state| state.tx.is_some()).ok_or("The linked computer is offline")?;
            let route = state.route.clone().ok_or("The active route is unavailable")?;
            (state.generation, route, state.route_evidence.clone())
        };
        let mut outcome = self.test_ai_handshake(node_id).await;
        if outcome.is_ok() && self.0.peers.lock().unwrap().get(node_id)
            .is_none_or(|state| state.tx.is_none() || state.generation != generation || state.route.as_deref() != Some(route.as_str())) {
            outcome = Err("The connection changed during the AI handshake test. Try again.".into());
        }
        Ok(AiHandshakeTestReport { handshake: outcome?, route, route_evidence, restored: None })
    }

    async fn probe_ai_handshake(&self, peer: &Peer, key: &[u8], connection: LinkConnection, endpoint: &str) -> Result<AiHandshakeTestReport, String> {
        let route_evidence = Some(connection.evidence.clone());
        let reply = self.exchange_probe(peer, key, connection, ProbeRequest::AiStatus).await?;
        let report = reply.get("ai_status")
            .ok_or("The linked computer does not support an isolated AI status query. Update both computers before testing a selected route.")?;
        let mut snapshot = PeerState::default();
        if !snapshot.record_ai_report(report) {
            return Err("The linked computer returned an invalid AI status report.".into());
        }
        if self.peer(&peer.node_id).is_none_or(|current| current.key != peer.key) {
            return Err("The saved computer's trust changed during the AI status query.".into());
        }
        let (_, mine) = self.me();
        Ok(AiHandshakeTestReport {
            handshake: handshake(&peer.node_id, &peer.name, &mine, Some(&snapshot)),
            route: endpoint.into(), route_evidence, restored: None,
        })
    }

    /// Sends bounded authenticated data over separately selected local and remote addresses.
    pub async fn transfer_trial(&self, node_id: &str, paths: Vec<TransferPath>) -> Result<TransferTrial, String> {
        let _run = self.0.stress_test_lock.try_lock().map_err(|_| "A communication test is already running")?;
        let token = self.0.running.lock().unwrap().clone().ok_or("linking is off")?;
        let peer = self.peer(node_id).ok_or("Linked computer not found")?;
        if !(2..=4).contains(&paths.len()) {
            return Err("Choose two to four paths to the same linked computer".into());
        }
        let interfaces = if_addrs::get_if_addrs().map_err(|error| error.to_string())?;
        let mut planned: Vec<(Option<ProbeSource>, String)> = Vec::with_capacity(paths.len());
        let mut destinations = std::collections::HashSet::new();
        for path in paths {
            let source = path.source.map(|address| validate_probe_source(&interfaces, address)).transpose()?;
            let bluetooth = bluetooth_address(&path.endpoint);
            let destination = if let Some(address) = bluetooth {
                if source.is_some() { return Err("A native Bluetooth path has no IP source address".into()); }
                format!("rfcomm:{address}")
            } else {
                if source.is_none() { return Err("Choose a local IP source for each TCP path".into()); }
                let endpoint: SocketAddr = path.endpoint.parse().map_err(|_| "Choose a saved IP or native Bluetooth endpoint")?;
                format!("tcp:{}", endpoint.ip().to_canonical())
            };
            if !peer.addrs.contains(&path.endpoint) {
                return Err("Choose a saved endpoint for this linked computer".into());
            }
            if !destinations.insert(destination)
                || planned.iter().any(|(existing, _)| match (existing, &source) {
                    (Some(existing), Some(source)) => existing.interface == source.interface,
                    (None, None) => true,
                    _ => false,
                })
            {
                return Err("Each path needs a different local adapter and peer endpoint".into());
            }
            planned.push((source, path.endpoint));
        }

        let key = peer_key(&peer)?;
        let mut running = tokio::task::JoinSet::new();
        for (index, (source, endpoint)) in planned.into_iter().enumerate() {
            let (link, peer, key) = (self.clone(), peer.clone(), key.clone());
            running.spawn(async move { (index, link.transfer_path(&peer, &key, source, endpoint).await) });
        }
        let mut results = Vec::new();
        loop {
            tokio::select! {
                _ = token.cancelled() => return Err("The direct link was turned off".into()),
                result = running.join_next() => match result {
                    Some(result) => results.push(result.map_err(|error| error.to_string())?),
                    None => break,
                }
            }
        }
        results.sort_by_key(|(index, _)| *index);
        let paths: Vec<_> = results.into_iter().map(|(_, result)| result).collect();
        Ok(TransferTrial {
            overlap_ms: transfer_overlap(&paths),
            distinct_receiver_interfaces: distinct_receiver_interfaces(&paths),
            compute_routes: compute_routes::recommend(&paths),
            paths,
        })
    }

    async fn transfer_path(&self, peer: &Peer, key: &[u8], source: Option<ProbeSource>, endpoint: String) -> TransferResult {
        let mut receipts: Vec<TransferReceipt> = Vec::with_capacity(TRIAL_CHUNKS);
        let mut probe_times = Vec::with_capacity(TRIAL_CHUNKS);
        let mut route_evidence = None;
        let result: Result<(), String> = async {
            for index in 0..TRIAL_CHUNKS {
                if index > 0 {
                    tokio::time::sleep(TRIAL_INTERVAL).await;
                }
                let budget = if bluetooth_address(&endpoint).is_some() { BLUETOOTH_CONNECT_TIMEOUT + HANDSHAKE_TIMEOUT } else { HANDSHAKE_TIMEOUT };
                let started = Instant::now();
                let receipt = tokio::time::timeout(budget, async {
                    let connection = connect_endpoint(&endpoint, source.as_ref().map(|source| source.address)).await
                        .map_err(|error| format!("Could not connect to the peer endpoint: {error}"))?;
                    let evidence = connection.evidence.clone();
                    route_evidence = Some(evidence.clone());
                    let chunk = random_hex(TRIAL_CHUNK_BYTES / 2);
                    let reply = self.exchange_probe(peer, key, connection, ProbeRequest::Transfer(&chunk)).await?;
                    let receipt: TransferReceipt = serde_json::from_value(reply["transfer_receipt"].clone())
                        .map_err(|_| "The linked computer did not return a payload receipt. Update both computers.")?;
                    if !receipt_matches_path(&receipt, &evidence, source.as_ref())
                        || receipt.bytes != chunk.len() || receipt.sha256 != hex(&Sha256::digest(chunk.as_bytes()))
                    {
                        return Err("The payload receipt did not match the requested path or checksum".into());
                    }
                    Ok::<_, String>(receipt)
                }).await
                    .unwrap_or_else(|_| Err("Payload probe timed out".into()))
                    .map_err(|error| format!("Sample {} of {TRIAL_CHUNKS}: {error}", index + 1))?;
                if receipts.last().is_some_and(|prev| prev.clock_id != receipt.clock_id || prev.received_ms > receipt.received_ms) {
                    return Err("The receiver clock changed during the test".into());
                }
                receipts.push(receipt);
                probe_times.push(started.elapsed().as_millis() as u64);
            }
            Ok(())
        }.await;
        probe_times.sort_unstable();
        let median_probe_ms = (probe_times.len() == TRIAL_CHUNKS)
            .then(|| u64::midpoint(probe_times[(TRIAL_CHUNKS - 1) / 2], probe_times[TRIAL_CHUNKS / 2]));
        TransferResult { source, endpoint, route_evidence, receipts, median_probe_ms, error: result.err() }
    }

    /// Tests connectivity, route latency, and sync alignment for a paired computer.
    pub async fn test_peer(&self, node_id: &str, source: Option<IpAddr>) -> Result<PeerTestReport, String> {
        self.test_peer_selected(node_id, source, &[]).await
    }

    pub async fn test_peer_selected(&self, node_id: &str, source: Option<IpAddr>, endpoints: &[String]) -> Result<PeerTestReport, String> {
        let peer = self.peer(node_id).ok_or_else(|| format!("computer {node_id} not found"))?;
        let key = peer_key(&peer)?;
        let interfaces = if_addrs::get_if_addrs().unwrap_or_default();
        let selected = source.map(|address| validate_probe_source(&interfaces, address)).transpose()?;
        let mut probes = tokio::task::JoinSet::new();
        for (index, addr) in selected_endpoints(&peer, endpoints)?.into_iter()
            .filter(|address| source.is_none() || bluetooth_address(address).is_none()).enumerate() {
            let link = self.clone();
            let peer = peer.clone();
            let key = key.clone();
            probes.spawn(async move {
                let kind = route_kind(&addr).to_string();
                let native = bluetooth_address(&addr).is_some();
                let started = std::time::Instant::now();
                let timeout = if native { BLUETOOTH_CONNECT_TIMEOUT } else { Duration::from_secs(1) };
                let (rtt_ms, authenticated_ms, local_ip, route_evidence, status) = match tokio::time::timeout(timeout, connect_endpoint(&addr, source)).await {
                    Ok(Ok(connection)) => {
                        let elapsed = started.elapsed().as_millis() as u64;
                        let evidence = connection.evidence.clone();
                        let local_ip = evidence.local_addr().map(|address| address.ip());
                        let result = tokio::time::timeout(timeout, link.probe_route(&peer, &key, connection)).await;
                        let authenticated_ms = matches!(&result, Ok(Ok(())))
                            .then(|| started.elapsed().as_millis() as u64);
                        let status = match authenticated_ms {
                            Some(total) => format!("Authenticated probe passed in {total} ms"),
                            None => probe_status::authentication_failure(native, if local_ip.is_some() { "TCP" } else { "RFCOMM" }, elapsed, result.is_err()),
                        };
                        (Some(elapsed), authenticated_ms, local_ip, Some(evidence), status)
                    }
                    Ok(Err(error)) => (None, None, None, None, probe_status::connection_failure(native, Some(&error))),
                    Err(_) => (None, None, None, None, probe_status::connection_failure(native, None)),
                };
                (index, RouteTest { addr, kind, reachable: rtt_ms.is_some(), rtt_ms, authenticated_ms, local_ip, local_interface: route_evidence.as_ref().and_then(RouteEvidence::local_interface), route_evidence, status })
            });
        }
        let mut completed = Vec::new();
        while let Some(result) = probes.join_next().await {
            completed.push(result.map_err(|e| format!("Route check failed: {e}"))?);
        }
        completed.sort_by_key(|(index, _)| *index);
        let routes: Vec<_> = completed.into_iter().map(|(_, mut route)| {
            if route.local_interface.is_none() { route.local_interface = route.local_ip.and_then(|ip| interface_name(&interfaces, ip)); }
            route
        }).collect();

        // Use the current session after the probes, since failover might have occurred.
        let (connected, active_route, rtt_ms, queued_outgoing) = {
            let states = self.0.peers.lock().unwrap();
            let state = states.get(node_id);
            let session = state.filter(|state| state.tx.is_some());
            (
                session.is_some(),
                session.and_then(|state| state.route.clone()),
                session.and_then(|state| state.rtt_ms),
                state.map_or(0, |state| state.outbox.len()),
            )
        };

        let handshake_ok = if endpoints.is_empty() { connected }
            else { !routes.is_empty() && routes.iter().all(|route| route.authenticated_ms.is_some()) };
        let summary = if !endpoints.is_empty() {
            if handshake_ok { "The selected routes returned authenticated replies. The live session was left in place.".into() }
            else { "The selected routes did not all authenticate. An existing session on another route does not verify them.".into() }
        } else if connected {
            let latency = rtt_ms.map(|ms| format!(" · {ms} ms round trip")).unwrap_or_default();
            format!(
                "Authenticated session via {}{latency} · {} outgoing queued",
                active_route.as_deref().unwrap_or("active link"),
                queued_outgoing
            )
        } else if routes.iter().any(|r| r.reachable) {
            "Routes reachable, but link handshake is not active".to_string()
        } else {
            "No network routes reachable to peer".to_string()
        };

        Ok(PeerTestReport {
            source: selected,
            node_id: peer.node_id,
            name: peer.name,
            connected,
            active_route,
            handshake_ok,
            rtt_ms,
            routes,
            queued_outgoing,
            summary,
        })
    }

    /// Queues a packet for every paired computer; it is delivered now if connected, otherwise
    /// as soon as a route comes back. Returns the packet id.
    pub fn send(&self, kind: PacketKind, payload: Value) -> Result<String, String> {
        self.send_packet(None, false, kind, payload)
    }

    /// Queues a packet for one paired computer using the same reliable delivery as a broadcast.
    pub fn send_to(&self, node_id: &str, kind: PacketKind, payload: Value) -> Result<String, String> {
        self.send_packet(Some(node_id), false, kind, payload)
    }

    /// Queues an on-demand request only for peers connected at admission.
    pub fn send_connected(&self, kind: PacketKind, payload: Value) -> Result<String, String> {
        self.send_packet(None, true, kind, payload)
    }

    /// Sends an on-demand request to one peer only when its authenticated session is live at
    /// admission. Unlike ordinary reliable chat, compute requests never wait for an offline host.
    pub fn send_connected_to(&self, node_id: &str, kind: PacketKind, payload: Value) -> Result<String, String> {
        self.send_packet(Some(node_id), true, kind, payload)
    }

    /// Voice frames use the same signed, sealed session as chat. Speech is transient: it is
    /// never placed in the reliable outbox or replayed on a later connection.
    pub(crate) fn voice_session(&self, node_id: &str) -> Option<u64> {
        if !self.enabled() { return None; }
        self.0.peers.lock().unwrap().get(node_id)
            .filter(|state| state.tx.is_some() && state.supports_voice_frames)
            .map(|state| state.generation)
    }

    pub(crate) fn send_voice_frame(
        &self, node_id: &str, generation: u64, payload: Value,
    ) -> Result<(), String> {
        let (me, peer) = {
            let cfg = self.0.cfg.lock().unwrap();
            if !cfg.enabled { return Err("PeerLink is disabled.".into()); }
            (cfg.node_id.clone(), cfg.peers.iter().find(|peer| peer.node_id == node_id)
                .cloned().ok_or("The voice computer is no longer paired.")?)
        };
        let key = peer_key(&peer)?;
        let packet = PeerPacket::signed(
            &me, now_ms(), PacketKind::Voice, self.0.seq.fetch_add(1, Ordering::SeqCst),
            payload, &key,
        )?;
        let line = seal(&me, &key, &packet)?;
        let peers = self.0.peers.lock().unwrap();
        let tx = peers.get(node_id)
            .filter(|state| state.generation == generation && state.supports_voice_frames)
            .and_then(|state| state.tx.as_ref())
            .ok_or("The paired voice session ended.")?;
        tx.send(line).map_err(|_| "The paired voice session ended.".into())
    }

    pub(crate) fn send_lan_note(&self, node_id: &str, payload: Value) -> Result<String, String> {
        let supported = self.0.peers.lock().unwrap().get(node_id)
            .is_some_and(|state| state.tx.is_some() && state.supports_lan_notes);
        if !supported {
            return Err("Choose a connected computer that supports LAN notes.".into());
        }
        self.send_packet(Some(node_id), true, PacketKind::Chat, payload)
    }

    fn send_packet(&self, recipient: Option<&str>, connected_only: bool, kind: PacketKind, payload: Value) -> Result<String, String> {
        self.send_packet_inner(recipient, connected_only, kind, payload, None)?
            .ok_or_else(|| "No paired computers are connected.".into())
    }

    fn send_packet_inner(
        &self,
        recipient: Option<&str>,
        connected_only: bool,
        kind: PacketKind,
        payload: Value,
        required_pair: Option<(&str, Option<u64>)>,
    ) -> Result<Option<String>, String> {
        if kind == PacketKind::Voice { return Err("Voice frames require a live voice session.".into()); }
        let (me, peers, _pairing) = {
            let cfg = self.0.cfg.lock().unwrap();
            let peers = cfg.peers.iter()
                .filter(|peer| recipient.is_none_or(|id| peer.node_id == id))
                .cloned()
                .collect::<Vec<_>>();
            if let Some((binding, _)) = required_pair {
                if !cfg.enabled || peers.first().is_none_or(|peer| cleanup_binding(peer) != binding) {
                    return Ok(None);
                }
            }
            // Hold the pairing through bound control admission; unpair already takes these
            // locks in the same order. Ordinary chat releases config before outbox I/O.
            (cfg.node_id.clone(), peers, required_pair.map(|_| cfg))
        };
        if peers.is_empty() {
            return Err("no paired computers".into());
        }
        let seq = self.0.seq.fetch_add(1, Ordering::SeqCst);
        let mut prepared = Vec::with_capacity(peers.len());
        for peer in &peers {
            let key = peer_key(peer)?;
            let packet = PeerPacket::signed(&me, now_ms(), kind, seq, payload.clone(), &key)?;
            let line = seal(&me, &key, &packet)?;
            prepared.push((peer.node_id.clone(), packet, line));
        }
        let mut states = self.0.peers.lock().unwrap();
        if connected_only {
            prepared.retain(|(id, _, _)| states.get(id).is_some_and(|state| state.tx.is_some()));
        }
        if let Some((_, Some(generation))) = required_pair {
            prepared.retain(|(id, _, _)| states.get(id).is_some_and(|state| {
                state.generation == generation && state.cleanup_clock.is_some() && !state.outbox.iter().any(|queued| {
                    queued.kind == kind && queued.payload.get("kind") == payload.get("kind")
                        && queued.payload.get("cleanup") == payload.get("cleanup")
                })
            }));
        }
        let Some((_, first, _)) = prepared.first() else { return Ok(None) };
        let first_id = first.id.clone();
        if let Some((id, _)) = prepared.iter().find_map(|(id, _, _)| {
            let queued = states.get(id).map_or(0, |state| state.outbox.len());
            (queued >= OUTBOX_LIMIT).then_some((id, queued))
        }) {
            return Err(format!("the reliable queue for {id} is full; reconnect or unpair it before sending more"));
        }
        for (id, packet, _) in &prepared {
            states.entry(id.clone()).or_default().outbox.push_back(packet.clone());
        }
        // Saved before it goes on the wire, so a restart can't lose a queued message. Roll the
        // in-memory admission back if the durable write fails; the caller can then retry safely.
        if let Err(e) = self.persist_outbox(&states) {
            for (id, packet, _) in &prepared {
                if let Some(state) = states.get_mut(id) {
                    state.outbox.retain(|queued| queued.id != packet.id);
                }
            }
            return Err(e);
        }
        for (id, packet, line) in prepared {
            // With the window full, this packet waits in the outbox behind older ones.
            if let Some(s) = states.get_mut(&id).filter(|s| s.in_flight.len() < SEND_WINDOW) {
                if let Some(tx) = s.tx.as_ref() {
                    if tx.send(line).is_ok() { s.in_flight.insert(packet.id); }
                }
            }
        }
        Ok(Some(first_id))
    }

    /// An AI here (`our_ai`) was handed a message from `their_ai` on the computer shown as
    /// `computer`, and answered: one half of their handshake.
    pub fn acknowledge(&self, computer: &str, their_ai: &str, our_ai: &str) {
        let peers: Vec<(String, String)> =
            self.0.cfg.lock().unwrap().peers.iter().map(|p| (p.node_id.clone(), p.name.clone())).collect();
        if let Some((node, _)) = peers.iter().find(|(id, _)| nickname(id, &peers) == computer) {
            READ.lock().unwrap().entry(node.clone()).or_default().entry(their_ai.to_string()).or_default().insert(our_ai.to_string());
        }
    }

    /// This computer's id among the linked computers.
    pub fn node_id(&self) -> String {
        self.0.cfg.lock().unwrap().node_id.clone()
    }

    pub(crate) fn cleanup_targets(&self) -> Vec<CleanupTarget> {
        let cfg = self.0.cfg.lock().unwrap();
        let names: Vec<_> = cfg.peers.iter().map(|peer| (peer.node_id.clone(), peer.name.clone())).collect();
        cfg.peers.iter().map(|peer| CleanupTarget {
            id: peer.node_id.clone(),
            name: nickname(&peer.node_id, &names),
            binding: cleanup_binding(peer),
        }).collect()
    }

    pub(crate) fn cleanup_target_is_paired(&self, target: &CleanupTarget) -> bool {
        self.0.cfg.lock().unwrap().peers.iter()
            .any(|peer| peer.node_id == target.id && cleanup_binding(peer) == target.binding)
    }

    /// Fingerprint of the current enrolled key; it changes when the same node pairs again.
    pub(crate) fn pairing_binding(&self, node: &str) -> Option<String> {
        let cfg = self.0.cfg.lock().unwrap();
        let peer = cfg.peers.iter().find(|peer| peer.node_id == node)?;
        peer_key(peer).ok()?;
        Some(cleanup_binding(peer))
    }

    /// Keep a short final native operation linearized against changing the pairing. The
    /// operation must not call Link or wait for a remote response while holding this guard.
    pub(crate) fn with_current_pairing<T>(&self, node: &str, binding: &str, operation: impl FnOnce() -> T) -> Option<T> {
        let cfg = self.0.cfg.lock().unwrap();
        let peer = cfg.peers.iter().find(|peer| peer.node_id == node)?;
        if !cfg.enabled || cleanup_binding(peer) != binding { return None; }
        peer_key(peer).ok()?;
        let result = operation();
        drop(cfg);
        Some(result)
    }

    /// Revalidate a control recovered from the durable inbox under the current pairing key.
    pub(crate) fn packet_pairing_binding(&self, packet: &PeerPacket) -> Option<String> {
        let cfg = self.0.cfg.lock().unwrap();
        let peer = cfg.peers.iter().find(|peer| peer.node_id == packet.node_id)?;
        let key = peer_key(peer).ok()?;
        // Restore a durable packet only under its original trust relationship. Its wire age
        // was validated on arrival; a restart must not discard an already saved request.
        packet.validate(&peer.node_id, &key, packet.timestamp_ms).ok()?;
        Some(cleanup_binding(peer))
    }

    /// Admit a durable chat control under the same pairing that authorized the request.
    /// Hold the link configuration through outbox admission so a re-pair cannot re-sign it.
    pub(crate) fn send_bound_chat(&self, node: &str, binding: &str, payload: Value, connected_only: bool) -> Result<String, String> {
        self.send_packet_inner(Some(node), connected_only, PacketKind::Chat, payload, Some((binding, None)))?
            .ok_or_else(|| if connected_only { "The computer disconnected or its pairing changed. Issue a new request.".into() }
                else { "The computer's pairing changed. Issue a new request.".into() })
    }

    pub(crate) fn cleanup_scope(&self, target: &str, confirmed: u64) -> Option<(u64, u64)> {
        let states = self.0.peers.lock().unwrap();
        let state = states.get(target).filter(|state| state.tx.is_some())?;
        Some((state.generation, state.cleanup_clock?.cutoff(confirmed)))
    }

    pub(crate) fn send_cleanup_request(
        &self, target: &CleanupTarget, generation: u64, cutoff: u64, mut payload: Value,
    ) -> Result<(), String> {
        payload["recipient_cutoff_ms"] = Value::from(cutoff);
        self.send_packet_inner(Some(&target.id), true, PacketKind::Chat, payload, Some((&target.binding, Some(generation))))
            .map(|_| ())
    }

    /// A reconnect must earn a new reconciliation receipt, even between UI polls.
    pub(crate) fn session_generation(&self, node_id: &str) -> Option<u64> {
        self.0.peers.lock().unwrap().get(node_id)
            .filter(|peer| peer.tx.is_some()).map(|peer| peer.generation)
    }

    /// Cheap admission check for bounded background snapshots; avoids a full status/route scan.
    pub(crate) fn peer_queue_idle(&self, node_id: &str) -> bool {
        self.0.peers.lock().unwrap().get(node_id)
            .is_some_and(|peer| peer.tx.is_some() && peer.outbox.is_empty())
    }

    pub fn has_peers(&self) -> bool {
        !self.0.cfg.lock().unwrap().peers.is_empty()
    }

    /// Enrolled peers eligible for durable delivery, including peers currently offline.
    pub(crate) fn enabled_peer_names(&self) -> Vec<(String, String)> {
        let cfg = self.0.cfg.lock().unwrap();
        if !cfg.enabled {
            return vec![];
        }
        cfg.peers.iter().map(|peer| (peer.node_id.clone(), peer.name.clone())).collect()
    }

    /// The paired computer's nickname, for labelling what it sent. Unique among the paired
    /// computers, so two PCs both called "Desktop" show as "Desktop · 1a2b" and "Desktop · 9f8e".
    pub fn peer_name(&self, node_id: &str) -> String {
        let peers: Vec<(String, String)> =
            self.0.cfg.lock().unwrap().peers.iter().map(|p| (p.node_id.clone(), p.name.clone())).collect();
        nickname(node_id, &peers)
    }

    /// Packets received from paired computers, oldest first, each id once. Durable: written
    /// before the sender was told it arrived.
    pub fn inbox(&self) -> Vec<PeerPacket> {
        self.inbox_snapshot().packets
    }

    /// Captures the inbox prefix offered to startup replay. The writer lock makes `through` a
    /// stable boundary; live arrivals append after it and do not make compaction rescan the prefix.
    pub(crate) fn inbox_snapshot(&self) -> InboxSnapshot {
        let _writing = self.0.inbox_write.lock().unwrap();
        let bytes = match std::fs::read(&self.0.inbox_path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return InboxSnapshot {
                packets: vec![],
                through: 0,
                error: Some(format!("could not read peer inbox: {error}")),
            },
        };
        let through = bytes.iter().rposition(|byte| *byte == b'\n').map_or(0, |index| index + 1);
        let mut seen = std::collections::HashSet::new();
        let mut packets = Vec::new();
        let mut malformed = 0;
        for line in bytes[..through].split(|byte| *byte == b'\n') {
            if line.iter().all(u8::is_ascii_whitespace) { continue; }
            match serde_json::from_slice::<PeerPacket>(line) {
                Ok(packet) if !crate::peer_library::is_exchange(&packet) && seen.insert(packet.id.clone()) => packets.push(packet),
                Ok(_) => {}
                Err(_) => malformed += 1,
            }
        }
        let error = (malformed > 0).then(|| {
            format!("peer inbox contains {malformed} unreadable record(s) in the replay prefix; original retained")
        });
        InboxSnapshot { packets, through: through as u64, error }
    }

    /// Removes the successfully replayed prefix while preserving failed packets and every packet
    /// appended after the snapshot. Only that new tail is read again. A decode error leaves the
    /// entire inbox available for recovery, including packets the peer considers delivered.
    pub(crate) fn retain_inbox_snapshot(
        &self,
        snapshot: InboxSnapshot,
        failed: &std::collections::HashSet<String>,
    ) -> Result<usize, String> {
        if let Some(error) = snapshot.error { return Err(error); }
        let _writing = self.0.inbox_write.lock().unwrap();
        let mut file = match std::fs::File::open(&self.0.inbox_path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
            Err(error) => return Err(format!("could not read peer inbox: {error}")),
        };
        let length = file.metadata().map_err(|error| format!("could not inspect peer inbox: {error}"))?.len();
        if length < snapshot.through {
            return Err("peer inbox changed before replay compaction".into());
        }
        file.seek(SeekFrom::Start(snapshot.through)).map_err(|error| error.to_string())?;
        let mut tail = Vec::new();
        file.read_to_end(&mut tail).map_err(|error| format!("could not read peer inbox tail: {error}"))?;
        let offered: std::collections::HashSet<String> =
            snapshot.packets.iter().map(|packet| packet.id.clone()).collect();
        let mut seen = std::collections::HashSet::new();
        let mut kept = Vec::new();
        let mut count = 0;
        for packet in snapshot.packets.into_iter().filter(|packet| failed.contains(&packet.id)) {
            if seen.insert(packet.id.clone()) {
                kept.extend(serde_json::to_vec(&packet).map_err(|error| error.to_string())?);
                kept.push(b'\n');
                count += 1;
            }
        }
        for line in tail.split(|byte| *byte == b'\n') {
            if line.iter().all(u8::is_ascii_whitespace) { continue; }
            let packet = serde_json::from_slice::<PeerPacket>(line)
                .map_err(|error| format!("peer inbox tail contains an unreadable record; original retained: {error}"))?;
            if !offered.contains(&packet.id) && seen.insert(packet.id.clone()) {
                kept.extend(serde_json::to_vec(&packet).map_err(|error| error.to_string())?);
                kept.push(b'\n');
                count += 1;
            }
        }
        write_private_whole(&self.0.inbox_path, &kept)?;
        Ok(count)
    }
    /// Saves the outbox if acks changed it since the last save; keeps it dirty on failure so the next beat retries.
    fn flush_outbox(&self, node_id: &str) {
        let mut states = self.0.peers.lock().unwrap();
        if states.get_mut(node_id).is_some_and(|s| std::mem::take(&mut s.outbox_dirty)) {
            let result = self.persist_outbox(&states);
            if let Some(s) = states.get_mut(node_id) {
                match result {
                    Ok(()) => s.outbox_save_failing = false,
                    Err(e) => {
                        s.outbox_dirty = true;
                        if !std::mem::replace(&mut s.outbox_save_failing, true) {
                            eprintln!("link: could not save the outbox for {node_id}: {e}");
                        }
                    }
                }
            }
        }
    }

    fn persist_outbox(&self, states: &HashMap<String, PeerState>) -> Result<(), String> {
        // A save for any peer snapshots every queue, including searches still awaiting an ack.
        let q: HashMap<_, _> = states.iter().filter_map(|(id, state)| {
            let saved: Vec<_> = state.outbox.iter().filter(|packet| !crate::peer_library::is_exchange(packet)).collect();
            (!saved.is_empty()).then_some((id, saved))
        }).collect();
        write_private(&self.0.outbox_path, &serde_json::to_vec(&q).map_err(|e| e.to_string())?)
    }

    /// The sender keeps the packet and sends it again; the person is told what stopped it.
    fn not_filed(&self, what: &str, error: &str) {
        crate::saved::problem(&self.0.inbox_path, &format!("A message from a linked computer could not be {what} here: {error}. It will be sent again."));
    }

    fn append_inbox(&self, packet: &PeerPacket) -> Result<(), String> {
        // Keep the normal ordered dispatch, replay ledger and duplicate acknowledgements.
        if crate::peer_library::is_exchange(packet) { return Ok(()); }
        let _writing = self.0.inbox_write.lock().unwrap();
        let line = serde_json::to_vec(packet).map_err(|e| e.to_string())?;
        let mut options = std::fs::OpenOptions::new();
        // Read and write, as `append_line_to` needs.
        options.create(true).read(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut f = open_with_retry(&options, &self.0.inbox_path)?;
        crate::saved::append_line_to(&mut f, &line).map_err(|e| e.to_string())
    }

    // ---- internals ----------------------------------------------------------------------------

    fn save(&self, cfg: &LinkConfig) -> Result<(), String> {
        write_private(&self.0.cfg_path, &serde_json::to_vec_pretty(cfg).map_err(|e| e.to_string())?)
    }

    fn remember(&self, peer: Peer) -> Result<(), String> {
        let mut cfg = self.0.cfg.lock().unwrap();
        let replaced = cfg.peers.iter().any(|saved| saved.node_id == peer.node_id && saved.key != peer.key);
        let node = peer.node_id.clone();
        cfg.peers.retain(|p| p.node_id != peer.node_id);
        cfg.peers.push(peer);
        self.save(&cfg)?;
        if replaced {
            // The saved queue remains available for historical chat, but no old-key session
            // may publish or drain new controls after a pairing is repaired.
            if let Some(state) = self.0.peers.lock().unwrap().get_mut(&node) {
                if let Some(session) = state.session_cancel.take() { session.cancel(); }
                state.tx = None;
                state.generation = state.generation.wrapping_add(1);
                state.in_flight.clear();
                state.down_since_ms = now_ms();
                state.reset_signal_report();
                state.bluetooth_advertisement = None;
            }
            self.0.wake_dial.notify_waiters();
        }
        Ok(())
    }

    fn me(&self) -> (String, String) {
        let cfg = self.0.cfg.lock().unwrap();
        (cfg.node_id.clone(), cfg.name.clone())
    }

    fn peer(&self, node_id: &str) -> Option<Peer> {
        self.0.cfg.lock().unwrap().peers.iter().find(|p| p.node_id == node_id).cloned()
    }

    async fn listen(self, listener: TcpListener, token: CancellationToken) {
        loop {
            tokio::select! {
                _ = token.cancelled() => return,
                (stream, from) = crate::listening::next_connection(&listener) => {
                    let me = self.clone();
                    let t = token.clone();
                    tokio::spawn(async move {
                        let _ = me.accept(stream, from, t).await;
                    });
                }
            }
        }
    }

    async fn accept(self, stream: TcpStream, from: SocketAddr, token: CancellationToken) -> Result<(), String> {
        let mut connection = LinkConnection::tcp(stream)?;
        if let RouteEvidence::Tcp { remote_addr, .. } = &mut connection.evidence { *remote_addr = from; }
        self.accept_connection(connection, token).await
    }

    async fn accept_connection(self, connection: LinkConnection, token: CancellationToken) -> Result<(), String> {
        let LinkConnection { stream, evidence } = connection;
        let from = evidence.remote_addr();
        let route = evidence.remote_endpoint();
        let (r, mut w) = tokio::io::split(stream);
        let mut r = BufReader::new(r);
        let nonce = random_hex(16);
        write_wire(&mut w, &Wire::Challenge { nonce: nonce.clone() }).await?;
        let first = tokio::time::timeout(HANDSHAKE_TIMEOUT, read_wire(&mut r))
            .await
            .map_err(|_| "handshake timed out".to_string())??;
        match first {
            Wire::PairStart { node_id, name, port, spake } => {
                let from = from.ok_or("Pair this computer through its existing trusted IP connection before adding Bluetooth")?;
                self.pair_as_host(r, w, from, node_id, name, port, spake).await
            }
            Wire::Sealed { from: node, n, c } => {
                let peer = self.peer(&node).ok_or("unknown computer")?;
                let key = peer_key(&peer)?;
                let hello = open(&node, &key, &n, &c)?;
                hello.validate(&peer.node_id, &key, now_ms())?;
                if let Some(probe) = hello.payload.get("route_probe") {
                    if probe.get("challenge").and_then(Value::as_str) != Some(nonce.as_str()) {
                        return Err("stale route probe".into());
                    }
                    let probe_nonce = probe.get("nonce").and_then(Value::as_str)
                        .filter(|nonce| nonce.len() == 32 && nonce.bytes().all(|byte| byte.is_ascii_hexdigit()))
                        .ok_or("invalid route probe nonce")?;
                    let mut payload = json!({ "route_probe_ack": probe_nonce });
                    if probe.get("ai_status").and_then(Value::as_bool) == Some(true) {
                        payload["ai_status"] = json!(local_ai_report(&peer.node_id));
                    }
                    if let Some(chunk) = probe.get("transfer_chunk") {
                        let chunk = chunk.as_str().ok_or("invalid transfer chunk")?;
                        payload["transfer_receipt"] = json!(transfer_receipt(chunk, &evidence)?);
                    }
                    let reply = self.route_probe_frame(&key, payload)?;
                    tokio::time::timeout(HANDSHAKE_TIMEOUT, async {
                        w.write_all(reply.as_bytes()).await?;
                        w.flush().await
                    }).await
                        .map_err(|_| "route probe reply timed out".to_string())?
                        .map_err(|err| err.to_string())?;
                    return Ok(());
                }
                let h = hello.payload.get("hello").ok_or("expected hello")?;
                if h.get("challenge").and_then(Value::as_str) != Some(nonce.as_str()) {
                    return Err("stale hello".into());
                }
                let their_nonce = h.get("nonce").and_then(Value::as_str).unwrap_or_default().to_string();
                self.learn_addrs(&peer, h, from, false);
                let (me, _) = self.me();
                let mine = random_hex(16);
                let (answer, layer) = h.get("hybrid").filter(|_| self.hybrid_on()).and_then(|offer| hybrid::accept(Some(offer), &hybrid::Context {
                    pair: &key, dialler: &peer.node_id, acceptor: &me, nonces: [&nonce, &their_nonce],
                })).unzip();
                let reply = self.hello(&me, &key, &their_nonce, &mine, answer)?;
                let line = seal(&me, &key, &reply)?;
                w.write_all(format!("{line}\n").as_bytes()).await.map_err(|e| e.to_string())?;
                self.session(peer, (key, layer), r, w, route, evidence, None, token, None).await;
                Ok(())
            }
            _ => Err("unexpected first frame".into()),
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn pair_as_host(
        &self,
        mut r: BufReader<LinkReadHalf>,
        mut w: LinkWriteHalf,
        from: SocketAddr,
        their_id: String,
        their_name: String,
        their_port: u16,
        their_spake: String,
    ) -> Result<(), String> {
        validate_node_id(&their_id)?;
        let code = {
            let mut pending = self.0.pending.lock().unwrap();
            let p = pending.as_mut().ok_or("this computer isn't pairing right now")?;
            if p.expires_ms <= now_ms() {
                *pending = None;
                return Err("pairing code expired".into());
            }
            if p.busy {
                return Err("another pairing attempt is in progress".into());
            }
            p.busy = true;
            p.code.clone()
        };
        let handshake = async {
            let (my_id, my_name) = self.me();
            let (state, mine) = Spake2::<Ed25519Group>::start_symmetric(
                &Password::new(code.as_bytes()),
                &Identity::new(PAIR_ID),
            );
            let theirs = decode_hex(&their_spake).ok_or("bad pairing message")?;
            write_wire(
                &mut w,
                &Wire::PairStart { node_id: my_id.clone(), name: my_name, port: self.0.port, spake: hex(&mine) },
            )
            .await?;
            let shared = state.finish(&theirs).map_err(|_| "bad pairing message".to_string())?;
            let Wire::PairConfirm { mac } = read_wire(&mut r).await? else {
                return Err("expected confirmation".into());
            };
            let expected = confirm(&shared, &their_id, &my_id, &theirs, &mine);
            if !ct_eq(&decode_hex(&mac).unwrap_or_default(), &expected) {
                return Err("wrong pairing code".into());
            }
            write_wire(&mut w, &Wire::PairConfirm { mac: hex(&confirm(&shared, &my_id, &their_id, &mine, &theirs)) })
                .await?;
            let mut route = from;
            route.set_port(their_port);
            Ok(Peer {
                key: hex(&link_key(&shared, &my_id, &their_id)),
                node_id: their_id.clone(),
                name: clean_name(&their_name),
                addrs: vec![route.to_string()],
            })
        };
        // The whole exchange is bounded, so a connection that stalls halfway can't hold the code.
        let result = tokio::time::timeout(PAIR_TIMEOUT, handshake)
            .await
            .unwrap_or_else(|_| Err("pairing timed out".into()));
        let mut pending = self.0.pending.lock().unwrap();
        match result {
            Ok(peer) => {
                *pending = None;
                drop(pending);
                self.remember(peer)
            }
            Err(e) => {
                if let Some(p) = pending.as_mut() {
                    p.busy = false;
                    if e == "wrong pairing code" {
                        p.failures += 1;
                        if p.failures >= PAIR_ATTEMPTS {
                            *pending = None;
                        }
                    }
                }
                Err(e)
            }
        }
    }

    async fn pair_as_joiner(&self, stream: TcpStream, code: &str) -> Result<Peer, String> {
        let stream: LinkStream = Box::new(stream);
        let (r, mut w) = tokio::io::split(stream);
        let mut r = BufReader::new(r);
        let Wire::Challenge { .. } = read_wire(&mut r).await? else {
            return Err("that address isn't a Consilium link".into());
        };
        let (my_id, my_name) = self.me();
        let (state, mine) = Spake2::<Ed25519Group>::start_symmetric(
            &Password::new(code.as_bytes()),
            &Identity::new(PAIR_ID),
        );
        write_wire(
            &mut w,
            &Wire::PairStart { node_id: my_id.clone(), name: my_name, port: self.0.port, spake: hex(&mine) },
        )
        .await?;
        let Wire::PairStart { node_id: their_id, name, spake, .. } = read_wire(&mut r)
            .await
            .map_err(|_| "the other computer isn't pairing right now, or its code expired".to_string())?
        else {
            return Err("unexpected pairing reply".into());
        };
        validate_node_id(&their_id)?;
        let theirs = decode_hex(&spake).ok_or("bad pairing message")?;
        let shared = state.finish(&theirs).map_err(|_| "bad pairing message".to_string())?;
        write_wire(&mut w, &Wire::PairConfirm { mac: hex(&confirm(&shared, &my_id, &their_id, &mine, &theirs)) })
            .await?;
        let Ok(Wire::PairConfirm { mac }) = read_wire(&mut r).await else {
            return Err("wrong pairing code".into());
        };
        if !ct_eq(&decode_hex(&mac).unwrap_or_default(), &confirm(&shared, &their_id, &my_id, &theirs, &mine)) {
            return Err("wrong pairing code".into());
        }
        Ok(Peer { key: hex(&link_key(&shared, &my_id, &their_id)), node_id: their_id, name: clean_name(&name), addrs: vec![] })
    }

    fn hello(&self, me: &str, key: &[u8], challenge: &str, nonce: &str, hybrid: Option<Value>) -> Result<PeerPacket, String> {
        let (_, name) = self.me();
        let mut hello = json!({ "challenge": challenge, "nonce": nonce, "name": name, "addrs": self.local_addrs(true) });
        if let Some(hybrid) = hybrid { hello["hybrid"] = hybrid; }
        PeerPacket::signed(
            me,
            now_ms(),
            PacketKind::Heartbeat,
            self.0.seq.fetch_add(1, Ordering::SeqCst),
            json!({ "hello": hello }),
            key,
        )
    }

    fn learn_addrs(&self, peer: &Peer, hello: &Value, observed: Option<SocketAddr>, authenticated_dial: bool) {
        let node_id = &peer.node_id;
        // Only the link port and any port the user paired through, on private-LAN or Tailscale
        // addresses: a paired computer can't point this one at arbitrary hosts or services.
        let mut ports = vec![PORT, self.0.port];
        ports.extend(peer.addrs.iter().filter_map(|a| a.parse::<SocketAddr>().ok()).map(|a| a.port()));
        // Never learn this machine's own interface addresses as a route to the peer (#1666).
        let own: Vec<_> = if_addrs::get_if_addrs().unwrap_or_default().into_iter()
            .filter(|i| !i.is_loopback()).map(|i| i.ip()).collect();
        let ok = |a: &SocketAddr| ports.contains(&a.port()) && route_socket_allowed(*a) && !own.contains(&a.ip());
        let mut addrs: Vec<String> = hello
            .get("addrs")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).filter_map(|s| {
                bluetooth_address(s).map(|address| format!("rfcomm://{address}"))
                    .or_else(|| s.parse::<SocketAddr>().ok().filter(ok).map(|address| address.to_string()))
            }).take(8).collect())
            .unwrap_or_default();
        // Scope IDs belong to the announcing host. Use only the scope observed on
        // this end of an authenticated connection, or supplied by local discovery.
        let listen_port = addrs.iter().find_map(|a| a.parse::<SocketAddr>().ok().map(|a| a.port()));
        addrs.retain(|a| !matches!(a.parse::<SocketAddr>(), Ok(SocketAddr::V6(v6)) if ipv6_link_local(*v6.ip())));
        if let Some(obs) = observed {
            let candidate = if authenticated_dial && ok(&obs) {
                Some(obs)
            } else {
                listen_port.map(|port| {
                    let mut seen = obs;
                    seen.set_port(port);
                    seen
                })
            };
            if let Some(seen) = candidate.filter(|address| ok(address)) {
                if !addrs.contains(&seen.to_string()) {
                    addrs.insert(0, seen.to_string());
                }
            }
        }
        if addrs.is_empty() {
            return;
        }
        let mut cfg = self.0.cfg.lock().unwrap();
        if let Some(p) = cfg.peers.iter_mut().find(|p| &p.node_id == node_id && p.key == peer.key) {
            for old in p.addrs.clone() {
                if !addrs.contains(&old) && addrs.len() < 12 && !old.parse::<SocketAddr>().is_ok_and(|a| own.contains(&a.ip())) {
                    addrs.push(old);
                }
            }
            if p.addrs != addrs {
                p.addrs = addrs;
                let snapshot = cfg.clone();
                let _ = self.save(&snapshot);
            }
        }
    }

    async fn supervise(self, token: CancellationToken) {
        let mut backoff: HashMap<String, (Duration, u64)> = HashMap::new();
        let mut pending_dials: HashMap<String, oneshot::Receiver<()>> = HashMap::new();
        let mut next_radio_recovery = Instant::now();
        #[cfg(windows)]
        let mut next_wired_failback = Instant::now();
        let mut route_offsets = HashMap::new();
        let mut discovered = Vec::new();
        let mut discovery_generation = 0_u64;
        let mut pending_discovery: Option<(u64, oneshot::Receiver<Vec<String>>)> = None;
        let mut next_discovery = tokio::time::Instant::now();
        let mut next_interface_check = next_discovery;
        let mut previous_interfaces: Option<Vec<String>> = None;
        loop {
            tokio::select! {
                _ = token.cancelled() => return,
                _ = tokio::time::sleep(Duration::from_millis(500)) => {}
                _ = self.0.wake_dial.notified() => {}
            }
            let (me, peers) = {
                let cfg = self.0.cfg.lock().unwrap();
                (cfg.node_id.clone(), cfg.peers.clone())
            };
            let disconnected_saved_peer = {
                let states = self.0.peers.lock().unwrap();
                has_disconnected_saved_peer(&peers, &states)
            };
            if !cfg!(test) && disconnected_saved_peer && Instant::now() >= next_radio_recovery {
                next_radio_recovery = Instant::now() + RADIO_RECOVERY_COOLDOWN;
                let recovering = self.clone();
                let recovery_token = token.clone();
                tokio::spawn(async move { recovering.recover_radios(recovery_token).await });
            }
            #[cfg(windows)]
            if !cfg!(test) && !peers.is_empty() && Instant::now() >= next_wired_failback {
                next_wired_failback = Instant::now() + RADIO_RECOVERY_COOLDOWN;
                let link = self.clone();
                let running = token.clone();
                tokio::spawn(async move { link.try_wired_failback(running).await });
            }
            pending_dials.retain(|_, dial| {
                matches!(dial.try_recv(), Err(oneshot::error::TryRecvError::Empty))
            });
            let offline = disconnected_saved_peer;
            let now = tokio::time::Instant::now();

            let mut completed_discovery = None;
            if let Some((generation, scan)) = &mut pending_discovery {
                match scan.try_recv() {
                    Ok(hints) => {
                        completed_discovery = Some((*generation, hints));
                        pending_discovery = None;
                    }
                    Err(oneshot::error::TryRecvError::Closed) => {
                        pending_discovery = None;
                    }
                    Err(oneshot::error::TryRecvError::Empty) => {}
                }
            }

            if offline {
                // Recheck interfaces before consuming any completed scan.
                if now >= next_interface_check || completed_discovery.is_some() {
                    let mut interfaces = self.local_addrs(true);
                    interfaces.sort_unstable();
                    interfaces.dedup();
                    if previous_interfaces.as_ref().is_some_and(|old| old != &interfaces) {
                        discovery_generation = discovery_generation.wrapping_add(1);
                        discovered.clear();
                        backoff.clear();
                        route_offsets.clear();
                        next_discovery = now;
                    }
                    previous_interfaces = Some(interfaces);
                    next_interface_check = now + Duration::from_secs(2);
                }
            } else {
                if previous_interfaces.take().is_some() {
                    discovery_generation = discovery_generation.wrapping_add(1);
                }
                discovered.clear();
                next_discovery = now;
                next_interface_check = now;
            }

            if let Some((generation, mut hints)) = completed_discovery {
                hints.sort_unstable();
                hints.dedup();
                if offline && generation == discovery_generation && discovered != hints {
                    // Keep the next batch position: flapping hints must not pin retries
                    // to the first twelve saved routes.
                    discovered = hints;
                    backoff.clear();
                }
            }

            if offline && pending_discovery.is_none() && now >= next_discovery {
                next_discovery = now + Duration::from_secs(10);
                let (send, receive) = oneshot::channel();
                pending_discovery = Some((discovery_generation, receive));
                let link = self.clone();
                let cancel = token.clone();
                tokio::spawn(async move {
                    let hints = tokio::select! {
                        _ = cancel.cancelled() => return,
                        result = link.discover(false) => result.unwrap_or_default(),
                    };
                    let _ = send.send(hints);
                    link.0.wake_dial.notify_one();
                });
            }

            route_offsets.retain(|id, _| peers.iter().any(|peer| &peer.node_id == id));
            for peer in peers {
                let now = now_ms();
                let (connected, down_since, generation) = {
                    let mut states = self.0.peers.lock().unwrap();
                    let s = states.entry(peer.node_id.clone()).or_default();
                    if s.tx.is_none() && s.down_since_ms == 0 {
                        s.down_since_ms = now;
                    }
                    (s.tx.is_some(), s.down_since_ms, s.generation)
                };
                if connected {
                    route_offsets.remove(&peer.node_id);
                    continue;
                }
                if pending_dials.contains_key(&peer.node_id) {
                    continue;
                }
                // Freshly dropped links immediately clear accumulated backoff for instant failover.
                if now.saturating_sub(down_since) <= RETRY_MIN.as_millis() as u64 {
                    backoff.remove(&peer.node_id);
                }
                // The lower id dials; the higher one also dials once the link has been down a while,
                // in case only one direction gets through a firewall.
                if me > peer.node_id && now.saturating_sub(down_since) < BACKUP_DIAL_AFTER_MS {
                    continue;
                }
                let (delay, next_at) = backoff.get(&peer.node_id).copied().unwrap_or((RETRY_MIN, 0));
                if now < next_at {
                    continue;
                }
                let addrs = reconnect_routes(
                    &peer.addrs,
                    &discovered,
                    route_offsets.entry(peer.node_id.clone()).or_default(),
                );
                if addrs.is_empty() {
                    continue;
                }
                backoff.insert(peer.node_id.clone(), ((delay * 2).min(RETRY_MAX), now + delay.as_millis() as u64));
                let (pending, done) = oneshot::channel();
                pending_dials.insert(peer.node_id.clone(), done);
                let me2 = self.clone();
                let t = token.clone();
                tokio::spawn(async move {
                    let _ = me2.dial_on(peer, &addrs, None, t, Some((generation, pending))).await;
                });
            }
            // A working session resets that computer's back-off.
            let states = self.0.peers.lock().unwrap();
            backoff.retain(|id, _| !states.get(id).is_some_and(|s| s.tx.is_some()));
        }
    }

    #[cfg(windows)]
    async fn supervise_wifi_fallback(self, token: CancellationToken) {
        let mut profiles = self.0.backup_wifi.subscribe();
        let mut interval = tokio::time::interval(Duration::from_secs(2));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut wired = WiredLoss::default();
        let mut next_attempt = Instant::now();
        let mut worker = None::<(CancellationToken, tokio::task::JoinHandle<Result<bool, String>>)>;
        loop {
            let selected = profiles.borrow().clone();
            tokio::select! {
                biased;
                _ = token.cancelled() => return,
                changed = profiles.changed() => {
                    if changed.is_err() { return; }
                    if let Some((attempt, _)) = &worker { attempt.cancel(); }
                    wired = WiredLoss::default();
                    next_attempt = Instant::now();
                    continue;
                }
                _ = interval.tick(), if selected.is_some() => {}
            }
            let Some(profile) = selected else { continue; };
            let carrier = tokio::task::spawn_blocking(crate::wifi::wired_connected).await.ok().flatten();
            // Cancellation may have arrived during the native read.
            if token.is_cancelled() { return; }
            if profiles.has_changed().unwrap_or(true) { continue; }
            let now = Instant::now();
            let sustained = wired.observe(carrier, now);
            if carrier == Some(true) {
                next_attempt = now;
            }
            if let Some((attempt, handle)) = &worker {
                if !sustained { attempt.cancel(); }
                if !handle.is_finished() { continue; }
            }
            if let Some((attempt, handle)) = worker.take() {
                if !attempt.is_cancelled() {
                    match handle.await {
                        Ok(Ok(true)) => self.0.wake_dial.notify_one(),
                        Ok(Ok(false)) => {}
                        Ok(Err(error)) => eprintln!("peer link Wi-Fi fallback: {error}"),
                        Err(error) => eprintln!("peer link Wi-Fi fallback worker: {error}"),
                    }
                }
            }
            if !sustained || now < next_attempt { continue; }
            let Ok(guard) = Arc::clone(&self.0.wifi_fallback).try_lock_owned() else { continue; };
            next_attempt = now + RADIO_RECOVERY_COOLDOWN;
            let attempt = token.child_token();
            let cancel = attempt.clone();
            let handle = tokio::task::spawn_blocking(move || {
                let _guard = guard;
                if cancel.is_cancelled() || crate::wifi::wired_connected() != Some(false) {
                    return Ok(false);
                }
                crate::wifi::join_backup_wifi(&profile, &cancel)
            });
            worker = Some((attempt, handle));
        }
    }

    async fn recover_radios(&self, authorized: CancellationToken) {
        let Ok(mut last_attempt) = self.0.radio_recovery.try_lock() else { return; };
        if authorized.is_cancelled() || !self.enabled() || !self.has_peers() {
            return;
        }
        if last_attempt.is_some_and(|last| last.elapsed() < RADIO_RECOVERY_COOLDOWN) {
            return;
        }
        let peers = self.0.cfg.lock().unwrap().peers.clone();
        if !has_disconnected_saved_peer(&peers, &self.0.peers.lock().unwrap()) { return; }
        *last_attempt = Some(Instant::now());
        let attempt = authorized.child_token();
        let _cancel_on_exit = attempt.clone().drop_guard();
        let wifi_token = attempt.clone();
        let ethernet_token = attempt.clone();
        // A selected backup profile has its own wired-loss trigger and interface.
        let fallback_selected = cfg!(windows) && self.backup_wifi().is_some();
        let wifi = tokio::task::spawn_blocking(move || {
            if fallback_selected { Ok(false) } else { crate::wifi::recover_radio_power(wifi_token) }
        });
        let ethernet = tokio::task::spawn_blocking(move || {
            crate::wifi::recover_ethernet_power(ethernet_token)
        });
        let bluetooth = async {
            if crate::bluetooth::is_enabled() {
                crate::bluetooth::recover_radio_power(attempt.clone()).await
            } else {
                Ok(false)
            }
        };
        let (wifi, ethernet, bluetooth) = tokio::join!(wifi, ethernet, bluetooth);
        *last_attempt = Some(Instant::now());
        if authorized.is_cancelled() {
            return;
        }
        let wifi = wifi.unwrap_or_else(|error| Err(format!("Automatic Wi-Fi recovery worker failed: {error}")));
        let ethernet = ethernet.unwrap_or_else(|error| {
            Err(format!("Automatic Ethernet recovery worker failed: {error}"))
        });
        for error in [wifi.as_ref().err(), ethernet.as_ref().err(), bluetooth.as_ref().err()]
            .into_iter()
            .flatten()
        {
            eprintln!("peer link interface recovery: {error}");
        }
        if wifi.unwrap_or(false) || ethernet.unwrap_or(false) || bluetooth.unwrap_or(false) {
            // Radio state alone is not success. Wake the ordinary route dialler;
            // only its authenticated handshake is allowed to publish connected.
            self.0.wake_dial.notify_waiters();
        }
    }

    /// Connects to the peer and holds the automatic dial slot through authentication.
    async fn dial_on(
        self,
        peer: Peer,
        addrs: &[String],
        source: Option<IpAddr>,
        token: CancellationToken,
        pending: Option<(u64, oneshot::Sender<()>)>,
    ) -> Result<(), String> {
        let key = peer_key(&peer)?;
        let mut remaining: Vec<_> = addrs.iter().take(12).cloned().collect();
        let mut failure = "no route answered".to_string();
        loop {
            let result = tokio::select! {
                _ = token.cancelled() => return Ok(()),
                result = fastest_route(&remaining, source) => result,
            };
            let Some((connection, route, rtt)) = result else { return Err(failure) };
            let LinkConnection { stream, evidence } = connection;
            let (r, mut w) = tokio::io::split(stream);
            let mut r = BufReader::new(r);
            let reply = tokio::select! {
                _ = token.cancelled() => return Ok(()),
                reply = self.authenticate_route(&peer, &key, &mut r, &mut w) => reply,
            };
            match reply {
                Ok((reply, layer)) => {
                    self.learn_addrs(&peer, &reply, route.parse().ok(), true);
                    let admission = pending.map(|(generation, _pending)| SessionAdmission::Reconnect { generation, _pending });
                    self.session(peer, (key, layer), r, w, route, evidence, Some(rtt), token, admission).await;
                    return Ok(());
                }
                Err(error) => {
                    failure = error;
                    remaining.retain(|addr| addr != &route);
                }
            }
        }
    }

    /// A diagnostic handshake does not replace a live session. Older peers close the probe
    /// before registering it because this first authenticated frame has no session hello.
    async fn probe_route(&self, peer: &Peer, key: &[u8], connection: LinkConnection) -> Result<(), String> {
        self.exchange_probe(peer, key, connection, ProbeRequest::Route).await.map(|_| ())
    }

    async fn exchange_probe(&self, peer: &Peer, key: &[u8], connection: LinkConnection, request: ProbeRequest<'_>) -> Result<Value, String> {
        let (r, mut w) = tokio::io::split(connection.stream);
        let mut r = BufReader::new(r);
        let small = matches!(request, ProbeRequest::AiStatus);
        let Wire::Challenge { nonce } = read_probe_wire(&mut r, small).await
            .map_err(|error| format!("Could not read the peer challenge: {error}"))? else {
            return Err("expected challenge".into());
        };
        let mine = random_hex(16);
        let mut payload = json!({ "route_probe": { "challenge": nonce, "nonce": mine } });
        match request {
            ProbeRequest::Route => {}
            ProbeRequest::Transfer(chunk) => payload["route_probe"]["transfer_chunk"] = json!(chunk),
            ProbeRequest::AiStatus => payload["route_probe"]["ai_status"] = json!(true),
        }
        let request = self.route_probe_frame(key, payload)?;
        w.write_all(request.as_bytes()).await.map_err(|error| format!("Could not send the probe: {error}"))?;
        let Wire::Sealed { from, n, c } = read_probe_wire(&mut r, small).await
            .map_err(|error| format!("Could not read the authenticated probe reply: {error}"))? else {
            return Err("expected route probe reply".into());
        };
        if from != peer.node_id {
            return Err("a different computer answered".into());
        }
        let reply = open(&from, key, &n, &c)?;
        reply.validate(&peer.node_id, key, now_ms())?;
        if reply.payload.get("route_probe_ack").and_then(Value::as_str) != Some(mine.as_str()) {
            return Err("stale route probe reply".into());
        }
        Ok(reply.payload)
    }

    fn route_probe_frame(&self, key: &[u8], payload: Value) -> Result<String, String> {
        let (me, _) = self.me();
        let packet = PeerPacket::signed(
            &me, now_ms(), PacketKind::Heartbeat, self.0.seq.fetch_add(1, Ordering::SeqCst), payload, key,
        )?;
        let mut line = seal(&me, key, &packet)?;
        line.push('\n');
        Ok(line)
    }

    async fn authenticate_route(
        &self,
        peer: &Peer,
        key: &[u8],
        r: &mut BufReader<LinkReadHalf>,
        w: &mut LinkWriteHalf,
    ) -> Result<(Value, Option<hybrid::Layer>), String> {
        let (me, _) = self.me();
        tokio::time::timeout(HANDSHAKE_TIMEOUT, async {
            let Wire::Challenge { nonce } = read_wire(r).await? else {
                return Err("expected challenge".to_string());
            };
            let mine = random_hex(16);
            let offer = self.hybrid_on().then(hybrid::Offer::new).transpose()?;
            let hello = self.hello(&me, key, &nonce, &mine, offer.as_ref().map(hybrid::Offer::field))?;
            w.write_all(format!("{}\n", seal(&me, key, &hello)?).as_bytes()).await.map_err(|e| e.to_string())?;
            let Wire::Sealed { from, n, c } = read_wire(r).await? else {
                return Err("expected hello".to_string());
            };
            if from != peer.node_id {
                return Err("a different computer answered".to_string());
            }
            let reply = open(&from, key, &n, &c)?;
            reply.validate(&peer.node_id, key, now_ms())?;
            let h = reply.payload.get("hello").cloned().ok_or("expected hello")?;
            if h.get("challenge").and_then(Value::as_str) != Some(mine.as_str()) {
                return Err("stale hello".to_string());
            }
            // An older version, or one where it is switched off, answers without the field.
            let layer = match (offer, h.get("hybrid")) {
                (Some(offer), Some(answer)) => Some(offer.finish(answer, &hybrid::Context {
                    pair: key, dialler: &me, acceptor: &peer.node_id, nonces: [&nonce, &mine],
                })?),
                _ => None,
            };
            Ok((h, layer))
        })
        .await
        .map_err(|_| "handshake timed out".to_string())?
    }

    #[allow(clippy::too_many_arguments)]
    async fn session(
        &self,
        peer: Peer,
        keys: impl Into<hybrid::SessionKeys>,
        mut r: BufReader<LinkReadHalf>,
        mut w: LinkWriteHalf,
        route: String,
        evidence: RouteEvidence,
        rtt_ms: Option<u64>,
        token: CancellationToken,
        admission: Option<SessionAdmission>,
    ) {
        let hybrid::SessionKeys { pair: key, layer } = keys.into();
        let (mut wrap, mut unwrap) = layer.map(|layer| (layer.send, layer.receive)).unzip();
        let (me, _) = self.me();
        let local_addr = evidence.local_addr();
        let local_interface = evidence.local_interface();
        // Byte activity only keeps a native frame's idle watchdog alive. It
        // never updates authenticated packet timestamps or diagnostic counters.
        let read_progress = matches!(&evidence, RouteEvidence::BluetoothRfcomm { .. })
            .then(|| Arc::new(NativeReadProgress::new(Instant::now())));
        let (tx, mut rx) = mpsc::unbounded_channel::<String>();
        let token = token.child_token();
        let generation = {
            // Unpair and publication take these locks in the same order. A slow automatic
            // dial must never replace an established session or resurrect a removed peer.
            let cfg = self.0.cfg.lock().unwrap();
            let mut states = self.0.peers.lock().unwrap();
            if token.is_cancelled() || !cfg.peers.iter().any(|p| p.node_id == peer.node_id && p.key == peer.key) {
                return;
            }
            if admission.as_ref().is_some_and(|admission| !admission.allows(states.get(&peer.node_id))) {
                return;
            }
            let s = states.entry(peer.node_id.clone()).or_default();
            if matches!(&evidence, RouteEvidence::BluetoothRfcomm { .. }) {
                // Under the publication lock: a late startup TCP session must
                // observe cancellation before it can replace this native one.
                if let Some(startup) = s.startup_stress.take() { startup.cancel(); }
            }
            if let Some(previous) = s.session_cancel.replace(token.clone()) {
                previous.cancel();
            }
            s.generation += 1;
            s.tx = Some(tx.clone());
            s.route = Some(route);
            s.local_interface = local_interface;
            s.local_addr = local_addr;
            s.route_evidence = Some(evidence);
            s.rtt_ms = rtt_ms;
            s.last_seen_ms = now_ms();
            s.down_since_ms = 0;
            s.packets_in = 0;
            s.supports_lan_notes = false;
            s.supports_voice_frames = false;
            s.hybrid = wrap.is_some();
            s.cleanup_clock = None;
            s.work_activities.clear();
            s.work_reported = None; s.busy_report = None;
            s.reset_signal_report();
            s.bluetooth_advertisement = None;
            let stale = s.drop_stale_reconcile_frames();
            if stale > 0 {
                eprintln!("link: dropped {stale} chat sync frames for {} from an earlier session", peer.node_id);
            }
            // Re-send the oldest unacknowledged packets; each ack releases the next (#1666).
            s.in_flight.clear();
            s.window_moved_ms = now_ms();
            s.fill_window(&me, &key, &tx);
            drop(admission);
            s.generation
        };
        let current = |link: &Link| {
            link.0.peers.lock().unwrap().get(&peer.node_id).is_some_and(|s| s.generation == generation && s.tx.is_some())
        };
        let (in_tx, mut in_rx) = mpsc::channel::<Result<Wire, String>>(64);
        let reader_progress = read_progress.clone();
        let reader = tokio::spawn(async move {
            loop {
                let frame = if let Some(progress) = &reader_progress {
                    read_native_wire(&mut r, progress).await
                } else { read_wire(&mut r).await };
                let frame = match &mut unwrap { Some(half) => frame.and_then(|frame| half.unwrap(frame)), None => frame };
                let stop = frame.is_err();
                if in_tx.send(frame).await.is_err() || stop {
                    return;
                }
            }
        });
        let (heartbeat_tx, mut heartbeat_rx) = mpsc::channel(1); let (ack_tx, mut ack_rx) = mpsc::unbounded_channel::<String>();
        // Keep polling incoming frames while a partial write waits for the peer to read.
        // The writer must retain its position across those reads.
        let writer = async {
            loop {
                let line = tokio::select! {
                    biased;
                    line = heartbeat_rx.recv() => line, line = ack_rx.recv() => line,
                    line = rx.recv() => line,
                };
                let Some(line) = line else { break };
                // Wrapped as it is written, because the frames of the layer are numbered.
                let Ok(line) = (match &mut wrap { Some(half) => half.wrap(&line), None => Ok(line) }) else { break };
                if !write_session_frame(&mut w, line, &token, SESSION_WRITE_IDLE).await {
                    break;
                }
            }
        };
        tokio::pin!(writer);
        let mut beat = tokio::time::interval(HEARTBEAT);
        beat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = token.cancelled() => break,
                _ = &mut writer => break,
                frame = in_rx.recv() => {
                    let Some(Ok(Wire::Sealed { from, n, c })) = frame else { break };
                    if from != peer.node_id { break; }
                    let Ok(packet) = open(&from, &key, &n, &c) else { break };
                    if let Err(reason) = packet.validate(&peer.node_id, &key, now_ms()) { let gap = packet.timestamp_ms as i64 - now_ms() as i64; let first = self.0.peers.lock().unwrap().get_mut(&peer.node_id).is_some_and(|s| s.record_rejection(generation, &reason, gap)); if first { eprintln!("link: rejected a packet from {}: {reason} (peer clock {gap:+} ms vs ours)", peer.node_id); } continue; }
                    let active = self.0.peers.lock().unwrap().get_mut(&peer.node_id)
                        .is_some_and(|state| state.record_packet(generation, now_ms()));
                    if !active { break; }
                    self.receive(&me, &key, &peer.node_id, generation, packet, &ack_tx);
                }
                _ = beat.tick() => {
                    if !current(self) { break; }
                    let silent = self.0.peers.lock().unwrap().get(&peer.node_id).map_or(0, |s| now_ms().saturating_sub(s.last_seen_ms));
                    // A bounded queue may already hold frames received while
                    // a large outgoing write was in progress. Validate them
                    // before declaring the native reader silent.
                    let native_active = read_progress.as_ref().is_some_and(|progress|
                        progress.recent(Instant::now()) || !in_rx.is_empty());
                    if silent > DEAD_AFTER_MS && !native_active { break; }
                    self.flush_outbox(&peer.node_id);
                    if let Some(s) = self.0.peers.lock().unwrap().get_mut(&peer.node_id).filter(|s| s.generation == generation) {
                        if !s.in_flight.is_empty() && now_ms().saturating_sub(s.window_moved_ms) > WINDOW_STALL_MS {
                            eprintln!("link: no ack from {} for {} s; resending the oldest packets", peer.node_id, WINDOW_STALL_MS / 1000);
                            s.in_flight.clear();
                            s.window_moved_ms = now_ms();
                            if let Some(tx) = s.tx.clone() { s.fill_window(&me, &key, &tx); }
                        }
                    }
                    let ai = local_ai_report(&peer.node_id);
                    let sent_ms = now_ms();
                    let (busy, busy_age_ms) = crate::hivemind_status::local_wire();
                    let ping = PeerPacket::signed(
                        &me,
                        sent_ms,
                        PacketKind::Heartbeat,
                        self.0.seq.fetch_add(1, Ordering::SeqCst),
                        json!({
                            "ping": now_ms(),
                            "signal": SIGNAL_ON.load(Ordering::SeqCst),
                            "active": LOCAL_ACTIVE_MS.load(Ordering::SeqCst),
                            "working": local_activity(), "busy": busy, "busy_age_ms": busy_age_ms,
                            "work_activities": local_work_activities(),
                            "git": GIT_SUMMARY.lock().unwrap().clone(),
                            "build": crate::build_id::Build::this(),
                            "lan_notes": true,
                            "voice_frames": true,
                            "conversation_cleanup_v1": true,
                            "mesh": crate::mesh::heartbeat(),
                            "council": ai.council,
                            "read": ai.read,
                            "addrs": self.local_addrs(false),
                        }),
                        &key,
                    );
                    if let Ok(line) = ping.and_then(|p| seal(&me, &key, &p)) {
                        let _ = heartbeat_tx.try_send(line);
                    }
                }
            }
        }
        token.cancel();
        reader.abort();
        let _ = reader.await;
        let mut states = self.0.peers.lock().unwrap();
        if let Some(s) = states.get_mut(&peer.node_id) {
            if s.generation == generation {
                s.tx = None;
                s.session_cancel = None;
                s.down_since_ms = now_ms();
            }
        }
        drop(states);
        self.0.wake_dial.notify_waiters();
    }

    fn receive(&self, me: &str, key: &[u8], from: &str, generation: u64, packet: PeerPacket, tx: &mpsc::UnboundedSender<String>) {
        match packet.kind {
            PacketKind::Heartbeat => {
                let observed_ms = now_ms();
                let work_activities = mapped_work_activities(packet.payload.get("work_activities"), |owner, conversation| {
                    crate::peer_sync::progress_conversation(from, owner, conversation)
                });
                if let Some(state) = self.0.peers.lock().unwrap().get_mut(from) {
                    state.record_signal_report(generation, &packet.payload, Instant::now());
                    state.record_bluetooth_advertisement(generation, &packet.payload, Instant::now());
                    let received = Instant::now();
                    state.record_work_activities(generation, work_activities, received);
                    state.record_busy_report(
                        generation, packet.seq, packet.timestamp_ms,
                        &packet.payload, received, now_ms(),
                    );
                }
                if packet.payload.get("ping").is_some() {
                    if let Some(s) = self.0.peers.lock().unwrap().get_mut(from).filter(|state| state.generation == generation) {
                        s.signal_on = packet.payload.get("signal").and_then(Value::as_bool).unwrap_or(false);
                        s.active_ms = packet.payload.get("active").and_then(Value::as_u64).unwrap_or(0);
                        s.activity = read_activity(packet.payload.get("working"));
                        s.git = packet.payload.get("git").and_then(Value::as_str).map(clean_status).filter(|g| !g.is_empty());
                        s.build = packet.payload.get("build").and_then(crate::build_id::Build::from_peer);
                        s.supports_lan_notes = packet.payload.get("lan_notes").and_then(Value::as_bool) == Some(true);
                        s.supports_voice_frames = packet.payload.get("voice_frames").and_then(Value::as_bool) == Some(true);
                        s.cleanup_clock = (packet.payload.get("conversation_cleanup_v1").and_then(Value::as_bool) == Some(true))
                            .then_some(CleanupClock { peer_sent: packet.timestamp_ms, here_received: observed_ms });
                        s.record_ai_report(&packet.payload);
                        crate::mesh::heard(from, packet.payload.get("mesh"));
                    }
                    if packet.payload.get("addrs").is_some() {
                        if let Some(peer) = self.peer(from).filter(|p| peer_key(p).is_ok_and(|k| k == key)) {
                            self.learn_addrs(&peer, &packet.payload, None, false);
                        }
                        if let Some(state) = self.0.peers.lock().unwrap().get_mut(from) {
                            state.route_updates = state.route_updates.wrapping_add(1);
                        }
                    }
                }
            }
            PacketKind::Voice => {
                if self.voice_session(from) != Some(generation) { return; }
                // A request has side effects, so retain only its exact replay identity. Audio and
                // text themselves never reach either durable payload queue. Replies and acks are
                // admitted by the voice request's peer, session, id and chunk index.
                if packet.payload.get("type").and_then(Value::as_str) == Some("request")
                    && (!matches!(self.0.ledger.begin(&packet), Ok(ReplayDisposition::New | ReplayDisposition::Resume))
                        || !matches!(self.0.ledger.commit(&packet), Ok(true)))
                {
                    return;
                }
                crate::peer_voice::take_packet(&packet, generation);
            }
            PacketKind::Acknowledgement => {
                if let Some(id) = packet.payload.get("ack").and_then(Value::as_str) {
                    // A late old-key acknowledgement must not drain the replacement pairing's
                    // outbox with the previous session key, even if a generation was reused.
                    let cfg = self.0.cfg.lock().unwrap();
                    if !cfg.peers.iter().any(|peer| peer.node_id == from && peer_key(peer).is_ok_and(|saved| ct_eq(&saved, key))) {
                        return;
                    }
                    let mut states = self.0.peers.lock().unwrap();
                    if let Some(s) = states.get_mut(from) {
                        let before = s.outbox.len();
                        s.outbox.retain(|p| p.id != id);
                        if s.outbox.len() != before { s.outbox_dirty = true; }
                        if s.in_flight.remove(id) { s.window_moved_ms = now_ms(); }
                        if s.generation == generation {
                            if let Some(tx) = s.tx.clone() { s.fill_window(me, key, &tx); }
                        }
                    }
                }
            }
            _ => {
                // Released only after dispatch, so the commit winner hands P1 to the delivery worker
                // before an overlapping route can commit and dispatch the next packet.
                let ordered = self.0.receive_order.lock().unwrap_or_else(|p| p.into_inner());
                let deliver = match self.0.ledger.begin(&packet) {
                    Ok(ReplayDisposition::Duplicate) => false,
                    Ok(_) => true,
                    Err(error) => return self.not_filed("noted", &error),
                };
                // Durable packets are stored before the ack. Search controls need only the ID.
                // A crash between storing and committing stores it again, which `inbox` dedupes.
                if deliver {
                    if let Err(error) = self.append_inbox(&packet) {
                        return self.not_filed("stored", &error);
                    }
                    match self.0.ledger.commit(&packet) {
                        // Two active routes can both reserve the same packet before either commits.
                        // The first successful commit owns the notification.
                        Ok(true) => { receive_pause(&*self.0 as *const _ as usize, &packet); self.dispatch(packet.clone()) }
                        Ok(false) => {}
                        Err(error) => return self.not_filed("noted", &error),
                    }
                }
                drop(ordered);
                crate::saved::settled(&self.0.inbox_path);
                let ack = PeerPacket::signed(me, now_ms(), PacketKind::Acknowledgement, self.0.seq.fetch_add(1, Ordering::SeqCst), json!({ "ack": packet.id }), key);
                if let Ok(line) = ack.and_then(|p| seal(me, key, &p)) {
                    let _ = tx.send(line);
                }
            }
        }
    }
}

/// Test-only pause between `ledger.commit` and dispatch, so a test can hold the commit winner there.
#[cfg(test)]
type ReceivePause = (usize, std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>);
#[cfg(test)]
static RECEIVE_PAUSE: std::sync::Mutex<Option<ReceivePause>> = std::sync::Mutex::new(None);

#[cfg(test)]
fn receive_pause(owner: usize, packet: &PeerPacket) {
    let hook = {
        let mut slot = RECEIVE_PAUSE.lock().unwrap_or_else(|p| p.into_inner());
        if packet.seq == 1 && slot.as_ref().is_some_and(|(id, ..)| *id == owner) { slot.take() } else { None }
    };
    if let Some((_, reached, release)) = hook {
        let _ = reached.send(());
        let _ = release.recv_timeout(std::time::Duration::from_secs(10));
    }
}

#[cfg(not(test))]
#[inline(always)]
fn receive_pause(_: usize, _: &PeerPacket) {}
async fn connect_with_source(endpoint: &str, source: Option<IpAddr>) -> std::io::Result<TcpStream> {
    let Some(source) = source else { return TcpStream::connect(endpoint).await };
    let target = tokio::net::lookup_host(endpoint).await?
        .find(|target| target.is_ipv4() == source.is_ipv4())
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::AddrNotAvailable, "no endpoint in the selected address family"))?;
    let socket = if source.is_ipv4() { TcpSocket::new_v4()? } else { TcpSocket::new_v6()? };
    let bind = match (source, target) {
        (IpAddr::V6(source), SocketAddr::V6(target)) if ipv6_link_local(source) => {
            SocketAddrV6::new(source, 0, 0, target.scope_id()).into()
        }
        _ => SocketAddr::new(source, 0),
    };
    socket.bind(bind)?;
    socket.connect(target).await
}

fn connect_timeout(endpoint: &str) -> Duration {
    if bluetooth_address(endpoint).is_some() { BLUETOOTH_CONNECT_TIMEOUT } else { CONNECT_TIMEOUT }
}

async fn connect_endpoint(endpoint: &str, source: Option<IpAddr>) -> Result<LinkConnection, String> {
    if let Some(address) = bluetooth_address(endpoint) {
        if source.is_some() { return Err("Native Bluetooth has no IP source address".into()); }
        let token = CancellationToken::new();
        // Aborting a losing route race must cancel native connection attempts too.
        let guard = token.clone().drop_guard();
        let result = crate::bluetooth::connect(&address, token).await;
        if result.is_ok() { let _ = guard.disarm(); }
        result
    } else {
        let stream = connect_with_source(endpoint, source).await.map_err(|error| error.to_string())?;
        LinkConnection::tcp(stream)
    }
}

fn validate_probe_source(interfaces: &[if_addrs::Interface], address: IpAddr) -> Result<ProbeSource, &'static str> {
    interface_name(interfaces, address)
        .filter(|_| route_ip_allowed(address))
        .map(|interface| ProbeSource { address, interface })
        .ok_or("The selected source address is not available on a unique local interface")
}

/// Usable source addresses with an unambiguous local interface, for the connection diagnostic.
pub fn probe_sources() -> Result<Vec<ProbeSource>, String> {
    let interfaces = if_addrs::get_if_addrs().map_err(|error| error.to_string())?;
    let mut sources: Vec<_> = interfaces.iter().map(|interface| interface.ip().to_canonical())
        .filter(|address| !address.is_loopback() && route_ip_allowed(*address))
        .filter_map(|address| interface_name(&interfaces, address).map(|interface| ProbeSource { address, interface }))
        .collect();
    sources.sort_by(|a, b| (&a.interface, a.address).cmp(&(&b.interface, b.address)));
    sources.dedup_by(|a, b| a.address == b.address);
    Ok(sources)
}

fn interface_name(interfaces: &[if_addrs::Interface], ip: std::net::IpAddr) -> Option<String> {
    let mut names = interfaces.iter()
        .filter(|interface| interface.ip().to_canonical() == ip.to_canonical())
        .map(|interface| &interface.name);
    let first = names.next()?;
    names.all(|name| name == first).then(|| first.clone())
}

fn route_kind(addr: &str) -> &'static str {
    if bluetooth_address(addr).is_some() { return "Bluetooth RFCOMM"; }
    match addr.parse::<SocketAddr>().map(|socket| socket.ip().to_canonical()) {
        Ok(ip) if ip.is_loopback() => "Loopback",
        Ok(std::net::IpAddr::V4(ip)) if ip.is_link_local() => "Link-local",
        Ok(std::net::IpAddr::V6(ip)) if ipv6_link_local(ip) => "Link-local",
        Ok(std::net::IpAddr::V4(ip)) if ip.octets()[0] == 100 && ip.octets()[1] & 0xc0 == 64 => "Shared address space",
        Ok(_) => "IP route",
        Err(_) => "Unclassified endpoint",
    }
}

/// How long the stress test waits for the link to move onto a route and carry a packet.
const STRESS_SWITCH_TIMEOUT: Duration = Duration::from_secs(12);

/// One route in the communication stress test.
#[derive(Debug, Clone, Serialize)]
pub struct RouteSwitch {
    pub addr: String,
    pub kind: String,
    pub ok: bool,
    /// How long the switch took.
    pub ms: Option<u64>,
    pub requested_source: Option<IpAddr>,
    pub local_interface: Option<String>,
    pub local_addr: Option<SocketAddr>,
    pub route_evidence: Option<RouteEvidence>,
    pub detail: String,
}

/// The stress test with one linked computer: each route, and where the link ended up.
#[derive(Debug, Clone, Serialize)]
pub struct StressReport {
    pub node_id: String,
    pub computer: String,
    pub routes: Vec<RouteSwitch>,
    /// The final reconnect attempt, absent when no routes were tested.
    pub restored: Option<RouteSwitch>,
}

impl StressReport {
    /// The result as a status note for the conversation.
    pub fn summary(&self, when: &str) -> String {
        if self.routes.is_empty() {
            return format!("Communication stress test ({when}) with {}: not connected right now, so nothing was tested.", self.computer);
        }
        let ok = self.routes.iter().filter(|r| r.ok).count();
        let subject = if self.routes.iter().any(|r| r.requested_source.is_some()) { "local sources" } else { "configured endpoints" };
        let mut s = format!(
            "Communication stress test ({when}) with {}: {ok} of {} {subject} carried authenticated traffic during individual connection attempts.",
            self.computer,
            self.routes.len()
        );
        for r in &self.routes {
            s.push_str(&format!("\n{} {} {}: {}", if r.ok { "✓" } else { "✗" }, r.kind, r.addr, r.detail));
            if let Some(address) = r.requested_source {
                s.push_str(&format!(", requested source {address}"));
            }
            if let Some(interface) = &r.local_interface {
                s.push_str(&format!(", local interface {interface}"));
            }
        }
        match &self.restored {
            Some(r) if r.ok => {
                s.push_str(&format!("\nReconnected through {}: {}", r.addr, r.detail));
                if let Some(interface) = &r.local_interface {
                    s.push_str(&format!(", local interface {interface}"));
                }
            }
            Some(r) => s.push_str(&format!("\nReconnection unconfirmed: {}", r.detail)),
            None => s.push_str("\nThe test did not confirm traffic after attempting to reconnect."),
        }
        s
    }
}

async fn fastest_route(addrs: &[String], source: Option<IpAddr>) -> Option<(LinkConnection, String, u64)> {
    let mut probes = tokio::task::JoinSet::new();
    for addr in addrs.iter().take(12).cloned() {
        probes.spawn(async move {
            let started = std::time::Instant::now();
            let connection = tokio::time::timeout(connect_timeout(&addr), connect_endpoint(&addr, source)).await.ok()?.ok()?;
            Some((connection, addr, started.elapsed().as_millis() as u64))
        });
    }
    while let Some(result) = probes.join_next().await {
        if let Ok(Some(connected)) = result {
            // Dropping the set cancels the remaining probes before route authentication.
            return Some(connected);
        }
    }
    None
}

// ---- framing, crypto and helpers --------------------------------------------------------------

/// A stalled write must leave the session so pending messages can be resent after reconnect.
async fn write_session_frame<W: AsyncWriteExt + Unpin>(
    writer: &mut W,
    mut line: String,
    token: &CancellationToken,
    idle: Duration,
) -> bool {
    line.push('\n');
    let mut remaining = line.as_bytes();
    while !remaining.is_empty() {
        let written = tokio::select! {
            biased;
            _ = token.cancelled() => return false,
            result = tokio::time::timeout(idle, writer.write(remaining)) => result,
        };
        match written {
            Ok(Ok(count)) if count > 0 => remaining = &remaining[count..],
            _ => return false,
        }
    }
    true
}


#[derive(Clone, Copy)]
struct NativeFrameBudget { idle: Duration, absolute: Duration }
const NATIVE_FRAME_BUDGET: NativeFrameBudget = NativeFrameBudget {
    idle: Duration::from_millis(DEAD_AFTER_MS), absolute: Duration::from_secs(180),
};

struct NativeReadProgress { last_byte: Mutex<Instant> }
impl NativeReadProgress {
    fn new(now: Instant) -> Self { Self { last_byte: Mutex::new(now) } }
    fn record(&self, now: Instant) { *self.last_byte.lock().unwrap_or_else(|e| e.into_inner()) = now; }
    fn recent(&self, now: Instant) -> bool {
        now.saturating_duration_since(*self.last_byte.lock().unwrap_or_else(|e| e.into_inner())) < NATIVE_FRAME_BUDGET.idle
    }
}

struct NativeFrameDeadline { started: Instant, last_byte: Instant, budget: NativeFrameBudget }
impl NativeFrameDeadline {
    fn new(now: Instant, budget: NativeFrameBudget) -> Self { Self { started: now, last_byte: now, budget } }
    fn remaining(&self, now: Instant) -> Result<Duration, String> {
        let elapsed = now.saturating_duration_since(self.started);
        let idle = now.saturating_duration_since(self.last_byte);
        if elapsed >= self.budget.absolute { return Err("Bluetooth frame exceeded its absolute deadline".into()); }
        if idle >= self.budget.idle { return Err("Bluetooth frame stopped receiving data".into()); }
        Ok((self.budget.absolute - elapsed).min(self.budget.idle - idle))
    }
    fn record(&mut self, now: Instant) -> Result<(), String> {
        self.remaining(now)?;
        self.last_byte = now;
        Ok(())
    }
}

async fn read_line<R: AsyncBufRead + Unpin>(r: &mut R) -> Result<String, String> {
    read_line_clocked(r, None, Instant::now).await
}

async fn read_line_clocked<R: AsyncBufRead + Unpin>(
    r: &mut R, native: Option<(&NativeReadProgress, NativeFrameBudget)>, now: impl Fn() -> Instant,
) -> Result<String, String> {
    let mut watchdog = native.map(|(_, budget)| NativeFrameDeadline::new(now(), budget));
    let mut buf = Vec::new();
    loop {
        let avail = if let Some(watchdog) = &watchdog {
            let wait = watchdog.remaining(now())?;
            tokio::time::timeout(wait, r.fill_buf()).await
                .map_err(|_| watchdog.remaining(now()).err().unwrap_or_else(|| "Bluetooth frame read timed out".into()))?
                .map_err(|error| error.to_string())?
        } else { r.fill_buf().await.map_err(|error| error.to_string())? };
        if avail.is_empty() {
            return Err("connection closed".into());
        }
        if let Some(watchdog) = &mut watchdog {
            let now = now();
            watchdog.record(now)?;
            if let Some((progress, _)) = native { progress.record(now); }
        }
        if let Some(i) = avail.iter().position(|&b| b == b'\n') {
            buf.extend_from_slice(&avail[..i]);
            r.consume(i + 1);
            break;
        }
        let n = avail.len();
        buf.extend_from_slice(avail);
        r.consume(n);
        if buf.len() > LINE_LIMIT {
            return Err("frame too large".into());
        }
    }
    if buf.len() > LINE_LIMIT {
        return Err("frame too large".into());
    }
    String::from_utf8(buf).map_err(|_| "frame isn't text".into())
}

async fn read_wire<R: AsyncBufRead + Unpin>(r: &mut R) -> Result<Wire, String> {
    serde_json::from_str(&read_line(r).await?).map_err(|_| "malformed frame".into())
}

async fn read_probe_wire<R: AsyncBufRead + Unpin>(r: &mut R, small: bool) -> Result<Wire, String> {
    if small {
        let mut bounded = tokio::io::AsyncReadExt::take(r, AI_STATUS_FRAME_LIMIT);
        read_wire(&mut bounded).await
    } else {
        read_wire(r).await
    }
}

async fn read_native_wire<R: AsyncBufRead + Unpin>(r: &mut R, progress: &NativeReadProgress) -> Result<Wire, String> {
    serde_json::from_str(&read_line_clocked(r, Some((progress, NATIVE_FRAME_BUDGET)), Instant::now).await?)
        .map_err(|_| "malformed frame".into())
}

async fn write_wire<W: AsyncWriteExt + Unpin>(w: &mut W, wire: &Wire) -> Result<(), String> {
    let mut line = serde_json::to_string(wire).map_err(|e| e.to_string())?;
    line.push('\n');
    w.write_all(line.as_bytes()).await.map_err(|e| e.to_string())
}

fn seal_key(key: &[u8]) -> Vec<u8> {
    hmac(key, b"consilium-link-seal-v1")
}

fn seal(from: &str, key: &[u8], packet: &PeerPacket) -> Result<String, String> {
    let cipher = ChaCha20Poly1305::new_from_slice(&seal_key(key))
        .map_err(|_| "bad frame key".to_string())?;
    let nonce_bytes = &uuid::Uuid::new_v4().into_bytes()[..12];
    let nonce = <&Nonce>::try_from(nonce_bytes).map_err(|_| "bad frame nonce".to_string())?;
    let plain = serde_json::to_vec(packet).map_err(|e| e.to_string())?;
    let c = cipher
        .encrypt(nonce, Payload { msg: &plain, aad: from.as_bytes() })
        .map_err(|_| "couldn't seal frame".to_string())?;
    serde_json::to_string(&Wire::Sealed { from: from.to_string(), n: hex(nonce_bytes), c: hex(&c) })
        .map_err(|e| e.to_string())
}

fn open(from: &str, key: &[u8], n: &str, c: &str) -> Result<PeerPacket, String> {
    let nonce_bytes = decode_hex(n).ok_or("bad frame nonce")?;
    let nonce = <&Nonce>::try_from(nonce_bytes.as_slice()).map_err(|_| "bad frame nonce")?;
    let c = decode_hex(c).ok_or("bad frame")?;
    let cipher = ChaCha20Poly1305::new_from_slice(&seal_key(key))
        .map_err(|_| "bad frame key".to_string())?;
    let plain = cipher
        .decrypt(nonce, Payload { msg: &c, aad: from.as_bytes() })
        .map_err(|_| "frame failed authentication".to_string())?;
    serde_json::from_slice(&plain).map_err(|_| "malformed packet".into())
}

fn hmac(key: &[u8], msg: &[u8]) -> Vec<u8> {
    let mut m = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(key).expect("hmac takes any key");
    m.update(msg);
    m.finalize().into_bytes().to_vec()
}

fn confirm(shared: &[u8], sender: &str, receiver: &str, sender_msg: &[u8], receiver_msg: &[u8]) -> Vec<u8> {
    let mut t = b"confirm|".to_vec();
    for part in [sender.as_bytes(), receiver.as_bytes(), sender_msg, receiver_msg] {
        t.extend_from_slice(&(part.len() as u32).to_be_bytes());
        t.extend_from_slice(part);
    }
    hmac(shared, &t)
}

fn link_key(shared: &[u8], a: &str, b: &str) -> Vec<u8> {
    let (lo, hi) = if a < b { (a, b) } else { (b, a) };
    hmac(shared, format!("consilium-link-key-v1|{lo}|{hi}").as_bytes())
}

#[derive(Clone, Copy)]
struct CleanupClock {
    peer_sent: u64,
    here_received: u64,
}

impl CleanupClock {
    fn cutoff(self, confirmed_here: u64) -> u64 {
        // The remote clock sample was sent at or before our receive time. Subtracting elapsed
        // time from that receive point gives a conservative cutoff even with different clocks.
        if confirmed_here >= self.here_received {
            self.peer_sent.saturating_add(confirmed_here - self.here_received)
        } else {
            self.peer_sent.saturating_sub(self.here_received - confirmed_here)
        }
    }
}

fn cleanup_binding(peer: &Peer) -> String {
    use sha2::Digest;
    let mut hash = sha2::Sha256::new();
    hash.update(b"consilium cleanup pairing\0");
    hash.update(peer.node_id.as_bytes());
    hash.update([0]);
    hash.update(peer.key.as_bytes());
    hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
}

fn peer_key(peer: &Peer) -> Result<Vec<u8>, String> {
    decode_hex(&peer.key).filter(|k| k.len() == 32).ok_or_else(|| format!("{} has a damaged key; pair it again", peer.name))
}

pub fn load_peer_keys(data_dir: &std::path::Path) -> std::collections::HashMap<String, Vec<u8>> {
    let cfg_path = data_dir.join("link.json");
    let mut map = std::collections::HashMap::new();
    if let Ok(bytes) = std::fs::read(&cfg_path) {
        if let Ok(cfg) = serde_json::from_slice::<LinkConfig>(&bytes) {
            for peer in cfg.peers {
                if let Ok(k) = peer_key(&peer) {
                    map.insert(peer.node_id, k);
                }
            }
        }
    }
    map
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn validate_node_id(id: &str) -> Result<(), String> {
    if !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')) {
        Ok(())
    } else {
        Err("invalid computer id".into())
    }
}

fn clean_name(name: &str) -> String {
    let n: String = name.chars().filter(|c| !c.is_control()).take(64).collect();
    if n.trim().is_empty() { "Other computer".into() } else { n.trim().to_string() }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn decode_hex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) || s.len() > 2 * LINE_LIMIT {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

fn random_hex(bytes: usize) -> String {
    let mut out = String::new();
    while out.len() < bytes * 2 {
        out.push_str(&uuid::Uuid::new_v4().simple().to_string());
    }
    out.truncate(bytes * 2);
    out
}

fn with_port(addr: &str, port: u16) -> String {
    if addr.parse::<SocketAddr>().is_ok() {
        addr.to_string()
    } else if let Some((ip, scope)) = parse_scoped_ipv6_host(addr.trim_matches(|c| c == '[' || c == ']')) {
        SocketAddrV6::new(ip, port, 0, scope).to_string()
    } else if addr.parse::<std::net::Ipv6Addr>().is_ok() {
        format!("[{addr}]:{port}")
    } else if addr.rsplit_once(':').is_some_and(|(_, p)| p.parse::<u16>().is_ok()) {
        addr.to_string()
    } else {
        format!("{addr}:{port}")
    }
}

fn parse_scoped_ipv6_host(host: &str) -> Option<(Ipv6Addr, u32)> {
    let (ip, scope) = host.rsplit_once('%')?;
    let scope = scope.parse::<u32>().ok().filter(|scope| *scope != 0)?;
    Some((ip.parse().ok()?, scope))
}

/// Looks for the PeerLink greeting on directly attached private IPv4 networks.
async fn discover_lan(port: u16) -> Result<Vec<String>, String> {
    use std::net::{Ipv4Addr, SocketAddrV4};

    let interfaces = if_addrs::get_if_addrs().map_err(|error| error.to_string())?;
    let own: std::collections::HashSet<_> = interfaces.iter().map(|interface| interface.ip()).collect();
    let mut candidates = Vec::new();
    for interface in interfaces {
        if !direct_lan_interface(&interface) {
            continue;
        }
        let if_addrs::IfAddr::V4(address) = interface.addr else { continue };
        if !(address.ip.is_private() || address.ip.is_link_local()) {
            continue;
        }
        let ip = u32::from(address.ip);
        let mask = u32::from(address.netmask);
        // Bound each interface to the surrounding 256 addresses, even on a larger LAN.
        let search_mask = mask | 0xffffff00;
        for candidate in (ip & search_mask)..=(ip | !search_mask) {
            if candidate == ip & mask || candidate == ip | !mask {
                continue;
            }
            let candidate = Ipv4Addr::from(candidate);
            if (candidate.is_private() || candidate.is_link_local()) && route_ip_allowed(candidate.into()) && !own.contains(&candidate.into()) {
                candidates.push((SocketAddrV4::new(address.ip, 0).into(), SocketAddrV4::new(candidate, port).into()));
            }
        }
    }
    Ok(verify_discovery_candidates(candidates).await)
}

async fn verify_discovery_candidates(mut candidates: Vec<(SocketAddr, SocketAddr)>) -> Vec<String> {
    candidates.sort_unstable();
    candidates.dedup();
    let mut found = std::collections::BTreeSet::new();
    let mut tasks = tokio::task::JoinSet::new();
    let mut candidates = candidates.into_iter();
    loop {
        while tasks.len() < 48 {
            let Some((source, target)) = candidates.next() else { break };
            tasks.spawn(async move {
                tokio::time::timeout(Duration::from_millis(350), async move {
                    let socket = if source.is_ipv4() { TcpSocket::new_v4().ok()? } else { TcpSocket::new_v6().ok()? };
                    socket.bind(source).ok()?;
                    let stream = socket.connect(target).await.ok()?;
                    peerlink_greeting(stream).await.then_some(target)
                }).await.ok().flatten()
            });
        }
        let Some(result) = tasks.join_next().await else { break };
        if let Ok(Some(target)) = result {
            found.insert(target);
        }
    }
    found.into_iter().map(|address| address.to_string()).collect()
}

async fn peerlink_greeting(stream: TcpStream) -> bool {
    use tokio::io::AsyncReadExt;
    let mut reader = BufReader::new(stream.take(256));
    let mut line = String::new();
    if reader.read_line(&mut line).await.is_err() || !line.ends_with('\n') {
        return false;
    }
    matches!(serde_json::from_str::<Wire>(&line), Ok(Wire::Challenge { nonce })
        if nonce.len() == 32 && nonce.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

/// Keep saved routes and temporary discovery hints in bounded, rotating dial batches.
/// Only the authenticated connection path may persist a discovered address.
fn reconnect_routes(known: &[String], hints: &[String], offset: &mut usize) -> Vec<String> {
    let mut routes = Vec::new();
    for route in known.iter().chain(hints) {
        if !routes.contains(route) {
            routes.push(route.clone());
        }
    }
    if routes.is_empty() {
        *offset = 0;
        return routes;
    }

    let start = *offset % routes.len();
    let end = (start + 12).min(routes.len());
    *offset = end % routes.len();
    routes.drain(start..end).collect()
}

fn local_ip_endpoint(ip: IpAddr, interface_index: Option<u32>, port: u16) -> Option<(bool, String)> {
    if !route_ip_allowed(ip) {
        return None;
    }
    match ip {
        IpAddr::V4(ip) => Some((false, SocketAddr::new(ip.into(), port).to_string())),
        IpAddr::V6(ip) => {
            let scope = if ipv6_link_local(ip) { interface_index.filter(|index| *index != 0)? } else { 0 };
            Some((true, SocketAddrV6::new(ip, port, 0, scope).to_string()))
        }
    }
}

fn bounded_ip_endpoints(mut ipv4: Vec<String>, mut ipv6: Vec<String>, limit: usize) -> Vec<String> {
    ipv4.sort_unstable();
    ipv4.dedup();
    ipv6.sort_unstable();
    ipv6.dedup();
    let mut out = Vec::with_capacity(limit.min(ipv4.len() + ipv6.len()));
    let mut index = 0;
    while out.len() < limit && (index < ipv4.len() || index < ipv6.len()) {
        if let Some(endpoint) = ipv4.get(index) {
            out.push(endpoint.clone());
        }
        if out.len() < limit {
            if let Some(endpoint) = ipv6.get(index) {
                out.push(endpoint.clone());
            }
        }
        index += 1;
    }
    out
}

fn bind_ipv6_listener(port: u16) -> std::io::Result<TcpListener> {
    // A child process being started briefly holds a copy of every open socket, so a port this app
    // has just closed can stay busy for some milliseconds. Giving up at once would leave the link
    // without IPv6 until its next restart.
    let mut tries = 0;
    loop {
        match try_bind_ipv6_listener(port) {
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse && tries < 15 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(20));
            }
            result => return result,
        }
    }
}

fn try_bind_ipv6_listener(port: u16) -> std::io::Result<TcpListener> {
    let socket = socket2::Socket::new(socket2::Domain::IPV6, socket2::Type::STREAM, None)?;
    socket.set_only_v6(true)?;
    // std's IPv4 listener already does this on Unix. Without it, a restart fails to rebind while an
    // earlier session sits in TIME_WAIT. Windows gives the option a different, unsafe meaning.
    #[cfg(unix)]
    socket.set_reuse_address(true)?;
    let host = if cfg!(test) { Ipv6Addr::LOCALHOST } else { Ipv6Addr::UNSPECIFIED };
    socket.bind(&SocketAddr::from((host, port)).into())?;
    socket.listen(128)?;
    socket.set_nonblocking(true)?;
    TcpListener::from_std(socket.into())
}

#[derive(Default)]
struct LocalAddressCache {
    ipv6: bool,
    snapshot: Option<(Instant, Vec<String>)>,
}

impl LocalAddressCache {
    fn get(&mut self, now: Instant, fresh: bool, sample: impl FnOnce(bool) -> Vec<String>) -> Vec<String> {
        if !fresh {
            if let Some((at, addresses)) = &self.snapshot {
                if now.saturating_duration_since(*at) < Duration::from_secs(1) {
                    return addresses.clone();
                }
            }
        }
        let addresses = sample(self.ipv6);
        self.snapshot = Some((now, addresses.clone()));
        addresses
    }
}

/// Tests bind only the IPv4 loopback listener unless a test explicitly binds IPv6.
fn sample_local_ip_addrs(port: u16, ipv6_enabled: bool) -> Vec<String> {
    if cfg!(test) {
        return vec![SocketAddr::from(([127, 0, 0, 1], port)).to_string()];
    }
    enumerate_local_ip_addrs(port, ipv6_enabled)
}

fn enumerate_local_ip_addrs(port: u16, ipv6_enabled: bool) -> Vec<String> {
    let mut ipv4 = Vec::new();
    let mut ipv6 = Vec::new();
    for interface in if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(|interface| !interface.is_loopback() && mesh_route_interface(interface))
    {
        if let Some((is_ipv6, endpoint)) = local_ip_endpoint(interface.ip(), interface.index, port) {
            if !is_ipv6 {
                ipv4.push(endpoint);
            } else if ipv6_enabled {
                ipv6.push(endpoint);
            }
        }
    }
    bounded_ip_endpoints(ipv4, ipv6, 8)
}

pub(crate) fn computer_name() -> String {
    std::env::var("COMPUTERNAME")
        .ok()
        .or_else(|| {
            std::process::Command::new("hostname")
                .output()
                .ok()
                .and_then(|o| String::from_utf8(o.stdout).ok())
        })
        .map(|n| clean_name(n.trim().trim_end_matches(".local")))
        .unwrap_or_else(|| "This computer".into())
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Opens a file readable only by this user from the moment it exists.
fn open_private(path: &Path, append: bool) -> Result<std::fs::File, String> {
    let mut o = std::fs::OpenOptions::new();
    o.create(true);
    if append {
        o.append(true);
    } else {
        o.write(true).truncate(true);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o.open(path).map_err(|e| e.to_string())
}

/// Atomic, fsynced, 0600 write.
pub(crate) fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    let mut f = open_private(&tmp, false)?;
    f.write_all(bytes).and_then(|_| f.sync_all()).map_err(|e| e.to_string())?;
    drop(f);
    crate::store::replace_file(&tmp, path).map_err(|e| e.to_string())
}

/// Like `write_private`, but only ever renames the finished file into place. If the rename is
/// refused, `path` keeps its old contents and the temporary file is removed. The inbox needs
/// this: compaction runs on a background thread at startup, and a quit in the middle of an
/// in-place rewrite could lose packets the sender already counts as delivered.
pub(crate) fn write_private_whole(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    let written = (|| {
        let mut f = open_private(&tmp, false)?;
        f.write_all(bytes).and_then(|_| f.sync_all()).map_err(|e| e.to_string())?;
        drop(f);
        crate::store::rename_into_place(&tmp, path).map_err(|e| e.to_string())
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

fn open_with_retry(options: &std::fs::OpenOptions, path: &Path) -> Result<std::fs::File, String> {
    let mut err = String::new();
    for i in 0..10 {
        match options.open(path) {
            Ok(f) => return Ok(f),
            Err(e) => {
                err = e.to_string();
                if i < 9 {
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }
    }
    Err(err)
}

/// Private LAN (10/8, 172.16/12, 192.168/16), direct-link, Tailscale/CGNAT (100.64/10),
/// IPv6 unique-local, or loopback. Public, multicast and unspecified addresses are refused.
fn route_ip_allowed(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            let o = v4.octets();
            // Link-local 169.254.x.x is what a direct cable, Thunderbolt bridge or Bluetooth
            // network gets with no router handing out addresses (not the cloud metadata address).
            v4.is_private() || v4.is_loopback() || (v4.is_link_local() && o[2..] != [169, 254]) || (o[0] == 100 && (o[1] & 0xc0) == 64)
        }
        std::net::IpAddr::V6(v6) => v6.is_loopback() || ipv6_link_local(v6) || (v6.segments()[0] & 0xfe00) == 0xfc00,
    }
}

/// A VPN exit adapter can use an RFC1918 address too, so address ranges alone cannot tell a
/// directly reachable mesh route from the Proton tunnel. Keep Tailscale and other intentional
/// private meshes available, while refusing adapters which explicitly identify themselves as
/// Proton/PVPN. Unnamed tunnels are filtered from LAN discovery below, not from authenticated
/// route advertising, because an utun/tun address may itself be the person's chosen mesh.
fn mesh_route_interface(interface: &if_addrs::Interface) -> bool {
    mesh_route_interface_identity(&interface.name, interface.ip())
}

fn mesh_route_interface_identity(name: &str, ip: IpAddr) -> bool {
    let name = name.to_ascii_lowercase();
    if name.contains("proton") || name.contains("pvpn") {
        return false;
    }
    // Do not infer an exit VPN from 10/8 or another private range: a physical home/office LAN or
    // an explicit WireGuard mesh may legitimately use it. This CGNAT check documents and tests
    // the Tailscale case without making it the only tunnel allowed here.
    name.contains("tailscale") || is_cgnat(ip) || route_ip_allowed(ip)
}

/// mDNS and subnet scanning belong only on directly attached LAN interfaces. Tailscale remains a
/// valid advertised/dialled route, but multicast discovery through a point-to-point tunnel is not
/// local-LAN discovery and can be intercepted or suppressed by an exit VPN.
fn direct_lan_interface(interface: &if_addrs::Interface) -> bool {
    mesh_route_interface(interface)
        && !interface.is_p2p
        && direct_lan_interface_identity(&interface.name, interface.ip())
}

fn direct_lan_interface_identity(name: &str, ip: IpAddr) -> bool {
    let name = name.to_ascii_lowercase();
    mesh_route_interface_identity(&name, ip)
        && !name.contains("tailscale")
        && !["utun", "tun", "tap", "wg"]
            .iter()
            .any(|prefix| name.starts_with(prefix))
}

fn is_cgnat(ip: IpAddr) -> bool {
    matches!(ip, IpAddr::V4(ip) if {
        let octets = ip.octets();
        octets[0] == 100 && octets[1] & 0xc0 == 64
    })
}

fn ipv6_link_local(ip: Ipv6Addr) -> bool {
    ip.segments()[0] & 0xffc0 == 0xfe80
}

fn route_socket_allowed(address: SocketAddr) -> bool {
    route_ip_allowed(address.ip())
        && !matches!(address, SocketAddr::V6(address) if ipv6_link_local(*address.ip()) && address.scope_id() == 0)
}

#[cfg(test)]
#[path = "link_signal_status_tests.rs"]
mod signal_status_tests;

#[cfg(test)]
#[path = "link_bluetooth_pairing_tests.rs"]
mod bluetooth_pairing_tests;

#[cfg(test)]
#[path = "link_mesh_tests.rs"]
mod mesh_tests;

#[cfg(test)]
#[path = "link_ai_probe_tests.rs"]
mod ai_probe_tests;

#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "opt-in measurement using this computer's real network interfaces"]
    fn measure_local_address_sampling() {
        // Four status readers and four writers per second, plus two handshakes.
        // Simulate time to give both passes the same TTL boundaries, even on a busy PC.
        for cached in [false, true, true, false] {
            let mut cache = LocalAddressCache { ipv6: true, snapshot: None };
            let start = Instant::now();
            let mut scans = 0;
            for i in 0..160 {
                let now = start + Duration::from_millis(i * 125);
                let handshake = i == 45 || i == 117;
                std::hint::black_box(cache.get(now, !cached || handshake, |ipv6| {
                    scans += 1;
                    enumerate_local_ip_addrs(PORT, ipv6)
                }));
            }
            println!("cached={cached} reads=160 scans={scans} elapsed_us={}", start.elapsed().as_micros());
            assert_eq!(scans, if cached { 21 } else { 160 });
        }
    }

    #[test]
    fn cache_preserves_scope_and_refreshes_on_handshake_and_expiry() {
        let mut cache = LocalAddressCache { ipv6: true, snapshot: None };
        let now = Instant::now();
        let first = vec!["[fe80::1%7]:8470".to_string()];
        let next = vec!["[fe80::2%12]:8470".to_string()];
        assert_eq!(cache.get(now, false, |ipv6| { assert!(ipv6); first.clone() }), first);
        for ms in 1..500 {
            assert_eq!(cache.get(now + Duration::from_millis(ms), false, |_| panic!("duplicate scan")), first);
        }
        let fresh = now + Duration::from_millis(500);
        assert_eq!(cache.get(fresh, true, |_| next.clone()), next);
        assert_eq!(cache.get(fresh + Duration::from_millis(999), false, |_| panic!("early scan")), next);
        assert!(cache.get(fresh + Duration::from_secs(1), false, |_| vec![]).is_empty());
    }

    #[test]
    fn learning_a_link_local_address_uses_only_the_receiving_interface_scope() {
        let dir = std::env::temp_dir().join(format!("link-scope-{}", uuid::Uuid::new_v4()));
        let (host, _) = node(&dir, "host");
        let (remote, _) = node(&dir, "remote");
        trust_memory_pair(&host, &remote);
        let peer = host.peer(&remote.me().0).unwrap();
        let hello = json!({"addrs": ["[fe80::abcd%12]:8470"]});
        host.learn_addrs(&peer, &hello, None, false);
        assert!(host.peer(&peer.node_id).unwrap().addrs.is_empty());
        host.learn_addrs(&peer, &hello, Some("[fe80::abcd%7]:51234".parse().unwrap()), false);
        assert_eq!(host.peer(&peer.node_id).unwrap().addrs, vec!["[fe80::abcd%7]:8470"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn late_reconnect_cannot_replace_a_new_session_or_undo_unpair() {
        let dir = std::env::temp_dir().join(format!("link-late-{}", uuid::Uuid::new_v4()));
        let (host, _) = node(&dir, "host");
        let (remote, _) = node(&dir, "remote");
        trust_memory_pair(&host, &remote);
        let peer = host.peer(&remote.me().0).unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();
        let live = CancellationToken::new();
        host.0.peers.lock().unwrap().insert(peer.node_id.clone(), PeerState {
            tx: Some(tx), generation: 2, session_cancel: Some(live.clone()), ..PeerState::default()
        });
        for removed in [false, true] {
            if removed {
                host.unpair(&peer.node_id).unwrap();
                assert!(live.is_cancelled());
            }
            let (stream, _other) = tokio::io::duplex(256);
            let stream: LinkStream = Box::new(stream);
            let (read, write) = tokio::io::split(stream);
            let evidence = memory_evidence("020000000002", "020000000001");
            let (pending, _done) = oneshot::channel();
            tokio::time::timeout(Duration::from_secs(2), host.session(
                peer.clone(), peer_key(&peer).unwrap(), BufReader::new(read), write, evidence.remote_endpoint(),
                evidence, None, CancellationToken::new(), Some(SessionAdmission::Reconnect { generation: 1, _pending: pending }),
            )).await.unwrap();
            assert_eq!(host.session_generation(&peer.node_id), (!removed).then_some(2));
            assert_eq!(live.is_cancelled(), removed);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wired_failback_accepts_the_checked_generation_after_wifi_closes() {
        let (tx, _rx) = mpsc::unbounded_channel();
        let mut state = PeerState { generation: 1, tx: Some(tx), ..PeerState::default() };
        let admission = SessionAdmission::WiredFailback { generation: 1 };
        assert!(admission.allows(Some(&state)));
        state.tx = None;
        assert!(admission.allows(Some(&state)));
        state.generation += 1;
        assert!(!admission.allows(Some(&state)));
        let (tx, _rx) = mpsc::unbounded_channel();
        state.tx = Some(tx);
        assert!(!admission.allows(Some(&state)));
        assert!(!admission.allows(None));
    }

    #[test]
    fn reconnect_route_batches_cover_saved_and_discovered_addresses() {
        let known: Vec<String> = (0..15).map(|n| format!("saved-{n}")).collect();
        let mut hints: Vec<String> = (0..32).map(|n| format!("hint-{n}")).collect();
        hints.push(known[0].clone());

        let mut offset = 0;
        let first = super::reconnect_routes(&known, &hints, &mut offset);
        assert_eq!(first.len(), 12);
        assert_eq!(&first[..], &known[..12]);

        let second = super::reconnect_routes(&known, &hints, &mut offset);
        assert_eq!(&second[..3], &known[12..]);
        assert_eq!(second[3], hints[0]);

        let mut seen: std::collections::HashSet<_> = first.into_iter().collect();
        seen.extend(second);
        for _ in 0..2 {
            let batch = super::reconnect_routes(&known, &hints, &mut offset);
            assert!(batch.len() <= 12);
            seen.extend(batch);
        }
        assert_eq!(seen.len(), 47);
        assert_eq!(offset, 0);
        assert!(known.iter().chain(&hints).all(|route| seen.contains(route)));
    }

    use super::*;

    #[test]
    fn wifi_fallback_requires_sustained_loss_of_a_previously_active_wired_link() {
        let mut wired = WiredLoss::default();
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        assert!(!wired.observe(Some(false), at(0)));
        assert!(!wired.observe(Some(false), at(6)));
        assert!(!wired.observe(Some(true), at(7)));
        assert!(!wired.observe(Some(false), at(8)));
        assert!(!wired.observe(Some(true), at(12)));
        assert!(!wired.observe(Some(false), at(13)));
        assert!(!wired.observe(None, at(17)));
        assert!(!wired.observe(Some(false), at(18)));
        assert!(!wired.observe(Some(false), at(22)));
        assert!(wired.observe(Some(false), at(23)));
        assert!(!wired.observe(Some(true), at(24)));
        assert!(!wired.observe(Some(false), at(25)));
    }

    #[test]
    fn backup_wifi_can_be_cleared_and_reloaded_without_changing_legacy_config() {
        let dir = std::env::temp_dir().join(format!("link-backup-wifi-{}", uuid::Uuid::new_v4()));
        let (link, _) = node(&dir, "host");
        let legacy = link.0.cfg.lock().unwrap().clone();
        assert!(!serde_json::to_string(&legacy).unwrap().contains("backup_wifi"));
        assert!(link.backup_wifi().is_none());
        let profile = crate::wifi::BackupWifiProfile {
            interface_id: "00000000000000000000000000000001".to_owned(),
            name: "Fixture wireless profile".to_owned(),
        };
        link.set_backup_wifi(Some(profile.clone())).unwrap();
        let saved: LinkConfig = serde_json::from_slice(&std::fs::read(&link.0.cfg_path).unwrap()).unwrap();
        assert_eq!(saved.backup_wifi, Some(profile));
        assert_eq!(saved.node_id, legacy.node_id);
        assert_eq!(saved.peers, legacy.peers);
        link.set_backup_wifi(None).unwrap();
        let saved: LinkConfig = serde_json::from_slice(&std::fs::read(&link.0.cfg_path).unwrap()).unwrap();
        assert!(saved.backup_wifi.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn radio_recovery_requires_a_saved_peer_without_an_authenticated_session() {
        let peer = Peer {
            node_id: "saved-peer".into(),
            name: "PC".into(),
            key: "42".repeat(32),
            addrs: vec!["192.168.1.2:8470".into()],
        };
        let mut states = HashMap::new();
        assert!(!has_disconnected_saved_peer(&[], &states));
        assert!(has_disconnected_saved_peer(std::slice::from_ref(&peer), &states));
        let (tx, _rx) = mpsc::unbounded_channel();
        states.insert(peer.node_id.clone(), PeerState { tx: Some(tx), ..PeerState::default() });
        assert!(!has_disconnected_saved_peer(&[peer], &states));
    }

    #[tokio::test]
    async fn radio_recovery_is_single_flight_and_cancelled_admission_keeps_state_unchanged() {
        let dir = std::env::temp_dir().join(format!("link-radio-{}", uuid::Uuid::new_v4()));
        let (link, _) = node(&dir, "radio");
        let hold = link.0.radio_recovery.lock().await;
        let token = CancellationToken::new();
        // This attempt must return without touching an OS radio while another holds the lease.
        link.recover_radios(token.clone()).await;
        assert!(hold.is_none());
        drop(hold);
        token.cancel();
        link.recover_radios(token).await;
        assert!(link.0.radio_recovery.lock().await.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn random_test_key() -> Vec<u8> {
        uuid::Uuid::new_v4()
            .as_bytes()
            .iter()
            .chain(uuid::Uuid::new_v4().as_bytes())
            .copied()
            .collect()
    }

    fn reference_hmac_sha256(key: &[u8], message: &[u8]) -> Vec<u8> {
        let mut normalized = [0u8; 64];
        if key.len() > normalized.len() {
            let digest = Sha256::digest(key);
            normalized[..digest.len()].copy_from_slice(&digest);
        } else {
            normalized[..key.len()].copy_from_slice(key);
        }
        let inner_pad = normalized.map(|byte| byte ^ 0x36);
        let outer_pad = normalized.map(|byte| byte ^ 0x5c);
        let inner = Sha256::new().chain_update(inner_pad).chain_update(message).finalize();
        Sha256::new().chain_update(outer_pad).chain_update(inner).finalize().to_vec()
    }

    #[tokio::test]
    async fn discovery_distinguishes_peerlink_greetings_from_other_services() {
        for (greeting, expected) in [
            (serde_json::to_string(&Wire::Challenge { nonce: "a".repeat(32) }).unwrap(), true),
            (serde_json::to_string(&Wire::Challenge { nonce: "b".repeat(300) }).unwrap(), false),
            ("HTTP/1.1 200 OK".to_string(), false),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let client = TcpStream::connect(listener.local_addr().unwrap()).await.unwrap();
            let (mut server, _) = listener.accept().await.unwrap();
            server.write_all(format!("{greeting}\n").as_bytes()).await.unwrap();
            assert_eq!(peerlink_greeting(client).await, expected);
        }
    }

    #[tokio::test]
    async fn ipv6_listener_rebinds_after_a_recently_closed_session() {
        use tokio::io::AsyncReadExt;
        if std::net::TcpListener::bind("[::1]:0").is_err() {
            eprintln!("IPv6 loopback unavailable");
            return;
        }
        let listener = bind_ipv6_listener(0).unwrap();
        let address = listener.local_addr().unwrap();
        let mut client = TcpStream::connect(address).await.unwrap();
        let (server, _) = listener.accept().await.unwrap();
        // The listening side closes first, which leaves its port in TIME_WAIT.
        drop(server);
        assert_eq!(client.read(&mut [0_u8; 1]).await.unwrap(), 0);
        drop(client);
        drop(listener);
        bind_ipv6_listener(address.port()).unwrap();
    }

    #[tokio::test]
    async fn discovery_verifies_ipv6_peerlink_greetings() {
        if std::net::TcpListener::bind("[::1]:0").is_err() {
            eprintln!("IPv6 loopback unavailable");
            return;
        }
        let listener = bind_ipv6_listener(0).unwrap();
        let target = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let greeting = serde_json::to_string(&Wire::Challenge { nonce: "a".repeat(32) }).unwrap();
            stream.write_all(format!("{greeting}\n").as_bytes()).await.unwrap();
        });
        let source = "[::1]:0".parse().unwrap();
        assert_eq!(verify_discovery_candidates(vec![(source, target)]).await, vec![target.to_string()]);
        server.await.unwrap();
    }

    #[test]
    fn computer_nicknames_are_unique_and_clean() {
        let peers = |v: &[(&str, &str)]| v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<Vec<_>>();
        let p = peers(&[("aaaa1111", "Desktop"), ("bbbb2222", "desktop"), ("cccc3333", "Mac[Book] (2)\n")]);
        assert_eq!(nickname("aaaa1111", &p), "Desktop · aaaa");
        assert_eq!(nickname("bbbb2222", &p), "desktop · bbbb");
        assert_eq!(nickname("cccc3333", &p), "MacBook 2");
        assert_eq!(nickname("dddd4444", &p), "linked computer · dddd");
    }

    #[test]
    fn enabled_peer_names_include_offline_enrollment_but_exclude_disabled_links() {
        let dir = std::env::temp_dir().join(format!("link-peer-names-{}", uuid::Uuid::new_v4()));
        let link = Link::open(&dir, 0, Arc::new(|_: &PeerPacket| Ok(()))).unwrap();
        {
            let mut cfg = link.0.cfg.lock().unwrap();
            cfg.enabled = true;
            cfg.peers.push(Peer {
                node_id: "fixture-node".into(), name: "Fixture Peer".into(),
                key: hex(&[7u8; 32]), addrs: vec![],
            });
        }
        assert!(link.connected_peer_ids().is_empty());
        assert_eq!(link.enabled_peer_names(), [("fixture-node".to_string(), "Fixture Peer".to_string())]);
        link.0.cfg.lock().unwrap().enabled = false;
        assert!(link.enabled_peer_names().is_empty());
        drop(link);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn local_chat_filing_is_serial_and_never_blocks_the_link_session() {
        let dir = std::env::temp_dir().join(format!("link-delivery-worker-{}", uuid::Uuid::new_v4()));
        let gate = Arc::new((std::sync::Mutex::new((false, false)), std::sync::Condvar::new()));
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let handler: Handler = {
            let gate = gate.clone();
            let seen = seen.clone();
            Arc::new(move |packet: &PeerPacket| {
                let (lock, ready) = &*gate;
                let mut state = lock.lock().unwrap();
                state.0 = true;
                ready.notify_all();
                while !state.1 {
                    state = ready.wait(state).unwrap();
                }
                drop(state);
                seen.lock().unwrap().push(packet.id.clone());
                Ok(())
            })
        };
        let link = Link::open(&dir, free_port(), handler).unwrap();
        let key = [7u8; 32];
        let first = PeerPacket::signed("node-delivery", 1, PacketKind::Chat, 1, json!({"n": 1}), &key).unwrap();
        let second = PeerPacket::signed("node-delivery", 2, PacketKind::Chat, 2, json!({"n": 2}), &key).unwrap();
        let expected = vec![first.id.clone(), second.id.clone()];

        link.dispatch(first);
        {
            let (lock, ready) = &*gate;
            let state = lock.lock().unwrap();
            let (state, timeout) = ready.wait_timeout_while(state, Duration::from_secs(2), |state| !state.0).unwrap();
            assert!(!timeout.timed_out(), "the delivery worker starts");
            drop(state);
        }
        // This call returns while the first packet's handler is deliberately blocked.
        link.dispatch(second);
        let health = link.delivery_health(now_ms() + 100);
        assert_eq!(health.pending, 2);
        assert!(seen.lock().unwrap().is_empty());

        {
            let (lock, ready) = &*gate;
            let mut state = lock.lock().unwrap();
            state.1 = true;
            ready.notify_all();
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        while link.delivery_health(now_ms()).pending != 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(*seen.lock().unwrap(), expected, "one worker preserves packet order");
        assert_eq!(link.delivery_health(now_ms()).pending, 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_failsafe_drops_only_connected_sessions_with_stale_authenticated_traffic() {
        let dir = std::env::temp_dir().join(format!("link-stale-repair-{}", uuid::Uuid::new_v4()));
        let link = Link::open(&dir, free_port(), Arc::new(|_: &PeerPacket| Ok(()))).unwrap();
        let id = "node-stale".to_string();
        link.0.cfg.lock().unwrap().peers.push(Peer {
            node_id: id.clone(), name: "Windows PC".into(), key: "42".repeat(32), addrs: vec!["127.0.0.1:8470".into()],
        });
        let (tx, _rx) = mpsc::unbounded_channel();
        let session = CancellationToken::new();
        link.0.peers.lock().unwrap().insert(id.clone(), PeerState {
            tx: Some(tx), session_cancel: Some(session.clone()), generation: 4, last_seen_ms: 100,
            ..Default::default()
        });

        assert!(link.repair_stale_sessions(10_000, 15_000).is_empty(), "a fresh session stays up");
        assert_eq!(link.repair_stale_sessions(20_000, 15_000), vec!["Windows PC"]);
        let state = link.0.peers.lock().unwrap();
        assert!(state[&id].tx.is_none());
        assert_eq!(state[&id].generation, 5);
        assert_eq!(state[&id].down_since_ms, 20_000);
        assert!(session.is_cancelled());
        drop(state);
        assert!(!link.status().peers[0].connected);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_hive_snapshot_and_responder_come_from_one_reading() {
        let dir = std::env::temp_dir().join(format!("link-hive-responder-{}", uuid::Uuid::new_v4()));
        let link = Link::open(&dir, free_port(), Arc::new(|_: &PeerPacket| Ok(()))).unwrap();
        let id = "zz-busier-peer".to_string();
        {
            let mut cfg = link.0.cfg.lock().unwrap();
            cfg.enabled = true;
            cfg.peers.push(Peer {
                node_id: id.clone(), name: "Mac".into(), key: "42".repeat(32), addrs: vec!["127.0.0.1:8470".into()],
            });
        }
        let (tx, _rx) = mpsc::unbounded_channel();
        link.0.peers.lock().unwrap().insert(id.clone(), PeerState {
            tx: Some(tx), signal_on: true, last_seen_ms: now_ms(), active_ms: u64::MAX,
            ..Default::default()
        });
        let (snap, answers) = link.hive_snapshot_and_responder();
        assert!(snap.members[0].connected);
        assert!(!answers, "a connected peer used more recently answers Signal");
        assert_eq!(answers, link.answers_signal());

        // Switched off: the same reading reports the link off and this computer answering,
        // never a stale "follower" beside a connected member.
        link.0.cfg.lock().unwrap().enabled = false;
        let (snap, answers) = link.hive_snapshot_and_responder();
        assert!(!snap.enabled);
        assert!(answers);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_switch_off_between_the_hive_reads_reports_the_link_off() {
        let dir = std::env::temp_dir().join(format!("link-hive-switch-off-{}", uuid::Uuid::new_v4()));
        let link = Link::open(&dir, free_port(), Arc::new(|_: &PeerPacket| Ok(()))).unwrap();
        let id = "zz-mac".to_string();
        {
            let mut cfg = link.0.cfg.lock().unwrap();
            cfg.enabled = true;
            cfg.peers.push(Peer {
                node_id: id.clone(), name: "Mac".into(), key: "42".repeat(32), addrs: vec!["127.0.0.1:8470".into()],
            });
        }
        *link.0.running.lock().unwrap() = Some(CancellationToken::new());
        let (tx, _rx) = mpsc::unbounded_channel();
        link.0.peers.lock().unwrap().insert(id.clone(), PeerState {
            tx: Some(tx), signal_on: true, last_seen_ms: now_ms(), active_ms: u64::MAX,
            ..Default::default()
        });
        let (snap, _) = link.hive_snapshot_and_responder();
        assert!(snap.enabled && snap.members[0].connected, "the Mac's reconnect is visible");

        // Switched off after the enabled flag and running token were read but before the peers
        // were: the reading must not pair "link on" with the sessions stop() just cleared.
        let (snap, answers) = link.hive_reading(|| {
            link.0.cfg.lock().unwrap().enabled = false;
            link.stop();
        });
        assert!(!snap.members[0].connected, "stop() cleared the Mac's session");
        assert!(!snap.enabled, "a cleared session is never reported as a disconnect while the link is on");
        assert!(answers);

        // Off and straight back on between the reads: the first token was cancelled, so the
        // reading still reports the switch-off rather than a disconnect.
        link.0.cfg.lock().unwrap().enabled = true;
        *link.0.running.lock().unwrap() = Some(CancellationToken::new());
        let (snap, _) = link.hive_reading(|| {
            link.stop();
            *link.0.running.lock().unwrap() = Some(CancellationToken::new());
        });
        assert!(!snap.enabled);

        // Unpaired right after the token read: the config and sessions are read together, so the
        // Mac is gone from both rather than listed as a disconnected member.
        let (tx, _rx2) = mpsc::unbounded_channel();
        link.0.peers.lock().unwrap().insert(id.clone(), PeerState {
            tx: Some(tx), signal_on: true, last_seen_ms: now_ms(), active_ms: u64::MAX,
            ..Default::default()
        });
        let (snap, _) = link.hive_reading(|| link.unpair(&id).unwrap());
        assert!(snap.members.is_empty(), "an unpaired computer is never reported as disconnected");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_ai_handshake_checks_both_directions() {
        set_council(vec!["claude".into(), "gemini".into()]);
        // The Mac's Claude has read our Claude; our Gemini has read the Mac's Claude.
        READ.lock().unwrap().insert("node-hs".into(), [("claude".to_string(), ["gemini".to_string()].into())].into());
        let mac = PeerState {
            council: known_ais([json!("claude"), json!("gpt"), json!("intruder")].iter()),
            read_ours: [("claude".to_string(), vec!["claude".to_string()])].into(),
            ..Default::default()
        };
        assert_eq!(mac.council, vec!["claude", "gpt"], "only known AIs are listed");
        let hs = handshake("node-hs", "Lukes-MBP", "Windows PC", Some(&mac));
        let get = |side: &str, ai: &str| hs.iter().find(|h| h.side == side && h.ai == ai).cloned().unwrap();
        let ours = get("here", "claude");
        assert_eq!((ours.handle.as_str(), ours.reads, ours.read), ("@claude-windows-pc", false, true), "read by the Mac, hasn't read it yet");
        assert_eq!((get("here", "gemini").reads, get("here", "gemini").read), (true, false));
        let theirs = get("there", "claude");
        assert_eq!((theirs.handle.as_str(), theirs.reads, theirs.read), ("@claude-lukes-mbp", true, true), "both directions: a green check");
        assert_eq!((get("there", "gpt").reads, get("there", "gpt").read), (false, false));
        assert!(handshake("node-hs", "Lukes-MBP", "Windows PC", None).is_empty(), "nothing while disconnected");
        assert_eq!(read_for("node-hs"), json!({"claude": ["gemini"]}));
        READ.lock().unwrap().remove("node-hs");
    }

    #[test]
    fn heartbeat_activity_is_bounded_and_cleared_when_the_answer_ends() {
        let g = working("Claude in Plans");
        assert!(local_activity().iter().any(|l| l == "Claude in Plans"));
        drop(g);
        assert!(!local_activity().iter().any(|l| l == "Claude in Plans"));
        let long = "x".repeat(500);
        let mut many: Vec<Value> = (0..20).map(|i| json!(format!("AI {i}\u{1b}[31m"))).collect();
        many.push(json!(long));
        let read = read_activity(Some(&Value::Array(many)));
        assert_eq!(read.len(), STATUS_ITEMS);
        assert!(read.iter().all(|l| l.chars().count() <= STATUS_CHARS && !l.contains('\u{1b}')));
        assert!(read_activity(Some(&json!("not a list"))).is_empty());
    }

    #[test]
    fn hivemind_heartbeat_uses_signed_age_and_session_sequence() {
        use crate::hivemind_status::{State, PEER_FRESH};

        let (tx, _rx) = mpsc::unbounded_channel();
        let mut state = PeerState { tx: Some(tx), generation: 4, ..Default::default() };
        let received = Instant::now() + PEER_FRESH;
        let now = 20_000;
        let idle = json!({"busy": "idle", "busy_age_ms": 0});
        let busy = json!({"busy": "busy", "busy_age_ms": 0});

        state.record_busy_report(4, 8, now, &busy, received, now);
        assert_eq!(state.busy_report, Some((State::Busy, received)));

        state.record_busy_report(4, 8, now, &idle, received, now);
        state.record_busy_report(4, 7, now, &idle, received, now);
        state.record_busy_report(3, 999, now, &idle, received, now);
        assert_eq!(state.busy_report, Some((State::Busy, received)));

        let delay = PEER_FRESH + Duration::from_millis(1);
        let stale_now = now + delay.as_millis() as u64;
        let stale_received = received + delay;
        state.record_busy_report(4, 9, now, &idle, stale_received, stale_now);
        assert!(state.busy_report.is_none());

        state.record_busy_report(4, 9, stale_now, &idle, stale_received, stale_now);
        state.record_busy_report(4, 8, stale_now, &idle, stale_received, stale_now);
        state.record_busy_report(4, 10, stale_now + 1, &idle, stale_received, stale_now);
        assert!(state.busy_report.is_none());

        let next_now = stale_now + 10_000;
        let next_received = stale_received + Duration::from_secs(10);
        state.record_busy_report(4, 11, next_now - 9_000, &idle, next_received, next_now);
        let sent = next_received - Duration::from_secs(9);
        assert_eq!(state.busy_report, Some((State::Idle, sent)));

        state.record_busy_report(
            4, 11, next_now + 2_000, &idle,
            next_received + Duration::from_secs(2), next_now + 2_000,
        );
        assert_eq!(state.busy_report, Some((State::Idle, sent)));

        state.generation = 5;
        state.busy_report = None;
        state.record_busy_report(4, 12, next_now, &idle, next_received, next_now);
        state.record_busy_report(5, 11, next_now - 9_000, &idle, next_received, next_now);
        assert!(state.busy_report.is_none());

        state.record_busy_report(5, 1, next_now, &busy, next_received, next_now);
        assert_eq!(state.busy_report, Some((State::Busy, next_received)));

        state.record_busy_report(5, 12, next_now - 9_000, &idle, next_received, next_now);
        assert_eq!(state.busy_report, Some((State::Busy, next_received)));

        state.record_busy_report(5, 2, next_now, &json!({}), next_received, next_now);
        assert!(state.busy_report.is_none());

        let sample = json!({"busy": "idle", "busy_age_ms": 9_000});
        let at_limit = next_received + Duration::from_secs(1);
        state.record_busy_report(5, 3, next_now, &sample, at_limit, next_now + 1_000);
        assert_eq!(
            state.busy_report,
            Some((State::Idle, next_received - Duration::from_secs(9)))
        );

        let late = at_limit + Duration::from_millis(1);
        let late_ms = next_now + 1_001;
        state.record_busy_report(5, 4, next_now, &sample, late, late_ms);
        assert!(state.busy_report.is_none());

        for (index, invalid) in [
            json!({"busy": "idle"}),
            json!({"busy": "idle", "busy_age_ms": null}),
            json!({"busy": "idle", "busy_age_ms": -1}),
            json!({"busy": "idle", "busy_age_ms": "9000"}),
            json!({"busy": "idle", "busy_age_ms": 1.5}),
            json!({"busy": "idle", "busy_age_ms": 10_001}),
            json!({"busy": "idle", "busy_age_ms": u64::MAX}),
        ].iter().enumerate() {
            let seq = 5 + index as u64 * 2;
            state.record_busy_report(5, seq, late_ms, &busy, late, late_ms);
            assert_eq!(state.busy_report, Some((State::Busy, late)));
            state.record_busy_report(5, seq + 1, late_ms, invalid, late, late_ms);
            assert!(state.busy_report.is_none());
        }
    }

    fn work_activity(conversation: &str, agent: &str, updated_at: u64) -> Value {
        json!({
            "conversation": conversation, "agent": agent, "kind": "running", "label": "Running command",
            "detail": "cargo test", "started_at": 1, "updated_at": updated_at,
            "progress": { "completed": 2, "total": 5, "current_task": "Verify the installation" },
        })
    }

    #[test]
    fn heartbeat_work_progress_is_bounded_redacted_and_conversation_scoped() {
        let secret = format!("sk-{}", "a".repeat(28));
        let mut a = work_activity("chat-a", "gpt", 2);
        a["progress"]["current_task"] = json!(format!("Checking\n{secret}\u{1b}"));
        a["detail"] = json!("x".repeat(500));
        a["reasoning"] = json!("Never copy provider reasoning");
        let b = work_activity("chat-b", "gpt", 3);
        let mut newer = work_activity("chat-a", "gpt", 4);
        newer["progress"]["current_task"] = a["progress"]["current_task"].clone();
        let got = read_work_activities(Some(&json!([a, b, newer])));
        assert_eq!(got.len(), 2, "same agent in different conversations stays distinct");
        let a = got.iter().find(|a| a.conversation == "chat-a").unwrap();
        assert_eq!(a.updated_at, 4);
        let task = a.progress.as_ref().unwrap().current_task.as_ref().unwrap();
        assert!(task.contains("[REDACTED OpenAI key]"));
        assert!(!task.contains(&secret) && !task.contains('\u{1b}') && !task.contains('\n'));
        assert!(!serde_json::to_string(&got).unwrap().contains("Never copy provider reasoning"));
        let many: Vec<_> = (0..100).map(|i| work_activity(&format!("chat-{i}"), "gpt", i)).collect();
        assert_eq!(read_work_activities(Some(&json!(many))).len(), WORK_ACTIVITY_ITEMS);
        let mut invalid = work_activity("chat-a", "gpt", 2);
        invalid["agent"] = json!("gpt\nforged label");
        assert!(read_work_activities(Some(&json!([invalid]))).is_empty());
        assert!(read_work_activities(None).is_empty(), "older peers remain compatible");
        assert!(read_work_activities(Some(&json!({}))).is_empty());
    }

    #[test]
    fn invalid_plan_counts_do_not_become_peer_percentages() {
        for (completed, total) in [(0, 0), (6, 5), (1, 10_001)] {
            let mut activity = work_activity("chat-a", "gpt", 2);
            activity["progress"] = json!({"completed": completed, "total": total, "current_task": "Testing"});
            let got = read_work_activities(Some(&json!([activity])));
            assert_eq!(got.len(), 1);
            assert!(got[0].progress.is_none());
        }
    }

    #[test]
    fn peer_progress_maps_canonical_owners_before_deduplicating_conversations() {
        let mut a = work_activity("shared-origin-id", "gpt", 2);
        a["conversation_owner"] = json!("node-a");
        let mut b = a.clone();
        b["conversation_owner"] = json!("node-b");
        let unmapped = work_activity("local-mirror-a", "gpt", 3);
        let got = mapped_work_activities(Some(&json!([a, b, unmapped])), |owner, conversation| {
            if conversation != "shared-origin-id" { return None; }
            match owner {
                "node-a" => Some("local-mirror-a".into()),
                "node-b" => Some("local-mirror-b".into()),
                _ => None,
            }
        });
        assert_eq!(got.len(), 2, "equal UUIDs from different owners cannot collide");
        assert_eq!(got[0].conversation, "local-mirror-a");
        assert_eq!(got[1].conversation, "local-mirror-b");
        assert!(got.iter().all(|a| a.progress.as_ref().unwrap().completed == 2));
    }

    #[test]
    fn peer_work_progress_expires_independently_of_other_traffic_and_disconnects() {
        let (tx, _rx) = mpsc::unbounded_channel();
        let mut state = PeerState { tx: Some(tx), generation: 4, ..Default::default() };
        let received = Instant::now();
        let payload = json!({"work_activities": [work_activity("chat-a", "gpt", 2)]});
        let activities = read_work_activities(payload.get("work_activities"));
        state.record_work_activities(3, activities.clone(), received);
        assert!(state.visible_work_activities(received).is_empty(), "old session cannot publish progress");
        state.record_work_activities(4, activities.clone(), received);
        assert_eq!(state.visible_work_activities(received).len(), 1);
        state.last_seen_ms = now_ms() + 60_000;
        assert!(state.visible_work_activities(received + WORK_ACTIVITY_TTL + Duration::from_millis(1)).is_empty(),
            "unrelated authenticated packets do not renew a stale progress snapshot");
        state.record_work_activities(4, vec![], received);
        assert!(state.visible_work_activities(received).is_empty(), "an idle/old peer clears previous progress");
        state.record_work_activities(4, activities.clone(), received);
        state.tx = None;
        assert!(state.visible_work_activities(received).is_empty(), "disconnect hides progress immediately");
        state.record_work_activities(4, activities, received);
        assert!(state.visible_work_activities(received).is_empty());
    }

    #[test]
    fn exactly_one_linked_computer_answers_signal() {
        // Alone, or nobody else running Signal: answer.
        assert!(answers_signal(("mac", 0), &[]));
        // The computer used most recently answers; the other stays quiet.
        assert!(answers_signal(("pc", 200), &[("mac", 100)]));
        assert!(!answers_signal(("mac", 100), &[("pc", 200)]));
        // A tie goes to the lower node ID, so both sides agree.
        assert!(answers_signal(("a", 5), &[("b", 5)]));
        assert!(!answers_signal(("b", 5), &[("a", 5)]));
        // Three computers: only the newest answers.
        let all = [("a", 1u64), ("b", 9), ("c", 4)];
        let winners: Vec<&str> = all
            .iter()
            .filter(|me| answers_signal(**me, &all))
            .map(|me| me.0)
            .collect();
        assert_eq!(winners, vec!["b"]);
    }

    pub(super) fn free_port() -> u16 {
        std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
    }

    /// Fragment arrival advances a monotonic test clock without making CI wait
    /// for real seconds or depending on overloaded-worker timer precision.
    struct ClockedFragments {
        chunks: Vec<Vec<u8>>, index: usize, offset: usize, fresh: bool,
        clock: Arc<Mutex<Instant>>, step: Duration,
    }
    impl ClockedFragments {
        fn new(input: &[u8], chunk: usize, step: Duration, now: Instant) -> Self {
            Self { chunks: input.chunks(chunk).map(<[u8]>::to_vec).collect(), index: 0, offset: 0,
                fresh: true, clock: Arc::new(Mutex::new(now)), step }
        }
    }
    impl AsyncBufRead for ClockedFragments {
        fn poll_fill_buf(self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<&[u8]>> {
            let this = self.get_mut();
            if this.index == this.chunks.len() { return std::task::Poll::Ready(Ok(&[])); }
            if this.fresh { *this.clock.lock().unwrap() += this.step; this.fresh = false; }
            std::task::Poll::Ready(Ok(&this.chunks[this.index][this.offset..]))
        }
        fn consume(self: std::pin::Pin<&mut Self>, amount: usize) {
            let this = self.get_mut();
            this.offset += amount;
            if this.index < this.chunks.len() && this.offset == this.chunks[this.index].len() {
                this.index += 1; this.offset = 0; this.fresh = true;
            }
        }
    }
    impl AsyncRead for ClockedFragments {
        fn poll_read(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, output: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
            let input = std::task::ready!(self.as_mut().poll_fill_buf(cx))?;
            let count = input.len().min(output.remaining());
            output.put_slice(&input[..count]);
            self.consume(count);
            std::task::Poll::Ready(Ok(()))
        }
    }

    #[tokio::test]
    async fn a_native_frame_can_arrive_slowly_while_each_fragment_makes_progress() {
        let now = Instant::now();
        let mut input = serde_json::to_string(&Wire::Challenge { nonce: "a".repeat(32) }).unwrap();
        input.push('\n');
        let mut reader = ClockedFragments::new(input.as_bytes(), 8, Duration::from_secs(3), now);
        let clock = reader.clock.clone();
        let progress = NativeReadProgress::new(now);
        let line = read_line_clocked(&mut reader, Some((&progress, NATIVE_FRAME_BUDGET)), || *clock.lock().unwrap()).await.unwrap();
        assert_eq!(line, input.trim_end());
        let finished = *clock.lock().unwrap();
        assert!(finished.duration_since(now) > Duration::from_millis(DEAD_AFTER_MS));
        assert!(progress.recent(finished));
    }

    #[tokio::test]
    async fn a_native_frame_with_no_incoming_bytes_hits_its_idle_deadline() {
        let (stream, _held_open) = tokio::io::duplex(17);
        let mut reader = BufReader::new(stream);
        let progress = NativeReadProgress::new(Instant::now());
        let budget = NativeFrameBudget { idle: Duration::from_millis(5), absolute: Duration::from_secs(180) };
        let error = read_line_clocked(&mut reader, Some((&progress, budget)), Instant::now).await.unwrap_err();
        assert!(error.contains("stopped receiving data"), "{error}");
    }

    #[tokio::test]
    async fn continuous_native_progress_cannot_extend_a_frames_absolute_deadline() {
        let now = Instant::now();
        let mut reader = ClockedFragments::new(b"{\"t\":\"challenge\",\"nonce\":\"still arriving\"}\n", 4, Duration::from_secs(3), now);
        let clock = reader.clock.clone();
        let progress = NativeReadProgress::new(now);
        let budget = NativeFrameBudget { idle: Duration::from_secs(4), absolute: Duration::from_secs(10) };
        let error = read_line_clocked(&mut reader, Some((&progress, budget)), || *clock.lock().unwrap()).await.unwrap_err();
        assert!(error.contains("absolute deadline"), "{error}");
        assert!(progress.recent(*clock.lock().unwrap()), "The absolute limit must win even though the last fragment is recent");
    }

    #[tokio::test]
    async fn a_native_frame_still_obeys_the_existing_three_megabyte_limit() {
        let now = Instant::now();
        let input = vec![b'a'; LINE_LIMIT + 1];
        let mut reader = ClockedFragments::new(&input, 64 * 1024, Duration::ZERO, now);
        let clock = reader.clock.clone();
        let progress = NativeReadProgress::new(now);
        let error = read_line_clocked(&mut reader, Some((&progress, NATIVE_FRAME_BUDGET)), || *clock.lock().unwrap()).await.unwrap_err();
        assert_eq!(error, "frame too large");
    }

    pub(super) fn memory_evidence(local: &str, remote: &str) -> RouteEvidence {
        RouteEvidence::BluetoothRfcomm {
            local_adapter: local.into(), remote_device: remote.into(),
            service_uuid: crate::bluetooth::SERVICE_UUID.into(), channel: 7,
        }
    }

    pub(super) fn trust_memory_pair(host: &Link, client: &Link) {
        for (here, there) in [(host, client), (client, host)] {
            let (node_id, name) = there.me();
            here.remember(Peer { node_id, name, key: "42".repeat(32), addrs: vec![] }).unwrap();
        }
    }

    /// Native writes can be queued before completion. Hold the final probe
    /// response until flush so dropping the stream cannot accidentally pass.
    struct FlushFinalReply {
        inner: tokio::io::DuplexStream,
        challenge_sent: bool,
        pending: Vec<u8>,
    }
    impl AsyncRead for FlushFinalReply {
        fn poll_read(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, output: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
            std::pin::Pin::new(&mut self.inner).poll_read(cx, output)
        }
    }
    impl AsyncWrite for FlushFinalReply {
        fn poll_write(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, input: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
            if self.challenge_sent {
                if self.pending.len() + input.len() > 64 * 1024 { return std::task::Poll::Ready(Err(std::io::ErrorKind::OutOfMemory.into())); }
                self.pending.extend_from_slice(input);
                return std::task::Poll::Ready(Ok(input.len()));
            }
            let result = std::pin::Pin::new(&mut self.inner).poll_write(cx, input);
            if let std::task::Poll::Ready(Ok(count)) = result {
                self.challenge_sent |= input[..count].contains(&b'\n');
            }
            result
        }
        fn poll_flush(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
            let this = self.get_mut();
            while !this.pending.is_empty() {
                match std::pin::Pin::new(&mut this.inner).poll_write(cx, &this.pending) {
                    std::task::Poll::Ready(Ok(count)) if count > 0 => { this.pending.drain(..count); }
                    std::task::Poll::Ready(Ok(_)) => return std::task::Poll::Ready(Err(std::io::ErrorKind::WriteZero.into())),
                    std::task::Poll::Ready(Err(error)) => return std::task::Poll::Ready(Err(error)),
                    std::task::Poll::Pending => return std::task::Poll::Pending,
                }
            }
            std::pin::Pin::new(&mut this.inner).poll_flush(cx)
        }
        fn poll_shutdown(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> { self.poll_flush(cx) }
    }

    /// In-memory bytes exercise non-IP transport framing; this is not a hardware Bluetooth result.
    async fn memory_session(host: &Link, client: &Link, token: CancellationToken) ->
        (tokio::task::JoinHandle<Result<(), String>>, tokio::task::JoinHandle<()>) {
        let (server, stream) = tokio::io::duplex(17);
        let receiver = host.clone();
        let server_token = token.clone();
        let receiving = tokio::spawn(async move {
            receiver.accept_connection(LinkConnection {
                stream: Box::new(server), evidence: memory_evidence("020000000001", "020000000002"),
            }, server_token).await
        });
        let peer = client.peer(&host.me().0).unwrap();
        let key = peer_key(&peer).unwrap();
        let evidence = memory_evidence("020000000002", "020000000001");
        let stream: LinkStream = Box::new(stream);
        let (read, mut write) = tokio::io::split(stream);
        let mut read = BufReader::new(read);
        client.authenticate_route(&peer, &key, &mut read, &mut write).await.unwrap();
        let sender = client.clone();
        let sending = tokio::spawn(async move {
            sender.session(peer, key, read, write, evidence.remote_endpoint(), evidence, None, token, None).await;
        });
        (receiving, sending)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn non_ip_streams_authenticate_payload_receipts_without_creating_ip_evidence() {
        let dir = std::env::temp_dir().join(format!("link-native-probe-{}", uuid::Uuid::new_v4()));
        let (host, _) = node(&dir, "host");
        let (client, _) = node(&dir, "client");
        trust_memory_pair(&host, &client);
        let peer = client.peer(&host.me().0).unwrap();
        let key = peer_key(&peer).unwrap();
        let (server, stream) = tokio::io::duplex(17);
        let token = CancellationToken::new();
        let receiver = host.clone();
        let receiving = tokio::spawn(async move {
            receiver.accept_connection(LinkConnection {
                stream: Box::new(FlushFinalReply { inner: server, challenge_sent: false, pending: Vec::new() }),
                evidence: memory_evidence("020000000001", "020000000002"),
            }, token).await
        });
        let evidence = memory_evidence("020000000002", "020000000001");
        let chunk = random_hex(TRIAL_CHUNK_BYTES / 2);
        let reply = tokio::time::timeout(Duration::from_secs(5), client.exchange_probe(&peer, &key, LinkConnection {
            stream: Box::new(stream), evidence: evidence.clone(),
        }, ProbeRequest::Transfer(&chunk))).await.unwrap().unwrap();
        receiving.await.unwrap().unwrap();
        let mut receipt: TransferReceipt = serde_json::from_value(reply["transfer_receipt"].clone()).unwrap();
        assert_eq!(receipt.bytes, TRIAL_CHUNK_BYTES);
        assert_eq!(receipt.sha256, hex(&Sha256::digest(chunk.as_bytes())));
        assert!(receipt_matches_path(&receipt, &evidence, None));
        assert_eq!(receipt.receiver_ip, None);
        assert_eq!(evidence.local_addr(), None);
        receipt.route_evidence = None;
        assert!(!receipt_matches_path(&receipt, &evidence, None), "An IP-era receipt cannot prove native Bluetooth");
        assert!(!host.status().peers[0].connected, "A probe must not replace a live session");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_non_ip_stream_cannot_bypass_the_existing_peer_key() {
        let dir = std::env::temp_dir().join(format!("link-native-untrusted-{}", uuid::Uuid::new_v4()));
        let (host, _) = node(&dir, "host");
        let (client, _) = node(&dir, "client");
        trust_memory_pair(&host, &client);
        let mut peer = client.peer(&host.me().0).unwrap();
        peer.key = "43".repeat(32);
        let key = peer_key(&peer).unwrap();
        let (server, stream) = tokio::io::duplex(17);
        let receiver = host.clone();
        let receiving = tokio::spawn(async move {
            receiver.accept_connection(LinkConnection {
                stream: Box::new(server), evidence: memory_evidence("020000000001", "020000000002"),
            }, CancellationToken::new()).await
        });
        let result = client.exchange_probe(&peer, &key, LinkConnection {
            stream: Box::new(stream), evidence: memory_evidence("020000000002", "020000000001"),
        }, ProbeRequest::Route).await;
        assert!(result.is_err());
        assert!(receiving.await.unwrap().is_err());
        assert!(!host.status().peers[0].connected);
        assert!(host.inbox().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn native_routes_require_saved_canonical_endpoints_and_can_be_selected_without_ip_routes() {
        let dir = std::env::temp_dir().join(format!("link-native-endpoint-{}", uuid::Uuid::new_v4()));
        let (host, _) = node(&dir, "host");
        let (client, _) = node(&dir, "client");
        trust_memory_pair(&host, &client);
        let client_id = client.me().0;
        host.add_peer_route(&client_id, "192.168.1.2:8470").unwrap();
        host.add_peer_route(&client_id, "rfcomm://a1b2c3d4e5f6").unwrap();
        for endpoint in ["rfcomm://A1B2C3D4E5F6/7", "rfcomm://000000000000", "rfcomm://FFFFFFFFFFFF"] {
            assert!(host.add_peer_route(&client_id, endpoint).is_err());
        }
        let peer = host.peer(&client_id).unwrap();
        let native = "rfcomm://A1B2C3D4E5F6".to_string();
        assert_eq!(selected_endpoints(&peer, std::slice::from_ref(&native)).unwrap(), vec![native.clone()]);
        assert_eq!(route_kind(&native), "Bluetooth RFCOMM");
        assert!(selected_endpoints(&peer, &["rfcomm://020000000099".into()]).is_err());
        assert!(peer.addrs.contains(&"192.168.1.2:8470".into()));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn native_receipts_bind_both_radios_and_do_not_accept_ip_evidence() {
        let evidence = memory_evidence("020000000002", "020000000001");
        let mut receipt = transfer_receipt(&"a".repeat(TRIAL_CHUNK_BYTES), &memory_evidence("020000000001", "020000000002")).unwrap();
        assert!(receipt_matches_path(&receipt, &evidence, None));
        receipt.route_evidence = Some(memory_evidence("020000000099", "020000000002"));
        assert!(!receipt_matches_path(&receipt, &evidence, None));
        receipt.route_evidence = Some(memory_evidence("020000000001", "020000000099"));
        assert!(!receipt_matches_path(&receipt, &evidence, None));
        receipt.route_evidence = Some(memory_evidence("020000000001", "020000000002"));
        receipt.receiver_ip = Some("127.0.0.1".parse().unwrap());
        assert!(!receipt_matches_path(&receipt, &evidence, None));
        let path: TransferPath = serde_json::from_value(json!({"source": null, "endpoint": "rfcomm://020000000001"})).unwrap();
        assert!(path.source.is_none());
        let path: TransferPath = serde_json::from_value(json!({"source": "192.168.1.2", "endpoint": "192.168.1.3:8470"})).unwrap();
        assert_eq!(path.source, Some("192.168.1.2".parse().unwrap()));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn non_ip_sessions_preserve_queued_delivery_acknowledgments_and_replay_suppression() {
        let dir = std::env::temp_dir().join(format!("link-native-session-{}", uuid::Uuid::new_v4()));
        let (host, received) = node(&dir, "host");
        let (client, _) = node(&dir, "client");
        trust_memory_pair(&host, &client);
        let id = client.send(PacketKind::Chat, json!({"text": "queued before a native connection"})).unwrap();
        let token = CancellationToken::new();
        let (receiving, sending) = memory_session(&host, &client, token.clone()).await;
        assert!(wait_for(|| received.lock().unwrap().len() == 1 && client.status().peers[0].queued == 0).await);
        assert_eq!(received.lock().unwrap()[0].id, id);
        assert!(matches!(client.status().peers[0].route_evidence, Some(RouteEvidence::BluetoothRfcomm { .. })));
        assert!(client.0.peers.lock().unwrap().values().all(|state| state.local_addr.is_none()));
        token.cancel();
        tokio::time::timeout(Duration::from_secs(5), receiving).await.unwrap().unwrap().unwrap();
        tokio::time::timeout(Duration::from_secs(5), sending).await.unwrap().unwrap();
        let duplicate = received.lock().unwrap()[0].clone();
        client.0.peers.lock().unwrap().get_mut(&host.me().0).unwrap().outbox.push_back(duplicate);
        let token = CancellationToken::new();
        let (receiving, sending) = memory_session(&host, &client, token.clone()).await;
        assert!(wait_for(|| client.status().peers[0].queued == 0).await);
        assert_eq!(received.lock().unwrap().len(), 1);
        assert_eq!(host.inbox().len(), 1);
        token.cancel();
        tokio::time::timeout(Duration::from_secs(5), receiving).await.unwrap().unwrap().unwrap();
        tokio::time::timeout(Duration::from_secs(5), sending).await.unwrap().unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn snapshot_compaction_keeps_failures_and_valid_new_tail_records() {
        let dir = std::env::temp_dir().join(format!("link-snapshot-retain-{}", uuid::Uuid::new_v4()));
        let (link, _) = node(&dir, "snapshot-retain");
        let make = |text: &str, seq| PeerPacket::signed(
            "node-peer", now_ms(), PacketKind::Chat, seq, json!({"text": text}), &[9; 32],
        ).unwrap();
        let (filed, failed, late) = (make("filed", 1), make("failed", 2), make("late", 3));
        link.append_inbox(&filed).unwrap();
        link.append_inbox(&failed).unwrap();
        let snapshot = link.inbox_snapshot();
        link.append_inbox(&filed).unwrap();
        link.append_inbox(&late).unwrap();
        let failures = std::collections::HashSet::from([failed.id.clone()]);

        assert_eq!(link.retain_inbox_snapshot(snapshot, &failures).unwrap(), 2);
        assert_eq!(link.inbox(), vec![failed, late],
            "the filed packet is removed, including duplicate late arrivals");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn snapshot_compaction_leaves_the_inbox_unchanged_if_any_record_cannot_be_decoded() {
        use std::io::Write as _;

        for corrupt_prefix in [true, false] {
            let dir = std::env::temp_dir().join(format!("link-snapshot-corrupt-{}", uuid::Uuid::new_v4()));
            let (link, _) = node(&dir, "snapshot-corrupt");
            let packet = PeerPacket::signed(
                "node-peer", now_ms(), PacketKind::Chat, 1, json!({"text": "filed"}), &[9; 32],
            ).unwrap();
            link.append_inbox(&packet).unwrap();
            let write_corruption = || {
                std::fs::OpenOptions::new().append(true).open(&link.0.inbox_path).unwrap()
                    .write_all(b"\xff\n").unwrap();
            };
            if corrupt_prefix { write_corruption(); }
            let snapshot = link.inbox_snapshot();
            assert_eq!(snapshot.packets, vec![packet]);
            if !corrupt_prefix { write_corruption(); }
            let original = std::fs::read(&link.0.inbox_path).unwrap();
            assert!(link.retain_inbox_snapshot(snapshot, &Default::default()).is_err());
            assert_eq!(std::fs::read(&link.0.inbox_path).unwrap(), original);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn cleanup_clock_keeps_conversations_created_after_confirmation_on_a_skewed_peer() {
        let confirmed = 100_000;
        let late_heartbeat = CleanupClock { peer_sent: 95_000, here_received: 110_050 };
        assert_eq!(late_heartbeat.cutoff(confirmed), 84_950);
        assert!(late_heartbeat.cutoff(confirmed) < 86_000, "chat created one second after confirmation");

        let early_heartbeat = CleanupClock { peer_sent: 114_000, here_received: 99_050 };
        assert_eq!(early_heartbeat.cutoff(confirmed), 114_950);
        assert!(early_heartbeat.cutoff(confirmed) < 116_000, "chat created one second after confirmation");
    }

    pub(super) fn node(dir: &Path, name: &str) -> (Link, Arc<Mutex<Vec<PeerPacket>>>) {
        let got = Arc::new(Mutex::new(Vec::new()));
        let sink = got.clone();
        let handler: Handler = Arc::new(move |p: &PeerPacket| {
            sink.lock().unwrap().push(p.clone());
            Ok(())
        });
        (Link::open(&dir.join(name), free_port(), handler).unwrap(), got)
    }

    pub(super) async fn wait_for(mut f: impl FnMut() -> bool) -> bool {
        for _ in 0..200 {
            if f() {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        false
    }

    #[test]
    fn only_the_current_connected_session_can_prove_route_traffic() {
        let (tx, _rx) = mpsc::unbounded_channel();
        let mut state = PeerState {
            tx: Some(tx),
            generation: 2,
            last_seen_ms: 100,
            ..PeerState::default()
        };
        assert!(!state.record_packet(1, 110));
        assert_eq!((state.packets_in, state.last_seen_ms), (0, 100));
        assert!(state.record_packet(2, 120));
        assert_eq!((state.packets_in, state.last_seen_ms), (1, 120));
        state.tx = None;
        assert!(!state.record_packet(2, 130));
        assert_eq!((state.packets_in, state.last_seen_ms), (1, 120));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_stress_test_switches_through_every_route_and_reports_each() {
        let dir = std::env::temp_dir().join(format!("link-stress-{}", uuid::Uuid::new_v4()));
        let (host, _) = node(&dir, "host");
        let (joiner, _) = node(&dir, "joiner");
        let code = host.begin_pairing().unwrap();
        let good = format!("127.0.0.1:{}", host.0.port);
        joiner.join(&good, &code.code).await.unwrap();
        assert!(wait_for(|| joiner.status().peers.first().is_some_and(|p| p.connected)).await, "session comes up");
        // One route that works and one that is down (nothing listens there).
        let dead = format!("127.0.0.1:{}", free_port());
        joiner.0.cfg.lock().unwrap().peers[0].addrs = vec![good.clone(), dead.clone()];
        // A startup test holding the guard blocks a second diagnostic on the same device.
        let running = joiner.0.stress_test_lock.lock().await;
        assert_eq!(
            joiner.stress_test(None, &[]).await.unwrap_err(),
            "A communication stress test is already running"
        );
        drop(running);
        let host_id = host.status().node_id;
        let previous_session = joiner.0.peers.lock().unwrap()[&host_id].session_cancel.clone().unwrap();
        let reports = joiner.stress_test(None, &[]).await.unwrap();
        assert!(previous_session.is_cancelled(), "the replaced session stops writing immediately");
        assert_eq!(reports.len(), 1);
        let r = &reports[0];
        assert_eq!(r.routes.len(), 2);
        assert!(r.routes[0].ok && r.routes[0].addr == good, "{:?}", r.routes[0]);
        assert!(r.routes[0].detail.contains("traffic confirmed"));
        assert!(r.routes[0].local_addr.unwrap().ip().is_loopback());
        assert_eq!(r.routes[1].local_addr, None);
        assert_eq!(r.routes[1].local_interface, None);
        assert!(!r.routes[1].ok && r.routes[1].addr == dead, "{:?}", r.routes[1]);
        let restored = r.restored.as_ref().expect("reconnect attempted");
        assert!(restored.ok, "{}", restored.detail);
        assert_eq!(restored.addr, good, "back on the working route");
        assert!(restored.ms.is_some(), "reconnect timing captured");
        assert!(wait_for(|| joiner.status().peers[0].connected).await);
        let note = r.summary("requested");
        assert!(note.contains("1 of 2 configured endpoints carried authenticated traffic") && note.contains("✓ Loopback") && note.contains("✗ Loopback"), "{note}");
        host.stop();
        joiner.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn startup_stress_stays_on_ip_and_cannot_replace_a_native_session() {
        let dir = std::env::temp_dir().join(format!("link-startup-stress-{}", uuid::Uuid::new_v4()));
        let (host, _) = node(&dir, "host");
        let (client, _) = node(&dir, "client");
        struct Cleanup { host: Link, client: Link, dir: PathBuf }
        impl Drop for Cleanup {
            fn drop(&mut self) {
                self.host.stop();
                self.client.stop();
                let _ = std::fs::remove_dir_all(&self.dir);
            }
        }
        let _cleanup = Cleanup { host: host.clone(), client: client.clone(), dir: dir.clone() };
        let code = host.begin_pairing().unwrap();
        let ip = format!("127.0.0.1:{}", host.0.port);
        client.join(&ip, &code.code).await.unwrap();
        let host_id = host.me().0;
        assert!(wait_for(|| client.status().peers[0].connected).await);
        let native = "rfcomm://020000000001".to_string();
        client.0.cfg.lock().unwrap().peers[0].addrs = vec![native.clone(), ip.clone()];
        let addresses = client.peer(&host_id).unwrap().addrs;
        assert_eq!(StressOrigin::StartupIpOnly.eligible_routes(&addresses), vec![ip.clone()]);
        assert!(StressOrigin::Manual.eligible_routes(&addresses).contains(&native));

        // The actual unattended path tests and restores TCP even though a
        // native endpoint is saved. No Bluetooth API is needed by this fixture.
        let reports = client.startup_stress_test().await.unwrap();
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].routes.len(), 1);
        assert!(reports[0].routes[0].ok, "{reports:?}");
        assert_eq!(reports[0].routes[0].addr, ip);
        assert!(reports[0].restored.as_ref().is_some_and(|route| route.ok && route.addr == ip));

        // The TCP policy phase above is genuine. Isolate the controlled
        // publication race below from both ordinary reconnect supervisors:
        // cancelling their parents also fences any already queued auto-dial.
        host.stop();
        client.stop();
        let running = CancellationToken::new();
        *client.0.running.lock().unwrap() = Some(running.clone());
        // Keep only a live placeholder for registering the startup owner.
        // Actual late TCP/native publication still uses production session().
        let (tx, _current_tcp) = mpsc::unbounded_channel();
        {
            let mut states = client.0.peers.lock().unwrap();
            let state = states.get_mut(&host_id).unwrap();
            state.tx = Some(tx);
            state.session_cancel = Some(running.child_token());
        }
        let startup = client.startup_stress_scope(&host_id, &running).unwrap();
        let startup_token = startup.stop.as_ref().clone();
        // Pause a TCP session just before publication, as if its startup
        // authentication completed while a native route was becoming active.
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let held = TcpStream::connect(listener.local_addr().unwrap()).await.unwrap();
        let (socket, _) = listener.accept().await.unwrap();
        let LinkConnection { stream, evidence } = LinkConnection::tcp(socket).unwrap();
        let route = evidence.remote_endpoint();
        let (read, write) = tokio::io::split(stream);
        let peer = client.peer(&host_id).unwrap();
        let key = peer_key(&peer).unwrap();
        let owner = client.clone();
        let (release, paused) = oneshot::channel();
        let queued_tcp = tokio::spawn(async move {
            // An earlier assertion dropping the sender is teardown, not an
            // independent fixture panic or a reason to publish a session.
            if paused.await.is_ok() {
                owner.session(peer, key, BufReader::new(read), write, route, evidence, None, startup_token, None).await;
            }
        });
        let native_token = running.child_token();
        let (receiving, sending) = memory_session(&host, &client, native_token.clone()).await;
        let published = wait_for(|| client.0.peers.lock().unwrap().get(&host_id).is_some_and(|state|
            state.tx.is_some() && matches!(state.route_evidence.as_ref(), Some(RouteEvidence::BluetoothRfcomm { .. })))).await;
        let (observed_generation, connected) = {
            let states = client.0.peers.lock().unwrap();
            let state = &states[&host_id];
            (state.generation, state.tx.is_some())
        };
        assert!(published, "Controlled native publication failed: generation={observed_generation}, connected={connected}, sender_finished={}, receiver_finished={}", sending.is_finished(), receiving.is_finished());
        assert!(startup.stop.is_cancelled(), "Native publication preempts only the startup child");
        let (generation, native_session) = {
            let peers = client.0.peers.lock().unwrap();
            (peers[&host_id].generation, peers[&host_id].session_cancel.clone().unwrap())
        };
        assert!(client.startup_stress_test().await.unwrap().is_empty(), "A live native route is left alone");
        release.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(2), queued_tcp).await.unwrap().unwrap();
        drop(startup);
        let final_generation = client.0.peers.lock().unwrap()[&host_id].generation;
        assert_eq!(final_generation, generation);
        assert!(!native_session.is_cancelled(), "Neither late TCP publication nor startup restoration replaces native");
        native_token.cancel();
        tokio::time::timeout(Duration::from_secs(2), sending).await.unwrap().unwrap();
        tokio::time::timeout(Duration::from_secs(2), receiving).await.unwrap().unwrap().unwrap();
        drop(held);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_scoped_stress_test_leaves_other_peers_on_their_sessions() {
        let dir = std::env::temp_dir().join(format!("link-scoped-stress-{}", uuid::Uuid::new_v4()));
        let (host, _) = node(&dir, "host");
        let (selected, _) = node(&dir, "selected");
        let (other, _) = node(&dir, "other");
        let address = format!("127.0.0.1:{}", host.0.port);
        for peer in [&selected, &other] {
            let code = host.begin_pairing().unwrap();
            peer.join(&address, &code.code).await.unwrap();
        }
        let selected_id = selected.status().node_id;
        let other_id = other.status().node_id;
        assert!(wait_for(|| host.connected_peer_ids().len() == 2).await);
        let (selected_before, other_before) = {
            let peers = host.0.peers.lock().unwrap();
            (peers[&selected_id].generation, peers[&other_id].generation)
        };
        assert_eq!(host.stress_test(Some("missing"), &[]).await.unwrap_err(), "Linked computer not found");
        let source: IpAddr = "127.0.0.1".parse().unwrap();
        let reports = host.stress_test(Some(&selected_id), &[source]).await.unwrap();
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].node_id, selected_id);
        assert_eq!(reports[0].routes.len(), 1);
        let route = &reports[0].routes[0];
        assert!(route.ok, "{route:?}");
        assert_eq!(route.requested_source, Some(source));
        assert_eq!(route.local_addr.unwrap().ip(), source);
        assert!(reports[0].restored.as_ref().is_some_and(|route| route.ok), "{reports:?}");
        assert!(reports[0].restored.as_ref().unwrap().requested_source.is_none());
        {
            let peers = host.0.peers.lock().unwrap();
            assert!(peers[&selected_id].generation > selected_before);
            assert_eq!(peers[&other_id].generation, other_before);
            assert!(peers[&other_id].tx.is_some());
        }
        host.stop();
        selected.stop();
        other.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn pairs_with_code_then_delivers_once_and_acks() {
        let dir = std::env::temp_dir().join(format!("link-test-{}", uuid::Uuid::new_v4()));
        let (host, host_got) = node(&dir, "host");
        let (joiner, _) = node(&dir, "joiner");
        let code = host.begin_pairing().unwrap();
        let addr = format!("127.0.0.1:{}", host.0.port);
        let view = joiner.join(&addr, &code.code).await.unwrap();
        assert_eq!(view.node_id, host.status().node_id);
        assert!(wait_for(|| host.status().peers.len() == 1).await, "host remembers the joiner");
        // The code is single-use.
        assert!(host.status().pairing_code_expires_ms.is_none());
        // Both sides hold the same key.
        assert_eq!(host.0.cfg.lock().unwrap().peers[0].key, joiner.0.cfg.lock().unwrap().peers[0].key);

        assert!(wait_for(|| joiner.status().peers[0].connected && host.status().peers[0].connected).await, "session comes up");
        let names: std::collections::HashSet<_> = if_addrs::get_if_addrs()
            .unwrap_or_default()
            .into_iter()
            .filter(|interface| interface.ip().to_canonical() == std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST))
            .map(|interface| interface.name)
            .collect();
        let expected = (names.len() == 1).then(|| names.into_iter().next().unwrap());
        assert_eq!(host.status().peers[0].local_interface, expected);
        assert_eq!(joiner.status().peers[0].local_interface, expected);
        let id = joiner.send(PacketKind::Chat, json!({ "text": "hello from the PC" })).unwrap();
        assert!(wait_for(|| host_got.lock().unwrap().len() == 1).await);
        assert_eq!(host_got.lock().unwrap()[0].id, id);
        assert_eq!(host.inbox().len(), 1, "stored durably");
        assert!(wait_for(|| joiner.status().peers[0].queued == 0).await, "acknowledged");

        // Drop the session; a re-sent duplicate is acknowledged but not delivered twice.
        assert_eq!(host.connected_peer_ids(), vec![host.status().peers[0].node_id.clone()]);
        let dup = host_got.lock().unwrap()[0].clone();
        joiner.0.peers.lock().unwrap().get_mut(&view.node_id).unwrap().outbox.push_back(dup);
        joiner.stop();
        assert!(wait_for(|| !host.status().peers[0].connected).await, "host notices the drop");
        assert!(host.connected_peer_ids().is_empty());
        let disconnected = &host.status().peers[0];
        assert_eq!(disconnected.local_interface, None);
        assert_eq!(disconnected.rtt_ms, None);
        let report = host.test_peer(&disconnected.node_id, None).await.unwrap();
        assert!(!report.connected);
        assert_eq!(report.active_route, None);
        assert_eq!(report.rtt_ms, None);
        joiner.start();
        assert!(wait_for(|| joiner.status().peers[0].connected && joiner.status().peers[0].queued == 0).await, "reconnects and drains");
        assert_eq!(host_got.lock().unwrap().len(), 1);
        assert_eq!(host.inbox().len(), 1);
        host.stop();
        joiner.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn queued_chat_is_delivered_once_over_an_alternate_route() {
        let dir = std::env::temp_dir().join(format!("link-alternate-{}", uuid::Uuid::new_v4()));
        let (host, received) = node(&dir, "host");
        let (joiner, _) = node(&dir, "joiner");
        // Give the joiner the first dial so the host cannot bypass the test proxy.
        {
            let mut host_cfg = host.0.cfg.lock().unwrap();
            let mut joiner_cfg = joiner.0.cfg.lock().unwrap();
            if host_cfg.node_id < joiner_cfg.node_id {
                std::mem::swap(&mut host_cfg.node_id, &mut joiner_cfg.node_id);
            }
        }
        let direct = format!("127.0.0.1:{}", host.0.port);
        let code = host.begin_pairing().unwrap();
        joiner.join(&direct, &code.code).await.unwrap();
        assert!(wait_for(|| joiner.status().peers[0].connected).await);
        // Keep the listener available for the proxy without a competing reverse dial.
        host.0.cfg.lock().unwrap().peers[0].addrs.clear();
        joiner.stop();
        assert!(wait_for(|| !host.status().peers[0].connected).await);

        let id = joiner.send(PacketKind::Chat, json!({ "text": "queued during route change" })).unwrap();
        assert_eq!(joiner.status().peers[0].queued, 1);

        // A second loopback endpoint forwards the same authenticated peer session.
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let alternate = listener.local_addr().unwrap().to_string();
        let proxy = tokio::spawn(async move {
            while let Ok((mut inbound, _)) = listener.accept().await {
                let Ok(mut outbound) = TcpStream::connect(&direct).await else { continue };
                let _ = tokio::io::copy_bidirectional(&mut inbound, &mut outbound).await;
            }
        });
        let unavailable = tokio::net::TcpSocket::new_v4().unwrap();
        unavailable.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        joiner.0.cfg.lock().unwrap().peers[0].addrs =
            vec![unavailable.local_addr().unwrap().to_string(), alternate.clone()];
        joiner.start();
        assert!(wait_for(|| {
            let status = joiner.status();
            let peer = &status.peers[0];
            peer.route.as_deref() == Some(alternate.as_str()) && peer.queued == 0
        }).await, "the alternate route drains the queue");
        assert_eq!(received.lock().unwrap().iter().map(|packet| packet.id.as_str()).collect::<Vec<_>>(), [id.as_str()]);
        assert_eq!(host.inbox().len(), 1);

        joiner.stop();
        proxy.abort();
        host.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn authenticated_discovery_restores_a_peer_with_a_stale_saved_route() {
        check_rediscovery(false).await;
    }

    #[tokio::test]
    async fn authenticated_ipv6_discovery_delivers_chat_after_ipv4_loss() {
        if std::net::TcpListener::bind("[::1]:0").is_err() {
            eprintln!("IPv6 loopback unavailable");
            return;
        }
        check_rediscovery(true).await;
    }

    async fn check_rediscovery(ipv6: bool) {
        let dir = std::env::temp_dir().join(format!("link-discovery-{}", uuid::Uuid::new_v4()));
        let (host, received) = node(&dir, "host");
        let (joiner, _) = node(&dir, "joiner");
        let (host_id, host_name) = host.me();
        let (joiner_id, joiner_name) = joiner.me();
        let direct = if ipv6 {
            format!("[::1]:{}", host.0.port)
        } else {
            format!("127.0.0.1:{}", host.0.port)
        };
        let stale = format!("127.0.0.2:{}", host.0.port);
        let shared = hex(&random_test_key());

        host.remember(Peer {
            node_id: joiner_id,
            name: joiner_name,
            key: shared.clone(),
            addrs: Vec::new(),
        }).unwrap();
        joiner.remember(Peer {
            node_id: host_id.clone(),
            name: host_name,
            key: shared,
            addrs: vec![stale],
        }).unwrap();

        host.start();
        if ipv6 {
            let listener = bind_ipv6_listener(host.0.port).unwrap();
            let token = host.0.running.lock().unwrap().clone().unwrap();
            tokio::spawn(host.clone().listen(listener, token));
        }
        joiner.start();

        let id = joiner.send(PacketKind::Chat, json!({"text": "queued during discovery"})).unwrap();
        assert_eq!(joiner.status().peers[0].queued, 1);

        *joiner.0.test_discovery_hints.lock().unwrap() = Some(vec![direct.clone()]);
        joiner.0.wake_dial.notify_one();

        assert!(wait_for(|| {
            joiner.status().peers.first().is_some_and(|peer| {
                peer.connected && peer.route.as_deref() == Some(direct.as_str()) && peer.queued == 0
            }) && received.lock().unwrap().iter().any(|packet| packet.id == id)
        }).await);

        let saved: LinkConfig = serde_json::from_slice(
            &std::fs::read(&joiner.0.cfg_path).unwrap()
        ).unwrap();
        assert!(saved.peers.iter().find(|peer| peer.node_id == host_id)
            .unwrap().addrs.contains(&direct));
        assert_eq!(received.lock().unwrap().iter().filter(|packet| packet.id == id).count(), 1);

        joiner.stop();
        host.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn two_active_route_losses_redial_without_restarting_peerlink() {
        let dir = std::env::temp_dir().join(format!("link-live-failover-{}", uuid::Uuid::new_v4()));
        let (host, received) = node(&dir, "host");
        let (joiner, _) = node(&dir, "joiner");
        // Give the joiner the first dial so the host cannot bypass the test proxy.
        {
            let mut host_cfg = host.0.cfg.lock().unwrap();
            let mut joiner_cfg = joiner.0.cfg.lock().unwrap();
            if host_cfg.node_id < joiner_cfg.node_id {
                std::mem::swap(&mut host_cfg.node_id, &mut joiner_cfg.node_id);
            }
        }
        let direct = format!("127.0.0.1:{}", host.0.port);
        let code = host.begin_pairing().unwrap();

        // Three proxies give one peer independent TCP endpoints inside loopback.
        let mut routes = Vec::new();
        let mut proxies = Vec::new();
        for _ in 0..3 {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            routes.push(listener.local_addr().unwrap().to_string());
            let direct = direct.clone();
            proxies.push(tokio::spawn(async move {
                while let Ok((mut incoming, _)) = listener.accept().await {
                    let Ok(mut outgoing) = TcpStream::connect(&direct).await else { break };
                    let _ = tokio::io::copy_bidirectional(&mut incoming, &mut outgoing).await;
                }
            }));
        }

        joiner.join(&routes[0], &code.code).await.unwrap();
        assert!(wait_for(|| joiner.status().peers[0].route.as_deref() == Some(routes[0].as_str())).await);
        host.0.cfg.lock().unwrap().peers[0].addrs.clear();
        let mut expected = Vec::new();
        for (failed, backup) in routes.windows(2).enumerate() {
            proxies[failed].abort();
            assert!(wait_for(|| !joiner.status().peers[0].connected).await);

            let id = joiner.send(PacketKind::Chat, json!({ "text": format!("during route loss {failed}") })).unwrap();
            assert_eq!(joiner.status().peers[0].queued, 1);
            expected.push(id);

            // Introduce the next route with the test message already queued.
            joiner.0.cfg.lock().unwrap().peers[0].addrs = routes[..=failed + 1].to_vec();
            joiner.0.wake_dial.notify_one();
            assert!(wait_for(|| {
                let status = joiner.status();
                let peer = &status.peers[0];
                peer.route.as_deref() == Some(backup[1].as_str()) && peer.queued == 0
            }).await, "route {} carries traffic after loss {failed}", backup[1]);
            assert_eq!(
                received.lock().unwrap().iter().map(|packet| packet.id.clone()).collect::<Vec<_>>(),
                expected
            );
            assert_eq!(host.inbox().len(), expected.len());
        }
        joiner.stop();
        host.stop();
        proxies[2].abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn session_writes_finish_or_release_the_connection_when_stalled() {
        let (mut writer, _reader) = tokio::io::duplex(1);
        let token = CancellationToken::new();
        assert!(!write_session_frame(&mut writer, "frame".into(), &token, Duration::from_millis(40)).await);
        token.cancel();
        assert!(!write_session_frame(&mut writer, "frame".into(), &token, Duration::from_secs(1)).await);

        let (mut writer, reader) = tokio::io::duplex(1);
        let receive = tokio::spawn(async move { read_line(&mut BufReader::new(reader)).await });
        assert!(write_session_frame(&mut writer, "frame".into(), &CancellationToken::new(), Duration::from_secs(1)).await);
        assert_eq!(receive.await.unwrap().unwrap(), "frame");
    }

    #[tokio::test]
    async fn a_blocked_outgoing_write_does_not_block_incoming_messages() {
        use std::pin::Pin;
        use std::task::{Context, Poll};
        use tokio::io::{DuplexStream, ReadBuf};
        // Observe a genuine pending partial write without requiring a separate wake for every
        // byte. On loaded runners, a one-byte pipe can let the unchanged session idle watchdog
        // close the connection while this ordering test is still driving the transport.
        const PATIENCE: Duration = Duration::from_secs(30);
        struct ObservedWrite {
            stream: DuplexStream,
            blocked: Arc<Notify>,
            partial: bool,
        }
        impl AsyncRead for ObservedWrite {
            fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
                Pin::new(&mut self.get_mut().stream).poll_read(cx, buf)
            }
        }
        impl AsyncWrite for ObservedWrite {
            fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<std::io::Result<usize>> {
                let this = self.get_mut();
                let result = Pin::new(&mut this.stream).poll_write(cx, buf);
                match &result {
                    Poll::Ready(Ok(n)) => this.partial = *n > 0 && *n < buf.len(),
                    Poll::Pending if this.partial => this.blocked.notify_one(),
                    _ => {}
                }
                result
            }
            fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
                Pin::new(&mut self.get_mut().stream).poll_flush(cx)
            }
            fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
                Pin::new(&mut self.get_mut().stream).poll_shutdown(cx)
            }
        }

        let dir = std::env::temp_dir().join(format!("link-duplex-{}", uuid::Uuid::new_v4()));
        let (local, received) = node(&dir, "local");
        let (remote, _) = node(&dir, "remote");
        trust_memory_pair(&local, &remote);
        let (local_id, _) = local.me();
        let (remote_id, _) = remote.me();
        let peer = local.peer(&remote_id).unwrap();
        let key = peer_key(&peer).unwrap();
        let outbound = local.send(PacketKind::Chat, json!({"text": "queued message"})).unwrap();
        let inbound = PeerPacket::signed(
            &remote_id, now_ms(), PacketKind::Chat, 1, json!({"text": "incoming message"}), &key,
        ).unwrap();
        let line = seal(&remote_id, &key, &inbound).unwrap() + "\n";

        let (stream, mut remote_stream) = tokio::io::duplex(64);
        let blocked = Arc::new(Notify::new());
        let stream: LinkStream = Box::new(ObservedWrite {
            stream, blocked: blocked.clone(), partial: false,
        });
        let (read, write) = tokio::io::split(stream);
        let evidence = memory_evidence("020000000001", "020000000002");
        let token = CancellationToken::new();
        let session_token = token.clone();
        let session_key = key.clone();
        let running = tokio::spawn(async move {
            local.session(
                peer, session_key, BufReader::new(read), write, evidence.remote_endpoint(),
                evidence, None, session_token, None,
            ).await
        });
        // Do not consume any outbound bytes until we observe a partial write actually pending.
        tokio::time::timeout(PATIENCE, blocked.notified()).await.unwrap();
        tokio::time::timeout(PATIENCE, remote_stream.write_all(line.as_bytes()))
            .await.unwrap().unwrap();
        let delivered = tokio::time::timeout(PATIENCE, async {
            while received.lock().unwrap().is_empty() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }).await.is_ok();
        let resumed = delivered && tokio::time::timeout(PATIENCE, async {
            let mut reader = BufReader::new(remote_stream);
            let mut got_outbound = false;
            let mut got_ack = false;
            while !got_outbound || !got_ack {
                let Wire::Sealed { from, n, c } = read_wire(&mut reader).await.unwrap() else {
                    panic!("expected an authenticated session frame");
                };
                assert_eq!(from, local_id);
                let packet = open(&from, &key, &n, &c).unwrap();
                got_outbound |= packet.id == outbound;
                got_ack |= packet.kind == PacketKind::Acknowledgement
                    && packet.payload["ack"].as_str() == Some(inbound.id.as_str());
            }
        }).await.is_ok();

        token.cancel();
        running.await.unwrap();
        let _ = std::fs::remove_dir_all(dir);
        assert!(delivered, "the authenticated message must be delivered while the write is blocked");
        assert!(resumed, "the partial write must resume and acknowledge the incoming message");
        assert_eq!(*received.lock().unwrap(), vec![inbound]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn redial_waits_for_the_pending_peer_handshake() {
        let dir = std::env::temp_dir().join(format!("link-single-dial-{}", uuid::Uuid::new_v4()));
        let (host, _) = node(&dir, "host");
        let (joiner, _) = node(&dir, "joiner");
        let direct = format!("127.0.0.1:{}", host.0.port);
        let code = host.begin_pairing().unwrap();
        joiner.join(&direct, &code.code).await.unwrap();
        joiner.stop();
        host.stop();
        let stalled = TcpListener::bind("127.0.0.1:0").await.unwrap();
        joiner.0.cfg.lock().unwrap().peers[0].addrs = vec![stalled.local_addr().unwrap().to_string()];
        joiner.start();

        let (first, _) = tokio::time::timeout(Duration::from_secs(8), stalled.accept()).await.unwrap().unwrap();
        assert!(tokio::time::timeout(Duration::from_secs(2), stalled.accept()).await.is_err());
        drop(first);
        assert!(tokio::time::timeout(Duration::from_secs(6), stalled.accept()).await.unwrap().is_ok());

        joiner.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn dial_tries_another_endpoint_after_a_failed_handshake() {
        let dir = std::env::temp_dir().join(format!("link-auth-fallback-{}", uuid::Uuid::new_v4()));
        let (host, _) = node(&dir, "host");
        let (joiner, _) = node(&dir, "joiner");
        let direct = format!("127.0.0.1:{}", host.0.port);
        let code = host.begin_pairing().unwrap();
        joiner.join(&direct, &code.code).await.unwrap();
        joiner.stop();
        assert!(wait_for(|| !host.status().peers[0].connected).await);
        host.0.cfg.lock().unwrap().peers[0].addrs.clear();
        let peer = joiner.0.cfg.lock().unwrap().peers[0].clone();

        let broken = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let first = broken.local_addr().unwrap().to_string();
        let backup = tokio::net::TcpSocket::new_v4().unwrap();
        backup.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let second = backup.local_addr().unwrap().to_string();
        let proxy = tokio::spawn(async move {
            let (untrusted, _) = broken.accept().await.unwrap();
            // Only expose the backup after the first TCP connection had time to win.
            tokio::time::sleep(Duration::from_millis(100)).await;
            let backup = backup.listen(4).unwrap();
            drop(untrusted);
            let (mut incoming, _) = backup.accept().await.unwrap();
            let mut outgoing = TcpStream::connect(direct).await.unwrap();
            let _ = tokio::io::copy_bidirectional(&mut incoming, &mut outgoing).await;
        });

        let token = CancellationToken::new();
        let dial = {
            let me = joiner.clone();
            let token = token.clone();
            let routes = [first, second.clone()];
            tokio::spawn(async move { me.dial_on(peer, &routes, None, token, None).await })
        };
        assert!(wait_for(|| joiner.status().peers[0].route.as_deref() == Some(second.as_str())).await);
        token.cancel();
        dial.await.unwrap().unwrap();
        proxy.abort();
        host.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn wrong_codes_fail_and_burn_the_code_after_three() {
        let dir = std::env::temp_dir().join(format!("link-test-{}", uuid::Uuid::new_v4()));
        let (host, _) = node(&dir, "host");
        let (joiner, _) = node(&dir, "joiner");
        let code = host.begin_pairing().unwrap();
        let wrong = if code.code == "000000" { "111111" } else { "000000" };
        let addr = format!("127.0.0.1:{}", host.0.port);
        for _ in 0..3 {
            assert!(joiner.join(&addr, wrong).await.is_err());
        }
        assert!(joiner.join(&addr, &code.code).await.is_err(), "code is gone after 3 misses");
        assert!(host.status().peers.is_empty() && joiner.status().peers.is_empty());
        host.stop();
        joiner.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hmac_sha256_matches_an_independent_implementation_and_existing_seal_key() {
        let seed = random_test_key();
        let mut long_key = seed.repeat(5);
        long_key.truncate(131);
        for key in [seed[..20].to_vec(), seed[..4].to_vec(), long_key] {
            let message = random_test_key();
            assert_eq!(hmac(&key, &message), reference_hmac_sha256(&key, &message));
        }
        let key = random_test_key();
        assert_eq!(seal_key(&key), reference_hmac_sha256(&key, b"consilium-link-seal-v1"));
    }

    #[test]
    fn sealed_frames_reject_tampering_and_wrong_keys() {
        let key = random_test_key();
        let p = PeerPacket::signed("node-a", now_ms(), PacketKind::Chat, 1, json!({"text": "hi"}), &key).unwrap();
        let Wire::Sealed { from, n, c } = serde_json::from_str(&seal("node-a", &key, &p).unwrap()).unwrap() else { panic!() };
        assert_eq!(open(&from, &key, &n, &c).unwrap(), p);
        assert!(open("node-b", &key, &n, &c).is_err());
        assert!(open(&from, &random_test_key(), &n, &c).is_err());
        let mut bad = c.clone();
        bad.replace_range(0..2, if &c[0..2] == "00" { "01" } else { "00" });
        assert!(open(&from, &key, &n, &bad).is_err());
        for bad_nonce in [String::new(), n[..n.len() - 2].to_string(), format!("{n}{n}"), format!("g{}", &n[1..])] {
            assert_eq!(open(&from, &key, &bad_nonce, &c).unwrap_err(), "bad frame nonce");
        }
        assert_eq!(with_port("192.168.1.5", PORT), "192.168.1.5:8470");
        assert_eq!(with_port("pc.local:9000", PORT), "pc.local:9000");
        assert_eq!(with_port("fe80::1%7", PORT), "[fe80::1%7]:8470");
    }

    #[test]
    fn routes_are_limited_to_private_networks() {
        for ok in ["192.168.1.5", "10.0.0.2", "172.20.1.1", "100.101.102.103", "127.0.0.1", "169.254.1.1", "fd7a:115c::1", "fe80::1"] {
            assert!(route_ip_allowed(ok.parse().unwrap()), "{ok}");
        }
        for bad in ["8.8.8.8", "169.254.169.254", "100.128.0.1", "0.0.0.0", "224.0.0.1", "2001:db8::1"] {
            assert!(!route_ip_allowed(bad.parse().unwrap()), "{bad}");
        }
        assert!(route_socket_allowed("[fe80::1%7]:8470".parse().unwrap()));
        assert!(!route_socket_allowed("[fe80::1]:8470".parse().unwrap()));
    }

    #[test]
    fn vpn_exit_interfaces_are_not_mesh_routes_or_local_discovery() {
        let lan: IpAddr = "10.20.30.4".parse().unwrap();
        let tailscale: IpAddr = "100.87.1.4".parse().unwrap();
        assert!(mesh_route_interface_identity("Ethernet", lan));
        assert!(direct_lan_interface_identity("Ethernet", lan));
        assert!(mesh_route_interface_identity("tailscale0", tailscale));
        assert!(!direct_lan_interface_identity("tailscale0", tailscale));

        for name in ["ProtonVPN", "pvpn-killswitch"] {
            assert!(!mesh_route_interface_identity(name, lan), "{name}");
            assert!(!direct_lan_interface_identity(name, lan), "{name}");
        }
        assert!(!mesh_route_interface_identity("ProtonVPN", tailscale));
        for name in ["utun4", "tun0", "tap12"] {
            assert!(mesh_route_interface_identity(name, lan), "{name}");
            assert!(!direct_lan_interface_identity(name, lan), "{name}");
        }
        // A macOS Tailscale Network Extension may also be surfaced as utunN. Its CGNAT address
        // remains a usable authenticated route, but is never used for multicast discovery.
        assert!(mesh_route_interface_identity("utun7", tailscale));
        assert!(!direct_lan_interface_identity("utun7", tailscale));
        // Generic WireGuard can be an intentional mesh route even when it uses 10/8. Only its
        // mDNS/subnet scan is suppressed; RFC1918 by itself is never treated as Proton VPN.
        assert!(mesh_route_interface_identity("wg0", lan));
        assert!(!direct_lan_interface_identity("wg0", lan));
    }

    #[test]
    fn local_ipv6_advertisements_are_scoped_and_not_starved_by_ipv4() {
        assert_eq!(
            local_ip_endpoint("fe80::20".parse().unwrap(), Some(7), PORT),
            Some((true, "[fe80::20%7]:8470".into())),
        );
        assert_eq!(local_ip_endpoint("fe80::20".parse().unwrap(), None, PORT), None);
        assert_eq!(
            local_ip_endpoint("fd7a:115c::20".parse().unwrap(), Some(7), PORT),
            Some((true, "[fd7a:115c::20]:8470".into())),
        );
        assert_eq!(
            bounded_ip_endpoints(
                (1..=8).map(|n| format!("192.168.1.{n}:8470")).collect(),
                vec!["[fd7a:115c::20]:8470".into(), "[fe80::20%7]:8470".into()],
                8,
            ),
            vec![
                "192.168.1.1:8470", "[fd7a:115c::20]:8470",
                "192.168.1.2:8470", "[fe80::20%7]:8470",
                "192.168.1.3:8470", "192.168.1.4:8470",
                "192.168.1.5:8470", "192.168.1.6:8470",
            ],
        );
    }

    #[test]
    fn inbox_repairs_an_interrupted_final_record() {
        let dir = std::env::temp_dir().join(format!("link-test-{}", uuid::Uuid::new_v4()));
        let (link, _) = node(&dir, "inbox-repair");
        let key = [9u8; 32];
        let first = PeerPacket::signed("node-peer", now_ms(), PacketKind::Chat, 1, json!({"text": "one"}), &key).unwrap();
        let second = PeerPacket::signed("node-peer", now_ms(), PacketKind::Chat, 2, json!({"text": "two"}), &key).unwrap();
        link.append_inbox(&first).unwrap();
        std::fs::OpenOptions::new().append(true).open(&link.0.inbox_path).unwrap().write_all(b"{\"cut_off\"").unwrap();
        link.append_inbox(&second).unwrap();
        assert_eq!(link.inbox(), vec![first, second]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn overlapping_route_waits_for_the_commit_winner_to_dispatch() {
        let dir = std::env::temp_dir().join(format!("link-pause-{}", uuid::Uuid::new_v4()));
        let (link, got) = node(&dir, "pause");
        let key = random_test_key();
        let packet = |seq: u64| PeerPacket::signed("node-peer", now_ms(), PacketKind::Chat, seq, json!({ "text": seq }), &key).unwrap();
        let (p1, p2) = (packet(1), packet(2));
        let (reached_tx, reached_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        *RECEIVE_PAUSE.lock().unwrap() = Some((&*link.0 as *const _ as usize, reached_tx, release_rx));
        // Route A wins P1's commit and is held just before dispatch.
        let route_a = {
            let (link, p1, key) = (link.clone(), p1.clone(), key.clone());
            std::thread::spawn(move || {
                let (tx, _rx) = mpsc::unbounded_channel();
                link.receive("node-me", &key, "node-peer", 1, p1, &tx);
            })
        };
        reached_rx.recv_timeout(Duration::from_secs(10)).expect("route A reached the pause after committing P1");
        // The commit winner must still hold the receive-order lock here.
        let held = matches!(link.0.receive_order.try_lock(), Err(std::sync::TryLockError::WouldBlock));
        // Route B delivers P1 (now a duplicate) and then P2 while route A is still held.
        let route_b = {
            let (link, key) = (link.clone(), key.clone());
            std::thread::spawn(move || {
                let (tx, _rx) = mpsc::unbounded_channel();
                link.receive("node-me", &key, "node-peer", 1, p1, &tx);
                link.receive("node-me", &key, "node-peer", 1, p2, &tx);
            })
        };
        std::thread::sleep(Duration::from_millis(300));
        let _ = release_tx.send(());
        route_a.join().unwrap();
        route_b.join().unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while got.lock().unwrap().len() < 2 && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(Duration::from_millis(200));
        *RECEIVE_PAUSE.lock().unwrap() = None;
        assert!(held, "the commit winner must hold receive_order until it has dispatched");
        let seqs: Vec<u64> = got.lock().unwrap().iter().map(|p| p.seq).collect();
        assert_eq!(seqs, vec![1, 2], "an overlapping route must not dispatch P2 before the commit winner dispatches P1");
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn overlapping_routes_dispatch_each_packet_once_in_send_order() {
        let dir = std::env::temp_dir().join(format!("link-order-{}", uuid::Uuid::new_v4()));
        let (link, got) = node(&dir, "order");
        let key = random_test_key();
        let packets: Vec<PeerPacket> = (1..=200u64)
            .map(|seq| PeerPacket::signed("node-peer", now_ms(), PacketKind::Chat, seq, json!({ "text": seq }), &key).unwrap())
            .collect();
        // Two live routes (say Ethernet and Wi-Fi) deliver the same stream at the same time.
        let routes: Vec<_> = (0..2)
            .map(|_| {
                let (link, packets, key) = (link.clone(), packets.clone(), key.clone());
                std::thread::spawn(move || {
                    let (tx, _rx) = mpsc::unbounded_channel();
                    for p in packets {
                        link.receive("node-me", &key, "node-peer", 1, p, &tx);
                    }
                })
            })
            .collect();
        for route in routes {
            route.join().unwrap();
        }
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while got.lock().unwrap().len() < packets.len() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(Duration::from_millis(200));
        let seqs: Vec<u64> = got.lock().unwrap().iter().map(|p| p.seq).collect();
        assert_eq!(seqs, (1..=200u64).collect::<Vec<_>>(), "each packet reaches the handler once, in send order");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn targeted_packet_queues_only_for_its_recipient() {
        let dir = std::env::temp_dir().join(format!("link-target-{}", uuid::Uuid::new_v4()));
        let (host, _) = node(&dir, "host");
        let requester = "node-requester000000";
        let bystander = "node-bystander000000";
        for id in [requester, bystander] {
            host.remember(Peer {
                node_id: id.into(),
                name: id.into(),
                key: hex(&[42; 32]),
                addrs: vec![],
            }).unwrap();
        }
        host.send_to(requester, PacketKind::Chat, json!({ "kind": "resources" })).unwrap();
        let status = host.status();
        assert_eq!(status.peers.iter().find(|peer| peer.node_id == requester).unwrap().queued, 1);
        assert_eq!(status.peers.iter().find(|peer| peer.node_id == bystander).unwrap().queued, 0);
        let scan = json!({ "kind": "resources_request" });
        assert!(host.send_connected(PacketKind::Chat, scan.clone()).is_err());
        let (tx, mut receiver) = mpsc::unbounded_channel();
        host.0.peers.lock().unwrap().get_mut(requester).unwrap().tx = Some(tx);
        host.send_connected(PacketKind::Chat, scan).unwrap();
        assert!(receiver.try_recv().is_ok(), "connected peer received the request");
        assert!(host.send_connected_to(bystander, PacketKind::Chat, json!({ "kind": "model_request" })).is_err());
        host.send_connected_to(requester, PacketKind::Chat, json!({ "kind": "model_request" })).unwrap();
        assert!(receiver.try_recv().is_ok(), "only the selected connected peer received model work");
        let status = host.status();
        assert_eq!(status.peers.iter().find(|peer| peer.node_id == requester).unwrap().queued, 3);
        assert_eq!(status.peers.iter().find(|peer| peer.node_id == bystander).unwrap().queued, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn linked_search_is_delivered_once_without_persisting_queries_or_passages() {
        let dir = std::env::temp_dir().join(format!("link-search-{}", uuid::Uuid::new_v4()));
        let (host, received) = node(&dir, "host");
        let other = "node-search-peer";
        let key = random_test_key();
        host.remember(Peer {
            node_id: other.into(), name: "Peer".into(), key: hex(&key), addrs: vec![],
        }).unwrap();
        let (tx, mut wire) = mpsc::unbounded_channel();
        host.0.peers.lock().unwrap().entry(other.into()).or_default().tx = Some(tx);
        let (ack, mut acknowledgements) = mpsc::unbounded_channel();
        let me = host.me().0;
        for (seq, kind, text) in [
            (1, crate::peer_library::REQUEST_KIND, "private question"),
            (2, crate::peer_library::RESPONSE_KIND, "private passage"),
        ] {
            let payload = json!({"kind": kind, "text": text});
            host.send_connected_to(other, PacketKind::Chat, payload.clone()).unwrap();
            let Wire::Sealed { from, n, c } = serde_json::from_str(&wire.try_recv().unwrap()).unwrap() else { panic!("sealed search") };
            assert_eq!(open(&from, &key, &n, &c).unwrap().payload, payload);
            let inbound = PeerPacket::signed(other, now_ms(), PacketKind::Chat, seq, payload, &key).unwrap();
            for _ in 0..2 {
                host.receive(&me, &key, other, 1, inbound.clone(), &ack);
                assert!(acknowledgements.try_recv().is_ok(), "duplicates also need an ack");
            }
        }
        assert!(wait_for(|| received.lock().unwrap().len() == 2).await);
        assert!(host.inbox().is_empty(), "no search replay after restart");
        // A later save of a mixed queue must not leak the still-unacknowledged searches.
        let chat = json!({"kind": "message", "text": "keep this chat"});
        let id = host.send_to(other, PacketKind::Chat, chat.clone()).unwrap();
        assert_eq!(host.0.peers.lock().unwrap()[other].outbox.len(), 3);
        let saved: HashMap<String, Vec<PeerPacket>> =
            serde_json::from_slice(&std::fs::read(&host.0.outbox_path).unwrap()).unwrap();
        assert_eq!(saved[other].len(), 1);
        assert_eq!(saved[other][0].id, id);
        let incoming = PeerPacket::signed(other, now_ms(), PacketKind::Chat, 4, chat, &key).unwrap();
        host.receive(&me, &key, other, 1, incoming.clone(), &ack);
        assert!(wait_for(|| received.lock().unwrap().len() == 3).await);
        assert_eq!(host.inbox(), vec![incoming]);
        for path in [&host.0.outbox_path, &host.0.inbox_path] {
            assert!(!std::fs::read_to_string(path).unwrap().contains("private "));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn linked_search_retries_only_under_its_original_pairing() {
        let me = "node-search-sender";
        let key = random_test_key();
        let mut state = PeerState::default();
        for kind in [crate::peer_library::REQUEST_KIND, crate::peer_library::RESPONSE_KIND, "message"] {
            let packet = PeerPacket::signed(me, now_ms(), PacketKind::Chat, 1, json!({"kind": kind}), &key).unwrap();
            state.outbox.push_back(packet);
        }
        let (tx, mut wire) = mpsc::unbounded_channel();
        state.fill_window(me, &key, &tx);
        assert_eq!(wire.len(), 3, "the same connected peer can retry all three");
        while wire.try_recv().is_ok() {}
        state.in_flight.clear();
        state.fill_window(me, &random_test_key(), &tx);
        assert_eq!(wire.len(), 1);
        assert_eq!(state.outbox.len(), 1);
        assert_eq!(state.outbox[0].payload["kind"], "message");
    }

    #[test]
    fn legacy_search_records_are_skipped_without_losing_queued_chat() {
        let dir = std::env::temp_dir().join(format!("link-old-search-{}", uuid::Uuid::new_v4()));
        let (host, _) = node(&dir, "host");
        let other = "node-search-peer";
        let key = random_test_key();
        host.remember(Peer {
            node_id: other.into(), name: "Peer".into(), key: hex(&key), addrs: vec![],
        }).unwrap();
        let mixed = |sender: &str| {
            [crate::peer_library::REQUEST_KIND, "message", crate::peer_library::RESPONSE_KIND]
                .into_iter().map(|kind| PeerPacket::signed(sender, now_ms(), PacketKind::Chat, 1,
                    json!({"kind": kind, "text": "fixture"}), &key).unwrap()).collect::<Vec<_>>()
        };
        let outgoing = mixed(&host.me().0);
        let incoming = mixed(other);
        let old_queue = serde_json::to_vec(&HashMap::from([(other, &outgoing)])).unwrap();
        std::fs::write(&host.0.outbox_path, &old_queue).unwrap();
        for packet in &incoming {
            crate::saved::append_line(&host.0.inbox_path, &serde_json::to_vec(packet).unwrap()).unwrap();
        }
        let old_inbox = std::fs::read(&host.0.inbox_path).unwrap();
        drop(host);
        let (reopened, _) = node(&dir, "host");
        assert_eq!(reopened.0.peers.lock().unwrap()[other].outbox, VecDeque::from([outgoing[1].clone()]));
        let snapshot = reopened.inbox_snapshot();
        assert_eq!(snapshot.packets, vec![incoming[1].clone()]);
        assert_eq!(std::fs::read(&reopened.0.inbox_path).unwrap(), old_inbox);
        assert_eq!(std::fs::read(&reopened.0.outbox_path).unwrap(), old_queue);
        // The next successful save and normal replay compaction perform the rewrite.
        reopened.flush_outbox(other);
        let saved: HashMap<String, Vec<PeerPacket>> =
            serde_json::from_slice(&std::fs::read(&reopened.0.outbox_path).unwrap()).unwrap();
        assert_eq!(saved[other], vec![outgoing[1].clone()]);
        let failed = std::collections::HashSet::from([incoming[1].id.clone()]);
        assert_eq!(reopened.retain_inbox_snapshot(snapshot, &failed).unwrap(), 1);
        assert_eq!(std::fs::read_to_string(&reopened.0.inbox_path).unwrap(),
            format!("{}\n", serde_json::to_string(&incoming[1]).unwrap()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn voice_frames_are_scoped_to_current_supported_session_and_not_persisted() {
        let dir = std::env::temp_dir().join(format!("link-voice-{}", uuid::Uuid::new_v4()));
        let (host, received) = node(&dir, "voice-host");
        let requester = "node-voice-requester";
        let key = random_test_key();
        host.remember(Peer {
            node_id: requester.into(), name: "Requester".into(), key: hex(&key), addrs: vec![],
        }).unwrap();
        host.0.cfg.lock().unwrap().enabled = true;
        let payload = json!({"type":"cancel","request_id":uuid::Uuid::new_v4().to_string()});
        assert!(host.send_voice_frame(requester, 3, payload.clone()).is_err());
        assert!(host.send_to(requester, PacketKind::Voice, payload.clone()).is_err());
        let (tx, mut output) = mpsc::unbounded_channel();
        {
            let mut peers = host.0.peers.lock().unwrap();
            let peer = peers.entry(requester.to_string()).or_default();
            peer.generation = 3;
            peer.tx = Some(tx);
        }
        assert!(host.send_voice_frame(requester, 3, payload.clone()).is_err(), "older peer");
        host.0.peers.lock().unwrap().get_mut(requester).unwrap().supports_voice_frames = true;
        assert!(host.send_voice_frame(requester, 2, payload.clone()).is_err(), "stale session");
        host.send_voice_frame(requester, 3, payload.clone()).unwrap();
        let line = output.try_recv().unwrap();
        let Wire::Sealed { from, n, c } = serde_json::from_str(&line).unwrap() else { panic!("sealed voice") };
        let sent = open(&from, &key, &n, &c).unwrap();
        assert_eq!(sent.kind, PacketKind::Voice);
        assert_eq!(sent.payload, payload);
        assert_eq!(host.0.peers.lock().unwrap()[requester].outbox.len(), 0);
        let (ack, mut acknowledgement) = mpsc::unbounded_channel();
        let inbound = PeerPacket::signed(requester, now_ms(), PacketKind::Voice, 1, payload, &key).unwrap();
        host.receive(&from, &key, requester, 3, inbound, &ack);
        assert!(host.inbox().is_empty());
        assert!(received.lock().unwrap().is_empty(), "audio/control do not enter chat delivery");
        assert!(acknowledgement.try_recv().is_err(), "no reliable acknowledgement");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn stalled_pairing_releases_the_code_and_queue_survives_restart() {
        let dir = std::env::temp_dir().join(format!("link-test-{}", uuid::Uuid::new_v4()));
        let (host, _) = node(&dir, "host");
        let code = host.begin_pairing().unwrap();
        // A stranger starts pairing, then goes silent.
        let mut stall = TcpStream::connect(("127.0.0.1", host.0.port)).await.unwrap();
        let (_, mine) = Spake2::<Ed25519Group>::start_symmetric(&Password::new(b"000000"), &Identity::new(PAIR_ID));
        let start = serde_json::to_string(&Wire::PairStart { node_id: "node-stranger00000000".into(), name: "x".into(), port: 1, spake: hex(&mine) }).unwrap();
        stall.write_all(format!("{start}\n").as_bytes()).await.unwrap();
        assert!(wait_for(|| host.0.pending.lock().unwrap().as_ref().is_some_and(|p| p.busy)).await, "stranger holds the code");
        tokio::time::sleep(PAIR_TIMEOUT + Duration::from_millis(500)).await;
        assert!(host.0.pending.lock().unwrap().as_ref().is_some_and(|p| !p.busy), "timeout frees it");
        drop(stall);

        // The real computer then pairs, and a message queued while offline survives a restart.
        let (joiner, _) = node(&dir, "joiner");
        joiner.join(&format!("127.0.0.1:{}", host.0.port), &code.code).await.unwrap();
        host.stop();
        joiner.stop();
        let id = joiner.send(PacketKind::Chat, json!({ "text": "queued" })).unwrap();
        let port = joiner.0.port;
        drop(joiner);
        let reopened = Link::open(&dir.join("joiner"), port, Arc::new(|_: &PeerPacket| Ok(()))).unwrap();
        assert_eq!(reopened.status().peers[0].queued, 1);
        assert_eq!(reopened.0.peers.lock().unwrap().values().next().unwrap().outbox[0].id, id);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn peer_test_report_evaluates_routes_and_handshake() {
        let dir = std::env::temp_dir().join(format!("link-test-{}", uuid::Uuid::new_v4()));
        let (host, _) = node(&dir, "host-test");
        let code = host.begin_pairing().unwrap();
        let (joiner, _) = node(&dir, "joiner-test");
        joiner.join(&format!("127.0.0.1:{}", host.0.port), &code.code).await.unwrap();

        let joiner_id = joiner.0.cfg.lock().unwrap().node_id.clone();
        assert!(wait_for(|| host.status().peers[0].connected && joiner.status().peers[0].connected).await);
        let unavailable = tokio::net::TcpSocket::new_v4().unwrap();
        unavailable.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let unreachable = unavailable.local_addr().unwrap().to_string();
        let reachable = format!("127.0.0.1:{}", joiner.0.port);
        let other_service = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let unauthenticated = other_service.local_addr().unwrap().to_string();
        let listener = tokio::spawn(async move { drop(other_service.accept().await); });
        host.0.cfg.lock().unwrap().peers[0].addrs = vec![unreachable.clone(), reachable.clone(), unauthenticated.clone()];
        let host_session = host.0.peers.lock().unwrap()[&joiner_id].generation;
        let host_id = host.status().node_id;
        let joiner_session = joiner.0.peers.lock().unwrap()[&host_id].generation;
        let loopback = "127.0.0.1".parse().unwrap();
        let report = host.test_peer(&joiner_id, Some(loopback)).await.unwrap();
        listener.abort();
        assert_eq!(report.name, joiner.0.cfg.lock().unwrap().name);
        assert!(report.handshake_ok);
        assert_eq!(report.routes.len(), 3);
        // An authenticated heartbeat may put the peer's working address first.
        let route = |addr: &str| report.routes.iter().find(|route| route.addr == addr).unwrap();
        let unreachable = route(&unreachable);
        let reachable = route(&reachable);
        let unauthenticated = route(&unauthenticated);
        assert!(!unreachable.reachable && reachable.reachable && unauthenticated.reachable);
        assert_eq!(unreachable.authenticated_ms, None);
        assert!(reachable.authenticated_ms.unwrap() >= reachable.rtt_ms.unwrap());
        assert_eq!(unauthenticated.authenticated_ms, None);
        assert!(unauthenticated.status.contains("peer authentication unconfirmed"));
        assert_eq!(host.0.peers.lock().unwrap()[&joiner_id].generation, host_session);
        assert_eq!(joiner.0.peers.lock().unwrap()[&host_id].generation, joiner_session);
        assert_eq!(unreachable.local_ip, None);
        assert_eq!(unreachable.local_interface, None);
        let source = report.source.as_ref().unwrap();
        assert_eq!(source.address, loopback);
        assert_eq!(reachable.local_ip, Some(loopback));
        assert_eq!(reachable.local_interface, interface_name(&if_addrs::get_if_addrs().unwrap_or_default(), loopback));
        assert_eq!(reachable.local_interface.as_deref(), Some(source.interface.as_str()));
        assert!(host.test_peer(&joiner_id, Some("198.51.100.1".parse().unwrap())).await.unwrap_err()
            .contains("selected source address"));

        host.stop();
        joiner.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn paired_computers_exchange_lan_notes_only_after_advertising_support() {
        let dir = std::env::temp_dir().join(format!("link-lan-notes-{}", uuid::Uuid::new_v4()));
        let (host, _) = node(&dir, "host");
        let (joiner, received) = node(&dir, "joiner");
        assert!(crate::peer_sync::send_lan_note(&host, "unknown", "note").is_err());
        let code = host.begin_pairing().unwrap();
        joiner.join(&format!("127.0.0.1:{}", host.0.port), &code.code).await.unwrap();
        let recipient = joiner.status().node_id;
        assert!(wait_for(|| host.status().peers.iter().any(|peer| peer.supports_lan_notes)).await);
        assert!(crate::peer_sync::send_lan_note(&host, &recipient, &"x".repeat(1001)).is_err());
        let id = crate::peer_sync::send_lan_note(&host, &recipient, "Coffee ready.").unwrap();
        assert!(wait_for(|| received.lock().unwrap().iter().any(|packet| {
            packet.id == id && packet.payload["kind"] == "lan_note" && packet.payload["text"] == "Coffee ready."
        })).await);
        host.stop();
        joiner.stop();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn authenticated_payload_paths_report_overlap_without_replacing_session() {
        let dir = std::env::temp_dir().join(format!("link-transfer-{}", uuid::Uuid::new_v4()));
        let (host, _) = node(&dir, "host");
        let (joiner, _) = node(&dir, "joiner");
        let code = host.begin_pairing().unwrap();
        joiner.join(&format!("127.0.0.1:{}", host.0.port), &code.code).await.unwrap();
        assert!(wait_for(|| host.status().peers[0].connected && joiner.status().peers[0].connected).await);
        let joiner_id = joiner.status().node_id;
        let generation = host.0.peers.lock().unwrap()[&joiner_id].generation;
        let peer = host.peer(&joiner_id).unwrap();
        let key = peer_key(&peer).unwrap();
        let dest = format!("127.0.0.1:{}", joiner.0.port);
        let address = "127.0.0.1".parse().unwrap();
        let source = validate_probe_source(&if_addrs::get_if_addrs().unwrap(), address).unwrap();
        // Run the wire protocol on loopback. The public trial requires distinct interfaces and IPs.
        let (a, b, c) = tokio::join!(
            host.transfer_path(&peer, &key, Some(source.clone()), dest.clone()),
            host.transfer_path(&peer, &key, Some(source.clone()), dest.clone()),
            host.transfer_path(&peer, &key, Some(source), dest.clone()),
        );
        let mut paths = [a, b, c];
        for path in &paths {
            assert!(path.error.is_none(), "{:?}", path.error);
            assert_eq!(path.receipts.iter().map(|receipt| receipt.bytes).sum::<usize>(), 32 * 1024);
            assert!(path.receipts.iter().all(|receipt| receipt.receiver_ip == Some(address) && receipt.sha256.len() == 64));
            assert!(path.receipts.iter().all(|receipt| receipt.receiver_interface.as_deref() == Some(path.source.as_ref().unwrap().interface.as_str())));
        }
        assert!(transfer_overlap(&paths).is_some());
        assert!(!distinct_receiver_interfaces(&paths), "loopback samples share the same receiving adapter");
        for (index, path) in paths.iter_mut().enumerate() {
            for receipt in &mut path.receipts {
                receipt.receiver_interface = Some(format!("adapter-{index}"));
                receipt.route_evidence = None; // Older peers supplied names without typed transport evidence.
            }
        }
        assert!(distinct_receiver_interfaces(&paths));
        paths[1].receipts[0].receiver_interface = None;
        assert!(!distinct_receiver_interfaces(&paths));
        paths[0].receipts.pop();
        assert_eq!(transfer_overlap(&paths), None);
        let duplicate = || TransferPath { source: Some(address), endpoint: dest.clone() };
        assert!(host.transfer_trial(&joiner_id, vec![duplicate(), duplicate()]).await.unwrap_err()
            .contains("different local adapter"));
        let stub = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let stub_endpoint = stub.local_addr().unwrap().to_string();
        let close = tokio::spawn(async move { drop(stub.accept().await.unwrap()); });
        let unavailable = host.transfer_path(&peer, &key, paths[0].source.clone(), stub_endpoint).await;
        close.await.unwrap();
        assert!(unavailable.receipts.is_empty());
        assert!(unavailable.error.as_deref().unwrap().starts_with("Sample 1 of 4: Could not read the peer challenge"));
        assert_eq!(host.0.peers.lock().unwrap()[&joiner_id].generation, generation);
        let evidence = paths[0].route_evidence.as_ref().unwrap();
        assert!(transfer_receipt("a", evidence).is_err());
        assert!(transfer_receipt(&"g".repeat(TRIAL_CHUNK_BYTES), evidence).is_err());
        host.stop();
        joiner.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn three_endpoint_probes_overlap_without_replacing_the_peer_session() {
        let dir = std::env::temp_dir().join(format!("link-probe-overlap-{}", uuid::Uuid::new_v4()));
        let (host, _) = node(&dir, "host");
        let (joiner, received) = node(&dir, "joiner");
        let host_addr = format!("127.0.0.1:{}", host.0.port);
        let code = host.begin_pairing().unwrap();
        joiner.join(&host_addr, &code.code).await.unwrap();
        assert!(wait_for(|| host.status().peers[0].connected && joiner.status().peers[0].connected).await);

        let joiner_addr = format!("127.0.0.1:{}", joiner.0.port);
        let ready = Arc::new(tokio::sync::Barrier::new(3));
        let mut routes = Vec::new();
        let mut proxies = tokio::task::JoinSet::new();
        for _ in 0..3 {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            routes.push(listener.local_addr().unwrap().to_string());
            let (ready, target) = (ready.clone(), joiner_addr.clone());
            proxies.spawn(async move {
                let (mut client, _) = listener.accept().await.unwrap();
                let mut peer = TcpStream::connect(target).await.unwrap();
                let mut from_peer = BufReader::new(&mut peer);
                write_wire(&mut client, &read_wire(&mut from_peer).await.unwrap()).await.unwrap();
                let request = read_wire(&mut BufReader::new(&mut client)).await.unwrap();
                // Hold all three encrypted requests before forwarding any to the recipient.
                ready.wait().await;
                write_wire(from_peer.get_mut(), &request).await.unwrap();
                let reply = read_wire(&mut from_peer).await.unwrap();
                write_wire(&mut client, &reply).await.unwrap();
            });
        }
        let joiner_id = joiner.status().node_id;
        let generation = host.0.peers.lock().unwrap()[&joiner_id].generation;
        let host_id = host.status().node_id;
        let remote_generation = joiner.0.peers.lock().unwrap()[&host_id].generation;
        host.0.cfg.lock().unwrap().peers[0].addrs = routes;
        let report = host.test_peer(&joiner_id, None).await.unwrap();
        assert_eq!(report.routes.len(), 3);
        assert!(report.routes.iter().all(|route| route.authenticated_ms.is_some()), "{report:?}");
        while let Some(result) = proxies.join_next().await {
            result.unwrap();
        }
        assert_eq!(host.0.peers.lock().unwrap()[&joiner_id].generation, generation);
        assert_eq!(joiner.0.peers.lock().unwrap()[&host_id].generation, remote_generation);
        let packet = host.send(PacketKind::Chat, json!({ "text": "after the probes" })).unwrap();
        assert!(wait_for(|| host.status().peers[0].queued == 0).await);
        assert_eq!(received.lock().unwrap().iter().map(|item| item.id.as_str()).collect::<Vec<_>>(), [packet.as_str()]);

        host.stop();
        joiner.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_ai_handshake_test_waits_for_a_new_report_on_the_existing_session() {
        let dir = std::env::temp_dir().join(format!("link-ai-check-{}", uuid::Uuid::new_v4()));
        let (host, _) = node(&dir, "host");
        let (joiner, _) = node(&dir, "joiner");
        let code = host.begin_pairing().unwrap();
        joiner.join(&format!("127.0.0.1:{}", host.0.port), &code.code).await.unwrap();
        let joiner_id = joiner.status().node_id;
        assert!(wait_for(|| host.status().peers[0].connected && joiner.status().peers[0].connected).await);
        let (generation, reports) = {
            let states = host.0.peers.lock().unwrap();
            (states[&joiner_id].generation, states[&joiner_id].ai_reports)
        };
        assert!(host.test_ai_handshake(&joiner_id).await.is_ok());
        {
            let states = host.0.peers.lock().unwrap();
            assert_eq!(states[&joiner_id].generation, generation);
            assert!(states[&joiner_id].ai_reports > reports);
        }
        let endpoint = format!("127.0.0.1:{}", joiner.0.port);
        let host_generation = host.0.peers.lock().unwrap()[&joiner_id].generation;
        let joiner_generation = joiner.0.peers.lock().unwrap()[&host.me().0].generation;
        // A separately running data trial owns this lock. The isolated status
        // control must still answer without acquiring it or switching routes.
        let _data_trial = host.0.stress_test_lock.lock().await;
        let selected = host.test_ai_handshake_selected(&joiner_id, Some(&endpoint), Some("127.0.0.1".parse().unwrap())).await.unwrap();
        assert_eq!(selected.route, endpoint);
        assert!(matches!(selected.route_evidence, Some(RouteEvidence::Tcp { .. })));
        assert_eq!(selected.route_evidence.as_ref().and_then(RouteEvidence::local_addr).unwrap().ip(), "127.0.0.1".parse::<IpAddr>().unwrap());
        assert!(selected.restored.is_none(), "The primary session must never need restoration");
        assert_eq!(host.0.peers.lock().unwrap()[&joiner_id].generation, host_generation);
        assert_eq!(joiner.0.peers.lock().unwrap()[&host.me().0].generation, joiner_generation);
        assert!(host.test_ai_handshake_selected(&joiner_id, Some("rfcomm://020000000099"), None).await.is_err());
        assert!(host.test_ai_handshake_selected(&joiner_id, Some(&endpoint), Some("198.51.100.20".parse().unwrap())).await.is_err());
        host.stop();
        assert_eq!(host.test_ai_handshake(&joiner_id).await.unwrap_err(), "The linked computer is offline");
        joiner.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn failover_routes_can_be_added_and_refreshed() {
        let dir = std::env::temp_dir().join(format!("link-test-{}", uuid::Uuid::new_v4()));
        let (host, _) = node(&dir, "host-failover");
        let code = host.begin_pairing().unwrap();
        let (joiner, _) = node(&dir, "joiner-failover");
        joiner.join(&format!("127.0.0.1:{}", host.0.port), &code.code).await.unwrap();

        let joiner_id = joiner.0.cfg.lock().unwrap().node_id.clone();
        let routes = host.add_peer_route(&joiner_id, "192.168.1.200:8470").unwrap();
        assert!(routes.contains(&"192.168.1.200:8470".to_string()));

        // Invalid or public IP refused
        assert!(host.add_peer_route(&joiner_id, "8.8.8.8:8470").is_err());

        // Refresh routes succeeds
        let refreshed = host.refresh_routes(&joiner_id).unwrap();
        assert!(refreshed.contains(&"192.168.1.200:8470".to_string()));

        host.stop();
        joiner.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod rejection_tests {
    use super::*;

    #[test]
    fn rejections_are_counted_and_logged_once_per_reason_per_session() {
        let mut s = PeerState { generation: 7, ..Default::default() };
        assert!(s.record_rejection(7, "peer packet timestamp is too far in the future", 60_000));
        assert!(!s.record_rejection(7, "peer packet timestamp is too far in the future", 60_001));
        assert!(s.record_rejection(7, "peer packet authentication failed", 0));
        assert_eq!(s.rejected, 3);
        assert_eq!(s.clock_gap_ms, Some(0));
        s.generation = 8;
        assert!(s.record_rejection(8, "peer packet authentication failed", 5), "a new session logs again");
        assert_eq!(s.rejected, 4);
    }

    #[test]
    fn a_stale_session_cannot_record_rejections() {
        let mut s = PeerState { generation: 2, ..Default::default() };
        assert!(!s.record_rejection(1, "peer packet is outside the freshness window", -400_000));
        assert_eq!(s.rejected, 0);
        assert_eq!(s.clock_gap_ms, None);
    }
}

#[cfg(test)]
mod window_tests {
    use super::*;

    /// A fresh random 32-byte key per run (same construction as `tests::random_test_key`).
    fn window_test_key() -> Vec<u8> {
        uuid::Uuid::new_v4().as_bytes().iter().chain(uuid::Uuid::new_v4().as_bytes()).copied().collect()
    }

    #[test]
    fn send_window_caps_in_flight_and_refills_in_order() {
        let key = window_test_key();
        let mut s = PeerState::default();
        for seq in 1..=100u64 {
            s.outbox.push_back(
                PeerPacket::signed("mac-host", now_ms(), PacketKind::Chat, seq, json!({ "seq": seq }), &key).unwrap(),
            );
        }
        let (tx, mut rx) = mpsc::unbounded_channel::<String>();
        s.fill_window("win-host", &key, &tx);
        let mut sent = 0;
        while rx.try_recv().is_ok() { sent += 1; }
        assert_eq!(sent, SEND_WINDOW);
        assert_eq!(s.in_flight.len(), SEND_WINDOW);
        // Acking the oldest frees one slot; the next unsent packet (seq 65) goes out, nothing more.
        let first = s.outbox.pop_front().unwrap();
        assert!(s.in_flight.remove(&first.id));
        s.fill_window("win-host", &key, &tx);
        assert!(rx.try_recv().is_ok());
        assert!(rx.try_recv().is_err());
        let next = s.outbox.iter().find(|p| p.seq == 65).unwrap();
        assert!(s.in_flight.contains(&next.id));
        assert_eq!(s.in_flight.len(), SEND_WINDOW);
    }

    #[test]
    fn replacing_a_pairing_drops_only_old_bound_controls_from_the_saved_outbox() {
        let dir = std::env::temp_dir().join(format!("link-control-repair-{}", uuid::Uuid::new_v4()));
        let link_dir = dir.join("node-host");
        let link = Link::open(&link_dir, 0, Arc::new(|_| Ok(()))).unwrap();
        let remote = "node-peer";
        let old_key = window_test_key();
        let new_key = window_test_key();
        let make_peer = |key: &[u8]| Peer { node_id: remote.into(), name: "Peer".into(), key: hex(key), addrs: vec![] };
        link.remember(make_peer(&old_key)).unwrap();
        link.0.cfg.lock().unwrap().enabled = true;
        let original = link.pairing_binding(remote).unwrap();
        let bound = ["linked_ai_switch_v1", "linked_ai_switch_outcome_v1", "process_action_request_v1",
            "process_action_response_v1", "conversation_cleanup_v1", "conversation_cleanup_receipt_v1"];
        for kind in bound {
            link.send_bound_chat(remote, &original, json!({"kind": kind}), false).unwrap();
        }
        link.send_to(remote, PacketKind::Chat, json!({"kind": "message", "text": "retain historical chat"})).unwrap();
        // Repair directly, preserving the saved queue as Link::remember does in production.
        link.remember(make_peer(&new_key)).unwrap();
        let replacement = link.pairing_binding(remote).unwrap();
        assert_ne!(replacement, original);
        assert!(link.with_current_pairing::<()>(remote, &original, || panic!("stale pair admitted action")).is_none());
        assert_eq!(link.with_current_pairing(remote, &replacement, || 7), Some(7));
        assert!(link.send_bound_chat(remote, &original, json!({"kind": "linked_ai_switch_v1"}), false).is_err());
        link.send_bound_chat(remote, &replacement, json!({"kind": "linked_ai_switch_v1", "fresh": true}), false).unwrap();
        drop(link);
        let link = Link::open(&link_dir, 0, Arc::new(|_| Ok(()))).unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let local = link.node_id();
        {
            let mut peers = link.0.peers.lock().unwrap();
            let state = peers.get_mut(remote).unwrap();
            assert_eq!(state.outbox.len(), 8, "all old/new durable frames survived restart before admission");
            state.fill_window(&local, &new_key, &tx);
            assert_eq!(state.outbox.len(), 2);
            assert_eq!(state.outbox[0].payload["kind"], "message");
            assert_eq!(state.outbox[1].payload["fresh"], true);
            assert!(state.outbox_dirty);
        }
        assert!(rx.try_recv().is_ok());
        assert!(rx.try_recv().is_ok());
        assert!(rx.try_recv().is_err());
        link.flush_outbox(remote);
        let saved: HashMap<String, Vec<PeerPacket>> = serde_json::from_slice(&std::fs::read(link_dir.join("outbox.json")).unwrap()).unwrap();
        assert_eq!(saved[remote].len(), 2, "pruned frames are removed durably");
        drop(link);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_new_session_drops_only_stale_chat_sync_frames() {
        let key = window_test_key();
        let mut s = PeerState::default();
        let payloads = [
            json!({ "kind": "chat_sync_request", "conversation": "c", "request": "r1" }),
            json!({ "kind": "message", "text": "keep me" }),
            json!({ "kind": "chat_sync_probe", "conversation": "c" }),
            json!({ "kind": "chat_sync_ack", "conversation": "c" }),
            json!({ "kind": "chat_sync_page", "conversation": "c" }),
            json!({ "kind": "network_tasks_v2" }),
        ];
        for (seq, payload) in payloads.into_iter().enumerate() {
            s.outbox.push_back(PeerPacket::signed("mac-host", now_ms(), PacketKind::Chat, seq as u64, payload, &key).unwrap());
        }
        assert_eq!(s.drop_stale_reconcile_frames(), 4);
        let kept: Vec<_> = s.outbox.iter().map(|p| p.payload["kind"].as_str().unwrap().to_string()).collect();
        assert_eq!(kept, ["message", "network_tasks_v2"]);
        assert!(s.outbox_dirty, "the trimmed queue is saved on the next beat");
        s.outbox_dirty = false;
        assert_eq!(s.drop_stale_reconcile_frames(), 0);
        assert!(!s.outbox_dirty);
    }
}
