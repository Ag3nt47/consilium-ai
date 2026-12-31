//! Human-confirmed process control. All remote operations are typed and address one paired host.
//! A fresh native process identity is examined before either local or remote review; only the
//! exact instance is eligible for a subsequent native stop. Chat, command auto-run and agents
//! have no action entry point here.

use crate::peer_protocol::PeerPacket;
use crate::process_control_native::{self, ProcessIdentity, ProcessTarget, StopOutcome};
use crate::process_policy::{self, Decision, PolicyAction, PolicyReview, Proposal, PublicRule};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, Window};
use tauri_plugin_dialog::{
    DialogExt, MessageDialogButtons, MessageDialogKind, MessageDialogResult,
};
use tokio::sync::{oneshot, Semaphore};

pub(crate) const REQUEST_KIND: &str = "process_action_request_v1";
pub(crate) const RESPONSE_KIND: &str = "process_action_response_v1";
const MAX_REQUEST_AGE_MS: u64 = 30_000;
// Permit ordinary clock differences, but a review cannot be made valid by a substantially
// future-dated payload or by the durable chat packet's reconnect-time re-signing.
const MAX_FUTURE_SKEW_MS: u64 = 5_000;
const REVIEW_TIME: Duration = Duration::from_secs(60);
const STOP_TIMEOUT: Duration = Duration::from_secs(75);
const INSPECT_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
enum Operation {
    Prepare { target: ProcessTarget },
    Stop { identity: ProcessIdentity },
    ReviewPolicy { subject: PolicySubject },
    ApplyPolicy { proposal: Proposal },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum PolicySubject {
    Process { target: ProcessTarget },
    Rule { key: String, revision: u64 },
}

#[derive(Debug, Serialize, Deserialize)]
struct Request {
    request_id: String,
    /// Original source dispatch time, immutable inside the authenticated control payload.
    requested_at_ms: u64,
    operation: Operation,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub(crate) enum ActionResult {
    Prepared {
        identity: ProcessIdentity,
    },
    StopResult {
        outcome: StopOutcome,
        receipt_id: String,
    },
    PolicyPrepared {
        review: PolicyReview,
    },
    PolicyResult {
        rule: Option<PublicRule>,
        receipt_id: String,
    },
    Declined,
    Failed {
        detail: String,
    },
}

#[derive(Debug, Serialize, Deserialize)]
struct Response {
    request_id: String,
    result: ActionResult,
}

struct Waiting {
    node_id: String,
    binding: String,
    sender: oneshot::Sender<ActionResult>,
}

static APP: OnceLock<AppHandle> = OnceLock::new();
static WAITING: OnceLock<Mutex<HashMap<String, Waiting>>> = OnceLock::new();
static REMOTE_WORK: Semaphore = Semaphore::const_new(4);
static REVIEWING: AtomicBool = AtomicBool::new(false);

pub(crate) fn initialize(app: AppHandle) {
    let _ = APP.set(app);
}

/// The running app, for the parts of it that show a dialog without a command of the window.
pub(crate) fn app() -> Option<&'static AppHandle> {
    APP.get()
}

fn waiting() -> &'static Mutex<HashMap<String, Waiting>> {
    WAITING.get_or_init(|| Mutex::new(HashMap::new()))
}

fn clean(text: &str, limit: usize) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(limit)
        .collect()
}

fn failed(detail: &str) -> ActionResult {
    ActionResult::Failed {
        detail: clean(&crate::redact::scrub(detail), 500),
    }
}

fn valid_request_id(request_id: &str) -> bool {
    uuid::Uuid::parse_str(request_id).is_ok_and(|id| id.to_string() == request_id)
}

fn recent_timestamp(timestamp: u64, now: u64, max_age_ms: u64) -> bool {
    timestamp != 0
        && timestamp.saturating_sub(now) <= MAX_FUTURE_SKEW_MS
        && now.saturating_sub(timestamp) <= max_age_ms
}

fn fresh_request_times(requested: u64, packet: u64, now: u64, max_age_ms: u64) -> bool {
    // Packet and payload are both stamped by the source clock. The durable packet may be
    // signed again later, but the payload must precede it and still be within its own lifetime.
    requested <= packet
        && recent_timestamp(requested, now, max_age_ms)
        && recent_timestamp(packet, now, max_age_ms)
}

fn review_remaining_ms(requested: u64, now: u64) -> u64 {
    (REVIEW_TIME.as_millis() as u64).saturating_sub(now.saturating_sub(requested))
}

fn current_review(requested: u64, deadline: Instant) -> bool {
    Instant::now() <= deadline
        && recent_timestamp(
            requested,
            crate::store::now_ms(),
            REVIEW_TIME.as_millis() as u64,
        )
}

