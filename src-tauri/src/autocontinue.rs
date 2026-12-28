//! Auto-continue: when a turn ends while the conversation's task board still has work on it,
//! Consilium starts another round on its own, so the AIs carry on without the human typing
//! "continue". It stops on its own too:
//!
//! - when no task is left to do (every task is done, or the rest are blocked);
//! - when an AI here has asked the human something (a `REQUEST:` line) that the human hasn't
//!   answered and the AI hasn't withdrawn: it pauses with a note saying so, so the chat never just
//!   goes quiet. Another computer's AIs' requests are answered there and don't hold this one up.
//!   In an auto-run chat an ordinary request is approved on the human's behalf after `DELAY_SECS`
//!   (time to click Deny first) and work goes on, every time, with no limit. Explicit
//!   `[HUMAN_ONLY]`, install, and elevation requests still wait for the human;
//! - in a normal chat, after `MAX_ROUNDS` automatic rounds since the human's last message.
//!   Auto-run has no arbitrary round cap: it carries on while the task board keeps progressing;
//! - when `IDLE_ROUNDS` automatic rounds in a row changed nothing on the board, which is what
//!   waiting on a build, or every AI being out of usage, looks like. In a chat where the human
//!   turned on "Auto-run this chat" (`auto_run`) it takes `AUTO_RUN_IDLE_ROUNDS`, and a command
//!   box reporting back during a round counts as progress, since commands there report back by
//!   themselves. Without this idle stop, repeated "still waiting" answers would burn usage;
//! - when `DENIED_ROUNDS` automatic rounds in a row got only tool-denial errors from the AIs:
//!   the same access would be denied again, so it waits for the human to change something.
//!
//! The decision is worked out from the conversation and its board alone, so it survives restarts.
//! Any message from the human starts the count again; the human's Stop button never continues.

use crate::council::CONSILIUM;
use crate::store::Event;
use crate::tasks::{Board, Status};

/// How Consilium's own auto-continue notes begin; also how they are counted.
pub const PREFIX: &str = "Auto-continue";
/// Automatic rounds allowed after each message from the human.
pub const MAX_ROUNDS: usize = 8;
/// Automatic rounds in a row that changed nothing on the task board before it pauses.
pub const IDLE_ROUNDS: usize = 2;
/// The same in a chat where the human turned on Auto-run.
pub const AUTO_RUN_IDLE_ROUNDS: usize = 3;
/// How long after a turn ends before the next round starts, so the human can step in first.
pub const DELAY_SECS: u64 = 20;
/// The same in a chat where the human turned on Auto-run: they chose not to step in each time.
pub const AUTO_RUN_DELAY_SECS: u64 = 5;
/// While a command box holds rounds back, how often auto-continue looks again.
pub const RECHECK_SECS: u64 = 30;
const TASKS_IN_CONTINUE_NOTE: usize = 5;

/// The wait before the next automatic round.
pub fn delay_secs(auto_run: bool) -> u64 {
    if auto_run { AUTO_RUN_DELAY_SECS } else { DELAY_SECS }
}

#[derive(Debug, PartialEq)]
pub enum Decision {
    /// Start another round, posting this note.
    Continue(String),
    /// Stop, posting this note (once, when it pauses with work left).
    Pause(String),
    /// Stop quietly.
    Stop,
    /// Nothing to do yet (a command box is due to report back); look again in `RECHECK_SECS`.
    Recheck,
}

fn is_auto_note(e: &Event) -> bool {
    e.sender == CONSILIUM && e.via.is_none() && e.text.starts_with(PREFIX)
}

/// How an approval given on the human's behalf is written in an auto-continue note, one per line:
/// the same "Approved: <request>" the Approve button sends, so the AIs and the screen read it alike.
const APPROVED: &str = "Approved: ";
const AUTO_APPROVED: &str = "auto-approved because Auto-run this chat is on";

/// The request named by an explicit human decision. Unrelated human messages do not answer a
/// request: the request tray keeps its buttons until it sees one of these same three prefixes.
pub(crate) fn decided_request(text: &str) -> Option<&str> {
    let first = text.trim().lines().next()?.trim();
    for prefix in ["Approved:", "Denied:", "Response to request:"] {
        if first.get(..prefix.len()).is_some_and(|head| head.eq_ignore_ascii_case(prefix)) {
            return first.get(prefix.len()..).map(str::trim).filter(|request| !request.is_empty());
        }
    }
    None
}

/// Replay explicit decisions and withdrawals across the journal before applying expiry.
fn unanswered_owned(since_human: &[Event]) -> Vec<(String, String)> {
    unanswered_owned_after(since_human, 0)
}

pub(crate) const APPROVAL_REFS: &str = "Auto-approval request refs: ";
pub(crate) const PEER_APPROVAL_REFS: &str = "Peer auto-approval request refs: ";

/// Only locally filed, explicit auto-approval decisions can be relayed as peer receipts.
pub(crate) fn approval_refs(event: &Event) -> Option<Vec<(String, usize)>> {
    if event.kind != "system" || !is_auto_note(event) || event.source_event.is_some()
        || !event.text.starts_with(&format!("{PREFIX}: {AUTO_APPROVED}:")) {
        return None;
    }
    let raw = event.text.lines().find_map(|line| line.strip_prefix(APPROVAL_REFS))?;
    serde_json::from_str(raw).ok()
}

struct PendingRequest<'a> {
    event: &'a Event,
    index: usize,
    text: &'a str,
}

impl PendingRequest<'_> {
    fn auto_approvable(&self) -> bool {
        auto_approvable_request(crate::agents::is_local_id(&self.event.sender), self.text)
    }
}

fn auto_approvable_request(local: bool, request: &str) -> bool {
    !local && !crate::prompt::requires_human_approval(request)
}

/// Collect ordinary approvals independently of turn admission and provider capacity.
fn approval_batch(pending: &[PendingRequest<'_>]) -> Option<(Vec<String>, String)> {
    let mut targets = Vec::new();
    let mut references = Vec::new();
    let mut requests = Vec::new();
    for request in pending.iter().filter(|request| request.auto_approvable()) {
        if !targets.contains(&request.event.sender) {
            targets.push(request.event.sender.clone());
        }
        references.push((request.event.id.clone(), request.index));
        requests.push(request.text.to_owned());
    }
    if requests.is_empty() {
        return None;
    }
    Some((targets, approval_note(&requests, &references)))
}

const DEFERRED_AUTO_RUN: &str =
    "Auto-run will follow up after the current turn ends.";
const IDLE_AUTO_RUN: &str = "Auto-run will follow up with the requesters.";

/// An idle decision may be durable before its turn journal is. Only mark new,
/// local approvals, never an ordinary task round or a delegated decision.
pub(crate) fn mark_idle_approval(note: &str) -> std::borrow::Cow<'_, str> {
    if note.starts_with(&format!("{PREFIX}: {AUTO_APPROVED}:\n")) {
        format!("{note}\n{IDLE_AUTO_RUN}").into()
    } else {
        note.into()
    }
}

/// Approve only ordinary requests in the filtered local history, without
/// selecting anyone else for a new task round.
pub(crate) fn auto_run_approval(
    events: &[Event],
    now: u64,
) -> Option<(Vec<String>, String)> {
    let pending = pending_owned_after(
        events,
        now.saturating_sub(crate::prompt::STALE_REQUEST_MS),
        false,
    );
    approval_batch(&pending)
}

pub(crate) fn deferred_auto_run_approval(
    events: &[Event],
    now: u64,
) -> Option<(Vec<String>, String)> {
    let (targets, note) = auto_run_approval(events, now)?;
    Some((targets, format!("{note}\n{DEFERRED_AUTO_RUN}")))
}

/// Replay is opt-in. Never start a new turn from a legacy or delegated receipt.
pub(crate) fn is_recoverable_auto_run_approval(event: &Event) -> bool {
    event.kind == "system"
        && event.via.is_none()
        && event.source_event.is_none()
        && !event.to.is_empty()
        && matches!(event.text.lines().last(), Some(DEFERRED_AUTO_RUN | IDLE_AUTO_RUN))
        && approval_refs(event).is_some_and(|refs| !refs.is_empty())
}

/// An idle round may also target task owners. A receipt can only replay the
/// approval for an actual requester, even if Auto-continue has since changed.
pub(crate) fn approval_requesters<'a>(receipt: &'a Event, history: &[Event]) -> Vec<&'a String> {
    let Some(refs) = approval_refs(receipt) else { return vec![]; };
    // The recipient sees the entire note. One current request cannot make a
    // mixed batch with a stopped or retracted request safe to replay.
    let mut requesters = std::collections::HashSet::new();
    for (event_id, index) in refs {
        let Some(source) = history.iter().rev().find(|source| source.id == event_id) else { return vec![]; };
        if source.seq >= receipt.seq || source.via.is_some() || source.source_event.is_some()
            || !source.requests.get(index).is_some_and(|text|
                auto_approvable_request(crate::agents::is_local_id(&source.sender), text))
        {
            return vec![];
        }
        requesters.insert(source.sender.as_str());
    }
    receipt.to.iter().filter(|id| requesters.contains(id.as_str())).collect()
}

/// A terminal error and a hidden WAIT reply both finish a dispatch. A normal
/// read receipt or a namesake on another machine never finishes it.
pub(crate) fn approval_outcome(event: &Event) -> Option<(&str, &str)> {
    if event.via.is_some() || event.source_event.is_some()
        || matches!(event.sender.as_str(), "human" | CONSILIUM)
    {
        return None;
    }
    match event.kind.as_str() {
        "message" | "error" => Some((&event.sender, event.trigger.as_deref()?)),
        "seen" if event.seen.is_empty() => Some((&event.sender, event.trigger.as_deref()?)),
        _ => None,
    }
}

fn unanswered_owned_after(since_human: &[Event], fresh_after: u64) -> Vec<(String, String)> {
    open_requests_after(since_human, fresh_after, false)
}

pub(crate) fn open_requests_after(
    events: &[Event],
    fresh_after: u64,
    include_legacy_text: bool,
) -> Vec<(String, String)> {
    pending_owned_after(events, fresh_after, include_legacy_text)
        .into_iter()
        .map(|request| (request.event.sender.clone(), request.text.to_owned()))
        .collect()
}

/// Every request nobody has answered or withdrawn, with its place among the requests of its
/// message. Requests from linked computers are included: the person sees and answers those too.
pub(crate) fn waiting_requests(events: &[Event], fresh_after: u64) -> Vec<(&Event, usize)> {
    pending_requests_after(events, fresh_after, true, true, None).into_iter().map(|request| (request.event, request.index)).collect()
}

fn pending_owned_after(
    since_human: &[Event],
    fresh_after: u64,
    include_legacy_text: bool,
) -> Vec<PendingRequest<'_>> {
    pending_requests_after(since_human, fresh_after, include_legacy_text, false, None)
}

fn source_node(event: &Event) -> Option<&str> {
    event.source_event.as_deref().and_then(crate::peer_sync::source_parts).map(|(node, _)| node)
}

