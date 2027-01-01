//! Carries the conversation over Signal, both ways, once Signal setup is verified.
//!
//! Consilium creates Signal groups on the linked account: "Consilium" for the whole council and
//! "Consilium · <AI>" for each member, so the human can message one AI on its own. What the human
//! types in those groups on their phone becomes their message in the newest
//! conversation; "Approve" or "Deny" answers a single pending REQUEST. Each AI's message is sent
//! back to the group it was asked from, and Consilium's own notes go to the council group.
//!
//! Only messages from the linked account itself are accepted (Signal delivers what the human
//! sends from their phone to this linked device as a "sync" message), and only in Consilium's own
//! groups. Other chats and other people are ignored.
//! A launch directive from the verified primary phone can request local desktop
//! confirmation only. It never becomes a council prompt or fetches attachments.

use crate::bridge::{self, BridgeConfig, ResolvedSignalAction};
use crate::engine::Engine;
use crate::store::Event;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{atomic::{AtomicBool, Ordering}, mpsc, Arc};
use std::time::{Duration, Instant};

#[path = "signal_subscriber.rs"]
pub(crate) mod subscriber;

/// Longest text sent in one Signal message; longer replies are cut with a pointer to Consilium.
const MAX_OUT: usize = 3500;
const RECEIPT_TIMEOUT: Duration = Duration::from_secs(5);

/// Ready-made messages sent to the phone, so the human always hears back, even when something
/// goes wrong before any AI answers.
pub mod notice {
    /// Sent as soon as the Signal listener accepts a message for the conversation.
    pub const RECEIVED: &str = "Consilium: Message received from Signal.";
    /// Sent when a phone "Approve" or "Deny" answered a pending request.
    pub const DECISION: &str = "Consilium: Decision received and passed to the AI that asked.";
    pub const LAUNCH_PENDING: &str =
        "Consilium: Waiting for confirmation on the computer. Nothing has opened yet.";
    pub const LAUNCH_FAILED: &str =
        "Consilium: Could not request a launch. Check the target and send the command alone from your primary phone.";
    /// No AI in the council can take the message right now.
    pub const NO_AI: &str =
        "Consilium: Message received, but no AI can answer right now (all are out of usage or none are in the council). It's saved in the chat and will be answered once one is back.";
    /// The message couldn't be added to the conversation.
    pub const NOT_POSTED: &str =
        "Consilium: Sorry, your message couldn't be added to the chat. Please send it again, or open Consilium on the computer.";
    /// There is no conversation to post into.
    pub const NO_CONVERSATION: &str =
        "Consilium: Your message arrived. Open a conversation owned by this computer in Consilium, then send it again.";
    /// Signal reconnected after Consilium started or restarted.
    pub const BACK_ONLINE: &str =
        "Consilium: Back online. Messages you send here reach the council again.";
    /// A message was too long for Signal and was cut.
    pub const CUT: &str = "\n… (the rest is in Consilium)";
}

/// Where a phone message came from.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Origin {
    /// The Consilium council group.
    Council,
    /// One AI's own group.
    Agent(String),
}

/// A message the human sent from their phone.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Incoming {
    pub origin: Origin,
    pub text: String,
    pub timestamp: u64,
    /// Files sent with the message (pictures, documents), still on Signal's side.
    pub files: Vec<RemoteFile>,
    /// The configured Signal group it was sent in.
    pub group: String,
}

/// A file attached to a phone message, fetched from signal-cli with `getAttachment`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RemoteFile {
    pub id: String,
    pub name: String,
}

/// Most files taken from one phone message.
const MAX_FILES: usize = 10;

/// A file name for a Signal attachment: its own name, or one made from its type.
fn attachment_name(a: &Value, id: &str) -> String {
    if let Some(n) = a.get("filename").and_then(Value::as_str).map(str::trim).filter(|n| !n.is_empty()) {
        return n.to_string();
    }
    let ext = match a.get("contentType").and_then(Value::as_str).unwrap_or("") {
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/heic" => "heic",
        "application/pdf" => "pdf",
        "text/plain" => "txt",
        "video/mp4" => "mp4",
        "audio/aac" => "aac",
        "audio/mpeg" => "mp3",
        _ => "bin",
    };
    let short: String = id.chars().filter(char::is_ascii_alphanumeric).take(8).collect();
    format!("signal-{short}.{ext}")
}

/// Decodes standard base64 (as signal-cli returns attachment data); None if it isn't valid.
fn decode_base64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let (mut acc, mut bits) = (0u32, 0u32);
    let mut symbols = 0usize;
    let mut padding = 0usize;
    for c in s.bytes() {
        if matches!(c, b'\n' | b'\r' | b' ') {
            continue;
        }
        if c == b'=' {
            if symbols % 4 < 2 || padding >= 4 - symbols % 4 {
                return None;
            }
            padding += 1;
            continue;
        }
        if padding != 0 {
            return None;
        }
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        symbols += 1;
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    // Valid unpadded tails are accepted; unused tail bits must be zero.
    if symbols % 4 == 1
        || acc != 0
        || (padding != 0 && !(symbols + padding).is_multiple_of(4))
    {
        return None;
    }
    Some(out)
}

enum IncomingAttachmentFailure {
    Download(String),
    Storage(String),
    TooLarge(String),
}

fn attachment_failure_detail(position: usize, failure: &IncomingAttachmentFailure) -> String {
    let message = match failure {
        IncomingAttachmentFailure::Download(_) => {
            "Signal download failed; try resending this attachment.".to_string()
        }
        IncomingAttachmentFailure::Storage(_) => {
            "Local attachment storage failed; check Consilium's data-directory permissions and free space."
                .to_string()
        }
        IncomingAttachmentFailure::TooLarge(_) => format!(
            "Attachment exceeds Consilium's {} MB limit.",
            crate::attach::MAX_BYTES / (1024 * 1024)
        ),
    };
    format!("- Attachment {position}: {message}")
}

fn collect_incoming_attachments<T>(
    text: &str,
    files: &[RemoteFile],
    mut receive: impl FnMut(&RemoteFile) -> Result<T, IncomingAttachmentFailure>,
) -> (String, Vec<T>) {
    let mut attachments = Vec::new();
    let mut failed = Vec::new();
    for (position, file) in files.iter().take(MAX_FILES).enumerate() {
        match receive(file) {
            Ok(attachment) => attachments.push(attachment),
            Err(failure) => {
                let diagnostic = match &failure {
                    IncomingAttachmentFailure::Download(error)
                    | IncomingAttachmentFailure::Storage(error)
                    | IncomingAttachmentFailure::TooLarge(error) => error,
                };
                eprintln!(
                    "signal chat: attachment {} failed: {diagnostic:?}",
                    position + 1
                );
                failed.push(attachment_failure_detail(position + 1, &failure));
            }
        }
    }
    let mut text = text.to_string();
    if !failed.is_empty() {
        text.push_str(&format!(
            "\n\n({} file(s) sent from the phone could not be added.)\n{}",
            failed.len(),
            failed.join("\n")
        ));
    }
    if files.len() > MAX_FILES {
        text.push_str(&format!(
            "\n\n(Only the first {MAX_FILES} attachments can be processed per message; send the remaining files in another message.)"
        ));
    }
    (text.trim().to_string(), attachments)
}

fn ensure_attachment_size(
    decoded_len: usize,
    max_bytes: u64,
) -> Result<(), IncomingAttachmentFailure> {
    if decoded_len as u64 > max_bytes {
        return Err(IncomingAttachmentFailure::TooLarge(format!(
            "Decoded attachment was {decoded_len} bytes; limit is {max_bytes} bytes"
        )));
    }
    Ok(())
}

/// Downloads one attachment of a phone message from signal-cli.
fn fetch_file(
    cfg: &BridgeConfig,
    group: &str,
    f: &RemoteFile,
) -> Result<Vec<u8>, IncomingAttachmentFailure> {
    let r = call_with_timeout_typed(
        cfg,
        "getAttachment",
        json!({"id": f.id, "groupId": group}),
        Duration::from_secs(30),
    )
    .map_err(|failure| match failure {
        RpcFailure::ResponseTooLarge => IncomingAttachmentFailure::TooLarge(
            "Signal attachment response exceeded its frame limit".into(),
        ),
        RpcFailure::Other(error) => {
            IncomingAttachmentFailure::Download(format!("Signal download failed: {error}"))
        }
    })?;
    let data = r
        .get("data")
        .and_then(Value::as_str)
        .or_else(|| r.as_str())
        .ok_or_else(|| {
            IncomingAttachmentFailure::Download("Signal returned no attachment data".into())
        })?;
    let bytes = decode_base64(data).ok_or_else(|| {
        IncomingAttachmentFailure::Download("Signal returned invalid base64 attachment data".into())
    })?;
    ensure_attachment_size(bytes.len(), crate::attach::MAX_BYTES)?;
    Ok(bytes)
}

/// The envelope of a daemon `receive` notification. A client that sent `subscribeReceive` (as
/// Consilium does, since the daemon runs in manual receive mode) gets it at
/// `params.result.envelope`; a daemon that receives on its own puts it at `params.envelope`.
pub fn receive_envelope(v: &Value) -> Option<&Value> {
    if v.get("method").and_then(Value::as_str) != Some("receive") {
        return None;
    }
    let params = v.get("params")?;
    params.pointer("/result/envelope").or_else(|| params.get("envelope")).filter(|e| e.is_object())
}

/// Reads a daemon `receive` notification. Returns the human's own message when it was sent into
/// one of Consilium's groups; everything else is None.
pub fn parse_incoming(v: &Value, account: &str, groups: &bridge::SignalGroups) -> Option<Incoming> {
    let env = receive_envelope(v)?;
    let from_self = env.get("sourceNumber").and_then(Value::as_str) == Some(account)
        || env.get("source").and_then(Value::as_str) == Some(account);
    if !from_self || account.is_empty() {
        return None;
    }
    let sent = env.pointer("/syncMessage/sentMessage")?;
    let text = sent.get("message").and_then(Value::as_str).unwrap_or("").trim();
    let files: Vec<RemoteFile> = sent
        .get("attachments")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|a| {
                    let id = a.get("id").and_then(Value::as_str)?.to_string();
                    Some(RemoteFile { name: attachment_name(a, &id), id })
                })
                .take(MAX_FILES + 1) // Keep one extra descriptor for the limit notice.
                .collect()
        })
        .unwrap_or_default();
    if text.is_empty() && files.is_empty() {
        return None;
    }
    let timestamp = sent.get("timestamp").and_then(Value::as_u64).unwrap_or(0);
    let group = sent.pointer("/groupInfo/groupId").and_then(Value::as_str).filter(|g| !g.is_empty())?;
    let origin = if group == groups.main {
        Origin::Council
    } else {
        Origin::Agent(groups.agents.iter().find(|(_, id)| id.as_str() == group)?.0.clone())
    };
    Some(Incoming { origin, text: text.chars().take(8000).collect(), timestamp, files, group: group.into() })
}

/// On current signal-cli envelopes, require the verified ACI in addition to the linked number.
/// Older notifications may omit the ACI. Keep those own-account messages and allow ordinary
/// messages from the user's other Signal clients, without accepting our own generated replies.
pub(crate) fn verified_incoming(value: &Value, cfg: &BridgeConfig) -> Option<Incoming> {
    let envelope = receive_envelope(value)?;
    let aci = envelope.get("sourceUuid").and_then(Value::as_str)
        .or_else(|| envelope.get("sourceAci").and_then(Value::as_str));
    if aci.is_some_and(|aci| !cfg.is_sender_allowed(aci)) {
        return None;
    }
    let message = parse_incoming(value, &cfg.account, &cfg.groups)?;
    let primary_phone = envelope.get("sourceDevice").and_then(Value::as_u64) == Some(1);
    if !primary_phone && generated_notice(&message.text) {
        return None;
    }
    Some(message)
}

enum Launch {
    Confirm(String),
    Reject,
}

/// Reserve explicit action directives, leaving ordinary prose such as "launch a new project" alone.
fn launch_command(text: &str) -> Option<Launch> {
    if let ResolvedSignalAction::Launch { target } = bridge::resolve_incoming_message(text, &[], false) {
        return Some(Launch::Confirm(target));
    }
    const PREFIX: &str = "action:launch:";
    let text = text.trim();
    (text.eq_ignore_ascii_case("action:launch") || text.get(..PREFIX.len())
        .is_some_and(|s| s.eq_ignore_ascii_case(PREFIX))).then_some(Launch::Reject)
}

/// Keep launch authority on the live subscription. Serialized watchdog messages
/// carry neither the sender identity nor the primary device assertion.
fn live_incoming(value: &Value, cfg: &BridgeConfig) -> Option<(Incoming, Option<Launch>)> {
    let msg = verified_incoming(value, cfg)?;
    let Some(mut action) = launch_command(&msg.text) else { return Some((msg, None)) };
    let env = receive_envelope(value)?;
    let number = env["sourceNumber"].as_str().or_else(|| env["source"].as_str())?;
    let aci = env["sourceUuid"].as_str().or_else(|| env["sourceAci"].as_str())?;
    if !cfg.enabled || number != cfg.account || !cfg.is_sender_allowed(aci)
        || env["sourceDevice"].as_u64() != Some(1)
        || value.pointer("/params/result/account").and_then(Value::as_str).is_some_and(|account| account != cfg.account)
    {
        return None;
    }
    // Inspect the original envelope. Parsing a chat trims long text and omits
    // malformed file descriptors, which must never turn it into a valid command.
    let sent = env.pointer("/syncMessage/sentMessage")?;
    let files = sent.get("attachments").filter(|files| !files.is_null());
    if msg.timestamp == 0 || sent["message"].as_str()?.trim() != msg.text
        || files.is_some_and(|files| !files.as_array().is_some_and(Vec::is_empty))
    {
        action = Launch::Reject;
    }
    Some((msg, Some(action)))
}