fn valid_target(target: &ProcessTarget) -> bool {
    target.pid > 0
        && target.start_time_secs > 0
        && !target.name.is_empty()
        && target.name.chars().count() <= 160
        && !target.name.chars().any(char::is_control)
}

fn valid_identity(identity: &ProcessIdentity) -> bool {
    identity.pid > 0
        && identity.start_time_secs > 0
        && !identity.name.is_empty()
        && identity.name.chars().count() <= 160
        && !identity.name.chars().any(char::is_control)
        && !identity.token.is_empty()
        && identity.token.chars().count() <= 256
        && !identity.token.chars().any(char::is_control)
}

fn matches_target(target: &ProcessTarget, identity: &ProcessIdentity) -> bool {
    valid_identity(identity)
        && target.pid == identity.pid
        && target.name == identity.name
        && target.start_time_secs == identity.start_time_secs
}

fn peer_name(node: &str) -> Option<String> {
    let link = crate::link_handle().filter(|link| link.enabled())?;
    let peer = link
        .status()
        .peers
        .into_iter()
        .find(|peer| peer.node_id == node && peer.connected)?;
    Some(format!(
        "{} ({})",
        clean(&peer.name, 120),
        clean(&peer.node_id, 12)
    ))
}

/// The local fingerprint of one enrolled peer's key. A new key invalidates every
/// outstanding source confirmation, destination review and pending result for this pairing.
#[derive(Clone)]
struct PairedComputer {
    node_id: String,
    name: String,
    binding: String,
}

impl PairedComputer {
    fn connected(node: &str) -> Option<Self> {
        let link = crate::link_handle().filter(|link| link.enabled())?;
        Self::new(node, link.pairing_binding(node)?)
    }

    fn authenticated(packet: &PeerPacket) -> Option<Self> {
        let link = crate::link_handle().filter(|link| link.enabled())?;
        Self::new(&packet.node_id, link.packet_pairing_binding(packet)?)
    }

    fn new(node: &str, binding: String) -> Option<Self> {
        let peer = Self {
            node_id: node.into(),
            name: peer_name(node)?,
            binding,
        };
        peer.current().then_some(peer)
    }

    fn still_paired(&self) -> bool {
        crate::link_handle().is_some_and(|link| {
            link.enabled()
                && link.pairing_binding(&self.node_id).as_deref() == Some(self.binding.as_str())
        })
    }

    fn current(&self) -> bool {
        self.still_paired()
            && crate::link_handle()
                .is_some_and(|link| link.session_generation(&self.node_id).is_some())
    }
}

#[derive(Clone)]
struct RemoteReview {
    peer: PairedComputer,
    requested_at_ms: u64,
    deadline: Instant,
}

impl RemoteReview {
    fn current(&self) -> bool {
        current_review(self.requested_at_ms, self.deadline) && self.peer.current()
    }
}

const REVIEW_EXPIRED: &str =
    "The process-action review expired, or the requesting computer disconnected or changed its pairing.";

fn envelope(kind: &str, text: String) -> serde_json::Value {
    serde_json::json!({
        "conversation": "", "title": "", "id": uuid::Uuid::new_v4().to_string(),
        "sender": "system", "kind": kind, "to": [], "text": text,
    })
}

fn send_response(peer: &PairedComputer, request_id: String, result: ActionResult) {
    let Some(link) = crate::link_handle() else {
        return;
    };
    let Ok(text) = serde_json::to_string(&Response { request_id, result }) else {
        return;
    };
    let _ = link.send_bound_chat(
        &peer.node_id,
        &peer.binding,
        envelope(RESPONSE_KIND, text),
        true,
    );
}

async fn fetch(
    peer: &PairedComputer,
    operation: Operation,
    timeout: Duration,
) -> Result<ActionResult, String> {
    if !peer.current() {
        return Err(
            "The computer disconnected or changed its pairing. Refresh the inventory.".into(),
        );
    }
    let link = crate::link_handle().ok_or("The computer link is unavailable.")?;
    let request_id = uuid::Uuid::new_v4().to_string();
    let text = serde_json::to_string(&Request {
        request_id: request_id.clone(),
        requested_at_ms: crate::store::now_ms(),
        operation,
    })
    .map_err(|error| error.to_string())?;
    let (sender, receiver) = oneshot::channel();
    waiting().lock().unwrap().insert(
        request_id.clone(),
        Waiting {
            node_id: peer.node_id.clone(),
            binding: peer.binding.clone(),
            sender,
        },
    );
    if let Err(error) = link.send_bound_chat(
        &peer.node_id,
        &peer.binding,
        envelope(REQUEST_KIND, text),
        true,
    ) {
        waiting().lock().unwrap().remove(&request_id);
        return Err(format!("Could not contact the paired computer: {error}"));
    }
    let reply = tokio::time::timeout(timeout, receiver).await;
    waiting().lock().unwrap().remove(&request_id);
    if !peer.still_paired() {
        return Err("The computer changed its pairing or the link was disabled. Refresh the inventory for the actual outcome.".into());
    }
    match reply {
        Ok(Ok(result)) => Ok(result),
        _ => Err(format!("No confirmed process-action result arrived for {request_id}. Refresh the inventory before retrying.")),
    }
}