fn peer_resolved_request(request: &PendingRequest<'_>, references: &std::collections::HashSet<(String, usize)>, reviews: &[crate::peer_sync::CloudReviewProof]) -> bool {
    request.event.via.is_some() && !crate::prompt::requires_human_approval(request.text)
        && (request.event.source_event.as_ref().is_some_and(|source| references.contains(&(source.clone(), request.index)))
            || reviews.iter().any(|review| review.matches_request(request.event, request.index, request.text)))
}

fn pending_requests_after(
    since_human: &[Event], fresh_after: u64, include_legacy_text: bool, include_peer: bool,
    stopped: Option<u64>,
) -> Vec<PendingRequest<'_>> {
    let mut asked: Vec<PendingRequest<'_>> = Vec::new();
    let mut peer_approved = std::collections::HashSet::new();
    let mut peer_reviews = Vec::new();
    for e in since_human {
        if e.sender == CONSILIUM {
            if include_peer && e.kind == "system" && e.via.is_some() {
                if let Some(node) = source_node(e) {
                    if let Some(raw) = e.text.lines().find_map(|line| line.strip_prefix(PEER_APPROVAL_REFS)) {
                        if let Ok(references) = serde_json::from_str::<Vec<(String, usize)>>(raw) {
                            peer_approved.extend(references.into_iter().filter(|(source, _)| {
                                crate::peer_sync::source_parts(source).is_some_and(|(origin, _)| origin == node)
                            }));
                            asked.retain(|request| !peer_resolved_request(request, &peer_approved, &peer_reviews));
                        }
                    }
                }
                if let Some(proof) = crate::peer_sync::peer_cloud_review_proof(e) {
                    peer_reviews.push(proof);
                    asked.retain(|request| !peer_resolved_request(request, &peer_approved, &peer_reviews));
                }
                continue;
            }
            if let Some(receipt) = crate::cloud_review::receipt(e) {
                if receipt.completed && receipt.item.kind == crate::cloud_review::Kind::Request
                    && matches!(receipt.action, crate::cloud_review::Action::Approve | crate::cloud_review::Action::Deny) {
                    asked.retain(|request| request.event.id != receipt.item.event_id || request.index != receipt.item.index
                        || request.event.via.is_some() || request.event.sender != receipt.item.sender || !crate::agents::is_local_id(&request.event.sender)
                        || crate::cloud_review::source_digest(request.event) != receipt.item.digest
                        || crate::prompt::requires_human_approval(request.text));
                }
                continue;
            }
            if !is_auto_note(e) {
                continue;
            }
            if let Some(raw) = e.text.lines().find_map(|line| line.strip_prefix(APPROVAL_REFS)) {
                let Ok(references) = serde_json::from_str::<Vec<(String, usize)>>(raw) else {
                    continue;
                };
                asked.retain(|request| {
                    request.event.via.is_some() || crate::prompt::requires_human_approval(request.text)
                        || (!e.to.is_empty() && !e.to.contains(&request.event.sender))
                        || !references.iter().any(|(id, index)| {
                            id == &request.event.id && *index == request.index
                        })
                });
                continue;
            }
            for line in e.text.lines() {
                let Some(text) = line.trim().strip_prefix(APPROVED) else {
                    continue;
                };
                if crate::prompt::requires_human_approval(text) {
                    continue;
                }
                if let Some(index) = asked.iter().position(|request| {
                    request.event.via.is_none() && request.text.trim() == text.trim()
                        && (e.to.is_empty() || e.to.contains(&request.event.sender))
                }) {
                    asked.remove(index);
                }
            }
        } else if e.sender == "human" && e.kind == "message" {
            if let Some(request) = decided_request(&e.text) {
                if let Some(i) = asked.iter().position(|pending| pending.text.trim() == request) {
                    asked.remove(i);
                }
            }
        } else if e.sender != "human" && (e.via.is_none() || include_peer && source_node(e).is_some()) {
            if include_legacy_text && !matches!(e.kind.as_str(), "message" | "error") {
                continue;
            }
            // Exclude stopped automatic requests before matching later human decisions.
            // Otherwise a denial can be consumed by an older, same-worded request.
            let eligible = |request: &PendingRequest<'_>| {
                (stopped.is_none_or(|seq| e.seq > seq) || !request.auto_approvable())
                    && !peer_resolved_request(request, &peer_approved, &peer_reviews)
            };
            let mut request_index = 0;
            for line in e.text.lines().map(str::trim) {
                if let Some(withdrawal) = crate::prompt::strip_prefix_ci(line, "WITHDRAW:") {
                    asked.retain(|request| {
                        request.event.sender != e.sender
                            || source_node(request.event) != source_node(e)
                            || !crate::prompt::withdraws(withdrawal, request.text)
                    });
                    continue;
                }
                let Some(text) = crate::prompt::strip_prefix_ci(line, "REQUEST:")
                    .map(str::trim)
                    .filter(|text| !text.is_empty())
                else {
                    continue;
                };
                let index = request_index;
                request_index += 1;
                let text = match e.requests.get(index) {
                    Some(stored) => stored.as_str(),
                    None if include_legacy_text && e.requests.is_empty() => text,
                    None => continue,
                };
                let request = PendingRequest { event: e, index, text };
                if eligible(&request) { asked.push(request); }
            }
            asked.extend(e.requests.iter().enumerate().skip(request_index).map(|(index, text)| {
                PendingRequest { event: e, index, text }
            }).filter(eligible));
        }
    }
    asked.retain(|request| request.event.ts >= fresh_after);
    asked
}

/// The conversation owner may offer ordinary, still-pending peer requests back to their
/// originating computer. Only exact authenticated peer sources are eligible, never a local
/// request or a request already answered by a human or by an imported proof.
pub(crate) struct RemoteApprovalRequest {
    pub seq: u64,
    pub source: String,
    pub sender: String,
    pub index: usize,
    pub ts: u64,
}

impl RemoteApprovalRequest {
    pub(crate) fn fresh_and_ready(&self, now: u64) -> bool {
        now.checked_sub(self.ts).is_some_and(|age| age < crate::prompt::STALE_REQUEST_MS)
    }
}

/// Historical human decisions only name the request text. For delegated automatic actions,
/// hold any still-pending same-worded occurrence rather than guessing which one was denied.
fn latest_human_decisions(events: &[Event]) -> std::collections::HashMap<&str, u64> {
    events.iter().filter(|event| event.sender == "human" && event.kind == "message")
        .filter_map(|event| decided_request(&event.text).map(|request| (request, event.seq))).collect()
}

pub(crate) fn remote_approval_candidates(events: &[Event], now: u64) -> Vec<RemoteApprovalRequest> {
    let cutoff = now.saturating_sub(crate::prompt::STALE_REQUEST_MS);
    let decisions = latest_human_decisions(events);
    pending_requests_after(events, cutoff, true, true, None).into_iter().filter_map(|request| {
        let event = request.event;
        if event.via.is_none() || source_node(event).is_none()
            || crate::prompt::requires_human_approval(request.text)
            || decisions.get(request.text.trim()).is_some_and(|seq| *seq > event.seq) { return None; }
        Some(RemoteApprovalRequest { seq: event.seq, source: event.source_event.clone()?, sender: event.sender.clone(), index: request.index, ts: event.ts })
    }).collect()
}

#[cfg(test)]
fn remote_approval_refs(events: &[Event], now: u64) -> Vec<(String, usize)> {
    remote_approval_candidates(events, now).into_iter().filter(|request| request.fresh_and_ready(now))
        .map(|request| (request.source, request.index)).collect()
}

/// Accept a conversation owner's explicit, exact ordinary approval only for this computer's
/// still-pending, active cloud requesters. The local turn lease is taken by the engine.
pub(crate) fn delegated_approval(events: &[Event], references: &[(String, usize)], candidates: &[String]) -> Option<(String, Vec<String>)> {
    let mut approved = Vec::new();
    let mut refs = Vec::new();
    let mut targets = Vec::new();
    let now = crate::store::now_ms();
    let decisions = latest_human_decisions(events);
    for request in pending_owned_after(events, now.saturating_sub(crate::prompt::STALE_REQUEST_MS), false) {
        let event = request.event;
        if event.source_event.is_some() || crate::agents::is_local_id(&event.sender)
            || !candidates.contains(&event.sender) || !request.auto_approvable()
            || decisions.get(request.text.trim()).is_some_and(|seq| *seq > event.seq)
            || events.iter().any(|later| later.seq > event.seq && later.sender == event.sender
                && later.via.is_none() && later.kind == "system" && later.text.starts_with("Stopped "))
            || !references.iter().any(|(id, index)| id == &event.id && *index == request.index)
        { continue; }
        refs.push((event.id.clone(), request.index));
        approved.push(request.text.to_owned());
        if !targets.contains(&event.sender) { targets.push(event.sender.clone()); }
    }
    if approved.is_empty() { None } else {
        let note = format!("{}\nThe conversation owner authorized these exact requests.", approval_note(&approved, &refs));
        Some((note, targets))
    }
}

fn approval_note(approved: &[String], references: &[(String, usize)]) -> String {
    let approved = approved.iter().map(|r| format!("{APPROVED}{}", r.trim())).collect::<Vec<_>>().join("\n");
    let references = serde_json::to_string(references).expect("approval references are serializable");
    format!("{PREFIX}: {AUTO_APPROVED}:\n{approved}\n{APPROVAL_REFS}{references}\nGo ahead with what you asked.")
}

pub(crate) fn pending_review_requests(events: &[Event], fresh_after: u64) -> Vec<(&Event, usize, &str)> {
    pending_owned_after(events, fresh_after, false).into_iter().map(|r| (r.event, r.index, r.text)).collect()
}

fn unanswered(events: &[Event]) -> Vec<String> {
    unanswered_owned(events).into_iter().map(|(_, r)| r).collect()
}

/// Automatic work is local to its owner. A mirror's board also contains the other computers'
/// work; those tasks must neither wake this council nor reset its no-progress budget.
/// Use the board's existing canonical-handle localization, never a suffix/prefix guess.
pub fn local_board(board: &Board, candidates: &[String], here: &str) -> Board {
    let mut local = board.clone();
    crate::tasks::localize(&mut local, here, None);
    local.tasks.retain(|t| t.owner.as_ref().is_none_or(|owner| candidates.contains(owner)));
    local
}

/// Narrow runnable work without erasing a different local owner's real completion during the
/// last round. Terminal local rows never create targets, but still provide progress evidence.
pub fn decision_board(local: &Board, targets: &[String]) -> Board {
    let mut board = local.clone();
    board.tasks.retain(|task| !matches!(task.status, Status::Todo | Status::Doing)
        || task.owner.as_ref().is_none_or(|owner| targets.contains(owner)));
    board
}

/// Who one automatic round wakes, and how many candidates it leaves asleep and why.
#[derive(Debug, Default, PartialEq)]
pub struct Wake {
    pub woken: Vec<String>,
    /// A durable wait is active or their last reply was a waiting line and nothing woke them.
    pub skipped_waiting: usize,
    /// No open task of theirs, no unowned task, and no approved request of theirs.
    pub skipped_no_task: usize,
}