fn launch_receipt(action: Launch, request: impl FnOnce(&str) -> Result<(), String>) -> &'static str {
    let Launch::Confirm(target) = action else { return notice::LAUNCH_FAILED };
    if request(&target).is_ok() { notice::LAUNCH_PENDING } else { notice::LAUNCH_FAILED }
}

fn generated_notice(text: &str) -> bool {
    // The receipt may carry task progress and usage lines after its first line.
    text.starts_with(notice::RECEIVED)
        || matches!(text, notice::DECISION | notice::NO_AI | notice::NOT_POSTED
        | notice::NO_CONVERSATION | notice::BACK_ONLINE | notice::LAUNCH_PENDING | notice::LAUNCH_FAILED
        | "Consilium: Message received. Please wait for the AI response.")
        || text.starts_with("Consilium: Message received. Assigned to ")
        || text.starts_with("Consilium: Decision received and passed to ")
        || text.starts_with(signal_text::COMMAND_NOTICE_PREFIX)
        || text.starts_with("Startup check on Consilium (")
        || text.starts_with(crate::signal_hive::PREFIX)
}

/// REQUESTs in `events` not yet answered with "Approved:", "Denied:" or "Response to request:",
/// with the AI that asked each one.
pub fn pending_requests(events: &[Event]) -> Vec<(String, String)> {
    let mut open: Vec<(String, String)> = Vec::new();
    for e in events {
        if e.sender == "human" {
            let t = e.text.trim();
            open.retain(|(r, _)| {
                let r = r.trim();
                ![format!("Approved: {r}"), format!("Denied: {r}"), format!("Response to request: {r}")]
                    .iter()
                    .any(|a| t.starts_with(a.as_str()))
            });
        } else {
            for r in &e.requests {
                open.push((r.clone(), e.sender.clone()));
            }
        }
    }
    open
}

#[path = "signal_text.rs"]
pub(crate) mod signal_text;

fn phone_text(text: &str) -> String {
    crate::redact::scrub(&signal_text::without_shell_output(text))
}

/// The text sent to Signal for one conversation event, or None when it isn't worth sending.
pub fn outbound_text(e: &Event) -> Option<String> {
    let name = match e.sender.as_str() {
        "human" => {
            // A message received from Signal should not be echoed back to the phone
            if received_from_signal(e) {
                return None;
            }
            "You".to_string()
        }
        crate::council::CONSILIUM if e.kind == "system" => "Consilium".to_string(),
        id if e.kind == "message" => crate::agents::by_id(id).map_or(id.to_string(), |a| a.name.to_string()),
        _ => return None,
    };
    let body = e.text.trim();
    if body.is_empty() {
        return None;
    }
    // The startup check sends its report to the phone itself.
    if name == "Consilium" && body.starts_with(crate::startup_check::HEADER) {
        return None;
    }
    let phone_body = phone_text(body);
    let body = phone_body.trim();
    if body.is_empty() {
        return None;
    }
    let mut msg = if name == "Consilium" {
        format!("[Consilium]\n{body}")
    } else if name == "You" {
        if !e.to.is_empty() {
            let targets: Vec<String> = e
                .to
                .iter()
                .map(|t| crate::agents::by_id(t).map_or(t.clone(), |a| a.name.to_string()))
                .collect();
            format!("You (to {}): {body}", targets.join(", "))
        } else {
            format!("You: {body}")
        }
    } else {
        bridge::format_outbound_notification(&name, body)
    };
    if msg.chars().count() > MAX_OUT {
        msg = msg.chars().take(MAX_OUT).collect::<String>() + notice::CUT;
    }
    Some(msg)
}

pub(crate) fn addr(cfg: &BridgeConfig) -> Result<SocketAddr, String> {
    bridge::validate_loopback(&cfg.endpoint)?;
    let raw = cfg.endpoint.trim().trim_start_matches("tcp://").trim_start_matches("http://");
    raw.parse().map_err(|_| "bad Signal address".to_string())
}

/// One JSON-RPC call on its own connection; returns its `result`.
pub(crate) fn call(cfg: &BridgeConfig, method: &str, params: Value) -> Result<Value, String> {
    call_with_timeout(cfg, method, params, Duration::from_secs(30))
}

pub(crate) fn daemon_responds(cfg: &BridgeConfig) -> bool {
    call_with_timeout(cfg, "version", Value::Null, Duration::from_secs(5))
        .is_ok_and(|result| result.get("version").and_then(Value::as_str).is_some_and(|version| !version.is_empty()))
}

#[derive(Debug)]
enum RpcFailure {
    Other(String),
    ResponseTooLarge,
}

impl std::fmt::Display for RpcFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Other(error) => formatter.write_str(error),
            Self::ResponseTooLarge => {
                formatter.write_str("Signal response exceeded its size limit")
            }
        }
    }
}

impl From<subscriber::FrameReadError> for RpcFailure {
    fn from(error: subscriber::FrameReadError) -> Self {
        match error {
            subscriber::FrameReadError::Io(error) => Self::Other(error.to_string()),
            subscriber::FrameReadError::LimitExceeded => Self::ResponseTooLarge,
        }
    }
}

fn call_with_timeout(
    cfg: &BridgeConfig,
    method: &str,
    params: Value,
    timeout: Duration,
) -> Result<Value, String> {
    call_with_timeout_typed(cfg, method, params, timeout).map_err(|error| error.to_string())
}

fn call_with_timeout_typed(
    cfg: &BridgeConfig,
    method: &str,
    params: Value,
    timeout: Duration,
) -> Result<Value, RpcFailure> {
    let deadline = Instant::now() + timeout;
    let connect_limit = timeout.min(Duration::from_secs(5));
    let endpoint = addr(cfg).map_err(RpcFailure::Other)?;
    let s = TcpStream::connect_timeout(&endpoint, connect_limit)
        .map_err(|error| RpcFailure::Other(error.to_string()))?;
    let write_limit = rpc_time_left(deadline)
        .map_err(RpcFailure::Other)?
        .min(Duration::from_secs(5));
    s.set_write_timeout(Some(write_limit))
        .map_err(|error| RpcFailure::Other(error.to_string()))?;
    let id = format!("consilium-{}", uuid::Uuid::new_v4());
    let mut req = json!({"jsonrpc": "2.0", "id": id, "method": method});
    if !params.is_null() {
        req["params"] = params;
    }
    (&s).write_all(format!("{req}\n").as_bytes())
        .map_err(|error| RpcFailure::Other(error.to_string()))?;
    // Attachment replies contain base64; other RPCs only need room for metadata or notifications.
    let limit = if method == "getAttachment" {
        (crate::attach::MAX_BYTES * 4 / 3) as usize + 4096
    } else {
        512 * 1024
    };
    let mut reader = BufReader::new(&s);
    let mut bytes = Vec::new();
    loop {
        let remaining = rpc_time_left(deadline).map_err(RpcFailure::Other)?;
        s.set_read_timeout(Some(remaining))
            .map_err(|error| RpcFailure::Other(error.to_string()))?;
        let Some(line) = subscriber::read_frame(&mut reader, &mut bytes, limit)? else {
            continue;
        };
        let Ok(v) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if v.get("id").and_then(Value::as_str) != Some(id.as_str()) {
            continue;
        }
        if let Some(e) = v.get("error") {
            let m = e.get("message").and_then(Value::as_str).unwrap_or("unknown error");
            return Err(RpcFailure::Other(crate::redact::scrub(m)));
        }
        return Ok(v.get("result").cloned().unwrap_or(Value::Null));
    }
}

fn rpc_time_left(deadline: Instant) -> Result<Duration, String> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() { Err("Signal did not answer before the request deadline".into()) } else { Ok(remaining) }
}

pub(crate) fn send_group(cfg: &BridgeConfig, group: &str, text: &str) -> Result<(), String> {
    send_group_files(cfg, group, text, &[])
}

/// Receipts use the same acceptance check as other sends, with a short RPC deadline.
pub(crate) fn send_group_receipt(cfg: &BridgeConfig, group: &str, text: &str) -> Result<(), String> {
    send_group_files_with_timeout(cfg, group, text, &[], RECEIPT_TIMEOUT)
}

/// Sends a Consilium report to the council group when the phone link is active.
pub fn send_to_phone(text: &str) -> Result<(), String> {
    let cfg = BridgeConfig::load(&bridge::config_path(None))?;
    if !cfg.enabled || !bridge::valid_account(&cfg.account) || cfg.allowed_acis.is_empty() {
        return Err("Signal isn't set up".into());
    }
    if !crate::link::signal_on() {
        return Err("Signal isn't connected".into());
    }
    let mut msg = phone_text(text);
    if msg.chars().count() > MAX_OUT {
        msg = msg.chars().take(MAX_OUT).collect::<String>() + notice::CUT;
    }
    send_group(&cfg, &cfg.groups.main, &msg)
}

/// Include the account itself even when the person's phone is the group's only member.
pub(crate) fn group_send_params(group: &str, text: &str, files: &[String]) -> Value {
    let mut params = json!({ "groupId": group, "notifySelf": true, "message": text });
    if !files.is_empty() {
        params["attachments"] = json!(files);
    }
    params
}

pub(crate) fn group_send_accepted(cfg: Option<&BridgeConfig>, group: &str, result: &Value) -> bool {
    result.get("results").and_then(Value::as_array).is_some_and(|recipients| {
        recipients.iter().any(|entry| {
            if entry.get("type").and_then(Value::as_str) != Some("SUCCESS")
                || entry.get("groupId").and_then(Value::as_str) != Some(group)
            {
                return false;
            }
            cfg.is_none_or(|cfg| {
                let number = entry.pointer("/recipientAddress/number").and_then(Value::as_str);
                let uuid = entry.pointer("/recipientAddress/uuid").and_then(Value::as_str);
                number == Some(cfg.account.as_str())
                    || uuid.is_some_and(|uuid| cfg.allowed_acis.iter().any(|aci| aci.eq_ignore_ascii_case(uuid)))
            })
        })
    })
}

fn send_group_files(cfg: &BridgeConfig, group: &str, text: &str, files: &[String]) -> Result<(), String> {
    send_group_files_with_timeout(cfg, group, text, files, Duration::from_secs(30))
}

fn send_group_files_with_timeout(cfg: &BridgeConfig, group: &str, text: &str, files: &[String], timeout: Duration) -> Result<(), String> {
    if group.is_empty() {
        return Err("The Consilium Signal group has not been set up".into());
    }
    let result = call_with_timeout(cfg, "send", group_send_params(group, text, files), timeout)?;
    if !group_send_accepted(Some(cfg), group, &result) {
        return Err("Signal did not accept this group message for your account".into());
    }
    Ok(())
}

fn create_group(cfg: &BridgeConfig, name: &str, description: &str) -> Result<String, String> {
    let r = call(cfg, "updateGroup", json!({"name": name, "description": description}))?;
    r.get("groupId").and_then(Value::as_str).map(String::from).ok_or_else(|| "signal-cli gave no group ID".into())
}

/// Creates the council group and one group per member that don't exist yet, saves their IDs and
/// sends each new group a first message saying who's on the other end.
pub fn ensure_groups(cfg_path: &std::path::Path, members: &[String]) -> Result<BridgeConfig, String> {
    let mut cfg = BridgeConfig::load(cfg_path)?;
    let device = crate::signal_setup::device_name();
    if cfg.groups.main.is_empty() {
        let id = create_group(&cfg, "Consilium", "The Consilium council: messages here go to every AI.")?;
        cfg.groups.main = id.clone();
        cfg.save(cfg_path)?;
        let _ = send_group(
            &cfg,
            &id,
            &format!(
                "[Consilium]\nThis is the council chat for {device}. What you send here goes to every AI in the \
                 council, and their replies come back here. Reply Approve or Deny to answer a request when only \
                 one is waiting. Each AI also has its own group for messaging it on its own."
            ),
        );
    }
    for m in members {
        if cfg.groups.agents.contains_key(m) {
            continue;
        }
        let Some(agent) = crate::agents::by_id(m) else { continue };
        let id = create_group(
            &cfg,
            &format!("Consilium · {}", agent.name),
            &format!("Messages here go only to {}.", agent.name),
        )?;
        cfg.groups.agents.insert(m.clone(), id.clone());
        cfg.save(cfg_path)?;
        let _ = send_group(
            &cfg,
            &id,
            &format!(
                "[{}]\nHi, this is {} in Consilium on {device}. What you send in this group goes only to me, \
                 and I'll answer here.",
                agent.name, agent.name
            ),
        );
    }
    Ok(cfg)
}

/// Runs for the life of the app: links Signal and the newest conversation in both directions
/// while Signal is switched on and verified.
/// Asks signal-cli (in manual receive mode) to start passing messages to this connection.
pub const SUBSCRIBE: &str = subscriber::SUBSCRIBE_REQUEST;

/// Reads one whole line from signal-cli. A read timeout part-way through a line keeps what has
/// arrived in `buf` for the next call, so a long message (a photo, a long text) that arrives in
/// pieces isn't cut in two and lost. Returns None while the line is still incomplete.
pub fn read_whole_line(r: &mut impl BufRead, buf: &mut Vec<u8>) -> Result<Option<String>, String> {
    match r.read_until(b'\n', buf) {
        Ok(0) => return Err("signal-cli closed the connection".into()),
        Ok(_) => {}
        Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
        Err(e) => return Err(e.to_string()),
    }
    if buf.last() != Some(&b'\n') {
        if buf.len() > 16 * 1024 * 1024 {
            buf.clear(); // no line is ever this long; don't hold on to it
        }
        return Ok(None);
    }
    let line = String::from_utf8_lossy(buf).into_owned();
    buf.clear();
    Ok(Some(line))
}