pub(crate) fn take_response(packet: &PeerPacket, text: &str) {
    let Some(link) = crate::link_handle().filter(|link| link.enabled()) else {
        return;
    };
    let Some(binding) = link.packet_pairing_binding(packet) else {
        return;
    };
    take_bound_response(&packet.node_id, &binding, text);
}

fn take_bound_response(node: &str, binding: &str, text: &str) {
    let Ok(response) = serde_json::from_str::<Response>(text) else {
        return;
    };
    if !valid_request_id(&response.request_id) {
        return;
    }
    let pending = {
        let mut pending = waiting().lock().unwrap();
        if !pending
            .get(&response.request_id)
            .is_some_and(|entry| entry.node_id == node && entry.binding == binding)
        {
            return;
        }
        pending.remove(&response.request_id)
    };
    if let Some(pending) = pending {
        let result = match response.result {
            ActionResult::Failed { detail } => failed(&detail),
            ActionResult::StopResult { ref receipt_id, .. }
            | ActionResult::PolicyResult { ref receipt_id, .. }
                if receipt_id != &response.request_id =>
            {
                failed("The paired computer returned a mismatched process-action receipt.")
            }
            other => other,
        };
        let _ = pending.sender.send(result);
    }
}

struct ReviewGuard;
impl Drop for ReviewGuard {
    fn drop(&mut self) {
        REVIEWING.store(false, Ordering::Release);
    }
}

async fn confirm(
    window: &Window,
    identity: &ProcessIdentity,
    destination: &str,
    peer: Option<&str>,
    remote_request: bool,
) -> Result<bool, String> {
    let review = if let Some(requester) = peer {
        format!("The paired computer {requester} requests an exact process stop on this computer.")
    } else {
        format!("Stop this exact process on {destination}?")
    };
    let action = if remote_request {
        "Request stop"
    } else {
        "Stop process"
    };
    let remote_review = if remote_request {
        " The paired computer must also confirm the action on its own native review."
    } else {
        ""
    };
    let detail = format!("{review}\n\n{} (PID {})\nStart identity: {}\n\nStopping can discard unsaved work. The process identity is checked again immediately before stopping.{remote_review}", identity.name, identity.pid, identity.token);
    native_confirm(window, "Review process stop", detail, action).await
}

async fn native_confirm(
    window: &Window,
    title: &str,
    detail: String,
    action: &str,
) -> Result<bool, String> {
    if REVIEWING.swap(true, Ordering::AcqRel) {
        return Err("A process action is already being reviewed on this computer.".into());
    }
    let _guard = ReviewGuard;
    let (decision, result) = oneshot::channel();
    window
        .app_handle()
        .dialog()
        .message(detail)
        .title(title)
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(
            action.into(),
            "Cancel".into(),
        ))
        .parent(window)
        .show_with_result(move |decision_result| {
            let _ = decision.send(decision_result);
        });
    Ok(matches!(result.await, Ok(MessageDialogResult::Custom(button)) if button == action))
}

async fn confirm_policy(
    window: &Window,
    proposal: &Proposal,
    destination: &str,
    peer: Option<&str>,
    remote_request: bool,
) -> Result<bool, String> {
    let request = if let Some(requester) = peer {
        format!("The paired computer {requester} requests this policy change on this computer.")
    } else {
        format!("Review executable policy on {destination}.")
    };
    let effect = match proposal.resulting_decision() {
        Some(Decision::Allow) => "Allow removes Consilium's executable block for matching instances.",
        Some(Decision::Block) => "Block applies to current and future same-account instances of this exact executable version while Consilium is open. It monitors matching running process names and stops only instances with the verified executable identity. A shared executable can run different work, including unrelated scripts. Stopping can discard unsaved work. Brief or renamed instances may escape monitoring.",
        None => "Undo removes the most recent policy change and leaves no executable rule.",
    };
    let remote_review = if remote_request {
        " The paired computer must also review this change in its own native window."
    } else {
        ""
    };
    let unavailable = if !remote_request
        && proposal.resulting_decision() == Some(Decision::Block)
        && !process_policy::supported()
    {
        " Native executable enforcement is currently unavailable on this computer."
    } else {
        ""
    };
    let detail = format!("{request}\n\n{}: {}\nExecutable identity: {}\n\n{effect} The rule is stored on the owning computer. Enforcement runs only while Consilium is open. Undo changes the rule and cannot restart ended processes.{unavailable}{remote_review}", proposal.action.label(), proposal.executable.name, proposal.executable.key);
    let action = match (remote_request, proposal.action) {
        (true, PolicyAction::Allow) => "Request allow",
        (true, PolicyAction::Block) => "Request block",
        (true, PolicyAction::Undo) => "Request undo",
        (false, PolicyAction::Allow) => "Allow executable",
        (false, PolicyAction::Block) => "Block executable",
        (false, PolicyAction::Undo) => "Undo policy change",
    };
    native_confirm(window, "Review executable policy", detail, action).await
}