impl Wake {
    /// A short tally for the round's note, so idle invocations saved can be measured.
    pub fn tally(&self) -> String {
        format!(
            "Woke {}; skipped {} waiting and {} with no open task.",
            self.woken.len(),
            self.skipped_waiting,
            self.skipped_no_task
        )
    }
}

/// Selects candidates with actionable work, unassigned work, or an outstanding local approval.
/// An approval can wake an agent after a conversational waiting line. A durable wait takes
/// precedence because the council would skip that agent and leave its approval undelivered.
pub fn wake(
    events: &[Event],
    local: &Board,
    candidates: &[String],
    auto_run: bool,
    is_waiting: impl Fn(&str) -> bool,
) -> Wake {
    wake_at(events, local, candidates, auto_run, 0, None, is_waiting)
}

/// Auto-approval catch-up and wake selection must use the same whole-journal freshness cutoff.
pub(crate) fn wake_with_fresh_requests(
    events: &[Event], local: &Board, candidates: &[String], auto_run: bool,
    stopped: Option<u64>,
    is_waiting: impl Fn(&str) -> bool,
) -> Wake {
    wake_at(events, local, candidates, auto_run, request_cutoff(), stopped, is_waiting)
}

fn wake_at(
    events: &[Event], local: &Board, candidates: &[String], auto_run: bool,
    fresh_after: u64, stopped: Option<u64>, is_waiting: impl Fn(&str) -> bool,
) -> Wake {
    let open: Vec<_> = local.tasks.iter().filter(|t| matches!(t.status, Status::Todo | Status::Doing)).collect();
    let since = &events[since_human_start(events)..];
    let asking: Vec<(String, String)> = if auto_run {
        pending_requests_after(events, fresh_after, false, false, stopped)
            .into_iter()
            .filter(PendingRequest::auto_approvable)
            .map(|request| (request.event.sender.clone(), request.text.to_owned()))
            .collect()
    } else {
        vec![]
    };
    let mut wake = Wake::default();
    for id in candidates {
        let asks = asking.iter().any(|(asker, _)| asker == id);
        if !asks && !open.iter().any(|t| t.owner.as_ref().is_none_or(|owner| owner == id)) {
            wake.skipped_no_task += 1;
        } else if is_waiting(id) || (!asks && asleep(since, id)) {
            wake.skipped_waiting += 1;
        } else {
            wake.woken.push(id.clone());
        }
    }
    wake
}

/// A reply that only reports waiting: PASS, a "had nothing to add" note, or a one-line
/// `WAIT: <event>`. Prose is never classified, so "Waiting on CI while I fix routing" (real work)
/// still wakes its author next round (#398 review).
pub fn is_waiting_line(e: &Event) -> bool {
    if e.kind == "system" {
        return e.sender != CONSILIUM && e.text.ends_with("had nothing to add.");
    }
    if e.kind != "message" || !e.requests.is_empty() {
        return false;
    }
    let text = e.text.trim();
    if crate::prompt::is_pass(text) {
        return true;
    }
    // `WAIT: <event>` names one event on one line; anything after it is a report.
    text.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("wait:"))
        && !text[5..].trim().is_empty()
        && !text.contains('\n')
}

/// `id`'s newest local word since the human wrote was a waiting line, and nothing after it is
/// for them: no Consilium note other than auto-continue's own, no human event (a box's output),
/// and no message addressed to them.
fn asleep(since_human: &[Event], id: &str) -> bool {
    let mine = |e: &Event| e.sender == id && e.via.is_none() && (e.kind == "message" || e.kind == "system");
    let Some(i) = since_human.iter().rposition(mine) else { return false };
    is_waiting_line(&since_human[i])
        && !since_human[i + 1..].iter().any(|e| {
            e.sender == "human"
                || (e.sender == CONSILIUM && e.via.is_none() && !is_auto_note(e))
                || (e.kind == "message" && e.sender != id && (e.to.iter().any(|t| t == id) || crate::prompt::mentioned_agents(&e.text).iter().any(|t| t == id)))
        })
}

/// Switched-off or foreign AIs' approvals must not hold up or restart this local council.
/// Keep all event ids/times/notes so the existing human, approval and idle budgets still apply.
pub fn local_events(events: &[Event], candidates: &[String]) -> Vec<Event> {
    events.iter().cloned().map(|mut event| {
        if !candidates.contains(&event.sender) {
            event.requests.clear();
        }
        event
    }).collect()
}

/// How Consilium words a run, or a Deny, of a command box when it reports back in the human's
/// name (`runcmd::report` and the Deny button). That isn't the human writing, so it doesn't
/// restart the round count.
pub const RAN: &str = "Ran command from ";
pub const DENIED: &str = "Denied command from ";
/// A box with no result after this long has timed out (`runcmd::TIMEOUT` is 10 minutes), been
/// skipped or been left for the human, so it stops holding rounds back.
pub const PENDING_MS: u64 = 12 * 60 * 1000;
/// Boxes older than this aren't run when Auto-run is turned on later; they wait for a click.
pub const CATCH_UP_MS: u64 = 30 * 60 * 1000;

fn is_human_message(e: &Event) -> bool {
    e.sender == "human" && e.kind == "message" && !e.text.starts_with(RAN) && !e.text.starts_with(DENIED)
}

/// Where the events since the human last wrote begin.
pub fn since_human_start(events: &[Event]) -> usize {
    events.iter().rposition(is_human_message).map_or(0, |i| i + 1)
}

fn request_denied(events_after: &[Event], e: &Event) -> bool {
    if e.requests.is_empty() {
        return false;
    }
    events_after.iter().any(|later| {
        if later.sender != "human" || later.kind != "message" {
            return false;
        }
        let t = later.text.trim();
        if !t.starts_with("Denied:") {
            return false;
        }
        e.requests.iter().any(|r| {
            let r = r.trim();
            t.starts_with(&format!("Denied: {r}")) || (!r.is_empty() && t.contains(r))
        })
    })
}

/// Command boxes from AIs on this computer in `events[from..]`, under `max_age` ms old, that can
/// run here and have neither run nor been denied (a running one counts too): `(event id, index)`.
/// Skips boxes whose message asked a REQUEST that the human later Denied.
pub fn waiting_boxes(events: &[Event], from: usize, now: u64, max_age: u64) -> Vec<(String, usize)> {
    waiting_boxes_where(events, from, now, max_age, |_, _, _| true)
}

/// Catch-up shares the normal pending-box parser but can limit which boxes may run automatically.
pub(crate) fn waiting_boxes_where(
    events: &[Event], from: usize, now: u64, max_age: u64,
    mut eligible: impl FnMut(&Event, &[crate::runcmd::Block], &crate::runcmd::Block) -> bool,
) -> Vec<(String, usize)> {
    let mut out = Vec::new();
    // Built for the first box that needs it, then shared: most calls find no box at all.
    let mut handled: Option<crate::runcmd::Handled> = None;
    for (idx, e) in events.iter().enumerate().skip(from) {
        if e.kind != "message" || e.sender == "human" || e.sender == CONSILIUM || e.via.is_some() {
            continue;
        }
        if now.saturating_sub(e.ts) >= max_age {
            continue;
        }
        if request_denied(&events[idx + 1..], e) {
            continue;
        }
        let blocks = crate::runcmd::fenced_blocks(&e.text);
        for (i, b) in blocks.iter().enumerate() {
            if b.closed
                && eligible(e, &blocks, b)
                && crate::runcmd::check(b).is_ok()
                && !handled.get_or_insert_with(|| crate::runcmd::Handled::of(events)).has(&e.id, i)
            {
                out.push((e.id.clone(), i));
            }
        }
    }
    out
}

/// Whether an AI's command box is running, or about to, and will report back by itself.
/// `stale(id, index)`: started earlier and not running now; its receipt means it never runs again.
pub fn pending_boxes(events: &[Event], now: u64, stale: impl Fn(&str, usize) -> bool) -> bool {
    waiting_boxes(events, 0, now, PENDING_MS).iter().any(|(id, i)| !stale(id, *i))
}

/// The old signature, kept for the tests; the engine calls `decide_with`.
#[cfg(test)]
pub fn decide(events: &[Event], board: &Board, auto_run: bool) -> Decision {
    decide_with(events, board, auto_run, false)
}

/// `decide`, knowing whether a command box is still due to report back (`pending_boxes`).
pub fn decide_with(events: &[Event], board: &Board, auto_run: bool, boxes_pending: bool) -> Decision {
    decide_with_request_cutoff(events, board, auto_run, boxes_pending, 0, None)
}

pub(crate) fn decide_with_fresh_requests(events: &[Event], board: &Board, boxes_pending: bool, stopped: Option<u64>) -> Decision {
    decide_with_request_cutoff(events, board, true, boxes_pending, request_cutoff(), stopped)
}

pub(crate) fn request_cutoff() -> u64 {
    crate::store::now_ms().saturating_sub(crate::prompt::STALE_REQUEST_MS)
}