pub fn run(engine: Arc<Engine>, cfg_path: PathBuf) {
    std::thread::spawn(move || {
        let mut seen = RecentInbound::default();
        loop {
            if let Err(e) = session(&engine, &cfg_path, &mut seen) {
                eprintln!("signal chat: {e}");
            }
            std::thread::sleep(Duration::from_secs(5));
        }
    });
}

const LISTENER_RESTART_MARKER: &str = "signal-listener-restart";

/// Requests a reconnect of the desktop's Signal subscriber using a one-time local marker.
#[cfg(any(windows, test))]
pub(crate) fn request_listener_restart(data: &Path) -> Result<(), String> {
    crate::link::write_private(&data.join(LISTENER_RESTART_MARKER), uuid::Uuid::new_v4().simple().to_string().as_bytes())
}

pub(super) struct ListenerRestarts {
    path: PathBuf,
    last: Option<uuid::Uuid>,
    next_check: Instant,
}

impl ListenerRestarts {
    fn new(data: &Path) -> Self {
        let path = data.join(LISTENER_RESTART_MARKER);
        let last = read_listener_restart(&path);
        Self { path, last, next_check: Instant::now() }
    }

    fn take(&mut self) -> bool {
        let now = Instant::now();
        if now < self.next_check {
            return false;
        }
        self.next_check = now + Duration::from_secs(1);
        read_listener_restart(&self.path).is_some_and(|id| self.last.replace(id) != Some(id))
    }
}

fn read_listener_restart(path: &Path) -> Option<uuid::Uuid> {
    let mut value = String::new();
    std::fs::File::open(path).ok()?.take(64).read_to_string(&mut value).ok()?;
    uuid::Uuid::parse_str(value.trim()).ok()
}

fn request_daemon_recovery(cfg_path: &Path) {
    #[cfg(windows)]
    if crate::data_dir().as_deref().is_some_and(|data| {
        crate::signal_watchdog::configured(data)
            && crate::signal_watchdog::worker_running(data).is_ok_and(|running| running)
    }) {
        // Let the independent listener own the daemon so it can recover it while the GUI is down.
        return;
    }
    crate::signal_setup::revive(cfg_path);
}

#[derive(Default)]
struct Outbox {
    /// Cursors for active conversations: conversation ID -> highest seq mirrored.
    cursors: HashMap<String, u64>,
    retry_after: HashMap<String, Instant>,
    /// One in-progress notice per active command, discarded when its claim is released.
    running_notices: HashSet<crate::runcmd::RunningKey>,
}

#[derive(Default)]
struct RecentInbound {
    order: VecDeque<(String, u64)>,
    seen: HashSet<(String, u64)>,
}

impl RecentInbound {
    fn first(&mut self, msg: &Incoming) -> bool {
        if msg.timestamp == 0 { return true; }
        let key = (msg.group.clone(), msg.timestamp);
        if !self.seen.insert(key.clone()) { return false; }
        self.order.push_back(key);
        if self.order.len() > 2000 {
            if let Some(old) = self.order.pop_front() {
                self.seen.remove(&old);
            }
        }
        true
    }
}

fn same_receiver_config(now: &BridgeConfig, expected: &BridgeConfig) -> bool {
    now.enabled && now.account == expected.account && now.endpoint == expected.endpoint
        && now.groups == expected.groups && now.allowed_acis == expected.allowed_acis
        && !now.allowed_acis.is_empty()
}

fn session(engine: &Arc<Engine>, cfg_path: &Path, seen: &mut RecentInbound) -> Result<(), String> {
    crate::link::set_signal_on(false);
    let cfg = BridgeConfig::load(cfg_path)?;
    if cfg.enabled && bridge::valid_account(&cfg.account) && cfg.allowed_acis.is_empty() {
        // Saved but never verified: say so once (not every 5 s), so it isn't mistaken for a dead bridge.
        static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if !SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
            eprintln!("signal chat: number saved but not verified (no allowed sender yet); waiting for the Consilium group code from Settings > Signal");
        }
    }
    if !cfg.enabled || !bridge::valid_account(&cfg.account) || cfg.allowed_acis.is_empty() {
        // Not set up, switched off, or the setup's round trip hasn't been verified yet.
        return Ok(());
    }
    let members = engine.config.get().members;
    let cfg = match ensure_groups(cfg_path, &members) {
        Ok(c) => c,
        Err(e) => {
            // Usually signal-cli itself has stopped: start it again rather than waiting forever.
            request_daemon_recovery(cfg_path);
            return Err(e);
        }
    };
    let expected = cfg.clone();
    let current_path = cfg_path.to_path_buf();
    let decode_cfg = cfg.clone();
    let data = crate::data_dir();
    let restarts = data.as_deref().map(ListenerRestarts::new);
    let ready = Arc::new(AtomicBool::new(false));
    let receive_ready = ready.clone();
    let subscription = subscriber::start_with_restart(addr(&cfg)?, move || {
        BridgeConfig::load(&current_path).map(|now| same_receiver_config(&now, &expected))
    }, move |value| {
        let (msg, launch) = live_incoming(value, &decode_cfg)?;
        // The setup code is consumed by the verifier, not sent to the council.
        if crate::signal_setup::is_verification_reply(&msg.group, msg.timestamp, &msg.text, &decode_cfg.groups.main) {
            return None;
        }
        Some((msg, launch))
    }, move |active| {
        receive_ready.store(active, Ordering::Release);
        crate::link::set_signal_on(active);
    }, restarts)?;
    let (post, incoming) = mpsc::sync_channel(64);
    let post_engine = engine.clone();
    let post_config = cfg.clone();
    let post_path = cfg_path.to_path_buf();
    let delivery = std::thread::Builder::new().name("signal-chat-post".into())
        .spawn(move || post_messages(&post_engine, &post_config, &post_path, &ready, incoming))
        .map_err(|e| format!("couldn't start Signal chat posting: {e}"))?;
    loop {
        // Stop if Signal was switched off or re-set up; the outer loop starts again.
        let now = match BridgeConfig::load(cfg_path) {
            Ok(now) => now,
            // A short config-write gap pauses both dispatch and the socket;
            // accepted messages stay in this configuration's bounded channel.
            Err(_) => { std::thread::sleep(Duration::from_millis(250)); continue; }
        };
        if !same_receiver_config(&now, &cfg) { return Ok(()); }
        if delivery.is_finished() { return Ok(()); }
        if subscription.take_daemon_unresponsive() {
            request_daemon_recovery(cfg_path);
        }
        let first = match subscription.recv_timeout(Duration::from_millis(250)) {
            Ok((message, Some(action))) => {
                if !seen.first(&message) || !crate::link_answers_signal() { continue; }
                if !BridgeConfig::load(cfg_path).is_ok_and(|current| same_receiver_config(&current, &cfg)) { return Ok(()); }
                let reply = launch_receipt(action, |target| {
                    let convs = engine.store.list();
                    let conv = signal_conversation(&convs, |c| c.id.as_str()).ok_or(notice::NO_CONVERSATION)?;
                    crate::phone_launch::request(engine, &conv.id, target, &cfg, message.timestamp)
                });
                let _ = send_group_receipt(&cfg, &message.group, reply);
                continue;
            }
            Ok((message, None)) => Some(message),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Err("Signal subscriber stopped".into()),
        };
        let Some(msg) = receive_from_watchdog_inbox(data.as_deref(), &cfg, first) else { continue };
        // A queued copy has no device proof. Discard it before deduplication
        // so it cannot displace a fresh, verified live envelope.
        if launch_command(&msg.text).is_some() { continue; }
        if crate::signal_setup::is_verification_reply(&msg.group, msg.timestamp, &msg.text, &cfg.groups.main) {
            continue;
        }
        if !seen.first(&msg) { continue; }
        // Every linked computer receives each phone message; only one of them answers it.
        if !crate::link_answers_signal() {
            continue;
        }
        let receipt = status_receipt(engine);
        acknowledge_and_queue(msg, &receipt, &post, |group, text| {
            if let Err(e) = send_group_receipt(&cfg, group, text) {
                eprintln!("signal chat: couldn't acknowledge the phone message to its group: {e}");
            }
        });
    }
}

/// Receipt delivery never waits for attachment downloads, disk writes, or a running AI turn.
fn acknowledge_and_queue(msg: Incoming, receipt: &str, post: &mpsc::SyncSender<Incoming>, send: impl Fn(&str, &str)) {
    let group = msg.group.clone();
    send(&group, receipt);
    if post.try_send(msg).is_err() {
        send(&group, notice::NOT_POSTED);
    }
}