async fn prepare(target: ProcessTarget) -> ActionResult {
    if !valid_target(&target) {
        return failed("Refresh the process inventory and choose a known process instance.");
    }
    match tokio::task::spawn_blocking(move || process_control_native::inspect(&target)).await {
        Ok(Ok(identity)) => ActionResult::Prepared { identity },
        Ok(Err(error)) => failed(&error),
        Err(error) => failed(&error.to_string()),
    }
}

async fn prepare_policy(subject: PolicySubject) -> ActionResult {
    let result = tokio::task::spawn_blocking(move || match subject {
        PolicySubject::Process { target } if valid_target(&target) => {
            process_policy::review_process(&target)
        }
        PolicySubject::Process { .. } => {
            Err("Refresh the process inventory and choose a known process instance.".into())
        }
        PolicySubject::Rule { key, revision } => process_policy::review_rule(&key, revision),
    })
    .await;
    match result {
        Ok(Ok(review)) => ActionResult::PolicyPrepared { review },
        Ok(Err(error)) => failed(&error),
        Err(error) => failed(&error.to_string()),
    }
}

fn matches_policy_subject(subject: &PolicySubject, review: &PolicyReview) -> bool {
    if !process_policy::valid_executable(&review.executable) {
        return false;
    }
    if review.rule.as_ref().is_some_and(|rule| {
        rule.executable != review.executable
            || rule.revision == 0
            || rule.revision > review.registry_revision
    }) {
        return false;
    }
    match subject {
        PolicySubject::Process { target } => review
            .identity
            .as_ref()
            .is_some_and(|identity| matches_target(target, identity)),
        PolicySubject::Rule { key, revision } => {
            review.identity.is_none()
                && review
                    .rule
                    .as_ref()
                    .is_some_and(|rule| &rule.executable.key == key && &rule.revision == revision)
        }
    }
}

fn receipt_path(data: &Path, request_id: &str) -> Result<PathBuf, String> {
    if !valid_request_id(request_id) {
        return Err("Invalid process-action request identifier.".into());
    }
    let dir = data.join("process-action-receipts");
    Ok(dir.join(format!("{request_id}.json")))
}

#[derive(Serialize)]
struct Receipt<'a> {
    request_id: &'a str,
    origin: &'a str,
    identity: &'a ProcessIdentity,
    approved_at_ms: u64,
    result: Option<&'a ActionResult>,
}

fn claim_receipt(path: &Path, receipt: &impl Serialize) -> std::io::Result<()> {
    std::fs::create_dir_all(
        path.parent()
            .ok_or_else(|| std::io::Error::other("Process-action receipt has no parent"))?,
    )?;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    file.write_all(&serde_json::to_vec(receipt).map_err(std::io::Error::other)?)?;
    file.sync_all()
}

fn finish_receipt(path: &Path, receipt: &impl Serialize) -> std::io::Result<()> {
    serde_json::to_vec(receipt)
        .map_err(std::io::Error::other)
        .and_then(|bytes| crate::store::write_atomic(path, &bytes))
}

fn execute(
    data: &Path,
    request_id: &str,
    origin: &str,
    identity: &ProcessIdentity,
) -> ActionResult {
    if !valid_identity(identity) {
        return failed("The process identity is invalid. Refresh the inventory.");
    }
    let Ok(path) = receipt_path(data, request_id) else {
        return failed("Invalid process-action request identifier.");
    };
    let mut receipt = Receipt {
        request_id,
        origin,
        identity,
        approved_at_ms: crate::store::now_ms(),
        result: None,
    };
    // Claim before any OS action; a crash or replay may leave an unknown result but cannot repeat it.
    if let Err(error) = claim_receipt(&path, &receipt) {
        return failed(&format!(
            "Process action was already claimed or could not be recorded: {error}"
        ));
    }
    let result = match process_control_native::stop(identity) {
        Ok(outcome) => ActionResult::StopResult {
            outcome,
            receipt_id: request_id.into(),
        },
        Err(error) => failed(&error),
    };
    receipt.result = Some(&result);
    let persisted = finish_receipt(&path, &receipt);
    if persisted.is_err() {
        return failed("The process action finished, but its final receipt could not be saved. Do not retry until you refresh the process inventory.");
    }
    result
}