fn decide_with_request_cutoff(
    events: &[Event],
    board: &Board,
    auto_run: bool,
    boxes_pending: bool,
    fresh_after: u64,
    stopped: Option<u64>,
) -> Decision {
    let mut open: Vec<_> = board.tasks.iter().filter(|t| matches!(t.status, Status::Todo | Status::Doing)).collect();
    let since_human = &events[since_human_start(events)..];
    let (waiting, approval) = if auto_run {
        let pending = pending_requests_after(events, fresh_after, false, false, stopped);
        let approval = approval_batch(&pending);
        let waiting = pending.into_iter().map(|request| request.text.to_owned()).collect();
        (waiting, approval)
    } else {
        (unanswered(since_human), None)
    };
    if let Some((_, note)) = approval {
        return Decision::Continue(note);
    }
    if open.is_empty() {
        return Decision::Stop;
    }

    if auto_run && boxes_pending {
        return Decision::Recheck;
    }
    let notes: Vec<&Event> = since_human.iter().filter(|e| is_auto_note(e) && !e.text.contains(AUTO_APPROVED)).collect();
    // A pause note is the last word until the human writes again.
    if notes.last().is_some_and(|n| n.text.starts_with(&format!("{PREFIX} paused"))) {
        return Decision::Stop;
    }
    // Waiting for the human: say so once rather than going quiet. Their answer starts it again.
    if !waiting.is_empty() {
        let list = waiting.iter().map(|r| format!("- {}", r.trim())).collect::<Vec<_>>().join("\n");
        return Decision::Pause(format!(
            "{PREFIX} paused: waiting for your answer to {} request(s):\n{list}\nApprove or Deny them (or send any \
             message) to carry on. {} task(s) are still open.",
            waiting.len(),
            open.len()
        ));
    }
    let rounds: Vec<&&Event> = notes.iter().filter(|n| !n.text.starts_with(&format!("{PREFIX} paused"))).collect();
    // Another round can't get past a denied tool: the same access gets the same denial. Pause
    // instead of retrying in a loop, in auto-run chats too, until the human changes something.
    if denied_rounds(since_human) >= DENIED_ROUNDS {
        return Decision::Pause(format!(
            "{PREFIX} paused: in the last {DENIED_ROUNDS} rounds every AI reply was a denied tool call, so another \
             round would fail the same way. Check the AI's access and this conversation's project folder, then send \
             any message to carry on. {} task(s) are still open.",
            open.len()
        ));
    }
    if !auto_run && rounds.len() >= MAX_ROUNDS {
        return Decision::Pause(format!(
            "{PREFIX} paused after {MAX_ROUNDS} rounds on its own. {} task(s) are still open; send any message to carry on.",
            open.len()
        ));
    }
    // Rounds that changed nothing: count back from the newest note while no task changed after it.
    let last_change = board.tasks.iter().map(|t| t.updated).max().unwrap_or(0);
    // In an auto-run chat a command reporting back (in the human's name) is progress too.
    let last_report = if auto_run {
        since_human
            .iter()
            .filter(|e| e.sender == "human" && e.via.is_none() && (e.text.starts_with(RAN) || e.text.starts_with(DENIED)))
            .map(|e| e.ts)
            .max()
            .unwrap_or(0)
    } else {
        0
    };
    let last_progress = last_change.max(last_report);
    let idle = rounds.iter().rev().take_while(|n| last_progress < n.ts).count();
    let idle_rounds = if auto_run { AUTO_RUN_IDLE_ROUNDS } else { IDLE_ROUNDS };
    if idle >= idle_rounds {
        return Decision::Pause(format!(
            "{PREFIX} paused: the last {idle_rounds} rounds changed nothing on the task board, so the AIs are \
             probably waiting on a build, a reset or you. {} task(s) are still open; send any message to carry on.",
            open.len()
        ));
    }
    open.sort_by_key(|task| (task.status != Status::Doing, task.priority, task.id));
    let mut list = open.iter().take(TASKS_IN_CONTINUE_NOTE)
        .map(|t| format!("#{} {}", t.id, t.title)).collect::<Vec<_>>().join("; ");
    let omitted = open.len().saturating_sub(TASKS_IN_CONTINUE_NOTE);
    if omitted > 0 {
        list.push_str(&format!("; {omitted} more on the task board"));
    }
    let round = if auto_run {
        format!("round {}", rounds.len() + 1)
    } else {
        format!("round {} of {MAX_ROUNDS}", rounds.len() + 1)
    };
    Decision::Continue(format!(
        "{PREFIX} ({round}): {} task(s) still open: {list}. Carry on with the task you own, or take an \
         open one nobody owns. Don't repeat work another AI reports done. If you are only waiting on something \
         (a build, GitHub's checks, a reset), say so in one line and change nothing.",
        open.len()
    ))
}

/// Automatic rounds in a row whose AI replies were all tool denials before auto-continue pauses.
pub const DENIED_ROUNDS: usize = 2;