fn post_messages(engine: &Arc<Engine>, cfg: &BridgeConfig, cfg_path: &Path, ready: &AtomicBool, incoming: mpsc::Receiver<Incoming>) {
    static ANNOUNCED: AtomicBool = AtomicBool::new(false);
    let mut out = Outbox::default();
    let mut hive = crate::signal_hive::Watch::new(Instant::now());
    // Seed mirroring before the first accepted phone message is posted, so even a fast AI reply
    // arrives after the cursor. This may access desktop state, so it belongs on the posting worker.
    forward(engine, cfg, &mut out);
    loop {
        match BridgeConfig::load(cfg_path) {
            Ok(current) if same_receiver_config(&current, cfg) => {}
            Ok(_) => return,
            Err(_) => { std::thread::sleep(Duration::from_millis(250)); continue; }
        }
        if engine.config.get().members.iter().any(|m| !cfg.groups.agents.contains_key(m)) { return; }
        match incoming.recv_timeout(Duration::from_millis(250)) {
            Ok(message) => {
                let group = message.group.clone();
                if let Some(reply) = deliver(engine, cfg, &mut out, message) {
                    if BridgeConfig::load(cfg_path).is_ok_and(|current| same_receiver_config(&current, cfg)) {
                        let _ = send_group_receipt(cfg, &group, &reply);
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
            Err(mpsc::RecvTimeoutError::Timeout) if ready.load(Ordering::Acquire) => {
                if ANNOUNCED.swap(true, Ordering::SeqCst) {
                    forward(engine, cfg, &mut out);
                } else {
                    let _ = send_group_receipt(cfg, &cfg.groups.main, notice::BACK_ONLINE);
                }
                report_hive_changes(cfg, &mut hive);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

/// Tells the council group when a linked computer connects to or disconnects from this one.
fn report_hive_changes(cfg: &BridgeConfig, hive: &mut crate::signal_hive::Watch) {
    let now = Instant::now();
    if !hive.due(now) {
        return;
    }
    match crate::link_handle() {
        Some(link) => {
            let snap = link.hive_snapshot();
            let changes = hive.observe(&snap, now);
            // Each computer reports its own queue: only it can see it.
            let backlog = hive.backlog(&snap);
            hive.queue(changes, backlog);
        }
        None => hive.forget_connection_notices(),
    }
    // A notice the phone didn't get stays queued and is tried again on the next check.
    // The link is read afresh before every connection notice, the first included: it can
    // change while an earlier notice is being sent.
    // The responder is read under the same locks as each snapshot, so a handover or switch-off
    // during an earlier send can't fall between the two readings.
    let snapshot = || {
        crate::link_handle()
            .map(|link| link.hive_snapshot_and_responder())
            .unwrap_or_else(|| (Default::default(), true))
    };
    hive.flush(snapshot, |text| match send_group_receipt(cfg, &cfg.groups.main, text) {
        Ok(_) => true,
        Err(e) => {
            eprintln!("signal chat: couldn't report a hive mind change, will retry: {e}");
            false
        }
    });
}

/// When the separate watchdog is enrolled, both subscribers can see the same phone message.
/// A private inbox keeps ordinary messages received while the desktop was unavailable, and
/// lets only one copy pass through the existing chat dispatch path.
#[cfg(any(windows, test))]
fn receive_from_watchdog_inbox(data: Option<&Path>, cfg: &BridgeConfig, direct: Option<Incoming>) -> Option<Incoming> {
    let Some(inbox) = data.and_then(|data| crate::signal_watchdog::inbox::CouncilInbox::from_config(data, cfg)) else {
        return direct;
    };
    if let Some(message) = direct {
        if !crate::signal_watchdog::bufferable_council_text(&message.text)
            || !inbox.push(cfg, &message).unwrap_or(false)
        {
            return Some(message);
        }
    }
    inbox.take(cfg).ok().flatten()
}

#[cfg(not(any(windows, test)))]
fn receive_from_watchdog_inbox(_data: Option<&Path>, _cfg: &BridgeConfig, direct: Option<Incoming>) -> Option<Incoming> {
    direct
}

/// Use a conversation this bridge owns so its incoming Signal group is recorded with the message.
fn signal_conversation<T>(convs: &[T], id: impl Fn(&T) -> &str) -> Option<&T> {
    convs.iter().find(|c| !crate::peer_sync::is_mirror(id(c)))
}

/// The immediate receipt uses the current council switches, local power and PeerLink state, and
/// the last recorded plan usage. It does not start an AI or wait on a provider.
pub(crate) fn status_receipt(engine: &Arc<Engine>) -> String {
    let convs = engine.store.list();
    let conversation = signal_conversation(&convs, |c| c.id.as_str());
    let board = conversation.map(|c| crate::tasks::load(engine.store.dir(), &c.id)).unwrap_or_default();
    let switched_off = conversation.map(|c| engine.switched_off(&c.id)).unwrap_or_default();
    let usage = crate::usage::load(&engine.data);
    let council = engine.config.get();
    let members = crate::usage::status_members(&council.members, &switched_off, &usage, |id| {
        engine.is_available(id)
    });
    let hive = crate::link_handle().and_then(|link| crate::signal_hive::receipt_line(&link.hive_snapshot()));
    let waiting = crate::approvals::waiting(engine, crate::store::now_ms());
    let text = receipt_text(&board, &usage, &members, hive.as_deref(), |id| {
        let agent = crate::agents::by_id(id)?;
        if crate::agents::is_local(agent) {
            // A model must be on here. A peer's advertised capability is not a power status.
            (crate::localpower::state(id) == Some("on")).then_some(ReceiptAi::Local(agent.name))
        } else {
            Some(ReceiptAi::Provider(agent.name))
        }
    });
    text + &waiting_line(&waiting)
}

/// How much waits for the person, and in how many chats. Numbers only: titles and commands stay
/// on the computer, and what can be answered from the phone is unchanged.
fn waiting_line(waiting: &crate::approvals::Waiting) -> String {
    let mut line = match (waiting.total, waiting.conversations) {
        (0, _) => String::new(),
        (total, 1) => format!("\nWaiting for you: {total}, in one conversation."),
        (total, chats) => format!("\nWaiting for you: {total}, in {chats} conversations."),
    };
    match waiting.tool_calls {
        0 => {}
        1 => line.push_str(" Includes 1 tool call to review on the computer."),
        n => line.push_str(&format!(" Includes {n} tool calls to review on the computer.")),
    }
    if waiting.unread > 0 {
        line.push_str(&format!("\nChats that could not be checked: {}.", waiting.unread));
    }
    line
}

enum ReceiptAi {
    Provider(&'static str),
    Local(&'static str),
}

fn receipt_text(
    board: &crate::tasks::Board,
    usage: &crate::usage::Snapshot,
    members: &[&str],
    hive: Option<&str>,
    ai: impl Fn(&str) -> Option<ReceiptAi>,
) -> String {
    let mut text = notice::RECEIVED.to_string();
    let total = board.tasks.len();
    let done = board.tasks.iter().filter(|t| t.status == crate::tasks::Status::Done).count();
    // An empty board reads 0%, the same figure the board itself shows.
    let pct = (done * 100).checked_div(total).unwrap_or(0);
    text.push_str(&format!("\nTasks: {done} of {total} done ({pct}%)."));
    let mut left = Vec::new();
    let mut local = Vec::new();
    for &id in members {
        match ai(id) {
            Some(ReceiptAi::Provider(name)) => {
                if let Some(status) = usage.agents.get(id) {
                    left.push(format!("{name} {}%", status.remaining_percent));
                }
            }
            Some(ReceiptAi::Local(name)) => local.push(name),
            None => {}
        }
    }
    if !left.is_empty() {
        text.push_str(&format!("\nUsage left: {}.", left.join(", ")));
    }
    if !local.is_empty() {
        text.push_str(&format!("\nActive local AIs: {}.", local.join(", ")));
    }
    text.push('\n');
    text.push_str(hive.unwrap_or("Hive mind: disconnected."));
    text
}

/// Posts a phone message and reports only outcomes that add to the listener's initial receipt.
fn deliver(engine: &Arc<Engine>, cfg: &BridgeConfig, out: &mut Outbox, msg: Incoming) -> Option<String> {
    // A replayed or legacy command must reach neither a desktop request nor an AI.
    if launch_command(&msg.text).is_some() { return Some(notice::LAUNCH_FAILED.into()); }
    let convs = engine.store.list();
    let Some(conv) = signal_conversation(&convs, |c| c.id.as_str()) else {
        return Some(notice::NO_CONVERSATION.to_string());
    };
    let members = engine.config.get().members;
    let events = engine.store.load(&conv.id).unwrap_or_default();
    out.cursors.entry(conv.id.clone()).or_insert_with(|| events.last().map_or(0, |e| e.seq));
    let recent = &events[events.len().saturating_sub(400)..];
    let pending = pending_requests(recent);
    let auto = BridgeConfig::load(&bridge::config_path(None)).map(|c| c.auto_forward_decisions).unwrap_or(true);
    let (text, targets, decision) = match &msg.origin {
        Origin::Agent(a) => {
            let mine: Vec<String> = pending.iter().filter(|(_, by)| by == a).map(|(r, _)| r.clone()).collect();
            match bridge::resolve_incoming_message(&msg.text, &mine, auto) {
                ResolvedSignalAction::Decision { formatted_message, .. } => (formatted_message, vec![a.clone()], true),
                _ => (msg.text.clone(), vec![a.clone()], false),
            }
        }
        Origin::Council => {
            let reqs: Vec<String> = pending.iter().map(|(r, _)| r.clone()).collect();
            match bridge::resolve_incoming_message(&msg.text, &reqs, auto) {
                ResolvedSignalAction::Decision { request, formatted_message, .. } => {
                    let by = pending.iter().find(|(r, _)| *r == request).map(|(_, b)| b.clone());
                    let to = by.filter(|b| members.contains(b)).map_or_else(|| engine.config.regular().members, |b| vec![b]);
                    (formatted_message, to, true)
                }
                _ => (msg.text.clone(), engine.config.regular().members, false),
            }
        }
    };
    let targets: Vec<String> = targets.into_iter().filter(|t| members.contains(t)).collect();
    // Pictures and documents sent from the phone are saved into the conversation, so every AI
    // sees them like files attached in the app.
    let (text, attachments) = collect_incoming_attachments(&text, &msg.files, |file| {
        fetch_file(cfg, &msg.group, file)
            .and_then(|bytes| {
                engine
                    .attach_bytes(&conv.id, &file.name, &bytes)
                    .map_err(IncomingAttachmentFailure::Storage)
            })
    });
    if text.is_empty() && attachments.is_empty() {
        return Some(notice::NOT_POSTED.to_string());
    }
    match engine.send_signal_message(&conv.id, &text, attachments, targets, &msg.group) {
        Ok(e) => posting_follow_up(decision, &e.to),
        Err(e) => {
            eprintln!("signal chat: couldn't post the phone message: {e}");
            Some(notice::NOT_POSTED.to_string())
        }
    }
}

fn posting_follow_up(decision: bool, targets: &[String]) -> Option<String> {
    if targets.is_empty() { return Some(notice::NO_AI.to_string()); }
    if !decision { return None; }
    let names: Vec<String> = targets
        .iter()
        .map(|id| crate::agents::by_id(id).map_or(id.clone(), |a| a.name.to_string()))
        .collect();
    Some(format!("Consilium: Decision received and passed to {}.", names.join(", ")))
}

/// Send at most one new message before giving phone intake another turn.
fn forward(engine: &Arc<Engine>, cfg: &BridgeConfig, out: &mut Outbox) {
    forward_with(&engine.store, &engine.data, &cfg.groups, out, crate::peer_sync::is_mirror, |group, text, files| {
        send_group_files(cfg, group, text, files)
    });
}

fn forward_with(
    store: &crate::store::Store,
    data: &Path,
    groups: &bridge::SignalGroups,
    out: &mut Outbox,
    is_mirror: impl Fn(&str) -> bool,
    send: impl Fn(&str, &str, &[String]) -> Result<(), String>,
) {
    let convs = store.list();
    if convs.is_empty() {
        return;
    }
    let running = crate::runcmd::running_keys();
    out.running_notices.retain(|key| running.contains(key));
    let answers = crate::link_answers_signal();
    let conversations = convs.into_iter().map(|c| {
        let mirrored = is_mirror(&c.id);
        (c, mirrored)
    });
    for (conv, mirrored) in conversations.filter(|(_, mirrored)| answers || !*mirrored).take(10) {
        if out.retry_after.get(&conv.id).is_some_and(|until| Instant::now() < *until) {
            continue;
        }
        let events = store.load(&conv.id).unwrap_or_default();
        let newest = events.last().map_or(0, |e| e.seq);
        let cursor = match out.cursors.get(&conv.id) {
            Some(&c) => c,
            None => {
                // Start mirroring from now: older messages aren't replayed to the phone.
                out.cursors.insert(conv.id.clone(), newest);
                continue;
            }
        };
        let mut through = cursor;
        // The owner sends stored messages and receipts once. A mirror only knows about the
        // transient running state of a command executing locally, handled below.
        for e in events.iter().filter(|e| !mirrored && e.seq > cursor) {
            // Files attached in the app (by you or an AI) go to the phone with the message; files
            // that came from the phone aren't sent back.
            let from_phone = received_from_signal(e);
            let dir = store.files_dir(&conv.id);
            let files: Vec<String> = if from_phone {
                vec![]
            } else {
                e.attachments
                    .iter()
                    .filter(|a| crate::attach::belongs(&dir, a) && std::path::Path::new(&a.path).is_file())
                    .take(MAX_FILES)
                    .map(|a| a.path.clone())
                    .collect()
            };
            let outcome = signal_text::command_outcome(e);
            let command = outcome.and_then(|(id, index, _)| command_result_source(&events, e, id, index));
            if outcome.is_none() && e.sender == "human" && command_report_text(&e.text) {
                through = e.seq;
                continue;
            }
            let text = match outcome.map(|(_, index, status)| status.notice(command.map(|(_, shell)| shell), index))
                .or_else(|| outbound_text(e)) {
                Some(t) => t,
                None if !files.is_empty() && e.sender == "human" => format!("You: (sent {} file(s))", files.len()),
                None if !files.is_empty() && e.kind == "message" => {
                    let name = crate::agents::by_id(&e.sender).map_or(e.sender.as_str(), |agent| agent.name);
                    bridge::format_outbound_notification(name, &format!("(sent {} file(s))", files.len()))
                }
                None => {
                    through = e.seq;
                    continue;
                }
            };
            if let Some(group) = reply_group(&events, e, groups) {
                match send(group, &text, &files) {
                    Ok(()) => {
                        out.cursors.insert(conv.id.clone(), e.seq);
                        out.retry_after.remove(&conv.id);
                    }
                    Err(err) => {
                        eprintln!("signal chat: couldn't send to the Signal group: {err}");
                        out.cursors.insert(conv.id.clone(), through);
                        out.retry_after.insert(conv.id, Instant::now() + Duration::from_secs(10));
                    }
                }
                return;
            }
            eprintln!("signal chat: withheld a message with no verified destination (event {}).", e.id);
            through = e.seq;
        }
        out.cursors.insert(conv.id.clone(), newest);
        out.retry_after.remove(&conv.id);

        // A saved result takes precedence. The durable start receipt distinguishes an accepted
        // run from a transient claim while someone is denying or validating a suggestion.
        for claim in &running {
            let (owner, key) = claim;
            if owner != &conv.id || out.running_notices.contains(claim) {
                continue;
            }
            let Some((id, index)) = key.rsplit_once('#') else { continue };
            let Ok(index) = index.parse::<usize>() else { continue };
            let Some((suggestion, shell)) = find_command(&events, id, index) else { continue };
            if suggestion.via.is_some()
                || !crate::runcmd::was_started(&data.join("run-started"), &conv.id, id, index)
                || !crate::runcmd::is_running(&conv.id, id, index)
                || crate::runcmd::handled(&events, id, index)
            {
                continue;
            }
            let Some(group) = reply_group(&events, suggestion, groups) else { continue };
            let text = signal_text::CommandStatus::InProgress.notice(Some(shell), index);
            match send(group, &text, &[]) {
                Ok(()) => { out.running_notices.insert(claim.clone()); }
                Err(error) => {
                    eprintln!("signal chat: couldn't send command status to the Signal group: {error}");
                    out.retry_after.insert(conv.id.clone(), Instant::now() + Duration::from_secs(10));
                }
            }
            return;
        }
    }
}

fn find_command<'a>(events: &'a [Event], id: &str, index: usize) -> Option<(&'a Event, crate::runcmd::Shell)> {
    let suggestion = events.iter().find(|e| e.id == id)?;
    command_shell(suggestion, index).map(|shell| (suggestion, shell))
}

fn command_shell(suggestion: &Event, index: usize) -> Option<crate::runcmd::Shell> {
    if suggestion.sender == "human" || !matches!(suggestion.kind.as_str(), "message" | "error") {
        return None;
    }
    let block = crate::runcmd::fenced_blocks(&suggestion.text).into_iter().nth(index)?;
    if !block.closed { return None; }
    crate::runcmd::shell_for(&block.lang)
}

fn trigger_event<'a>(events: &'a [Event], trigger: &str) -> Option<&'a Event> {
    if trigger.starts_with("ev:") {
        events.iter().find(|e| e.source_event.as_deref() == Some(trigger))
    } else {
        events.iter().find(|e| e.id == trigger)
    }
}

fn command_result_source<'a>(
    events: &'a [Event],
    receipt: &Event,
    id: &str,
    index: usize,
) -> Option<(&'a Event, crate::runcmd::Shell)> {
    let Some(trigger) = receipt.trigger.as_deref() else {
        // Local denial and crash-recovery notices still carry the exact local command reference.
        return (receipt.via.is_none() && receipt.source_event.is_none())
            .then(|| find_command(events, id, index)).flatten();
    };
    let suggestion = trigger_event(events, trigger)?;
    let source_id = suggestion.source_event.as_deref()
        .and_then(|source| source.strip_prefix("ev:"))
        .and_then(|source| source.rsplit_once('/'))
        .map(|(_, id)| id);
    if suggestion.id != id && source_id != Some(id) {
        return None;
    }
    command_shell(suggestion, index).map(|shell| (suggestion, shell))
}

fn received_from_signal(event: &Event) -> bool {
    event.via.as_deref().is_some_and(|via| via.eq_ignore_ascii_case("signal"))
}

fn command_report_text(text: &str) -> bool {
    let text = text.trim_start();
    text.starts_with(crate::autocontinue::RAN) || text.starts_with(crate::autocontinue::DENIED)
}

/// Trace the recorded dispatch and any command receipts back to a known ingress event.
fn reply_group<'a>(events: &'a [Event], reply: &'a Event, groups: &'a bridge::SignalGroups) -> Option<&'a str> {
    let mut event = reply;
    let mut visited = HashSet::new();
    while visited.insert(event.id.as_str()) {
        if let Some((id, index, _)) = signal_text::command_outcome(event) {
            event = command_result_source(events, event, id, index)?.0;
        } else if let Some(trigger) = event.trigger.as_deref() {
            event = trigger_event(events, trigger)?;
        } else if event.sender == "human" && event.kind == "message" {
            if received_from_signal(event) {
                let group = event.signal_group.as_deref().filter(|group| !group.is_empty())?;
                return (group == groups.main || groups.agents.values().any(|candidate| candidate == group))
                    .then_some(group);
            }
            return (event.via.is_none()
                && event.source_event.is_none()
                && event.signal_group.is_none()
                && !command_report_text(&event.text)
                && !groups.main.is_empty()).then_some(groups.main.as_str());
        } else {
            return None;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phone_waiting_summary_only_uses_counts_even_when_the_list_is_cut() {
        let mut waiting = crate::approvals::Waiting::default();
        assert!(waiting_line(&waiting).is_empty());
        waiting.unread = 2;
        assert_eq!(waiting_line(&waiting), "\nChats that could not be checked: 2.");
        waiting.total = 141;
        waiting.conversations = 3;
        waiting.tool_calls = 1;
        assert_eq!(waiting_line(&waiting), "\nWaiting for you: 141, in 3 conversations. Includes 1 tool call to review on the computer.\nChats that could not be checked: 2.");
        waiting.tool_calls = 2;
        assert!(waiting_line(&waiting).contains("Includes 2 tool calls"));
    }

    #[test]
    fn phone_copy_keeps_prose_and_leaves_stored_commands_and_results_intact() {
        let source = concat!(
            "Checking service health.\n",
            "```powershell\n# Task: Check service health\nGet-Service\n```\n",
            "REQUEST: Continue?\nTASK: take Health check\n",
            "```text\n3 passed\n```\n"
        );
        for (sender, kind) in [
            ("claude", "message"),
            ("human", "message"),
            ("consilium", "system"),
        ] {
            let event = ev(1, sender, kind, source, vec![]);
            let phone = outbound_text(&event).unwrap();
            assert!(phone.contains("Checking service health."));
            assert!(!phone.contains("Get-Service"));
            assert!(!phone.contains("# Task: Check service health"));
            assert!(phone.contains("REQUEST: Continue?"));
            assert!(phone.contains("TASK: take Health check"));
            assert!(!phone.contains("3 passed"));
            assert_eq!(event.text, source);
            let blocks = crate::runcmd::fenced_blocks(&event.text);
            assert_eq!(blocks.len(), 2);
            assert_eq!(blocks[0].lang, "powershell");
            assert!(blocks[0].code.contains("Get-Service"));
            assert!(blocks[0].closed);
            assert_eq!(blocks[1].lang, "text");
        }
    }

    #[test]
    fn phone_summaries_are_applied_before_message_length_limits() {
        let source = format!(
            "```ps1\n{}\n```\nResults: 42 passed.",
            "Get-Date\n".repeat(MAX_OUT)
        );
        let event = ev(1, "claude", "message", &source, vec![]);
        let phone = outbound_text(&event).unwrap();
        assert!(phone.contains("Results: 42 passed."));
        assert!(!phone.contains("Get-Date"));
        assert!(!phone.ends_with(notice::CUT));
        assert_eq!(event.text, source);
    }

    #[test]
    fn outbound_relay_hides_every_line_in_a_runnable_command_block() {
        use crate::store::DeliveryContext;
        use std::cell::RefCell;

        let root = std::env::temp_dir().join(format!("consilium-signal-command-boundary-{}", uuid::Uuid::new_v4()));
        let store = crate::store::Store::new(root.join("conversations")).unwrap();
        let conv = store.create("Signal command boundary fixture").unwrap();
        let prompt = store.append_human_with_context(
            &conv.id, vec!["claude".into()], "Check service health", vec![], Some("Signal"), None,
            DeliveryContext { signal_group: Some("CLAUDE=".into()), ..Default::default() },
        ).unwrap();
        let groups = groups();
        let mut out = Outbox::default();
        let frames = RefCell::new(Vec::new());
        let deliver = |group: &str, text: &str, files: &[String]| {
            frames.borrow_mut().push(group_send_params(group, text, files));
            Ok(())
        };
        forward_with(&store, &root, &groups, &mut out, |_| false, deliver);

        let source = concat!(
            "Checking service health.\n",
            "```sh\n",
            "echo private_one\n",
            "````\n",
            "echo private_two\n",
            "```\n",
            "Ready to check.",
        );
        let suggestion = store.append_answer_with_trigger(
            &conv.id, "claude", vec![], source, None, vec![], Some(prompt.id),
        ).unwrap();
        let blocks = crate::runcmd::fenced_blocks(&suggestion.text);
        assert_eq!(blocks.len(), 1);
        assert!(blocks[0].closed);
        assert!(crate::runcmd::shell_for(&blocks[0].lang).is_some());
        assert!(blocks[0].code.contains("echo private_two"));

        forward_with(&store, &root, &groups, &mut out, |_| false, deliver);
        let payloads = frames.into_inner();
        assert_eq!(payloads.len(), 1);
        assert_eq!(payloads[0]["groupId"], "CLAUDE=");
        assert_eq!(payloads[0]["message"], "Claude: Checking service health.\nReady to check.");
        assert!(!payloads[0]["message"].as_str().unwrap().contains("private"));
        drop(store);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_phone_copy_removes_script_comments_and_redacts_prose() {
        // Assemble a fake token at runtime, following redact.rs test conventions.
        let fake = format!("{}{}", "AKIA", "A".repeat(16));
        let source = format!(
            "A fake key in prose: {fake}.\n```ps1\n# Task: {} {fake}\nGet-Date\n```",
            "x".repeat(110)
        );
        let phone = phone_text(&source);
        assert!(!phone.contains("AKIA"));
        assert!(!phone.contains("Get-Date"));
        assert!(!phone.contains("# Task"));
        let event = ev(1, "claude", "message", &source, vec![]);
        assert!(!outbound_text(&event).unwrap().contains("AKIA"));
    }

    #[test]
    fn command_notices_use_recorded_outcomes_without_output_or_false_success() {
        use crate::runcmd::{self, Outcome};
        use signal_text::{command_outcome, CommandStatus};

        for (code, timed_out, expected) in [
            (Some(0), false, CommandStatus::Succeeded),
            (Some(7), false, CommandStatus::Failed(7)),
            (None, true, CommandStatus::TimedOut),
            (None, false, CommandStatus::Stopped),
        ] {
            let outcome = Outcome { code, output: "private resulting text".into(), elapsed: Duration::from_secs(1), timed_out };
            for edited in [false, true] {
                let report = runcmd::report("Claude", "e1", 1, &outcome, edited);
                let event = ev(2, "human", "message", &report, vec![]);
                assert_eq!(command_outcome(&event), Some(("e1", 1, expected)));
                let ai_copy = ev(2, "claude", "message", &report, vec![]);
                assert!(command_outcome(&ai_copy).is_none());
                assert!(!outbound_text(&ai_copy).unwrap().contains("private resulting text"));
            }
            let phone = expected.notice(Some(runcmd::Shell::Pwsh), 1);
            assert!(!phone.contains("private"));
            assert_eq!(phone.contains("succeeded"), expected == CommandStatus::Succeeded);
            assert!(generated_notice(&phone));
        }
        let denied = ev(2, "human", "message", &format!("Denied command from Claude's message: don't run it.\n{}", runcmd::reference("e1", 1)), vec![]);
        assert_eq!(command_outcome(&denied), Some(("e1", 1, CommandStatus::Denied)));
        let unknown = ev(3, "consilium", "system", &runcmd::unknown_outcome_note("e1", 1), vec![]);
        assert_eq!(command_outcome(&unknown), Some(("e1", 1, CommandStatus::Unknown)));
        assert!(command_outcome(&ev(4, "human", "message", "Ran command from Claude's message (exit 0, succeeded, 1.0 s):\n```text\ncut off", vec![])).is_none());
    }

    fn fixture_shell() -> &'static str {
        ["powershell", "sh"].into_iter().find(|tag| {
            crate::runcmd::check(&crate::runcmd::Block {
                lang: (*tag).into(), code: "echo fixture".into(), closed: true,
            }).is_ok()
        }).expect("one of the built-in shells is available")
    }

    #[test]
    fn running_notices_are_isolated_for_identical_command_keys() {
        use crate::runcmd;
        use crate::store::DeliveryContext;
        use std::cell::RefCell;

        let root = std::env::temp_dir().join(format!(
            "consilium-signal-isolation-{}", uuid::Uuid::new_v4()
        ));
        let store = crate::store::Store::new(root.join("conversations")).unwrap();
        let lang = fixture_shell();
        let body = format!("\x60\x60\x60{lang}\necho fixture\n\x60\x60\x60");

        let seed = |group: &str| {
            let conv = store.create("Signal isolation fixture").unwrap();
            let prompt = store.append_human_with_context(
                &conv.id, vec!["claude".into()], "Check fixture", vec![],
                Some("Signal"), None,
                DeliveryContext {
                    signal_group: Some(group.into()),
                    ..Default::default()
                },
            ).unwrap();
            let answer = store.append_answer_with_trigger(
                &conv.id, "claude", vec![], &body, None, vec![], Some(prompt.id),
            ).unwrap();
            (conv.id, answer.id)
        };
        let (a, id) = seed("CLAUDE=");
        let (b, other_id) = seed("MAIN=");
        assert_ne!(a, b);
        assert_ne!(id, other_id);

        // Store normally creates fresh UUIDs. Force a collision only in
        // this temporary journal, preserving B's own prompt and trigger.
        let journal = root.join("conversations").join(format!("{b}.jsonl"));
        let contents = std::fs::read_to_string(&journal).unwrap();
        assert_eq!(contents.matches(other_id.as_str()).count(), 1);
        std::fs::write(
            &journal, contents.replacen(other_id.as_str(), &id, 1),
        ).unwrap();

        let events_a = store.load(&a).unwrap();
        let events_b = store.load(&b).unwrap();
        assert!(events_a.iter().any(|e| e.id == id && e.conversation == a));
        assert!(events_b.iter().any(|e| e.id == id && e.conversation == b));

        let groups = groups();
        let receipts = root.join("run-started");
        let scan = |out: &mut Outbox| {
            let sent = RefCell::new(Vec::<String>::new());
            forward_with(
                &store, &root, &groups, out, |_| false,
                |group: &str, _text: &str, files: &[String]| {
                    assert!(files.is_empty());
                    sent.borrow_mut().push(group.to_owned());
                    Ok(())
                },
            );
            sent.into_inner()
        };

        let mut out = Outbox::default();
        let mut independent = Outbox::default();
        let _ = scan(&mut out);
        let _ = scan(&mut independent);

        let (_, _, guard_a) = runcmd::take(&events_a, &id, 0).unwrap();
        assert!(scan(&mut out).is_empty(), "claim alone is insufficient");
        runcmd::mark_started(&receipts, &a, &id, 0).unwrap();
        assert!(!runcmd::was_started(&receipts, &b, &id, 0));
        assert_eq!(scan(&mut out), vec!["CLAUDE="]);
        assert!(scan(&mut out).is_empty(), "A must be announced once");

        let (_, _, guard_b) = runcmd::take(&events_b, &id, 0).unwrap();
        assert!(scan(&mut out).is_empty(), "B needs its own receipt");
        runcmd::mark_started(&receipts, &b, &id, 0).unwrap();
        assert_eq!(scan(&mut out), vec!["MAIN="]);
        assert!(scan(&mut out).is_empty(), "B must be announced once");

        drop(guard_a);
        assert!(scan(&mut out).is_empty());
        assert_eq!(
            scan(&mut independent), vec!["MAIN="],
            "A's stale receipt must not borrow B's active claim"
        );
        assert!(scan(&mut independent).is_empty());

        drop(guard_b);
        assert!(scan(&mut out).is_empty());
        assert!(scan(&mut independent).is_empty());
        assert!(out.running_notices.is_empty());
        assert!(independent.running_notices.is_empty());

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn phone_delivery_uses_the_requesting_group_and_only_sends_prose_and_run_status() {
        use crate::runcmd::{self, Outcome};
        use crate::store::DeliveryContext;
        use std::cell::RefCell;

        let root = std::env::temp_dir().join(format!("consilium-signal-output-{}", uuid::Uuid::new_v4()));
        let store = crate::store::Store::new(root.join("conversations")).unwrap();
        let conv = store.create("Signal fixture").unwrap();
        let prompt = store.append_human_with_context(
            &conv.id, vec!["claude".into()], "Check service health", vec![], Some("Signal"), None,
            DeliveryContext { signal_group: Some("CLAUDE=".into()), ..Default::default() },
        ).unwrap();
        let groups = groups();
        let mut out = Outbox::default();
        let frames = RefCell::new(Vec::new());
        let deliver = |group: &str, text: &str, files: &[String]| {
            frames.borrow_mut().push(group_send_params(group, text, files));
            Ok(())
        };
        forward_with(&store, &root, &groups, &mut out, |_| false, deliver);
        store.append_human_with_context(
            &conv.id, vec![], "A different question in the Council group", vec![], Some("Signal"), None,
            DeliveryContext { signal_group: Some("MAIN=".into()), ..Default::default() },
        ).unwrap();
        let tag = fixture_shell();
        let source = format!("Checking health.\n```{tag}\n# private script label\necho private_script\n```\nReady to check.");
        let suggestion = store.append_answer_with_trigger(
            &conv.id, "claude", vec![], &source, None, vec![], Some(prompt.id),
        ).unwrap();
        let (_, _, guard) = runcmd::take(&store.load(&conv.id).unwrap(), &suggestion.id, 0).unwrap();
        forward_with(&store, &root, &groups, &mut out, |_| false, deliver);
        forward_with(&store, &root, &groups, &mut out, |_| false, deliver);
        assert_eq!(frames.borrow().len(), 1, "a claim alone is not acceptance");
        runcmd::mark_started(&root.join("run-started"), &conv.id, &suggestion.id, 0).unwrap();
        forward_with(&store, &root, &groups, &mut out, |_| false, deliver);
        forward_with(&store, &root, &groups, &mut out, |_| false, deliver);
        assert_eq!(frames.borrow().len(), 2, "send the accepted status once");

        let outcome = Outcome { code: Some(0), output: "private execution result".into(), elapsed: Duration::from_secs(1), timed_out: false };
        let report = runcmd::report("Claude", &suggestion.id, 0, &outcome, true);
        let result = store.append_human_with_context(
            &conv.id, vec!["claude".into()], &report, vec![], None, None,
            DeliveryContext { trigger: Some(suggestion.id.clone()), ..Default::default() },
        ).unwrap();
        drop(guard);
        forward_with(&store, &root, &groups, &mut out, |_| false, deliver);
        let follow_up = format!("Health check finished.\n```{tag}\necho private_again\n```");
        let chained = store.append_answer_with_trigger(
            &conv.id, "claude", vec![], &follow_up, None, vec![], Some(result.id.clone()),
        ).unwrap();
        forward_with(&store, &root, &groups, &mut out, |_| false, deliver);
        let chained_report = runcmd::report("Claude", &chained.id, 0, &outcome, false);
        store.append_human_with_context(
            &conv.id, vec!["claude".into()], &chained_report, vec![], None, None,
            DeliveryContext { trigger: Some(chained.id), ..Default::default() },
        ).unwrap();
        forward_with(&store, &root, &groups, &mut out, |_| false, deliver);
        let files = store.files_dir(&conv.id);
        let attachment = crate::attach::save(&files, "known-route.txt", b"fixture").unwrap();
        let known_path = attachment.path.clone();
        store.import_new_with_trigger(
            &conv.id, "claude", "message", vec![], "Attached the fixture.", Some("Peer".into()),
            "ev:node-peer/known-file", Some(result.id.clone()), None, || Ok(vec![attachment]),
        ).unwrap();
        forward_with(&store, &root, &groups, &mut out, |_| false, deliver);
        let unresolved = crate::attach::save(&files, "unknown-route.txt", b"fixture").unwrap();
        store.import_new_with_trigger(
            &conv.id, "claude", "message", vec![], "An older peer reply.", Some("Peer".into()),
            "ev:node-peer/unknown-file", None, None, || Ok(vec![unresolved]),
        ).unwrap();
        forward_with(&store, &root, &groups, &mut out, |_| false, deliver);
        let mut mirror_out = Outbox::default();
        mirror_out.cursors.insert(conv.id.clone(), 0);
        forward_with(&store, &root, &groups, &mut mirror_out, |_| true, deliver);

        let payloads = frames.into_inner();
        assert_eq!(payloads.len(), 6, "a reply with no verified origin must not send text or files");
        assert!(payloads.iter().all(|params| params["groupId"] == "CLAUDE="));
        assert_eq!(payloads[0]["message"], "Claude: Checking health.\nReady to check.");
        assert!(payloads[1]["message"].as_str().unwrap().ends_with("was accepted and is in progress."));
        assert!(payloads[2]["message"].as_str().unwrap().ends_with("succeeded."));
        assert_eq!(payloads[3]["message"], "Claude: Health check finished.");
        assert!(payloads[4]["message"].as_str().unwrap().ends_with("succeeded."));
        assert_eq!(payloads[5]["attachments"], json!([known_path]));
        assert!(!payloads.iter().any(|params| params["message"].as_str().unwrap().contains("private")));
        let events = store.load(&conv.id).unwrap();
        assert!(events.iter().any(|event| event.id == suggestion.id && event.text == source));
        assert!(events.iter().any(|event| event.id == result.id && event.text == report));
        drop(store);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn queued_reply_never_uses_another_groups_receipt_or_a_legacy_read_receipt() {
        let groups = groups();
        let branch = |start, group: &str| {
            let mut request = ev(start, "human", "message", "Check service", vec![]);
            request.via = Some("Signal".into());
            request.signal_group = Some(group.into());
            let mut command = ev(start + 1, "claude", "message", "```sh\necho fixture\n```", vec![]);
            command.trigger = Some(request.id.clone());
            let report = crate::runcmd::report("Claude", &command.id, 0, &crate::runcmd::Outcome {
                code: Some(0), output: String::new(), elapsed: Duration::ZERO, timed_out: false,
            }, false);
            let mut result = ev(start + 2, "human", "message", &report, vec![]);
            result.trigger = Some(command.id.clone());
            [request, command, result]
        };
        for reversed in [false, true] {
            let [a, command_a, mut result_a] = branch(1, "CLAUDE=");
            let [b, command_b, mut result_b] = branch(4, "MAIN=");
            (result_a.seq, result_b.seq) = if reversed { (6, 7) } else { (7, 6) };
            let mut reply = ev(8, "claude", "message", "Reply to A", vec![]);
            reply.trigger = Some(result_a.id.clone());
            let mut events = vec![a, b, command_a, command_b, result_a, result_b];
            events.sort_by_key(|e| e.seq);
            assert_eq!(reply_group(&events, &reply, &groups), Some("CLAUDE="));
            reply.seen = reply.trigger.take().into_iter().collect();
            assert_eq!(reply_group(&events, &reply, &groups), None);
        }
    }

    #[test]
    fn mirrored_trigger_resolves_exact_source_and_requires_a_configured_group() {
        let mut ingress = ev(10, "human", "message", "Origin", vec![]);
        ingress.via = Some("Signal".into());
        ingress.signal_group = Some("CLAUDE=".into());
        ingress.source_event = Some("ev:node-a/root-id".into());
        let mut suggestion = ev(11, "claude", "message", "```sh\necho fixture\n```", vec![]);
        suggestion.source_event = Some("ev:node-b/suggestion-id".into());
        suggestion.trigger = ingress.source_event.clone();
        let report = crate::runcmd::report("Claude", "suggestion-id", 0, &crate::runcmd::Outcome {
            code: Some(0), output: String::new(), elapsed: Duration::ZERO, timed_out: false,
        }, false);
        let mut receipt = ev(12, "human", "message", &report, vec![]);
        receipt.trigger = suggestion.source_event.clone();
        let mut reply = ev(13, "claude", "message", "After run", vec![]);
        reply.trigger = Some(receipt.id.clone());
        let mut events = vec![ingress, suggestion, receipt];
        let mut groups = groups();
        assert_eq!(reply_group(&events, &reply, &groups), Some("CLAUDE="));
        groups.agents.insert("claude".into(), "CHANGED=".into());
        assert_eq!(reply_group(&events, &reply, &groups), None);
        groups.agents.insert("claude".into(), "CLAUDE=".into());
        events[0].signal_group = None;
        assert_eq!(reply_group(&events, &reply, &groups), None);
    }

    #[test]
    fn attachment_base64_accepts_valid_padded_and_unpadded_data() {
        let cases: &[(&str, &[u8])] = &[
            ("", b""),
            (" \r\n", b""),
            ("TQ", b"M"),
            ("TQ==", b"M"),
            ("TWE", b"Ma"),
            ("TWE=", b"Ma"),
            ("TWFu", b"Man"),
            ("T Q=\r\n=", b"M"),
            (" TWE= \r\n", b"Ma"),
            ("+/8=", &[0xfb, 0xff]),
            ("-_8=", &[0xfb, 0xff]),
            ("AAAA", &[0, 0, 0]),
        ];
        for &(encoded, expected) in cases {
            assert_eq!(
                decode_base64(encoded).as_deref(),
                Some(expected),
                "valid base64 rejected: {encoded:?}"
            );
        }
    }

    #[test]
    fn attachment_base64_rejects_invalid_padding_and_tail_bits() {
        for encoded in [
            "A", "T", "AAAAA", "TQ=", "TWE==", "TQ===",
            "TWFu=", "TQ=A", "AA=A", "=TQ=", "T=Q=",
            "====", "TQ==AA", "TQ==TQ==", "TQ=\r\nA",
            "TR", "TR==", "TWF", "TWF=", "AB==", "AAB=",
            "TQ==\t", "TQ==\0", "TQ$=",
        ] {
            assert!(
                decode_base64(encoded).is_none(),
                "invalid base64 accepted: {encoded:?}"
            );
        }
    }

    #[test]
    fn attachment_failure_preserves_successful_files_and_message() {
        let files = vec![
            RemoteFile {
                id: "good".into(),
                name: "picture.png".into(),
            },
            RemoteFile {
                id: "bad".into(),
                name: "private-name.txt".into(),
            },
        ];
        let (text, attachments) = collect_incoming_attachments("Please inspect", &files, |file| {
            if file.id == "good" {
                Ok(vec![1_u8, 2, 3])
            } else {
                Err(IncomingAttachmentFailure::Storage(
                    "private diagnostic".into(),
                ))
            }
        });
        assert_eq!(attachments, vec![vec![1_u8, 2, 3]]);
        assert!(text.starts_with("Please inspect"));
        assert!(text.contains("1 file(s)"));
        assert!(text.contains("- Attachment 2: Local attachment storage failed;"));
        assert!(!text.contains("private"));
    }

    #[test]
    fn all_failed_attachments_still_produce_useful_message() {
        let files = vec![
            RemoteFile {
                id: "one".into(),
                name: "one.txt".into(),
            },
            RemoteFile {
                id: "two".into(),
                name: "two.txt".into(),
            },
        ];
        let (text, attachments) = collect_incoming_attachments("", &files, |_| {
            Err::<(), _>(IncomingAttachmentFailure::Download("offline".into()))
        });
        assert!(attachments.is_empty());
        assert!(!text.is_empty());
        assert!(text.contains("2 file(s)"));
        assert!(text.contains("- Attachment 1: Signal download failed;"));
        assert!(text.contains("- Attachment 2: Signal download failed;"));
        assert!(text.contains("try resending"));
    }

    #[test]
    fn attachment_failures_do_not_publish_private_diagnostics_or_names() {
        let private = concat!(
            "sk-proj-",
            "private-test-token-not-a-real-key",
            "\r\nC:\\Users\\PrivateUser\\secret.txt ",
            "/Us",
            "ers/PrivateUser/secret.txt\u{001b}"
        );
        let files = vec![
            RemoteFile {
                id: "download".into(),
                name: private.into(),
            },
            RemoteFile {
                id: "storage".into(),
                name: private.into(),
            },
        ];
        let (text, _) = collect_incoming_attachments("", &files, |file| {
            let failure = if file.id == "download" {
                IncomingAttachmentFailure::Download(private.into())
            } else {
                IncomingAttachmentFailure::Storage(private.into())
            };
            Err::<(), _>(failure)
        });
        for forbidden in [
            "sk-proj",
            "private-test-token",
            "PrivateUser",
            "C:\\",
            "/Users/",
            "secret.txt",
        ] {
            assert!(
                !text.contains(forbidden),
                "Published private diagnostic: {forbidden}"
            );
        }
        assert!(text.chars().all(|c| c == '\n' || !c.is_control()));
        assert_eq!(
            text.lines()
                .filter(|line| line.starts_with("- Attachment "))
                .count(),
            2
        );
    }

    #[test]
    fn attachment_failure_summaries_remain_bounded() {
        let files: Vec<RemoteFile> = (0..MAX_FILES)
            .map(|index| RemoteFile {
                id: index.to_string(),
                name: "private-name".repeat(50),
            })
            .collect();
        let (text, attachments) = collect_incoming_attachments("", &files, |_| {
            Err::<(), _>(IncomingAttachmentFailure::Storage(
                "private-error".repeat(1024),
            ))
        });
        assert!(attachments.is_empty());
        assert!(text.len() <= 100 + 200 * MAX_FILES);
        assert_eq!(
            text.lines()
                .filter(|line| line.starts_with("- Attachment "))
                .count(),
            MAX_FILES
        );
        assert!(text.lines().all(|line| line.len() < 200));
    }

    #[test]
    fn attachment_parser_retains_only_one_overflow_descriptor() {
        for count in [0, MAX_FILES - 1, MAX_FILES, MAX_FILES + 1, MAX_FILES + 20] {
            let mut attachments = vec![json!({"filename": "missing-id.txt"})];
            for position in 0..count {
                attachments.push(json!({
                    "id": format!("id-{position}"),
                    "filename": format!("file-{position}.txt")
                }));
                attachments.push(json!({"id": false}));
            }
            let value = sync(
                ACC,
                json!({
                    "timestamp": 9,
                    "message": "Approve",
                    "groupInfo": {"groupId": "MAIN="},
                    "attachments": attachments
                }),
            );
            let incoming = parse_incoming(&value, ACC, &groups()).unwrap();
            assert_eq!(incoming.text, "Approve");
            assert_eq!(incoming.files.len(), count.min(MAX_FILES + 1));
            for (position, file) in incoming.files.iter().enumerate() {
                assert_eq!(file.id, format!("id-{position}"));
                assert_eq!(file.name, format!("file-{position}.txt"));
            }
        }
    }

    #[test]
    fn attachment_count_limit_reports_overflow_without_downloading_it() {
        for (count, all_fail) in [
            (0, false),
            (MAX_FILES - 1, false),
            (MAX_FILES, false),
            (MAX_FILES + 1, false),
            (MAX_FILES + 20, true),
        ] {
            let files: Vec<_> = (0..count)
                .map(|position| RemoteFile {
                    id: position.to_string(),
                    name: format!("file-{position}.txt"),
                })
                .collect();
            let mut attempted = 0;
            let (text, attachments) =
                collect_incoming_attachments("Approve", &files, |file| {
                    let position: usize = file.id.parse().unwrap();
                    assert!(position < MAX_FILES, "overflow file was downloaded");
                    assert_eq!(position, attempted);
                    attempted += 1;
                    if all_fail || position == 1 {
                        Err(IncomingAttachmentFailure::Download("test failure".into()))
                    } else {
                        Ok(position)
                    }
                });
            let expected: Vec<_> = (0..count.min(MAX_FILES))
                .filter(|position| !all_fail && *position != 1)
                .collect();
            let failures = if all_fail {
                count.min(MAX_FILES)
            } else if count > 1 {
                1
            } else {
                0
            };
            assert_eq!(attempted, count.min(MAX_FILES));
            assert_eq!(attachments, expected);
            assert!(text.starts_with("Approve"));
            assert_eq!(text.contains("Only the first"), count > MAX_FILES);
            assert_eq!(
                text.lines()
                    .filter(|line| line.starts_with("- Attachment "))
                    .count(),
                failures
            );
        }
    }

    #[test]
    fn decoded_attachment_size_uses_the_exact_byte_limit() {
        assert!(ensure_attachment_size(
            crate::attach::MAX_BYTES as usize,
            crate::attach::MAX_BYTES
        )
        .is_ok());
        assert!(matches!(
            ensure_attachment_size(
                crate::attach::MAX_BYTES as usize + 1,
                crate::attach::MAX_BYTES
            ),
            Err(IncomingAttachmentFailure::TooLarge(_))
        ));
    }

    #[test]
    fn encoded_length_cannot_enforce_the_decoded_byte_limit() {
        let five_bytes = "MTIzNDU=";
        let six_bytes = "MTIzNDU2";
        assert_eq!(five_bytes.len(), six_bytes.len());
        assert_eq!(decode_base64(five_bytes).unwrap().len(), 5);
        assert_eq!(decode_base64(six_bytes).unwrap().len(), 6);
        assert!(ensure_attachment_size(5, 5).is_ok());
        assert!(matches!(
            ensure_attachment_size(6, 5),
            Err(IncomingAttachmentFailure::TooLarge(_))
        ));
    }

    #[test]
    fn frame_limit_overflow_maps_to_too_large_without_message_matching() {
        assert!(matches!(
            RpcFailure::from(subscriber::FrameReadError::LimitExceeded),
            RpcFailure::ResponseTooLarge
        ));
    }

    #[test]
    fn too_large_notice_gives_the_limit_without_wrong_recovery_advice() {
        let notice = attachment_failure_detail(
            3,
            &IncomingAttachmentFailure::TooLarge("private diagnostic".into()),
        );
        assert!(notice.contains("Attachment 3"));
        assert!(notice.contains("50 MB limit"));
        assert!(!notice.contains("resend"));
        assert!(!notice.contains("permissions"));
        assert!(!notice.contains("free space"));
        assert!(!notice.contains("private"));
    }

    const ACC: &str = "+15551234567";

    #[test]
    fn unrelated_rpc_frames_do_not_keep_an_outbound_request_alive() {
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = listener.local_addr().unwrap().to_string();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut request = String::new();
            BufReader::new(&stream).read_line(&mut request).unwrap();
            let until = Instant::now() + Duration::from_secs(2);
            while Instant::now() < until {
                if stream.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":\"other\",\"result\":{}}\n").is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        let cfg = BridgeConfig { endpoint, ..Default::default() };
        let started = Instant::now();
        let result = call_with_timeout(&cfg, "version", json!({}), Duration::from_millis(180));
        assert_eq!(result.unwrap_err(), "Signal did not answer before the request deadline");
        assert!(started.elapsed() < Duration::from_secs(1));
        server.join().unwrap();
    }

    fn groups() -> bridge::SignalGroups {
        let mut g = bridge::SignalGroups { main: "MAIN=".into(), ..Default::default() };
        g.agents.insert("claude".into(), "CLAUDE=".into());
        g
    }

    fn sync(source: &str, sent: Value) -> Value {
        json!({"method": "receive", "params": {"envelope": {"sourceNumber": source, "syncMessage": {"sentMessage": sent}}}})
    }

    // The subscribeReceive wrapper plus the primary-device fields used by the Signal watchdog.
    fn phone(group: &str, text: &str) -> (BridgeConfig, Value) {
        let aci = "a1b2c3d4-e5f6-7890-abcd-ef1234567890";
        let cfg = BridgeConfig { enabled: true, account: ACC.into(), groups: groups(), allowed_acis: vec![aci.into()], ..Default::default() };
        let event = json!({"jsonrpc":"2.0", "method":"receive", "params":{"subscription":0, "result":{
            "account": ACC, "envelope": {"sourceNumber": ACC, "sourceUuid": aci, "sourceDevice": 1,
                "syncMessage":{"sentMessage":{"groupInfo":{"groupId":group}, "timestamp":1234, "message":text}}}
        }}});
        (cfg, event)
    }

    #[test]
    fn phone_launch_only_requests_confirmation_in_the_original_group() {
        for (group, text, expected) in [
            ("MAIN=", "action:launch:terminal", "terminal"), ("CLAUDE=", "launch vscode", "vscode"),
            ("MAIN=", "Launch dashboard", "dashboard"), ("CLAUDE=", "launch code", "code"),
        ] {
            let (cfg, event) = phone(group, text);
            let (msg, action) = live_incoming(&event, &cfg).unwrap();
            assert_eq!(msg.group, group);
            let mut requested = None;
            let reply = launch_receipt(action.unwrap(), |target| { requested = Some(target.to_string()); Ok(()) });
            assert_eq!(requested.as_deref(), Some(expected));
            assert_eq!(reply, notice::LAUNCH_PENDING);
            let mut seen = RecentInbound::default();
            assert!(seen.first(&msg) && !seen.first(&msg));
        }
        let (cfg, event) = phone("MAIN=", "launch terminal");
        let (_, action) = live_incoming(&event, &cfg).unwrap();
        assert_eq!(launch_receipt(action.unwrap(), |_| Err("private local detail".into())), notice::LAUNCH_FAILED);
        for receipt in [notice::LAUNCH_PENDING, notice::LAUNCH_FAILED] {
            let (_, mut echo) = phone("MAIN=", receipt);
            echo["params"]["result"]["envelope"]["sourceDevice"] = json!(2);
            assert!(live_incoming(&echo, &cfg).is_none());
        }
    }

    #[test]
    fn phone_launch_requires_a_verified_primary_phone_and_a_configured_group() {
        let (cfg, event) = phone("MAIN=", "launch terminal");
        for (field, value) in [
            ("sourceNumber", json!("+15559999999")), ("sourceUuid", json!("wrong")),
            ("sourceUuid", Value::Null), ("sourceDevice", json!(4)), ("sourceDevice", Value::Null),
        ] {
            let mut other = event.clone();
            other["params"]["result"]["envelope"][field] = value;
            assert!(live_incoming(&other, &cfg).is_none(), "{field}");
        }
        let (_, other) = phone("FAMILY=", "launch terminal");
        assert!(live_incoming(&other, &cfg).is_none());
        let mut wrong_account = event.clone();
        wrong_account["params"]["result"]["account"] = json!("+15559999999");
        assert!(live_incoming(&wrong_account, &cfg).is_none());
        let mut off = cfg;
        off.enabled = false;
        assert!(live_incoming(&event, &off).is_none());
    }

    #[test]
    fn phone_launch_rejects_files_and_invalid_directives_without_sending_them_to_an_ai() {
        let (cfg, event) = phone("MAIN=", "launch terminal");
        for files in [json!([{"id":"private-file"}]), json!([{}]), json!({})] {
            let mut with_file = event.clone();
            with_file["params"]["result"]["envelope"]["syncMessage"]["sentMessage"]["attachments"] = files;
            let (_, action) = live_incoming(&with_file, &cfg).unwrap();
            assert_eq!(launch_receipt(action.unwrap(), |_| panic!("must not queue")), notice::LAUNCH_FAILED);
        }
        for text in ["action:launch:", "action:launch:sh", "action:launch:code extra", "ACTION:LAUNCH:unknown"] {
            let (_, invalid) = phone("MAIN=", text);
            let (_, action) = live_incoming(&invalid, &cfg).unwrap();
            assert_eq!(launch_receipt(action.unwrap(), |_| panic!("must not queue")), notice::LAUNCH_FAILED);
        }
        let (_, long) = phone("MAIN=", &format!("launch terminal{}extra", " ".repeat(8000)));
        assert!(matches!(live_incoming(&long, &cfg), Some((_, Some(Launch::Reject)))));
        for text in ["launch a new project", "Explain launch vscode", "Approve", "Deny"] {
            let (_, ordinary) = phone("MAIN=", text);
            assert!(matches!(live_incoming(&ordinary, &cfg), Some((_, None))));
        }
    }

    #[test]
    fn phone_launch_replayed_as_chat_never_posts_or_downloads() {
        let bench = crate::test_support::temp_engine("");
        let conv = bench.engine.store.create("Phone intake").unwrap();
        let mut out = Outbox::default();
        for text in ["launch terminal", "action:launch:unknown"] {
            let (cfg, event) = phone("CLAUDE=", text);
            let mut msg = parse_incoming(&event, ACC, &cfg.groups).unwrap();
            msg.files.push(RemoteFile { id: "unused".into(), name: "unused.txt".into() });
            assert_eq!(deliver(&bench.engine, &cfg, &mut out, msg).as_deref(), Some(notice::LAUNCH_FAILED));
        }
        assert!(out.cursors.is_empty());
        assert!(bench.engine.store.load(&conv.id).unwrap().is_empty());
    }

    #[test]
    fn accepts_the_humans_own_messages_in_consiliums_groups() {
        let g = groups();
        let main = sync(ACC, json!({"message": "hi all", "timestamp": 7, "groupInfo": {"groupId": "MAIN="}}));
        assert_eq!(
            parse_incoming(&main, ACC, &g),
            Some(Incoming {
                origin: Origin::Council,
                text: "hi all".into(),
                timestamp: 7,
                files: vec![],
                group: "MAIN=".into()
            })
        );
        let own = sync(ACC, json!({"message": "just you", "timestamp": 8, "groupInfo": {"groupId": "CLAUDE="}}));
        assert_eq!(parse_incoming(&own, ACC, &g).unwrap().origin, Origin::Agent("claude".into()));
        let note = sync(ACC, json!({"message": "note", "destinationNumber": ACC}));
        assert!(parse_incoming(&note, ACC, &g).is_none());
    }

    #[test]
    fn takes_files_sent_from_the_phone() {
        let g = groups();
        let pic = sync(ACC, json!({"timestamp": 9, "groupInfo": {"groupId": "MAIN="},
            "attachments": [{"id": "abc123XYZ.jpg", "contentType": "image/jpeg"},
                            {"id": "q2", "contentType": "application/pdf", "filename": "plan.pdf"}]}));
        let m = parse_incoming(&pic, ACC, &g).expect("a picture with no text is still a message");
        assert_eq!(m.text, "");
        assert_eq!(m.group, "MAIN=");
        assert_eq!(m.files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["signal-abc123XY.jpg", "plan.pdf"]);
        assert_eq!(decode_base64("aGVsbG8gd29ybGQ=").unwrap(), b"hello world");
        assert_eq!(decode_base64("aGk").unwrap(), b"hi");
        assert_eq!(decode_base64("a*b"), None);
    }

    #[test]
    fn ignores_other_groups_other_chats_and_other_people() {
        let g = groups();
        let other_group = sync(ACC, json!({"message": "x", "groupInfo": {"groupId": "FAMILY="}}));
        assert_eq!(parse_incoming(&other_group, ACC, &g), None);
        let to_friend = sync(ACC, json!({"message": "x", "destinationNumber": "+15550000000"}));
        assert_eq!(parse_incoming(&to_friend, ACC, &g), None);
        let stranger = sync("+15559999999", json!({"message": "x", "groupInfo": {"groupId": "MAIN="}}));
        assert_eq!(parse_incoming(&stranger, ACC, &g), None);
        let incoming = json!({"method": "receive", "params": {"envelope": {"sourceNumber": "+15559999999",
            "dataMessage": {"message": "x", "groupInfo": {"groupId": "MAIN="}}}}});
        assert_eq!(parse_incoming(&incoming, ACC, &g), None);
        assert_eq!(parse_incoming(&main_without_setup(), ACC, &bridge::SignalGroups::default()), None);
    }

    #[test]
    fn reads_messages_in_the_subscribed_shape() {
        // What signal-cli actually sends to a client that asked with `subscribeReceive`.
        let g = groups();
        let wrap = |legacy: Value| {
            let env = legacy["params"]["envelope"].clone();
            json!({"jsonrpc": "2.0", "method": "receive",
                "params": {"subscription": 0, "result": {"account": ACC, "envelope": env}}})
        };
        let main = wrap(sync(ACC, json!({"message": "hello", "groupInfo": {"groupId": "MAIN="}, "timestamp": 7})));
        let got = parse_incoming(&main, ACC, &g).expect("the council group in the subscribed shape is read");
        assert_eq!(got.text, "hello");
        assert_eq!(got.timestamp, 7);
        let stranger = wrap(sync("+15559999999", json!({"message": "x", "groupInfo": {"groupId": "MAIN="}})));
        assert_eq!(parse_incoming(&stranger, ACC, &g), None);
        assert!(receive_envelope(&json!({"jsonrpc": "2.0", "id": "x", "result": 0})).is_none());
    }

    fn main_without_setup() -> Value {
        sync(ACC, json!({"message": "x", "groupInfo": {"groupId": ""}}))
    }

    fn ev(seq: u64, sender: &str, kind: &str, text: &str, requests: Vec<&str>) -> Event {
        let mut e: Event = serde_json::from_value(json!({
            "id": format!("e{seq}"), "seq": seq, "ts": 0, "conversation": "c", "sender": sender,
            "kind": kind, "text": text
        }))
        .unwrap();
        e.requests = requests.into_iter().map(String::from).collect();
        e
    }

    /// Hands out its chunks one per read, with a read timeout between them, like a socket.
    struct Chunky(Vec<Vec<u8>>, bool);
    impl std::io::Read for Chunky {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            self.1 = !self.1;
            if self.1 {
                return Err(std::io::ErrorKind::WouldBlock.into());
            }
            if self.0.is_empty() {
                return Ok(0);
            }
            let mut c = self.0.remove(0);
            let n = c.len().min(out.len());
            out[..n].copy_from_slice(&c[..n]);
            if n < c.len() {
                self.0.insert(0, c.split_off(n));
            }
            Ok(n)
        }
    }

    #[test]
    fn a_message_split_by_a_read_timeout_arrives_whole() {
        let msg = sync(ACC, json!({"message": "héllo", "groupInfo": {"groupId": "MAIN="}})).to_string();
        let bytes = format!("{msg}\n").into_bytes();
        // Split inside the two-byte "é" as well, and between lines.
        let cut = msg.find('é').unwrap() + 1;
        let chunks = vec![bytes[..10].to_vec(), bytes[10..cut].to_vec(), bytes[cut..].to_vec(), b"{\"a\":1}\n".to_vec()];
        let mut r = BufReader::with_capacity(4, Chunky(chunks, false));
        let mut buf = Vec::new();
        let mut lines = Vec::new();
        loop {
            match read_whole_line(&mut r, &mut buf) {
                Ok(Some(l)) => lines.push(l),
                Ok(None) => {}
                Err(_) => break,
            }
        }
        assert_eq!(lines, vec![format!("{msg}\n"), "{\"a\":1}\n".to_string()]);
        let v: Value = serde_json::from_str(&lines[0]).unwrap();
        assert_eq!(parse_incoming(&v, "+15551234567", &groups()).unwrap().text, "héllo");
    }

    #[test]
    fn receipt_is_sent_to_the_original_group_before_the_chat_can_post() {
        let event = sync(ACC, json!({"message": "first", "timestamp": 7, "groupInfo": {"groupId": "CLAUDE="}}));
        let first = parse_incoming(&event, ACC, &groups()).unwrap();
        let (post, incoming) = mpsc::sync_channel(1);
        let notices = std::cell::RefCell::new(Vec::new());
        acknowledge_and_queue(first.clone(), notice::RECEIVED, &post, |group, text| {
            assert_eq!(incoming.try_recv(), Err(mpsc::TryRecvError::Empty));
            notices.borrow_mut().push((group.to_owned(), text.to_owned()));
        });
        assert_eq!(*notices.borrow(), [("CLAUDE=".to_string(), notice::RECEIVED.to_string())]);

        // A prior post is blocked and the bounded queue is full. A later intake still gets
        // an immediate receipt and a truthful failure notice rather than blocking on the queue.
        let mut second = first.clone();
        second.timestamp += 1;
        acknowledge_and_queue(second, notice::RECEIVED, &post, |group, text| {
            notices.borrow_mut().push((group.to_owned(), text.to_owned()));
        });
        assert_eq!(incoming.try_recv().unwrap(), first);
        assert_eq!(incoming.try_recv(), Err(mpsc::TryRecvError::Empty));
        assert_eq!(*notices.borrow(), [
            ("CLAUDE=".to_string(), notice::RECEIVED.to_string()),
            ("CLAUDE=".to_string(), notice::RECEIVED.to_string()),
            ("CLAUDE=".to_string(), notice::NOT_POSTED.to_string()),
        ]);
    }

    #[test]
    fn receipt_reports_only_positive_provider_usage_and_ready_local_ais() {
        let mut board = crate::tasks::Board::default();
        for (id, status) in [(1, "done"), (2, "done"), (3, "doing")] {
            board.tasks.push(serde_json::from_value(json!({"id": id, "title": "t", "status": status, "by": "claude", "updated": 0})).unwrap());
        }
        let mut usage = crate::usage::Snapshot::default();
        for (id, remaining_percent) in [
            ("claude", 34), ("gemini", 1), ("gpt", 0), ("deepseek", 50),
            ("provider-unavailable", 80), ("local-ready", 13), ("local-exhausted", 0),
        ] {
            usage.agents.insert(id.into(), crate::agents::UsageStatus {
                remaining_percent, windows: vec![], model: None, overall: None, resets_available: None,
            });
        }
        let council = [
            "claude", "gpt", "gemini", "grok", "deepseek", "provider-unavailable",
            "local-ready", "local-muted", "local-off", "local-starting", "local-unavailable", "local-exhausted",
        ].map(str::to_owned);
        let switched_off = ["deepseek".into(), "local-muted".into()];
        let members = crate::usage::status_members(&council, &switched_off, &usage, |id| {
            !matches!(id, "provider-unavailable" | "local-unavailable")
        });
        let text = receipt_text(
            &board,
            &usage,
            &members,
            Some("Hive mind: Mac connected, Laptop disconnected."),
            |id| Some(match id {
                "claude" => ReceiptAi::Provider("Claude"),
                "gpt" => ReceiptAi::Provider("ChatGPT"),
                "gemini" => ReceiptAi::Provider("Gemini"),
                "grok" => ReceiptAi::Provider("Grok"),
                "deepseek" => ReceiptAi::Provider("DeepSeek"),
                "provider-unavailable" => ReceiptAi::Provider("Unavailable provider"),
                "local-ready" => ReceiptAi::Local("Ready model"),
                "local-muted" => ReceiptAi::Local("Muted model"),
                "local-unavailable" => ReceiptAi::Local("Unavailable model"),
                "local-exhausted" => ReceiptAi::Local("Exhausted model"),
                _ => return None,
            }),
        );
        assert_eq!(
            text,
            format!("{}\nTasks: 2 of 3 done (66%).\nUsage left: Claude 34%, Gemini 1%.\nActive local AIs: Ready model.\nHive mind: Mac connected, Laptop disconnected.", notice::RECEIVED)
        );
        assert!(generated_notice(&text), "the longer receipt must not echo back into the chat");
        assert!(generated_notice("Consilium hive mind:\n\u{1f7e2} Mac connected to PC."), "hive mind notices must not echo back either");
    }

    #[test]
    fn receipt_uses_disconnected_status_and_omits_empty_council_lines() {
        assert_eq!(
            receipt_text(
                &crate::tasks::Board::default(),
                &crate::usage::Snapshot::default(),
                &["claude"],
                None,
                |_| Some(ReceiptAi::Provider("Claude")),
            ),
            format!("{}\nTasks: 0 of 0 done (0%).\nHive mind: disconnected.", notice::RECEIVED)
        );
    }

    #[test]
    fn only_special_posting_outcomes_have_a_second_notice() {
        assert_eq!(posting_follow_up(false, &["gemini".into()]), None);
        assert_eq!(posting_follow_up(false, &["claude".into(), "gemini".into()]), None);
        assert_eq!(
            posting_follow_up(true, &["claude".into()]).as_deref(),
            Some("Consilium: Decision received and passed to Claude.")
        );
        assert_eq!(posting_follow_up(false, &[]).as_deref(), Some(notice::NO_AI));
    }

    #[test]
    fn verified_signal_clients_can_post_without_echoing_bridge_notices() {
        let aci = "a1b2c3d4-e5f6-7890-abcd-ef1234567890";
        let cfg = BridgeConfig { account: ACC.into(), groups: groups(), allowed_acis: vec![aci.into()], ..Default::default() };
        let mut event = sync(ACC, json!({"message": "hello from my linked device", "timestamp": 7, "groupInfo": {"groupId": "MAIN="}}));
        assert!(verified_incoming(&event, &cfg).is_some(), "legacy own-account envelope");
        event["params"]["envelope"]["sourceDevice"] = json!(4);
        event["params"]["envelope"]["sourceUuid"] = json!(aci);
        assert!(verified_incoming(&event, &cfg).is_some(), "verified linked client");
        event["params"]["envelope"]["sourceUuid"] = json!("00000000-0000-0000-0000-000000000000");
        assert!(verified_incoming(&event, &cfg).is_none(), "wrong exposed ACI");
        event["params"]["envelope"]["sourceUuid"] = json!(aci);
        for text in [notice::RECEIVED, notice::NOT_POSTED, notice::BACK_ONLINE, "Startup check on Consilium (test)"] {
            event["params"]["envelope"]["syncMessage"]["sentMessage"]["message"] = json!(text);
            assert!(verified_incoming(&event, &cfg).is_none(), "bridge-generated echo");
        }
    }

    #[test]
    fn a_buffered_repeat_has_no_second_receipt() {
        let event = sync(ACC, json!({"message": "hello", "timestamp": 7, "groupInfo": {"groupId": "MAIN="}}));
        let first = parse_incoming(&event, ACC, &groups()).unwrap();
        let mut accepted = RecentInbound::default();
        assert!(accepted.first(&first));
        assert!(!accepted.first(&first.clone()));
    }

    #[test]
    fn replies_use_one_group_and_include_the_owner_as_a_recipient() {
        let g = groups();
        let desktop = ev(1, "human", "message", "Desktop", vec![]);
        let mut reply = ev(2, "claude", "message", "Reply", vec![]);
        assert_eq!(reply_group(std::slice::from_ref(&desktop), &reply, &g), None);
        reply.trigger = Some(desktop.id.clone());
        assert_eq!(reply_group(std::slice::from_ref(&desktop), &reply, &g), Some("MAIN="));

        let params = group_send_params("MAIN=", "reply", &["phone-report.pdf".into()]);
        assert_eq!(params, json!({"groupId":"MAIN=", "message":"reply", "notifySelf":true, "attachments":["phone-report.pdf"]}));

        let cfg = BridgeConfig { account: ACC.into(), ..Default::default() };
        let success = |group, number| json!({"results":[{"groupId":group, "type":"SUCCESS", "recipientAddress":{"number":number}}]});
        assert!(group_send_accepted(Some(&cfg), "MAIN=", &success("MAIN=", ACC)));
        assert!(!group_send_accepted(Some(&cfg), "MAIN=", &success("MAIN=", "+15550000000")));
        assert!(!group_send_accepted(Some(&cfg), "MAIN=", &success("WRONG=", ACC)));
        assert!(!group_send_accepted(Some(&cfg), "MAIN=", &json!({"timestamp":42, "results":[]})));
    }

    #[test]
    fn answered_requests_are_no_longer_pending() {
        let events = vec![
            ev(1, "claude", "message", "a", vec!["May I delete X?"]),
            ev(2, "gemini", "message", "b", vec!["Install Y?"]),
            ev(3, "human", "message", "Approved: May I delete X?", vec![]),
        ];
        assert_eq!(pending_requests(&events), vec![("Install Y?".to_string(), "gemini".to_string())]);
    }

    #[test]
    fn messages_and_consilium_notes_are_sent() {
        let mut from_phone = ev(1, "human", "message", "hi", vec![]);
        from_phone.via = Some("Signal".into());
        assert_eq!(outbound_text(&from_phone), None);
        let from_mac = ev(2, "human", "message", "hi from mac", vec![]);
        assert_eq!(outbound_text(&from_mac), Some("You: hi from mac".to_string()));
        assert!(outbound_text(&ev(3, "claude", "message", "done", vec![])).unwrap().starts_with("Claude: done"));
        assert!(outbound_text(&ev(4, "consilium", "system", "updated", vec![])).unwrap().starts_with("[Consilium]\nupdated"));
        assert_eq!(outbound_text(&ev(5, "claude", "seen", "", vec![])), None);
        let long = outbound_text(&ev(6, "claude", "message", &"x".repeat(9000), vec![])).unwrap();
        assert!(long.chars().count() < MAX_OUT + 50 && long.ends_with("(the rest is in Consilium)"));
    }
}

#[cfg(test)]
mod live {
    /// Creates the real groups on the linked account. Run by hand: `cargo test --lib live_groups -- --ignored`.
    #[test]
    #[ignore]
    fn live_groups() {
        let members: Vec<String> = ["claude", "gpt", "gemini"].iter().map(|s| s.to_string()).collect();
        let cfg = super::ensure_groups(&crate::bridge::config_path(None), &members).unwrap();
        assert!(!cfg.groups.main.is_empty());
        assert_eq!(cfg.groups.agents.len(), 3);
    }
}