#[derive(Serialize)]
struct PolicyReceipt<'a> {
    request_id: &'a str,
    origin: &'a str,
    proposal: &'a Proposal,
    approved_at_ms: u64,
    result: Option<&'a ActionResult>,
}

fn execute_policy(
    data: &Path,
    request_id: &str,
    origin: &str,
    proposal: &Proposal,
) -> ActionResult {
    let Ok(path) = receipt_path(data, request_id) else {
        return failed("Invalid process-action request identifier.");
    };
    let mut receipt = PolicyReceipt {
        request_id,
        origin,
        proposal,
        approved_at_ms: crate::store::now_ms(),
        result: None,
    };
    if let Err(error) = claim_receipt(&path, &receipt) {
        return failed(&format!(
            "Policy action was already claimed or could not be recorded: {error}"
        ));
    }
    let result = match process_policy::apply(proposal) {
        Ok(rule) => ActionResult::PolicyResult {
            rule,
            receipt_id: request_id.into(),
        },
        Err(error) => failed(&error),
    };
    receipt.result = Some(&result);
    if finish_receipt(&path, &receipt).is_err() {
        return failed("The policy review finished, but its final receipt could not be saved. Refresh the executable policy before retrying.");
    }
    result
}

/// Revalidate the human review on the blocking worker as well. Hold the enrollment
/// binding through the native operation/registry write so a concurrent re-pair cannot
/// authorize an old review. The action does not call PeerLink while the lock is held.
fn run_confirmed(
    review: Option<RemoteReview>,
    action: impl FnOnce() -> ActionResult,
) -> ActionResult {
    let Some(review) = review else {
        return action();
    };
    if !review.current() {
        return failed(REVIEW_EXPIRED);
    }
    let Some(link) = crate::link_handle() else {
        return failed(REVIEW_EXPIRED);
    };
    link.with_current_pairing(&review.peer.node_id, &review.peer.binding, || {
        if !current_review(review.requested_at_ms, review.deadline) {
            return failed(REVIEW_EXPIRED);
        }
        action()
    })
    .unwrap_or_else(|| failed(REVIEW_EXPIRED))
}

async fn approved_policy(
    request_id: String,
    origin: String,
    proposal: Proposal,
    review: Option<RemoteReview>,
) -> ActionResult {
    let Some(data) = crate::data_dir() else {
        return failed("Process-action receipt storage is unavailable.");
    };
    match tokio::task::spawn_blocking(move || {
        run_confirmed(review, || {
            execute_policy(&data, &request_id, &origin, &proposal)
        })
    })
    .await
    {
        Ok(result) => result,
        Err(error) => failed(&error.to_string()),
    }
}

async fn approved_stop(
    request_id: String,
    origin: String,
    identity: ProcessIdentity,
    review: Option<RemoteReview>,
) -> ActionResult {
    let Some(data) = crate::data_dir() else {
        return failed("Process-action receipt storage is unavailable.");
    };
    match tokio::task::spawn_blocking(move || {
        run_confirmed(review, || execute(&data, &request_id, &origin, &identity))
    })
    .await
    {
        Ok(result) => result,
        Err(error) => failed(&error.to_string()),
    }
}