/// How many of the newest automatic rounds, in a row, got only tool-denial errors from the AIs.
fn denied_rounds(since_human: &[Event]) -> usize {
    let mut count = 0;
    let mut replies = 0;
    let mut all_denied = true;
    for e in since_human.iter().rev() {
        if is_auto_note(e) && !e.text.contains(AUTO_APPROVED) {
            if e.text.starts_with(&format!("{PREFIX} paused")) {
                break;
            }
            if replies == 0 || !all_denied {
                break;
            }
            count += 1;
            replies = 0;
            continue;
        }
        if e.sender == CONSILIUM || e.sender == "human" || !matches!(e.kind.as_str(), "message" | "error") {
            continue;
        }
        replies += 1;
        all_denied &= e.kind == "error" && e.text.contains("denied a tool call");
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tasks::Task;

    fn ev(seq: u64, ts: u64, sender: &str, kind: &str, text: &str, requests: Vec<String>) -> Event {
        let mut e: Event = serde_json::from_value(serde_json::json!({
            "id": format!("e{seq}"), "seq": seq, "ts": ts, "conversation": "c",
            "sender": sender, "kind": kind, "to": [], "text": text,
        }))
        .unwrap();
        e.requests = requests;
        e
    }

    fn board(status: Status, updated: u64) -> Board {
        Board {
            tasks: vec![Task {
                id: 1,
                title: "Sync".into(),
                owner: Some("claude".into()),
                status,
                priority: crate::tasks::Priority::Normal,
                effort: crate::tasks::Effort::Normal,
                note: None,
                by: "claude".into(),
                updated,
            }],
            next: 2,
        }
    }

    fn ids(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).into()).collect()
    }

    fn targets(events: &[Event], local: &Board, candidates: &[String], auto_run: bool) -> Vec<String> {
        wake(events, local, candidates, auto_run, |_| false).woken
    }

    #[test]
    fn foreign_only_open_work_never_restarts_this_computer() {
        let members = ids(&["gpt", "claude", "gemini"]);
        let mut foreign = board(Status::Doing, 1);
        foreign.tasks[0].owner = Some("gpt-msi-agent47".into());
        let local = local_board(&foreign, &members, "lukes-mbp");
        assert!(local.tasks.is_empty());
        for auto_run in [false, true] {
            assert!(targets(&[], &local, &members, auto_run).is_empty());
            assert_eq!(decide(&[], &local, auto_run), Decision::Stop);
        }
        assert_eq!(foreign.tasks[0].owner.as_deref(), Some("gpt-msi-agent47"), "never rewrite the shared board");
    }

    #[test]
    fn only_the_local_owner_is_reasked_and_handles_are_exact() {
        let members = ids(&["gpt", "claude", "gemini"]);
        let mut b = board(Status::Doing, 1);
        b.tasks[0].owner = Some("claude-lukes-mbp".into());
        let local = local_board(&b, &members, "lukes-mbp");
        assert_eq!(targets(&[], &local, &members, true), ids(&["claude"]));
        for owner in ["claude-lukes-mbp-other", "claude-msi-agent47", "human", "unknown", ""] {
            b.tasks[0].owner = Some(owner.into());
            assert!(local_board(&b, &members, "lukes-mbp").tasks.is_empty(), "not this AI: {owner}");
        }
        b.tasks[0].owner = Some("claude".into());
        assert_eq!(targets(&[], &local_board(&b, &members, "lukes-mbp"), &members, false), ids(&["claude"]));
    }

    #[test]
    fn blocked_done_and_disabled_owners_do_not_create_automatic_work() {
        let members = ids(&["gpt", "gemini"]);
        for status in [Status::Blocked, Status::Done] {
            let mut b = board(status, 1);
            for owner in [None, Some("gpt".into())] {
                b.tasks[0].owner = owner;
                let local = local_board(&b, &members, "lukes-mbp");
                assert!(targets(&[], &local, &members, true).is_empty());
                assert_eq!(decide(&[], &local, true), Decision::Stop);
            }
        }
        let b = board(Status::Doing, 1); // Claude is switched off/not a candidate.
        assert!(local_board(&b, &members, "lukes-mbp").tasks.is_empty());
    }

    #[test]
    fn genuinely_unassigned_todo_and_doing_work_remains_claimable() {
        let members = ids(&["gpt", "claude"]);
        for status in [Status::Todo, Status::Doing] {
            let mut b = board(status, 1);
            b.tasks[0].owner = None;
            let local = local_board(&b, &members, "lukes-mbp");
            assert_eq!(targets(&[], &local, &members, false), members);
            assert!(matches!(decide(&[], &local, false), Decision::Continue(_)));
        }
    }

    #[test]
    fn repeated_tool_denials_pause_instead_of_looping() {
        // The board keeps changing (another AI's progress), so the idle rule alone wouldn't stop it.
        let b = board(Status::Doing, 1_000);
        let denied = "Claude couldn't answer: Claude Code denied a tool call. Access mode is Chat. Denied tools include Read.";
        let note = |seq, ts| ev(seq, ts, CONSILIUM, "system", &format!("{PREFIX} (round {seq}): 1 task(s) still open"), vec![]);
        let one_round = vec![
            ev(1, 1, "human", "message", "go", vec![]),
            note(2, 2),
            ev(3, 3, "claude", "error", denied, vec![]),
        ];
        assert!(matches!(decide(&one_round, &b, true), Decision::Continue(_)), "one denial may be a fluke");
        let mut two_rounds = one_round.clone();
        two_rounds.extend([note(4, 4), ev(5, 5, "claude", "error", denied, vec![])]);
        assert!(matches!(decide(&two_rounds, &b, true), Decision::Pause(n) if n.contains("denied tool call")));
        assert!(matches!(decide(&two_rounds, &b, false), Decision::Pause(n) if n.contains("denied tool call")));
        // A real answer in the latest round means the AIs are getting somewhere.
        let mut answered = two_rounds.clone();
        answered.push(ev(6, 6, "gpt", "message", "Here is the fix.", vec![]));
        assert!(matches!(decide(&answered, &b, true), Decision::Continue(_)));
    }

    #[test]
    fn foreign_board_updates_do_not_reset_the_local_idle_budget() {
        let members = ids(&["claude"]);
        let mut b = board(Status::Doing, 1);
        let mut foreign = b.tasks[0].clone();
        foreign.id = 2;
        foreign.owner = Some("gpt-msi-agent47".into());
        foreign.updated = 10_000;
        b.tasks.push(foreign);
        let events = vec![ev(1, 10, "human", "message", "go", vec![]), auto(2, 20), auto(3, 30), auto(4, 40)];
        assert!(matches!(decide(&events, &b, true), Decision::Continue(_)), "old global-board behavior");
        let local = local_board(&b, &members, "lukes-mbp");
        assert!(matches!(decide(&events, &local, true), Decision::Pause(note) if note.contains("changed nothing")));
    }

    #[test]
    fn a_real_local_completion_is_progress_while_other_local_work_remains() {
        let members = ids(&["claude"]);
        let mut b = board(Status::Doing, 1);
        let mut completed = b.tasks[0].clone();
        completed.id = 2;
        completed.status = Status::Done;
        completed.updated = 45;
        b.tasks.push(completed);
        let events = vec![ev(1, 10, "human", "message", "go", vec![]), auto(2, 20), auto(3, 30), auto(4, 40)];
        let local = local_board(&b, &members, "lukes-mbp");
        assert_eq!(targets(&events, &local, &members, true), members);
        assert!(matches!(decide(&events, &local, true), Decision::Continue(_)), "a completed local task is still retained for progress accounting");
        b.tasks[0].status = Status::Done;
        assert_eq!(decide(&events, &local_board(&b, &members, "lukes-mbp"), true), Decision::Stop, "done-only boards never start a round");
    }

    #[test]
    fn final_scope_retains_one_local_owners_completion_while_another_keeps_working() {
        let members = ids(&["gpt", "claude"]);
        let mut b = board(Status::Doing, 1); // Claude still has work.
        let mut completed = b.tasks[0].clone();
        completed.id = 2;
        completed.owner = Some("gpt".into());
        completed.status = Status::Done;
        completed.updated = 45;
        b.tasks.push(completed);
        let events = vec![ev(1, 10, "human", "message", "go", vec![]), auto(2, 20), auto(3, 30), auto(4, 40)];
        let local = local_board(&b, &members, "lukes-mbp");
        let selected = targets(&events, &local, &members, true);
        assert_eq!(selected, ids(&["claude"]));
        let final_board = decision_board(&local, &selected);
        assert_eq!(final_board.tasks.len(), 2);
        assert!(matches!(decide(&events, &final_board, true), Decision::Continue(_)), "GPT's completed local work is genuine progress for the remaining Claude round");
        b.tasks[1].owner = Some("gpt-other-computer".into());
        let foreign = decision_board(&local_board(&b, &members, "lukes-mbp"), &selected);
        assert!(matches!(decide(&events, &foreign, true), Decision::Pause(note) if note.contains("changed nothing")), "foreign completions still do not reset local waiting");
    }

    #[test]
    fn remote_command_reports_neither_reset_rounds_nor_count_as_local_progress() {
        let mut events = vec![ev(1, 10, "human", "message", "go", vec![]), auto(2, 20), auto(3, 30), auto(4, 40)];
        for prefix in [RAN, DENIED] {
            let mut remote = ev(5, 45, "human", "message", &format!("{prefix}Claude's message (exit 0)"), vec![]);
            remote.via = Some("another-computer".into());
            events.push(remote);
            assert_eq!(since_human_start(&events), 1, "a command receipt is not a new human ask");
            assert!(matches!(decide(&events, &board(Status::Doing, 1), true), Decision::Pause(note) if note.contains("changed nothing")));
            events.pop();
        }
        events.push(ev(5, 45, "human", "message", &format!("{RAN}Claude's message (exit 0)"), vec![]));
        assert!(matches!(decide(&events, &board(Status::Doing, 1), true), Decision::Continue(_)), "local command results still count");
    }

    #[test]
    fn auto_run_approvals_resume_only_the_local_asker_without_needing_a_task() {
        let members = ids(&["gpt", "claude"]);
        let events = vec![ev(1, 10, "human", "message", "go", vec![]), ev(2, 20, "claude", "message", "REQUEST: publish?", vec!["publish?".into()])];
        assert!(targets(&events, &Board::default(), &members, false).is_empty());
        assert_eq!(targets(&events, &Board::default(), &members, true), ids(&["claude"]));
        let Decision::Continue(note) = decide(&events, &Board::default(), true) else { panic!("existing Auto-run approval preserved") };
        let mut approved = events.clone();
        approved.push(ev(3, 30, CONSILIUM, "system", &note, vec![]));
        assert!(targets(&approved, &Board::default(), &members, true).is_empty());
        let without_claude = local_events(&events, &ids(&["gpt"]));
        assert_eq!(decide(&without_claude, &Board::default(), true), Decision::Stop);
        let mut imported = events;
        imported[1].via = Some("MSI".into());
        assert!(targets(&imported, &Board::default(), &members, true).is_empty());
    }

    #[test]
    fn auto_approval_wakes_a_still_pending_asker_across_human_updates_and_ignores_stale_requests() {
        let members = ids(&["gpt", "claude"]);
        let events = vec![
            ev(1, 10, "gpt", "message", "REQUEST: stale?", vec!["stale?".into()]),
            ev(2, 20, "claude", "message", "REQUEST: continue this task?", vec!["continue this task?".into()]),
            ev(3, 30, "human", "message", "unrelated status update", vec![]),
        ];
        let board = Board::default();
        assert_eq!(wake_at(&events, &board, &members, true, 15, None, |_| false).woken, ids(&["claude"]));
        let Decision::Continue(note) = decide_with_request_cutoff(&events, &board, true, false, 15, None) else {
            panic!("a recent unanswered request still belongs to the active asker");
        };
        assert!(note.contains("Approved: continue this task?"));
        assert!(!note.contains("stale?"));
        let mut decided = events;
        decided.push(ev(4, 40, "human", "message", "Denied: continue this task?", vec![]));
        assert!(wake_at(&decided, &board, &members, true, 15, None, |_| false).woken.is_empty());
    }

    #[test]
    fn pre_stop_duplicates_cannot_consume_a_denial_for_a_new_request() {
        let ask = |seq| ev(seq, 50, "claude", "message", "REQUEST: Continue?", vec!["Continue?".into()]);
        let events = [
            ask(1), ask(2), ev(3, 50, "human", "message", "Denied: Continue?", vec![]),
        ];
        let board = Board::default();
        assert!(wake_at(&events, &board, &ids(&["claude"]), true, 0, Some(1), |_| false).woken.is_empty());
        assert!(matches!(decide_with_request_cutoff(&events, &board, true, false, 0, Some(1)), Decision::Stop));
    }

    #[test]
    fn remote_approval_is_immediate_but_rejects_future_and_stale_requests() {
        let request = crate::autocontinue::RemoteApprovalRequest {
            seq: 1,
            source: "ev:node-b/request".into(),
            sender: "gpt".into(),
            index: 0,
            ts: 100,
        };
        assert!(!request.fresh_and_ready(99));
        assert!(request.fresh_and_ready(100));
        assert!(request.fresh_and_ready(101));
        assert!(request.fresh_and_ready(100 + crate::prompt::STALE_REQUEST_MS - 1));
        assert!(!request.fresh_and_ready(100 + crate::prompt::STALE_REQUEST_MS));
    }

    #[test]
    fn owner_only_offers_fresh_unanswered_ordinary_peer_requests() {
        let mut remote = ev(1, 10_000, "claude", "message", "REQUEST: Run tests?", vec![]);
        remote.via = Some("Mac".into());
        remote.source_event = Some("ev:mac/remote-id".into());
        let mut other = ev(2, 10_000, "gpt", "message", "REQUEST: [HUMAN_ONLY] Install?", vec![]);
        other.via = Some("Mac".into());
        other.source_event = Some("ev:mac/manual-id".into());
        let mut events = vec![remote.clone(), other];
        assert_eq!(remote_approval_refs(&events, 10_000), vec![("ev:mac/remote-id".into(), 0)], "eligible immediately on arrival");
        assert_eq!(remote_approval_refs(&events, 20_000), vec![("ev:mac/remote-id".into(), 0)]);
        let note = format!("Auto-continue: peer approval\n{PEER_APPROVAL_REFS}[[\"ev:mac/remote-id\",0]]");
        let mut proof = ev(3, 20_000, CONSILIUM, "system", &note, vec![]);
        proof.via = Some("Mac".into());
        proof.source_event = Some("ev:mac/note-id".into());
        let mut in_reverse = vec![proof.clone()];
        in_reverse.extend(events.clone());
        assert!(remote_approval_refs(&in_reverse, 20_000).is_empty(), "out-of-order proof still resolves the exact request");
        events.push(proof);
        assert!(remote_approval_refs(&events, 20_000).is_empty());
        let denial = ev(4, 20_000, "human", "message", "Denied: Run tests?", vec![]);
        assert!(remote_approval_refs(&[remote.clone(), denial.clone()], 20_000).is_empty());
        let mut duplicate = remote.clone();
        duplicate.seq = 2;
        duplicate.id = "duplicate".into();
        duplicate.source_event = Some("ev:mac/duplicate".into());
        assert!(remote_approval_refs(&[remote.clone(), duplicate.clone(), denial.clone()], 20_000).is_empty(),
            "an ambiguous same-worded denial must not auto-approve another occurrence");
        duplicate.seq = 5;
        assert_eq!(remote_approval_refs(&[remote, denial, duplicate], 20_000), vec![("ev:mac/duplicate".into(), 0)],
            "a genuinely new occurrence after the decision can be approved");
    }

    #[test]
    fn delegated_approval_holds_ambiguous_local_decisions_and_accepts_a_new_exact_request() {
        let now = crate::store::now_ms();
        let first = ev(1, now, "claude", "message", "REQUEST: Run tests?", vec!["Run tests?".into()]);
        let second = ev(2, now, "claude", "message", "REQUEST: Run tests?", vec!["Run tests?".into()]);
        let denied = ev(3, now, "human", "message", "Denied: Run tests?", vec![]);
        let mut events = vec![first, second, denied];
        let candidates = ids(&["claude"]);
        assert!(delegated_approval(&events, &[("e1".into(), 0), ("e2".into(), 0)], &candidates).is_none());
        events.push(ev(4, now, "claude", "message", "REQUEST: Run tests?", vec!["Run tests?".into()]));
        let (note, targets) = delegated_approval(&events, &[("e2".into(), 0), ("e4".into(), 0)], &candidates).unwrap();
        assert_eq!(targets, candidates);
        assert!(note.contains(&format!("{APPROVAL_REFS}[[\"e4\",0]]")));
    }

    #[test]
    fn generic_auto_approval_leaves_local_requests_for_cloud_review() {
        assert!(!auto_approvable_request(true, "Approve"));
        assert!(!auto_approvable_request(true, "Run tests?"));
        assert!(auto_approvable_request(false, "Run tests?"));
        assert!(!auto_approvable_request(false, "[HUMAN_ONLY] Approve?"));
    }

    #[test]
    fn a_durable_wait_keeps_its_request_pending_while_other_approvals_proceed() {
        let members = ids(&["gpt", "claude"]);
        let events = vec![
            ev(1, 1, "human", "message", "go", vec![]),
            ev(2, 2, "gpt", "message", "REQUEST: first?", vec!["first?".into()]),
            ev(3, 3, "claude", "message", "REQUEST: second?", vec!["second?".into()]),
        ];
        let board = Board::default();
        let wake = wake(&events, &board, &members, true, |agent| agent == "gpt");
        assert_eq!(wake.woken, ids(&["claude"]));
        let eligible = local_events(&events, &wake.woken);
        let Decision::Continue(note) = decide(&eligible, &board, true) else {
            panic!("the available asker's approval should proceed");
        };
        assert!(!note.contains("first?"));
        assert!(note.contains("second?"));
    }

    #[test]
    fn tiering_does_not_consume_an_untargeted_standby_request() {
        let members = ids(&["gpt", "qwen"]);
        let mut events = vec![
            ev(1, 10, "human", "message", "go", vec![]),
            ev(2, 20, "gpt", "message", "REQUEST: publish flagship?", vec!["publish flagship?".into()]),
            ev(3, 30, "qwen", "message", "REQUEST: publish standby?", vec!["publish standby?".into()]),
        ];
        assert_eq!(targets(&events, &Board::default(), &members, true), members);
        let first = local_events(&events, &ids(&["gpt"]));
        let Decision::Continue(note) = decide(&first, &Board::default(), true) else { panic!("flagship approval") };
        assert!(note.contains("Approved: publish flagship?"));
        assert!(!note.contains("publish standby?"), "untargeted request stays pending");
        events.push(ev(4, 40, CONSILIUM, "system", &note, vec![]));
        assert_eq!(targets(&events, &Board::default(), &members, true), ids(&["qwen"]));
        let next = local_events(&events, &ids(&["qwen"]));
        assert!(matches!(decide(&next, &Board::default(), true), Decision::Continue(note) if note.contains("Approved: publish standby?")));
        assert_eq!(events[2].requests, vec!["publish standby?"], "do not mutate the journal's request");
    }

    #[test]
    fn identical_request_text_is_acknowledged_only_for_the_targeted_asker() {
        let members = ids(&["gpt", "qwen"]);
        let mut events = vec![
            ev(1, 10, "human", "message", "go", vec![]),
            ev(2, 20, "qwen", "message", "REQUEST: continue this task?", vec!["continue this task?".into()]),
            ev(3, 30, "gpt", "message", "REQUEST: continue this task?", vec!["continue this task?".into()]),
        ];
        let first = local_events(&events, &ids(&["gpt"]));
        let Decision::Continue(note) = decide(&first, &Board::default(), true) else { panic!("flagship approval") };
        let mut receipt = ev(4, 40, CONSILIUM, "system", &note, vec![]);
        receipt.to = ids(&["gpt"]);
        events.push(receipt);
        assert_eq!(targets(&events, &Board::default(), &members, true), ids(&["qwen"]), "older identical text must not consume the unaddressed request");
        let pending = unanswered_owned(&events[1..]);
        assert_eq!(pending, vec![("qwen".into(), "continue this task?".into())]);
    }

    #[test]
    fn remote_auto_notes_never_approve_pause_or_count_local_work() {
        let members = ids(&["claude"]);
        let mut events = vec![ev(1, 10, "human", "message", "go", vec![]), ev(2, 20, "claude", "message", "REQUEST: continue?", vec!["continue?".into()])];
        let Decision::Continue(note) = decide(&events, &Board::default(), true) else { panic!("local request") };
        let mut remote = ev(3, 30, CONSILIUM, "system", &note, vec![]);
        remote.to = members.clone(); remote.via = Some("other-computer".into());
        events.push(remote);
        assert_eq!(targets(&events, &Board::default(), &members, true), members, "a peer note cannot acknowledge our asker");
        let mut remote_notes = vec![ev(1, 10, "human", "message", "go", vec![])];
        for i in 0..(MAX_ROUNDS * 4) as u64 {
            let mut note = auto(i + 2, i + 20); note.via = Some("other-computer".into()); remote_notes.push(note);
        }
        let mut pause = ev(99, 99, CONSILIUM, "system", "Auto-continue paused: waiting there", vec![]);
        pause.via = Some("other-computer".into()); remote_notes.push(pause);
        assert!(matches!(decide(&remote_notes, &board(Status::Doing, 1), true), Decision::Continue(_)), "remote pauses/rounds belong to that computer");
        let mut human = ev(100, 100, "human", "message", "new direct request from the other computer", vec![]);
        human.via = Some("other-computer".into()); remote_notes.push(human);
        assert_eq!(since_human_start(&remote_notes), remote_notes.len(), "a remote human's direct ask still starts a fresh budget");
    }

    #[test]
    fn continuation_lists_at_most_five_active_and_prioritized_items() {
        let mut b = board(Status::Doing, 1);
        for id in 2..=12 {
            let mut task = b.tasks[0].clone();
            task.id = id;
            task.title = format!("Pending item {id}");
            task.status = Status::Todo;
            task.owner = None;
            b.tasks.push(task);
        }
        b.tasks.last_mut().unwrap().priority = crate::tasks::Priority::High;
        let Decision::Continue(note) = decide(&[], &b, false) else { panic!("continue open work") };
        assert!(note.starts_with("Auto-continue (round 1 of 8): 12 task(s) still open: #1 Sync; #12 Pending item 12; #2"));
        assert!(note.contains("7 more on the task board"));
        assert!(!note.contains("#6 "));
        assert!(!note.contains("#11 "));
    }

    fn auto(seq: u64, ts: u64) -> Event {
        ev(seq, ts, CONSILIUM, "system", &format!("{PREFIX} (round x)"), vec![])
    }

    #[test]
    fn command_boxes_hold_rounds_back_only_while_they_are_due_to_report() {
        let events = vec![ev(1, 10, "human", "message", "go", vec![]), boxed(2, 20)];
        let b = board(Status::Doing, 15);
        let now = 20 + 1000;
        assert!(pending_boxes(&events, now, |_, _| false));
        assert_eq!(decide_with(&events, &b, true, true), Decision::Recheck, "an auto-run chat waits for the box, and looks again");
        assert!(matches!(decide_with(&events, &b, false, true), Decision::Continue(_)), "a normal chat isn't held back");
        let mut done = events.clone();
        done.push(ran(3, 30, "e2"));
        assert!(!pending_boxes(&done, now, |_, _| false), "a box with a result is finished");
        assert!(!pending_boxes(&events, 20 + PENDING_MS, |_, _| false), "a box that never reported stops holding rounds back");
        let notes = vec![ev(1, 10, "claude", "message", "plan\n```text\nnot a command\n```", vec![])];
        assert!(!pending_boxes(&notes, 20, |_, _| false), "a text block isn't a command");
    }

    #[test]
    fn command_results_and_denials_dont_restart_the_round_count() {
        let mut events = vec![ev(1, 10, "human", "message", "go", vec![])];
        for i in 0..MAX_ROUNDS as u64 {
            events.push(auto(2 + 2 * i, 20 + 2 * i));
            events.push(ran(3 + 2 * i, 21 + 2 * i, "x"));
        }
        events.push(ev(100, 100, "human", "message", &format!("{DENIED}Claude's message.\n(command ref x#1)"), vec![]));
        assert!(matches!(decide(&events, &board(Status::Doing, 1000), false), Decision::Pause(t) if t.contains("rounds on its own")));
    }

    #[test]
    fn catch_up_picks_only_waiting_boxes_since_the_human_wrote() {
        let events = vec![boxed(1, 5), ev(2, 10, "human", "message", "go", vec![]), boxed(3, 20), boxed(4, 30), ran(5, 40, "e4")];
        let from = since_human_start(&events);
        assert_eq!(waiting_boxes(&events, from, 50, CATCH_UP_MS), vec![("e3".to_string(), 0)]);
        assert!(waiting_boxes(&events, from, 20 + CATCH_UP_MS, CATCH_UP_MS).is_empty(), "too old to run unasked");
    }

    #[test]
    fn waiting_boxes_runs_box_followed_by_authors_waiting_messages() {
        let events = vec![
            boxed(1, 5),
            ev(2, 10, "claude", "message", "Waiting on box e1#0... no files changed", vec![]),
            ev(3, 15, "claude", "message", "Still waiting on e1#0...", vec![]),
        ];
        // e1#0 must still run despite author's subsequent "waiting" status updates
        assert_eq!(waiting_boxes(&events, 0, 50, CATCH_UP_MS), vec![("e1".to_string(), 0)]);
    }

    #[test]
    fn waiting_boxes_skips_relayed_boxes_after_live_sync_or_reconnect() {
        let mut relayed = boxed(1, 5);
        relayed.via = Some("Lukes-MBP".into());
        relayed.source_event = Some("ev:mac-node/original-event".into());
        assert!(
            waiting_boxes(&[relayed], 0, 50, CATCH_UP_MS).is_empty(),
            "a copied box remains the originating computer's responsibility",
        );
    }

    #[test]
    fn waiting_boxes_skips_box_whose_request_was_denied() {
        let mut b = boxed(1, 5);
        b.requests = vec!["Delete old branch?".to_string()];
        let events = vec![
            b,
            ev(2, 10, "human", "message", "Denied: Delete old branch?", vec![]),
        ];
        assert!(waiting_boxes(&events, 0, 50, CATCH_UP_MS).is_empty());
    }

    #[test]
    fn waiting_boxes_skips_boxes_older_than_max_age() {
        let events = vec![boxed(1, 5)];
        // At ts 5 + CATCH_UP_MS + 1, box 1 is older than max_age and should be skipped
        assert!(waiting_boxes(&events, 0, 5 + CATCH_UP_MS + 1, CATCH_UP_MS).is_empty());
    }

    #[test]
    fn waiting_boxes_from_zero_picks_unhandled_boxes_across_human_messages() {
        let events = vec![
            boxed(1, 5),
            ev(2, 10, "human", "message", "Approved: run it", vec![]),
        ];
        // With from = 0, box 1 (e1#0) is picked because it was never handled and author didn't move on,
        // even though human wrote afterwards (e.g. approving a request).
        assert_eq!(waiting_boxes(&events, 0, 50, CATCH_UP_MS), vec![("e1".to_string(), 0)]);
    }

    const SHELL: &str = if cfg!(windows) { "powershell" } else { "bash" };

    fn boxed(seq: u64, ts: u64) -> Event {
        ev(seq, ts, "claude", "message", &format!("checking\n```{SHELL}\nls\n```"), vec![])
    }

    fn ran(seq: u64, ts: u64, of: &str) -> Event {
        let text = format!("{RAN}Claude's message (exit 0, succeeded, 1.0 s):\nok\n{}", crate::runcmd::reference(of, 0));
        ev(seq, ts, "human", "message", &text, vec![])
    }

    #[test]
    fn continues_while_work_is_open_and_stops_when_it_is_done() {
        let events = vec![ev(1, 10, "human", "message", "go", vec![]), ev(2, 20, "claude", "message", "did it", vec![])];
        assert!(matches!(decide(&events, &board(Status::Doing, 15), false), Decision::Continue(t) if t.contains("#1 Sync")));
        assert_eq!(decide(&events, &board(Status::Done, 15), false), Decision::Stop);
        assert_eq!(decide(&events, &board(Status::Blocked, 15), false), Decision::Stop);
    }

    #[test]
    fn identical_approval_consumes_only_the_exact_event_and_index() {
        let question = "Continue the next step?";
        let message = "REQUEST: Continue the next step?\nREQUEST: Continue the next step?";
        let mut events = vec![
            ev(1, 10, "claude", "message", message, vec![question.into(); 2]),
            ev(2, 20, "claude", "message", message, vec![question.into(); 2]),
            ev(3, 30, "consilium", "system", "", vec![]),
        ];
        for event in &mut events {
            event.id = uuid::Uuid::new_v4().to_string();
        }
        events[2].to = vec!["claude".into()];

        let mut all = vec![
            (events[0].id.clone(), 0usize),
            (events[0].id.clone(), 1usize),
            (events[1].id.clone(), 0usize),
            (events[1].id.clone(), 1usize),
        ];
        all.sort();

        let identities = |events: &[crate::store::Event]| {
            let mut ids: Vec<_> = super::waiting_requests(events, 0)
                .into_iter()
                .map(|(event, index)| (event.id.clone(), index))
                .collect();
            ids.sort();
            ids
        };

        assert_eq!(identities(&events[..2]), all);

        for selected in &all {
            events[2].text = super::approval_note(
                &[question.to_owned()],
                std::slice::from_ref(selected),
            );
            assert_eq!(
                super::approval_refs(&events[2]),
                Some(vec![selected.clone()]),
            );

            let mut expected = all.clone();
            expected.retain(|identity| identity != selected);
            assert_eq!(
                identities(&events),
                expected,
                "approval consumed the wrong request for {selected:?}",
            );
        }
    }

    #[test]
    fn waits_for_an_unanswered_request() {
        let events = vec![
            ev(1, 10, "human", "message", "go", vec![]),
            ev(2, 20, "claude", "message", "REQUEST: ok?", vec!["ok?".into()]),
        ];
        let Decision::Pause(note) = decide(&events, &board(Status::Doing, 15), false) else { panic!("says it is waiting") };
        assert!(note.contains("waiting for your answer") && note.contains("- ok?"), "{note}");
        let mut events = events;
        events.push(ev(3, 30, CONSILIUM, "system", &note, vec![]));
        assert_eq!(decide(&events, &board(Status::Doing, 15), false), Decision::Stop, "said once");
        events.push(ev(4, 40, "human", "message", "Approved: ok?", vec![]));
        assert!(matches!(decide(&events, &board(Status::Doing, 15), false), Decision::Continue(_)), "the answer restarts it");
    }

    #[test]
    fn withdrawn_and_other_computers_requests_dont_hold_rounds_back() {
        let b = board(Status::Doing, 15);
        let withdrawn = vec![
            ev(1, 10, "human", "message", "go", vec![]),
            ev(2, 20, "claude", "message", "REQUEST: Can I merge PR 47 now?", vec!["Can I merge PR 47 now?".into()]),
            ev(3, 25, "gpt", "message", "WITHDRAW: all", vec![]),
            ev(4, 30, "claude", "message", "Merged already.\nWITHDRAW: can i merge pr 47 now", vec![]),
        ];
        assert!(matches!(decide(&withdrawn, &b, false), Decision::Continue(_)), "withdrawn by its own AI");
        let only_gpt = vec![withdrawn[0].clone(), withdrawn[1].clone(), withdrawn[2].clone()];
        assert!(matches!(decide(&only_gpt, &b, false), Decision::Pause(_)), "another AI can't withdraw it");
        let mut theirs = ev(2, 20, "claude", "message", "REQUEST: Redo Signal setup?", vec!["Redo Signal setup?".into()]);
        theirs.via = Some("MSI-AGENT47".into());
        let remote = vec![ev(1, 10, "human", "message", "go", vec![]), theirs];
        assert!(matches!(decide(&remote, &b, false), Decision::Continue(_)), "answered on the other computer");
    }

    #[test]
    fn pauses_once_after_idle_rounds_and_restarts_after_the_human_writes() {
        let mut events = vec![ev(1, 10, "human", "message", "go", vec![]), auto(2, 30), auto(3, 40)];
        // The task last changed before both automatic rounds began.
        let b = board(Status::Doing, 20);
        let Decision::Pause(note) = decide(&events, &b, false) else { panic!("should pause") };
        events.push(ev(4, 50, CONSILIUM, "system", &note, vec![]));
        assert_eq!(decide(&events, &b, false), Decision::Stop);
        events.push(ev(5, 60, "human", "message", "continue", vec![]));
        assert!(matches!(decide(&events, &b, false), Decision::Continue(_)));
        // A task changing during a round counts as progress.
        let busy = vec![ev(1, 10, "human", "message", "go", vec![]), auto(2, 30), auto(3, 40)];
        assert!(matches!(decide(&busy, &board(Status::Doing, 45), false), Decision::Continue(_)));
    }

    #[test]
    fn caps_the_rounds_after_each_human_message() {
        let mut events = vec![ev(1, 10, "human", "message", "go", vec![])];
        for i in 0..MAX_ROUNDS as u64 {
            events.push(auto(2 + i, 20 + i));
        }
        assert!(matches!(decide(&events, &board(Status::Doing, 1000), false), Decision::Pause(t) if t.contains("rounds on its own")));
    }

    #[test]
    fn auto_run_chats_allow_more_quiet_rounds_but_keep_the_other_stops() {
        let mut events = vec![ev(1, 10, "human", "message", "go", vec![]), auto(2, 30), auto(3, 40)];
        let b = board(Status::Doing, 20);
        assert!(matches!(decide(&events, &b, false), Decision::Pause(_)), "a normal chat pauses");
        assert!(matches!(decide(&events, &b, true), Decision::Continue(_)), "an auto-run chat allows one more");
        events.push(auto(4, 50));
        assert!(
            matches!(decide(&events, &b, true), Decision::Pause(t) if t.contains("changed nothing")),
            "three quiet rounds pause an auto-run chat too"
        );
        // A command reporting back during a round is progress in an auto-run chat.
        let mut ran = events.clone();
        ran.insert(3, ev(9, 45, "human", "message", "Ran command from Claude's message (exit 0, succeeded, 1.0 s):\nok", vec![]));
        assert!(matches!(decide(&ran, &b, true), Decision::Continue(_)), "a command report counts as progress");
        let mut capped = vec![ev(1, 10, "human", "message", "go", vec![])];
        for i in 0..MAX_ROUNDS as u64 {
            capped.push(auto(2 + i, 20 + i));
        }
        assert!(matches!(decide(&capped, &board(Status::Doing, 1000), true), Decision::Continue(_)), "auto-run allows more rounds");
        let mut progressing = vec![ev(1, 10, "human", "message", "go", vec![])];
        for i in 0..(MAX_ROUNDS * 4) as u64 {
            progressing.push(auto(2 + i, 20 + i));
        }
        assert!(
            matches!(decide(&progressing, &board(Status::Doing, 1000), true), Decision::Continue(t) if t.contains("round 33")),
            "Auto-run has no arbitrary cap while the task board is still progressing",
        );
        let asked = vec![
            ev(1, 10, "human", "message", "go", vec![]),
            ev(2, 20, "claude", "message", "REQUEST: ok?", vec!["ok?".into()]),
        ];
        let Decision::Continue(note) = decide(&asked, &b, true) else { panic!("an auto-run chat approves it") };
        assert!(note.contains("auto-approved") && note.lines().any(|l| l == "Approved: ok?"), "{note}");
    }

    #[test]
    fn withdrawal_in_the_same_reply_preserves_the_later_request_index() {
        let request = "continue?";
        let withdrawn = "REQUEST: continue?\nWITHDRAW: continue?";
        let repeated = "REQUEST: continue?\nWITHDRAW: continue?\nREQUEST: continue?";
        let mut events = vec![
            ev(1, 1, "human", "message", "go", vec![]),
            ev(2, 30, "claude", "message", withdrawn, crate::store::requests_in(withdrawn)),
        ];
        assert!(pending_owned_after(&events, 0, false).is_empty());
        assert!(crate::prompt::open_requests(&events, 30, 10).is_empty());
        assert!(matches!(
            decide_with_request_cutoff(&events, &Board::default(), true, false, 20, None),
            Decision::Stop
        ));

        events[1].text = repeated.into();
        events[1].requests = crate::store::requests_in(repeated);
        assert_eq!(
            pending_owned_after(&events, 0, false)
                .iter()
                .map(|request| request.index)
                .collect::<Vec<_>>(),
            vec![1]
        );
        assert_eq!(
            crate::prompt::open_requests(&events, 30, 10),
            vec![("claude".to_string(), request.to_string())]
        );
        let Decision::Continue(receipt) =
            decide_with_request_cutoff(&events, &Board::default(), true, false, 20, None)
        else {
            panic!("the repeated request should be auto-approved");
        };
        let receipt_refs = receipt
            .lines()
            .find_map(|line| line.strip_prefix(APPROVAL_REFS))
            .expect("the receipt should identify the approved request");
        assert_eq!(
            serde_json::from_str::<Vec<(String, usize)>>(receipt_refs).unwrap(),
            vec![(events[1].id.clone(), 1)]
        );
    }

    #[test]
    fn auto_approval_receipt_clears_fresh_duplicate() {
        let request = "continue?";
        let mut events = vec![
            ev(1, 1, "human", "message", "go", vec![]),
            ev(2, 10, "claude", "message", "REQUEST: continue?", vec![request.into()]),
            ev(3, 30, "claude", "message", "REQUEST: continue?", vec![request.into()]),
        ];
        events[1].id = "expired-request".into();
        events[2].id = "fresh-request".into();
        assert_eq!(
            crate::prompt::open_requests(&events, 30, 10),
            vec![("claude".to_string(), request.to_string())]
        );

        let Decision::Continue(receipt) =
            decide_with_request_cutoff(&events, &Board::default(), true, false, 20, None)
        else {
            panic!("the fresh request should be auto-approved");
        };
        let mut receipt_event = ev(4, 31, CONSILIUM, "system", &receipt, vec![]);
        receipt_event.to.push("claude".into());
        events.push(receipt_event);
        assert!(crate::prompt::open_requests(&events, 31, 11).is_empty());
        assert!(unanswered_owned_after(&events[1..], 20).is_empty());
        assert_eq!(
            unanswered_owned(&events[1..]),
            vec![("claude".to_string(), request.to_string())]
        );
    }

    #[test]
    fn auto_run_chats_approve_each_request_once_and_the_human_can_deny_first() {
        let empty = Board::default();
        let mut events = vec![
            ev(1, 10, "human", "message", "go", vec![]),
            ev(2, 20, "claude", "message", "REQUEST: push to main?", vec!["push to main?".into()]),
        ];
        assert_eq!(decide(&events, &empty, false), Decision::Stop, "a normal chat waits for the human");
        let Decision::Continue(note) = decide(&events, &empty, true) else { panic!("approved even with no tasks") };
        events.push(ev(3, 30, CONSILIUM, "system", &note, vec![]));
        assert_eq!(decide(&events, &empty, true), Decision::Stop, "approved once; nothing else to do");
        // The human answers first (Deny): nothing is approved for them.
        let denied = vec![
            ev(1, 10, "human", "message", "go", vec![]),
            ev(2, 20, "claude", "message", "REQUEST: push to main?", vec!["push to main?".into()]),
            ev(3, 25, "human", "message", "Denied: push to main?", vec![]),
        ];
        assert_eq!(decide(&denied, &empty, true), Decision::Stop);
        // Every request is approved, however many rounds have run.
        let mut many = vec![ev(1, 10, "human", "message", "go", vec![])];
        for i in 0..MAX_ROUNDS as u64 {
            many.push(auto(2 + i, 20 + i));
        }
        many.push(ev(99, 99, "claude", "message", "REQUEST: again?", vec!["again?".into()]));
        assert!(matches!(decide(&many, &empty, true), Decision::Continue(t) if t.contains("Approved: again?")));
    }

    #[test]
    fn auto_run_catches_up_a_request_before_an_unrelated_human_message() {
        let empty = Board::default();
        let mut events = vec![
            ev(1, 10, "human", "message", "start", vec![]),
            ev(2, 20, "claude", "message", "REQUEST: publish the fix?", vec!["publish the fix?".into()]),
            ev(3, 30, "human", "message", "unrelated status question", vec![]),
        ];
        let Decision::Continue(note) = decide(&events, &empty, true) else {
            panic!("the still-pending request should be approved after Auto-run is enabled")
        };
        assert!(note.contains("Approved: publish the fix?"), "{note}");
        events.push(ev(4, 40, CONSILIUM, "system", &note, vec![]));
        assert_eq!(decide(&events, &empty, true), Decision::Stop, "the request is approved only once");
    }

    #[test]
    fn human_only_requests_stay_pending_live_and_during_catch_up() {
        let members = ids(&["claude"]);
        let b = board(Status::Doing, 1);
        let requests = [
            "[HUMAN_ONLY] Is VirtualBox or VMware already installed?",
            "[HUMAN_ONLY] Publish v0.3.76 without the Security Center?",
            "[HUMAN_ONLY] Install VirtualBox, including its system drivers?",
        ];

        for (i, request) in requests.into_iter().enumerate() {
            let live = vec![
                ev(1, 10, "human", "message", "go", vec![]),
                ev(2, 20, "claude", "message", &format!("REQUEST: {request}"), vec![request.to_string()]),
            ];
            assert!(targets(&live, &Board::default(), &members, true).is_empty(), "case {i} must not wake its asker");
            let Decision::Pause(note) = decide(&live, &b, true) else {
                panic!("case {i} must pause for the human")
            };
            assert!(note.contains(request), "{note}");
            assert!(!note.contains(APPROVED), "{note}");

            // Catch-up scans the full journal. An unrelated human message must not answer an
            // older human-only request when Auto-run is enabled later.
            let mut caught_up = live;
            caught_up.push(ev(3, 30, "human", "message", "unrelated status update", vec![]));
            let Decision::Pause(note) = decide(&caught_up, &b, true) else {
                panic!("case {i} must remain pending during catch-up")
            };
            assert!(note.contains(request), "{note}");

            let decision = match i {
                0 => format!("Approved: {request}"),
                1 => format!("Denied: {request}"),
                _ => format!("Response to request: {request}\nUse the isolated VM."),
            };
            caught_up.push(ev(4, 40, "human", "message", &decision, vec![]));
            assert!(unanswered(&caught_up).is_empty(), "case {i} needs an explicit human answer");
        }
    }

    #[test]
    fn human_only_request_does_not_block_an_ordinary_auto_approval() {
        let b = board(Status::Doing, 1);
        let release = "[HUMAN_ONLY] Publish v0.3.76 without the Security Center?";
        let mut events = vec![
            ev(1, 10, "human", "message", "go", vec![]),
            ev(2, 20, "gpt", "message", &format!("REQUEST: {release}"), vec![release.into()]),
            ev(3, 30, "claude", "message", "REQUEST: continue the local tests?", vec!["continue the local tests?".into()]),
        ];
        let Decision::Continue(note) = decide(&events, &b, true) else { panic!("ordinary request should auto-approve") };
        assert!(note.contains("Approved: continue the local tests?"), "{note}");
        assert!(!note.contains(release), "{note}");
        events.push(ev(4, 40, CONSILIUM, "system", &note, vec![]));
        assert!(matches!(decide(&events, &b, true), Decision::Pause(note) if note.contains(release)));
    }

    #[test]
    fn only_an_explicit_human_decision_resolves_an_older_request() {
        let empty = Board::default();
        let mut events = vec![
            ev(1, 10, "claude", "message", "REQUEST: publish the fix?", vec!["publish the fix?".into()]),
            ev(2, 20, "human", "message", "tell me the test status", vec![]),
        ];
        assert!(matches!(decide(&events, &empty, true), Decision::Continue(note) if note.contains("Approved: publish the fix?")));
        events.push(ev(3, 30, "human", "message", "Denied: publish the fix?", vec![]));
        assert_eq!(decide(&events, &empty, true), Decision::Stop);
    }

    #[test]
    fn a_waiting_owner_sleeps_until_something_is_for_it() {
        let members = ids(&["claude", "gpt"]);
        let mut b = board(Status::Doing, 1);
        b.tasks[0].owner = None; // unowned: both are candidates
        let base = vec![
            ev(1, 10, "human", "message", "go", vec![]),
            ev(2, 20, "claude", "message", "WAIT: ci b10275e", vec![]),
            ev(3, 30, "gpt", "message", "PASS", vec![]),
        ];
        let w = wake(&base, &b, &members, true, |_| false);
        assert!(w.woken.is_empty());
        assert_eq!(w.skipped_waiting, 2);
        assert_eq!(w.tally(), "Woke 0; skipped 2 waiting and 0 with no open task.");

        // A CI note wakes everyone waiting; auto-continue's own note doesn't.
        let mut own = base.clone();
        own.push(ev(4, 40, CONSILIUM, "system", &format!("{PREFIX} (round 2)"), vec![]));
        assert_eq!(wake(&own, &b, &members, true, |_| false).skipped_waiting, 2);
        let mut ci = base.clone();
        ci.push(ev(4, 40, CONSILIUM, "system", "GitHub checks passed for x main @abc (1 workflow).", vec![]));
        assert_eq!(wake(&ci, &b, &members, true, |_| false).woken, members);

        // An @mention from a third AI wakes only the AI it names.
        let members3 = ids(&["claude", "gpt", "gemini"]);
        let mut named = base.clone();
        named.push(ev(4, 40, "gemini", "message", "@claude please merge #397.", vec![]));
        named.push(ev(5, 50, "gemini", "message", "WAIT: ci abc", vec![]));
        let w = wake(&named, &b, &members3, true, |_| false);
        assert_eq!(w.woken, ids(&["claude"]));
        assert_eq!(w.skipped_waiting, 2);
    }

    #[test]
    fn command_output_wakes_an_owner_after_pass_or_wait() {
        let members = ids(&["claude"]);
        let b = board(Status::Doing, 1);
        for quiet in ["PASS", "WAIT: cargo check"] {
            let mut events = vec![
                ev(1, 10, "human", "message", "go", vec![]),
                ev(2, 20, "claude", "message", "Here is the check:\n```bash\ncargo check\n```", vec![]),
                ev(3, 30, "claude", "message", quiet, vec![]),
            ];
            assert_eq!(wake(&events, &b, &members, true, |_| false).skipped_waiting, 1, "{quiet} sleeps");
            // A box's result arrives in the human's name but doesn't restart the round count.
            let out = format!("{RAN}Claude's message (exit 0, succeeded, 4.0 s):\n```text\nFinished\n```");
            events.push(ev(4, 40, "human", "message", &out, vec![]));
            assert_eq!(since_human_start(&events), 1, "box output isn't the human writing");
            assert_eq!(wake(&events, &b, &members, true, |_| false).woken, members, "{quiet} then box output wakes");
            let denied = format!("{DENIED}Claude's message.");
            events[3] = ev(4, 40, "human", "message", &denied, vec![]);
            assert_eq!(wake(&events, &b, &members, true, |_| false).woken, members, "{quiet} then a Deny wakes");
        }
    }

    #[test]
    fn only_pass_wait_and_nothing_to_add_are_waiting_lines() {
        let line = |t: &str| is_waiting_line(&ev(1, 1, "claude", "message", t, vec![]));
        assert!(line("PASS"));
        assert!(line("WAIT: ci b10275e"));
        assert!(is_waiting_line(&ev(1, 1, "gpt", "system", "ChatGPT had nothing to add.", vec![])));
        // Prose is never a waiting line, however it opens (#398 review).
        for t in [
            "Still waiting for main's CI to pass. Nothing has changed.",
            "Waiting on CI while I fix command routing.",
            "Still waiting on CI, but the fix is ready and I'll push it now.",
            "Waiting detection is fixed; tests passed. Next I'll review command routing.",
            "Waiting on CI. I found a routing bug and will fix it next.",
            "Merged #396 as ca5a003; waiting on the release next.",
            "WAIT: ci abc\nAlso pushed the fix.",
            "WAIT:",
        ] {
            assert!(!line(t), "{t}");
        }
        assert!(!is_waiting_line(&ev(1, 1, "claude", "message", "WAIT: ci abc", vec!["ok?".into()])));
    }

    #[test]
    fn no_task_and_waiting_are_counted_apart() {
        let members = ids(&["claude", "gemini"]);
        let events = vec![
            ev(1, 10, "human", "message", "go", vec![]),
            ev(2, 20, "claude", "message", "PASS", vec![]),
        ];
        let w = wake(&events, &board(Status::Doing, 1), &members, true, |_| false);
        assert_eq!((w.woken.len(), w.skipped_waiting, w.skipped_no_task), (0, 1, 1));
    }

    #[test]
    fn auto_run_never_approves_install_or_elevation_requests() {
        let install_req = r#"Install this for the stated task? INSTALL_COMMAND_JSON: "pip install foo""#;
        let elevated_req = r#"Approve one elevated command on macos? ELEVATED_COMMAND_JSON: "sudo id""#;
        let members = ids(&["gpt", "claude"]);
        let b = board(Status::Doing, 1);

        // Even with no open tasks, an install/elevation request does not wake an idle asker or auto-approve.
        let install_only = vec![
            ev(1, 10, "human", "message", "go", vec![]),
            ev(2, 20, "gpt", "error", &format!("ChatGPT couldn't answer.\nREQUEST: {install_req}"), vec![install_req.into()]),
        ];
        assert!(targets(&install_only, &Board::default(), &members, true).is_empty());
        assert_eq!(decide(&install_only, &Board::default(), true), Decision::Stop);

        // With open work, auto-run pauses for human approval instead of posting Approved:.
        let Decision::Pause(note) = decide(&install_only, &b, true) else {
            panic!("auto-run must pause for manual install approval");
        };
        assert!(note.contains(install_req), "{note}");
        assert!(!note.contains(APPROVED), "{note}");

        // Same for elevation, and ordinary requests still auto-approve without consuming the privileged one.
        let mixed = vec![
            ev(1, 10, "human", "message", "go", vec![]),
            ev(2, 20, "gpt", "error", &format!("REQUEST: {elevated_req}"), vec![elevated_req.into()]),
            ev(3, 25, "claude", "message", "REQUEST: push branch?", vec!["push branch?".into()]),
        ];
        let Decision::Continue(approved_note) = decide(&mixed, &b, true) else {
            panic!("ordinary request should still auto-approve");
        };
        assert!(approved_note.contains("Approved: push branch?"), "{approved_note}");
        assert!(!approved_note.contains(elevated_req), "{approved_note}");

        let mut after_mixed = mixed.clone();
        after_mixed.push(ev(4, 30, CONSILIUM, "system", &approved_note, vec![]));
        let Decision::Pause(paused) = decide(&after_mixed, &b, true) else {
            panic!("privileged request must still pause after ordinary request is approved");
        };
        assert!(paused.contains(elevated_req), "{paused}");

        // Even if a prior Auto-continue note falsely wrote Approved: for an install request, ignore it.
        let legacy_poisoned = vec![
            ev(1, 10, "human", "message", "go", vec![]),
            ev(2, 20, "gpt", "error", &format!("REQUEST: {install_req}"), vec![install_req.into()]),
            ev(3, 30, CONSILIUM, "system", &format!("{PREFIX}: {AUTO_APPROVED}:\n{APPROVED}{install_req}\nGo ahead."), vec![]),
        ];
        let Decision::Pause(still_waiting) = decide(&legacy_poisoned, &b, true) else {
            panic!("poisoned consilium auto-approval must not mark install request answered");
        };
        assert!(still_waiting.contains(install_req), "{still_waiting}");
    }
}