/// Only the app's main native window can originate a human stop request. A remote host still
/// reviews the precise instance independently before its own native process operation.
pub(crate) async fn request_stop(
    window: Window,
    node: Option<String>,
    target: ProcessTarget,
) -> Result<ActionResult, String> {
    if window.label() != "main" {
        return Err("Review process actions in the main Consilium window.".into());
    }
    if !valid_target(&target) {
        return Err("Refresh the process inventory and choose a known process instance.".into());
    }
    let peer = node
        .as_deref()
        .map(|node| PairedComputer::connected(node).ok_or("Choose a connected paired computer."))
        .transpose()?;
    let (destination, prepared) = if let Some(peer) = &peer {
        let result = fetch(
            peer,
            Operation::Prepare {
                target: target.clone(),
            },
            INSPECT_TIMEOUT,
        )
        .await?;
        (peer.name.clone(), result)
    } else {
        ("this computer".into(), prepare(target.clone()).await)
    };
    let identity = match prepared {
        ActionResult::Prepared { identity } if matches_target(&target, &identity) => identity,
        ActionResult::Prepared { .. } => {
            return Err("The process changed before review. Refresh the inventory.".into())
        }
        result @ (ActionResult::Declined | ActionResult::Failed { .. }) => return Ok(result),
        _ => {
            return Err("The paired computer did not return a process identity for review.".into())
        }
    };
    if !confirm(&window, &identity, &destination, None, peer.is_some()).await? {
        return Ok(ActionResult::Declined);
    }
    if let Some(peer) = peer {
        match fetch(&peer, Operation::Stop { identity }, STOP_TIMEOUT).await? {
            result @ (ActionResult::StopResult { .. }
            | ActionResult::Declined
            | ActionResult::Failed { .. }) => Ok(result),
            _ => Err(
                "The paired computer did not return a stop outcome. Refresh the inventory.".into(),
            ),
        }
    } else {
        Ok(approved_stop(
            uuid::Uuid::new_v4().to_string(),
            "local".into(),
            identity,
            None,
        )
        .await)
    }
}

pub(crate) async fn request_policy(
    window: Window,
    node: Option<String>,
    action: PolicyAction,
    subject: PolicySubject,
) -> Result<ActionResult, String> {
    if window.label() != "main" {
        return Err("Review executable policies in the main Consilium window.".into());
    }
    let peer = node
        .as_deref()
        .map(|node| PairedComputer::connected(node).ok_or("Choose a connected paired computer."))
        .transpose()?;
    let (destination, prepared) = if let Some(peer) = &peer {
        let result = fetch(
            peer,
            Operation::ReviewPolicy {
                subject: subject.clone(),
            },
            INSPECT_TIMEOUT,
        )
        .await?;
        (peer.name.clone(), result)
    } else {
        (
            "this computer".into(),
            prepare_policy(subject.clone()).await,
        )
    };
    let review = match prepared {
        ActionResult::PolicyPrepared { review } if matches_policy_subject(&subject, &review) => {
            review
        }
        result @ (ActionResult::Declined | ActionResult::Failed { .. }) => return Ok(result),
        _ => {
            return Err(
                "The executable policy changed or could not be reviewed. Refresh the inventory."
                    .into(),
            )
        }
    };
    if action == PolicyAction::Undo && review.rule.is_none() {
        return Err("There is no executable rule to undo.".into());
    }
    let proposal = Proposal::for_review(action, review);
    if !confirm_policy(&window, &proposal, &destination, None, peer.is_some()).await? {
        return Ok(ActionResult::Declined);
    }
    if let Some(peer) = peer {
        let result = fetch(
            &peer,
            Operation::ApplyPolicy {
                proposal: proposal.clone(),
            },
            STOP_TIMEOUT,
        )
        .await?;
        match &result {
            ActionResult::PolicyResult { rule, .. }
                if rule.as_ref().map(|rule| rule.decision) == proposal.resulting_decision()
                    && rule.as_ref().is_none_or(|rule| rule.executable == proposal.executable && rule.revision > 0) => Ok(result),
            ActionResult::Declined | ActionResult::Failed { .. } => Ok(result),
            _ => Err("The paired computer did not return a policy result. Refresh the executable policy.".into()),
        }
    } else {
        Ok(approved_policy(
            uuid::Uuid::new_v4().to_string(),
            "local".into(),
            proposal,
            None,
        )
        .await)
    }
}

/// This function is reached only by a deduplicated, authenticated PeerLink control packet.
pub(crate) fn take_request(packet: &PeerPacket, text: &str) {
    let Ok(request) = serde_json::from_str::<Request>(text) else {
        return;
    };
    if !valid_request_id(&request.request_id) {
        return;
    }
    let Some(peer) = PairedComputer::authenticated(packet) else {
        return;
    };
    let max_age = match &request.operation {
        Operation::Prepare { .. } | Operation::ReviewPolicy { .. } => {
            INSPECT_TIMEOUT.as_millis() as u64
        }
        Operation::Stop { .. } | Operation::ApplyPolicy { .. } => MAX_REQUEST_AGE_MS,
    };
    let now = crate::store::now_ms();
    if !fresh_request_times(request.requested_at_ms, packet.timestamp_ms, now, max_age) {
        send_response(
            &peer,
            request.request_id,
            failed("The process-action request expired."),
        );
        return;
    }
    let Ok(permit) = REMOTE_WORK.try_acquire() else {
        send_response(
            &peer,
            request.request_id,
            failed("This computer is already handling process reviews."),
        );
        return;
    };
    // Account for time spent in the durable outbox before this computer received the request.
    // The monotonic deadline also prevents a local wall-clock adjustment extending a review.
    let deadline =
        Instant::now() + Duration::from_millis(review_remaining_ms(request.requested_at_ms, now));
    let review = RemoteReview {
        peer,
        requested_at_ms: request.requested_at_ms,
        deadline,
    };
    tauri::async_runtime::spawn(async move {
        let _permit = permit;
        let result = match request.operation {
            Operation::Prepare { target } => prepare(target).await,
            Operation::Stop { identity } => {
                review_remote_stop(&review, &request.request_id, identity).await
            }
            Operation::ReviewPolicy { subject } => prepare_policy(subject).await,
            Operation::ApplyPolicy { proposal } => {
                review_remote_policy(&review, &request.request_id, proposal).await
            }
        };
        send_response(&review.peer, request.request_id, result);
    });
}

async fn review_remote_policy(
    review: &RemoteReview,
    request_id: &str,
    proposal: Proposal,
) -> ActionResult {
    let Some(data) = crate::data_dir() else {
        return failed("Process-action receipt storage is unavailable.");
    };
    if receipt_path(&data, request_id).is_ok_and(|path| path.exists()) {
        return failed("This policy-action request was already reviewed or claimed.");
    }
    let checked = proposal.clone();
    match tokio::task::spawn_blocking(move || process_policy::check_proposal(&checked)).await {
        Ok(Ok(())) => {}
        Ok(Err(error)) => return failed(&error),
        Err(error) => return failed(&error.to_string()),
    }
    let Some(window) = APP.get().and_then(|app| app.get_window("main")) else {
        return failed("The owning computer has no native review window.");
    };
    if !review.current() {
        return failed(REVIEW_EXPIRED);
    }
    match confirm_policy(
        &window,
        &proposal,
        "this computer",
        Some(&review.peer.name),
        false,
    )
    .await
    {
        Ok(true) if review.current() => {
            approved_policy(
                request_id.into(),
                review.peer.node_id.clone(),
                proposal,
                Some(review.clone()),
            )
            .await
        }
        Ok(true) => failed(REVIEW_EXPIRED),
        Ok(false) => ActionResult::Declined,
        Err(error) => failed(&error),
    }
}

async fn review_remote_stop(
    review: &RemoteReview,
    request_id: &str,
    identity: ProcessIdentity,
) -> ActionResult {
    if !process_control_native::stop_supported() || !valid_identity(&identity) {
        return failed("Exact-instance process stop is unavailable on this computer.");
    }
    let Some(data) = crate::data_dir() else {
        return failed("Process-action receipt storage is unavailable.");
    };
    if receipt_path(&data, request_id).is_ok_and(|path| path.exists()) {
        return failed("This process-action request was already reviewed or claimed.");
    }
    let target = ProcessTarget {
        pid: identity.pid,
        name: identity.name.clone(),
        start_time_secs: identity.start_time_secs,
    };
    if !matches!(prepare(target).await, ActionResult::Prepared { identity: observed } if observed == identity)
    {
        return failed(
            "The process changed or exited before review. Refresh the process inventory.",
        );
    }
    let Some(window) = APP.get().and_then(|app| app.get_window("main")) else {
        return failed("The owning computer has no native review window.");
    };
    if !review.current() {
        return failed(REVIEW_EXPIRED);
    }
    match confirm(
        &window,
        &identity,
        "this computer",
        Some(&review.peer.name),
        false,
    )
    .await
    {
        Ok(true) if review.current() => {
            approved_stop(
                request_id.into(),
                review.peer.node_id.clone(),
                identity,
                Some(review.clone()),
            )
            .await
        }
        Ok(true) => failed(REVIEW_EXPIRED),
        Ok(false) => ActionResult::Declined,
        Err(error) => failed(&error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::peer_protocol::PacketKind;

    #[test]
    fn reconnect_resigning_cannot_refresh_an_old_process_action() {
        let now = 100_000;
        let requested = now - MAX_REQUEST_AGE_MS - 1;
        let request = Request {
            request_id: uuid::Uuid::new_v4().to_string(),
            requested_at_ms: requested,
            operation: Operation::Stop {
                identity: ProcessIdentity {
                    pid: 42,
                    name: "Synthetic".into(),
                    start_time_secs: 1,
                    token: "fixture".into(),
                },
            },
        };
        let text = serde_json::to_string(&request).unwrap();
        // Link re-signs the durable chat payload at reconnect time. The packet timestamp is
        // fresh, but the immutable dispatch time inside the authenticated payload is old.
        let replay = PeerPacket::signed(
            "paired-host",
            now,
            PacketKind::Chat,
            1,
            envelope(REQUEST_KIND, text),
            &[7; 32],
        )
        .unwrap();
        let decoded: Request =
            serde_json::from_str(replay.payload["text"].as_str().unwrap()).unwrap();
        assert_eq!(replay.timestamp_ms, now);
        assert_eq!(decoded.requested_at_ms, requested);
        assert!(!fresh_request_times(
            decoded.requested_at_ms,
            replay.timestamp_ms,
            now,
            MAX_REQUEST_AGE_MS
        ));
        assert!(fresh_request_times(
            now - 1_000,
            now,
            now,
            MAX_REQUEST_AGE_MS
        ));
        assert!(!fresh_request_times(now + 1, now, now, MAX_REQUEST_AGE_MS));
        let future = now + MAX_FUTURE_SKEW_MS + 1;
        assert!(!fresh_request_times(
            future,
            future,
            now,
            MAX_REQUEST_AGE_MS
        ));
        assert!(!fresh_request_times(0, now, now, MAX_REQUEST_AGE_MS));
        assert!(
            fresh_request_times(now + 1_000, now + 1_001, now, MAX_REQUEST_AGE_MS),
            "small ordinary host clock skew is permitted"
        );
        let mut missing = serde_json::to_value(request).unwrap();
        missing.as_object_mut().unwrap().remove("requested_at_ms");
        assert!(serde_json::from_value::<Request>(missing).is_err());
        assert_eq!(review_remaining_ms(now - 29_000, now), 31_000);
        assert_eq!(review_remaining_ms(now - 61_000, now), 0);
    }

    #[test]
    fn only_exact_ready_identity_can_be_reviewed() {
        let target = ProcessTarget {
            pid: 42,
            name: "Worker".into(),
            start_time_secs: 100,
        };
        let mut identity = ProcessIdentity {
            pid: 42,
            name: "Worker".into(),
            start_time_secs: 100,
            token: "native-instance".into(),
        };
        assert!(valid_target(&target));
        assert!(matches_target(&target, &identity));
        identity.start_time_secs += 1;
        assert!(!matches_target(&target, &identity));
        identity.start_time_secs -= 1;
        identity.token.clear();
        assert!(!matches_target(&target, &identity));
        assert!(receipt_path(Path::new("data"), "../bad").is_err());
    }

    #[test]
    fn remote_stop_results_are_bound_to_the_exact_authenticated_node_and_pairing() {
        let request_id = uuid::Uuid::new_v4().to_string();
        let (sender, mut receiver) = oneshot::channel();
        waiting().lock().unwrap().insert(
            request_id.clone(),
            Waiting {
                node_id: "expected-host".into(),
                binding: "original-pairing".into(),
                sender,
            },
        );
        let text = serde_json::to_string(&Response {
            request_id: request_id.clone(),
            result: ActionResult::StopResult {
                outcome: StopOutcome::Stopped,
                receipt_id: request_id.clone(),
            },
        })
        .unwrap();
        // This reducer receives the current pairing fingerprint only after packet authentication.
        take_bound_response("other-host", "original-pairing", &text);
        assert!(receiver.try_recv().is_err());
        assert!(waiting().lock().unwrap().contains_key(&request_id));
        take_bound_response("expected-host", "new-pairing", &text);
        assert!(receiver.try_recv().is_err());
        assert!(waiting().lock().unwrap().contains_key(&request_id));
        take_bound_response("expected-host", "original-pairing", &text);
        assert!(
            matches!(receiver.try_recv(), Ok(ActionResult::StopResult { outcome: StopOutcome::Stopped, receipt_id }) if receipt_id == request_id)
        );
        assert!(!waiting().lock().unwrap().contains_key(&request_id));
    }

    #[test]
    fn stop_receipt_is_single_use_even_when_native_identity_is_stale() {
        let data =
            std::env::temp_dir().join(format!("consilium-process-action-{}", uuid::Uuid::new_v4()));
        let id = uuid::Uuid::new_v4().to_string();
        // PID zero is refused without any native action; use the app's own PID with an invalid
        // native token to exercise the durable claim without ever targeting another process.
        let identity = ProcessIdentity {
            pid: std::process::id(),
            name: "test".into(),
            start_time_secs: 1,
            token: "invalid-review-token".into(),
        };
        let first = execute(&data, &id, "local", &identity);
        assert!(matches!(first, ActionResult::Failed { .. }));
        let second = execute(&data, &id, "local", &identity);
        assert!(
            matches!(second, ActionResult::Failed { detail } if detail.contains("already claimed"))
        );
        assert!(receipt_path(&data, &id).unwrap().is_file());
        let _ = std::fs::remove_dir_all(&data);
    }
}
