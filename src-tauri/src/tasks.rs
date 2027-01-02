//! The user's shared task checklist.
//!
//! AIs say what they take, finish, hand off or are blocked on with `TASK:` lines in their
//! messages; the human edits the same list in the app. Consilium keeps the list in
//! `network.tasks.json` beside the conversation logs, posts a short note in the chat where a
//! change originated, and gives the same list to every AI in every conversation. Legacy
//! `<conversation>.tasks.json` boards are imported once; mirror boards are skipped because their
//! owner already has the authoritative tasks.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub(crate) mod additions;
use additions::Additions;

/// Longest task title kept, in characters.
const MAX_TITLE: usize = 140;
/// Soft retained-history target and per-packet record limit. Unfinished work is never evicted.
const MAX_TASKS: usize = 200;
const SNAPSHOT_CHUNK_BYTES: usize = 96 * 1024;
const MAX_PLAN_TASKS: usize = 100;
const MAX_PLAN_BYTES: usize = 64 * 1024;
/// Finished tasks shown to the AIs (the newest ones).
const DONE_IN_PROMPT: usize = 5;
pub(crate) const LOCAL_OPEN_IN_PROMPT: usize = 8;
const NETWORK_BOARD_FILE: &str = "network.tasks.json";
const NETWORK_BOARD_ID: &str = "network-task-board-v1";
const NETWORK_BOARD_VERSION: u32 = 1;
const MAX_REPLICA_ID: usize = 96;

static LOCK: Mutex<()> = Mutex::new(());

struct BoardLock {
    // Drop the OS lock before allowing another in-process writer to enter.
    _file: std::fs::File,
    _process: std::sync::MutexGuard<'static, ()>,
}

/// Serialize a complete transaction across both app threads and separate CLI processes.
/// Public entry points acquire this once; private load/save helpers never lock recursively.
fn lock_board(conversations: &Path) -> Result<BoardLock, String> {
    let process = LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let file = std::fs::OpenOptions::new().create(true).truncate(false).read(true).write(true)
        .open(conversations.join("network.tasks.lock"))
        .map_err(|error| format!("Could not open the shared task-board lock: {error}"))?;
    file.lock().map_err(|error| format!("Could not lock the shared task board: {error}"))?;
    Ok(BoardLock { _file: file, _process: process })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ReassignmentChange {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recipient_binding: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_binding: Option<String>,
    // Same-owner edits keep the assignment binding but change the record revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_revision: Option<Revision>,
    task: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    task_key: Option<String>,
    from: String,
    to: String,
    status: Status,
    note: Option<String>,
    updated: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PendingReassignment {
    // One identity per transfer, retained when recovery updates display numbers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    receipt_id: Option<String>,
    note: String,
    changes: Vec<ReassignmentChange>,
}

const TASK_REASSIGNMENT_PREFIX: &str = "task-reassignment:";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ReassignmentKey {
    Marker(String),
    LegacyNote { original: String, journal: String },
}

impl PendingReassignment {
    fn publication_key(&self) -> ReassignmentKey {
        ReassignmentKey::new(self.receipt_id.as_deref(), &self.note)
    }
}

pub(crate) struct ReassignmentPublication {
    pub(crate) event: crate::store::Event,
    pub(crate) appended: bool,
}

impl ReassignmentKey {
    /// Serialize competing publishers against the durable board receipt.
    /// The caller delivers a new event only after the board lock is released.
    pub(crate) fn publish_reassignment(
        &self,
        store: &crate::store::Store,
        conversation: &str,
    ) -> Result<Option<ReassignmentPublication>, String> {
        self.with_pending(store.dir(), conversation, |note| {
            let events = store.load_for_reassignment(conversation)?;
            if let Some(event) = events
                .into_iter()
                .rev()
                .find(|event| self.matches_event(conversation, event))
            {
                return Ok(ReassignmentPublication {
                    event,
                    appended: false,
                });
            }

            let event = store.append_note_about(
                conversation,
                crate::council::CONSILIUM,
                note,
                self.seen(),
            )?;
            Ok(ReassignmentPublication {
                event,
                appended: true,
            })
        })
    }

    fn new(receipt_id: Option<&str>, note: &str) -> Self {
        match receipt_id {
            Some(id) => Self::Marker(format!("{TASK_REASSIGNMENT_PREFIX}{id}")),
            None => Self::LegacyNote {
                original: note.to_owned(),
                journal: crate::redact::scrub(note),
            },
        }
    }

    pub(crate) fn seen(&self) -> Vec<String> {
        match self {
            Self::Marker(marker) => vec![marker.clone()],
            Self::LegacyNote { .. } => Vec::new(),
        }
    }

    fn matches_note(&self, text: &str, seen: &[String]) -> bool {
        match self {
            Self::Marker(marker) => seen.contains(marker),
            Self::LegacyNote { journal, .. } => {
                text == journal
                    && !seen
                        .iter()
                        .any(|id| id.starts_with(TASK_REASSIGNMENT_PREFIX))
            }
        }
    }

    pub(crate) fn matches_event(
        &self,
        conversation: &str,
        event: &crate::store::Event,
    ) -> bool {
        event.conversation == conversation
            && event.sender == crate::council::CONSILIUM
            && event.kind == "system"
            && self.matches_note(&event.text, &event.seen)
    }

    // Recheck the durable identity while holding the same lock used by
    // reassignment. Journal lookup and append must both run inside apply.
    // UI delivery and board sharing must run after this method returns.
    pub(crate) fn with_pending<T>(
        &self,
        conversations: &Path,
        conversation: &str,
        apply: impl FnOnce(&str) -> Result<T, String>,
    ) -> Result<Option<T>, String> {
        let _guard = lock_board(conversations)?;
        let Some(pending) = load_pending_reassignment(conversations, conversation)? else {
            return Ok(None);
        };
        if &pending.publication_key() != self {
            return Err("task reassignment receipt changed before publication".into());
        }
        // The receipt may survive a later ownership cycle. Validate the
        // current assignments while the same board lock is still held.
        let stored = load_stored_with(conversations, false)?;
        let remaining = validate_reassignment_batch(
            &stored,
            &stored.board,
            &pending.changes,
        )?;
        if !remaining.is_empty() {
            return Err("task reassignment is not yet committed to the board".into());
        }
        apply(&pending.note).map(Some)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Todo,
    Doing,
    Blocked,
    Done,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Priority {
    High,
    #[default]
    Normal,
    Low,
}

impl Priority {
    fn is_normal(&self) -> bool {
        *self == Self::Normal
    }

    fn label(self) -> &'static str {
        match self {
            Self::High => "high",
            Self::Normal => "normal",
            Self::Low => "low",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Effort { Light, #[default] Normal, Heavy }

impl Effort {
    fn is_normal(&self) -> bool { *self == Self::Normal }
    pub fn weight(self) -> u64 { match self { Self::Light => 1, Self::Normal => 2, Self::Heavy => 3 } }
    fn label(self) -> &'static str { match self { Self::Light => "light", Self::Normal => "normal", Self::Heavy => "heavy" } }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Task {
    pub id: u32,
    pub title: String,
    /// Agent id, or "human"; none while nobody has taken it.
    #[serde(default)]
    pub owner: Option<String>,
    pub status: Status,
    #[serde(default, skip_serializing_if = "Priority::is_normal")]
    pub priority: Priority,
    #[serde(default, skip_serializing_if = "Effort::is_normal")]
    pub effort: Effort,
    /// Blocker, or a reference to an explicit handoff while work is in progress.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Who changed it last, and when (ms since the epoch).
    pub by: String,
    pub updated: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Board {
    pub tasks: Vec<Task>,
    #[serde(default)]
    pub next: u32,
}

/// On-disk envelope for the universal board. Keeping the identity and version outside `Board`
/// leaves the command and peer payloads backwards-compatible while making future migrations
/// explicit.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct StoredBoard {
    version: u32,
    id: String,
    board: Board,
    #[serde(default)]
    imported_legacy: BTreeSet<String>,
    #[serde(default)]
    legacy_migrated: bool,
    /// Stable identity of this installation's task-board replica. It is never shown to AIs.
    #[serde(default = "new_replica")]
    replica: String,
    /// Lamport clock advanced for every local task mutation.
    #[serde(default)]
    counter: u64,
    /// Highest task number ever allocated, including deleted tasks.
    #[serde(default)]
    next_floor: u32,
    /// Highest number allocated by a local add or legacy migration. Collision-only remaps are
    /// excluded so rebuilding an unchanged replica cannot move the same task again.
    #[serde(default)]
    preferred_floor: u32,
    /// Merge metadata keyed independently from the human-facing task number.
    #[serde(default)]
    records: BTreeMap<String, ReplicaTask>,
    /// Deleted records stay here so a computer returning after an outage cannot resurrect them.
    #[serde(default)]
    tombstones: BTreeMap<String, Tombstone>,
}

impl Default for StoredBoard {
    fn default() -> Self {
        Self {
            version: NETWORK_BOARD_VERSION,
            id: NETWORK_BOARD_ID.into(),
            board: Board::default(),
            imported_legacy: BTreeSet::new(),
            legacy_migrated: false,
            replica: new_replica(),
            counter: 0,
            next_floor: 0,
            preferred_floor: 0,
            records: BTreeMap::new(),
            tombstones: BTreeMap::new(),
        }
    }
}

fn new_replica() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// A deterministic last-writer-wins revision. The replica id breaks simultaneous-counter ties.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct Revision {
    counter: u64,
    replica: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ReplicaTask {
    key: String,
    preferred_id: u32,
    task: Task,
    revision: Revision,
    /// First revision of the current ownership assignment.
    /// Missing on older snapshots and on a fresh assignment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    assignment: Option<Revision>,
    /// Validated checkpoint provenance for this ownership assignment.
    /// Absent on legacy snapshots and tasks without a transferred checkpoint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    checkpoint: Option<TransferredCheckpoint>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct TransferredCheckpoint {
    source_binding: String,
    recipient_binding: String,
    reference: String,
}

impl ReplicaTask {
    fn assignment_revision(&self) -> &Revision {
        self.assignment.as_ref().unwrap_or(&self.revision)
    }

    fn valid_assignment(&self) -> bool {
        self.assignment.as_ref().is_none_or(|start| {
            valid_replica_id(&start.replica)
                && start.counter > 0
                && (start.counter < self.revision.counter || start == &self.revision)
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Tombstone {
    key: String,
    preferred_id: u32,
    revision: Revision,
}

/// Versioned peer payload for the one network-wide board.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ReplicaSnapshot {
    version: u32,
    id: String,
    next_floor: u32,
    preferred_floor: u32,
    tasks: Vec<ReplicaTask>,
    tombstones: Vec<Tombstone>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct PlanReceipt {
    pub added: usize,
    pub skipped: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BoardDelta {
    pub added: usize,
    pub completed: usize,
    pub dropped: usize,
    pub changed: bool,
    /// "#n title" for each task the merge added, completed or dropped, in task-number order.
    pub added_titles: Vec<String>,
    pub completed_titles: Vec<String>,
    pub dropped_titles: Vec<String>,
}

fn task_label(task: &Task) -> String {
    format!("#{} {}", task.id, task.title)
}

fn sorted_labels<'a>(tasks: impl Iterator<Item = &'a Task>) -> Vec<String> {
    let mut tasks: Vec<&Task> = tasks.collect();
    tasks.sort_by_key(|task| task.id);
    tasks.into_iter().map(task_label).collect()
}

/// A change to the board, from a `TASK:` line or the app.
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(tag = "op", rename_all = "lowercase")]
pub enum Op {
    /// A new task nobody has taken yet (or `owner`'s, from the app).
    Add {
        title: String,
        #[serde(default)]
        owner: Option<String>,
        #[serde(default)]
        priority: Priority,
    },
    /// Take a task and start it; a title that matches nothing becomes a new task.
    Take {
        task: String,
    },
    Done {
        task: String,
    },
    Block {
        task: String,
        #[serde(default)]
        note: Option<String>,
    },
    /// Give a task to someone else, who then has it in progress.
    Hand {
        task: String,
        to: String,
    },
    /// Back to not started, or not finished.
    Reopen {
        task: String,
    },
    Drop {
        task: String,
    },
    Merge {
        task: String,
        into: String,
    },
    Priority {
        task: String,
        priority: Priority,
    },
    Effort {
        task: String,
        effort: Effort,
    },
}

/// An explicitly numbered local assignment can update only its named tasks. A new title or
/// merge into an unrelated task needs a new assignment. General backlog work has no number scope.
pub(crate) fn retain_numbered_ops(ops: &mut Vec<Op>, scope: &HashSet<u32>) -> usize {
    if scope.is_empty() { return 0; }
    let before = ops.len();
    let in_scope = |reference: &str| exact_task_number(reference).is_some_and(|number| scope.contains(&number));
    ops.retain(|op| match op {
        Op::Add { .. } => false,
        Op::Merge { task, into } => in_scope(task) && in_scope(into),
        Op::Take { task } | Op::Done { task } | Op::Block { task, .. } | Op::Hand { task, .. }
        | Op::Reopen { task } | Op::Drop { task } | Op::Priority { task, .. } | Op::Effort { task, .. } => in_scope(task),
    });
    before - ops.len()
}

/// Local models pick up only light work by themselves. A task the human named by number, or one
/// the model already owns, is exempt. Effort changes and handing normal work to a local AI are held too,
/// since either would get around the limit.
pub(crate) fn retain_light_ops(ops: &mut Vec<Op>, board: &Board, who: &str, named: &HashSet<u32>) -> usize {
    retain_light_ops_with(ops, board, who, named, is_local_owner)
}

/// Includes local AIs on linked computers, whose names carry a computer suffix.
fn is_local_owner(id: &str) -> bool {
    match crate::agents::by_id(id) {
        Some(agent) => crate::agents::is_local(agent),
        None => split_remote(id).is_some_and(|(agent, _)| crate::agents::is_local_id(agent)),
    }
}

fn retain_light_ops_with(
    ops: &mut Vec<Op>, board: &Board, who: &str, named: &HashSet<u32>, local_owner: impl Fn(&str) -> bool,
) -> usize {
    let before = ops.len();
    let task = |reference: &str| board.find(reference).map(|index| &board.tasks[index]);
    let assigned = |task: &Task| named.contains(&task.id) || task.owner.as_deref() == Some(who);
    let is_self = |name: &str| name.trim().trim_start_matches('@').to_lowercase() == who;
    let is_local = |name: &str| {
        let id = name.trim().trim_start_matches('@').to_lowercase();
        id == who || local_owner(&id)
    };
    ops.retain(|op| match op {
        Op::Add { owner, .. } => owner.as_deref().is_none_or(|owner| !is_local(owner)),
        // Blocking or finishing an unowned task also makes the sender its owner.
        Op::Take { task: reference } | Op::Done { task: reference } | Op::Block { task: reference, .. } => task(reference).is_some_and(|t| t.effort == Effort::Light || assigned(t)),
        Op::Hand { task: reference, to } => {
            !is_local(to) || task(reference).is_some_and(|t| {
                t.effort == Effort::Light || named.contains(&t.id) || (is_self(to) && assigned(t))
            })
        }
        Op::Effort { task: reference, .. } => task(reference).is_some_and(|t| named.contains(&t.id)),
        _ => true,
    });
    before - ops.len()
}

pub fn path(conversations: &Path, _conversation: &str) -> PathBuf {
    conversations.join(NETWORK_BOARD_FILE)
}

fn reassignment_path(conversations: &Path, conversation: &str) -> PathBuf {
    conversations.join(format!("{conversation}.tasks-reassignment.json"))
}

fn load_pending_reassignment(
    conversations: &Path,
    conversation: &str,
) -> Result<Option<PendingReassignment>, String> {
    let path = reassignment_path(conversations, conversation);
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).map(Some).map_err(|e| e.to_string()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

fn save_pending_reassignment(
    conversations: &Path,
    conversation: &str,
    pending: &PendingReassignment,
) -> Result<(), String> {
    let path = reassignment_path(conversations, conversation);
    let text = serde_json::to_vec_pretty(pending).map_err(|e| e.to_string())?;
    crate::store::write_atomic(&path, &text).map_err(|e| e.to_string())
}

/// Whether a saved ownership transfer still needs its chat note and dispatch published.
pub fn has_pending_reassignment(conversations: &Path, conversation: &str) -> bool {
    // Unreadable metadata or a directory at the receipt path must go through
    // the checked reader. Only a missing receipt permits a fresh dispatch.
    reassignment_path(conversations, conversation).try_exists().unwrap_or(true)
}

/// Clears the durable transfer receipt only after its note, board share and dispatch are ready.
pub(crate) fn acknowledge_reassignment(
    conversations: &Path,
    conversation: &str,
    key: &ReassignmentKey,
) -> Result<(), String> {
    let _guard = lock_board(conversations)?;
    let Some(pending) = load_pending_reassignment(conversations, conversation)? else {
        return Ok(());
    };
    if &pending.publication_key() != key {
        return Err("task reassignment receipt changed before acknowledgement".into());
    }
    match std::fs::remove_file(reassignment_path(conversations, conversation)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}


/// Read display numbers and stable replica identities in the same board transaction.
pub fn load_dispatch_snapshot(conversations: &Path) -> Result<(Board, BTreeMap<u32, String>), String> {
    let _guard = lock_board(conversations)?;
    let stored = load_stored(conversations)?;
    let keys = dispatch_keys(&stored)?;
    Ok((stored.board, keys))
}

fn dispatch_keys(stored: &StoredBoard) -> Result<BTreeMap<u32, String>, String> {
    let mut keys = BTreeMap::new();
    for record in stored.records.values() {
        if keys.insert(record.task.id, format!("{}:{}", stored.id, record.key)).is_some() {
            return Err("Task identities are ambiguous".into());
        }
    }
    if stored.board.tasks.iter().any(|task| !keys.contains_key(&task.id)) {
        return Err("A task is missing its stable identity".into());
    }
    Ok(keys)
}

pub fn load(conversations: &Path, _conversation: &str) -> Board {
    load_checked(conversations).unwrap_or_default()
}

/// The board, for a decision that rests on what it says: an unreadable board is not an empty one.
pub fn load_checked(conversations: &Path) -> Result<Board, String> {
    let _guard = lock_board(conversations)?;
    load_stored(conversations).map(|stored| stored.board)
}

/// Inspect the persisted canonical board without migration or repair writes.
pub(crate) fn read_canonical_board(conversations: &Path) -> Result<Board, String> {
    let board_path = path(conversations, "");
    let text = std::fs::read_to_string(&board_path)
        .map_err(|error| format!("Could not read {}: {error}", board_path.display()))?;
    let mut stored: StoredBoard = serde_json::from_str(&text)
        .map_err(|error| format!("Could not read {}: {error}", board_path.display()))?;

    if stored.version != NETWORK_BOARD_VERSION
        || stored.id != NETWORK_BOARD_ID
        || !stored.legacy_migrated
    {
        return Err("Canonical task board is not ready".into());
    }

    let saved_tasks = stored.board.tasks.clone();
    rebuild_board(&mut stored);
    if stored.board.tasks != saved_tasks {
        return Err("Canonical task board disagrees with replica records".into());
    }
    Ok(stored.board)
}

#[cfg(test)]
#[test]
fn hivemind_board_probe_requires_canonical_data_without_writing() {
    let dir = std::env::temp_dir().join(format!("consilium-board-status-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&dir).unwrap();
    let board_path = path(&dir, "");

    assert!(read_canonical_board(&dir).is_err());
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);

    std::fs::write(&board_path, b"invalid").unwrap();
    assert!(read_canonical_board(&dir).is_err());
    assert_eq!(std::fs::read(&board_path).unwrap(), b"invalid");

    let unready = serde_json::to_vec(&StoredBoard::default()).unwrap();
    std::fs::write(&board_path, &unready).unwrap();
    assert!(read_canonical_board(&dir).is_err());
    assert_eq!(std::fs::read(&board_path).unwrap(), unready);

    migrate(&dir).unwrap();
    let before = std::fs::read(&board_path).unwrap();
    assert!(read_canonical_board(&dir).unwrap().tasks.is_empty());
    assert_eq!(std::fs::read(&board_path).unwrap(), before);

    let board = Board {
        tasks: vec![Task {
            id: 1,
            title: "Working".into(),
            owner: Some("gpt".into()),
            status: Status::Doing,
            priority: Priority::default(),
            effort: Effort::default(),
            note: None,
            by: "gpt".into(),
            updated: 1,
        }],
        next: 2,
    };
    replace(&dir, "", &board).unwrap();

    let before = std::fs::read(&board_path).unwrap();
    let read = read_canonical_board(&dir).unwrap();
    assert_eq!(read.tasks.iter().filter(|task| matches!(task.status, Status::Doing)).count(), 1);
    assert_eq!(std::fs::read(&board_path).unwrap(), before);

    let mut inconsistent: StoredBoard = serde_json::from_slice(&before).unwrap();
    inconsistent.board.tasks.clear();
    let inconsistent = serde_json::to_vec(&inconsistent).unwrap();
    std::fs::write(&board_path, &inconsistent).unwrap();
    assert!(read_canonical_board(&dir).is_err());
    assert_eq!(std::fs::read(&board_path).unwrap(), inconsistent);

    std::fs::remove_dir_all(&dir).unwrap();
}

/// Completes the one-time legacy import before an operation such as conversation deletion can
/// remove a legacy board. This is also useful at startup, but every read and write calls the same
/// migration defensively.
pub fn migrate(conversations: &Path) -> Result<Board, String> {
    let _guard = lock_board(conversations)?;
    load_stored(conversations).map(|stored| stored.board)
}

/// Replaces the materialized board in tests while preserving replica metadata for later merges.
#[cfg(test)]
pub fn replace(conversations: &Path, _conversation: &str, board: &Board) -> Result<bool, String> {
    let _guard = lock_board(conversations)?;
    let mut stored = load_stored(conversations)?;
    if stored.board == *board {
        return Ok(false);
    }
    let retained: HashSet<_> = board.tasks.iter().map(|task| task.id).collect();
    if stored.board.tasks.iter().any(|task| task.status != Status::Done && !retained.contains(&task.id)) {
        return Err("Complete unfinished tasks before removing them from the shared board.".into());
    }
    let before = stored.board.clone();
    stored.board = board.clone();
    record_local_changes(&mut stored, &before)?;
    save_stored(conversations, &stored)?;
    Ok(true)
}

/// Moves unfinished work away from unavailable AIs. The caller supplies canonical
/// board-owner ids (plain local ids or `<agent>-<computer>` handles) and only ids it has already
/// authenticated as ready. Work is spread over the least-loaded ready owners, with council order
/// breaking ties, so repeated calls are deterministic and idempotent.
#[cfg(test)]
pub(crate) fn reassign_unavailable(
    conversations: &Path, conversation: &str, unavailable: &[String], ready: &[String],
) -> Result<Option<ReassignmentKey>, String> {
    reassign_with_capacity(conversations, conversation, unavailable, ready, &Default::default(), Some(&[]))
}

pub(crate) mod handoff;

/// `events` is `None` when the caller saw a saved transfer and so did not load the chat. If that
/// transfer is gone once the board is locked, nothing moves: a new transfer made without the chat
/// would lose the previous owner's handoff. The next attempt loads it.
pub(crate) fn reassign_with_capacity(
    conversations: &Path,
    conversation: &str,
    unavailable: &[String],
    ready: &[String],
    capacity: &std::collections::HashMap<String, u8>,
    events: Option<&[crate::store::Event]>,
) -> Result<Option<ReassignmentKey>, String> {
    // Parse once before taking the shared board lock, even for large batch transfers.
    let references = events.map(|events| handoff::references(events, conversation, unavailable));
    let unavailable: std::collections::HashSet<&str> = unavailable.iter().map(String::as_str).collect();
    let mut seen = std::collections::HashSet::new();
    let ready: Vec<&str> = ready
        .iter()
        .map(String::as_str)
        .filter(|id| {
            !id.is_empty()
                && !unavailable.contains(id)
                && owner_agent(id).is_some()
                && seen.insert(*id)
        })
        .collect();
    let _g = lock_board(conversations)?;
    let describe = |task: &Task, from: &str, to: &str| {
        format!(
            "reassigned #{} {} from {} to {}",
            task.id,
            task.title,
            name(from),
            name(to)
        )
    };
    let summary = |board: &Board, changes: &[String]| {
        format!(
            "Tasks: Consilium {} because the previous owner is unavailable. {}",
            changes.join("; "),
            board.progress()
        )
    };
    if let Some(mut pending) = load_pending_reassignment(conversations, conversation)? {
        let review = |reason: &str| format!("{REASSIGNMENT_REVIEW} {reason}. The receipt was retained.");
        if pending.changes.is_empty() {
            return Err(review("the receipt contains no changes"));
        }

        let mut stored = load_stored(conversations)?;
        let keys = dispatch_keys(&stored)?;
        let current_bindings = handoff::assignment_bindings(&stored, &keys)?;
        let mut positions = std::collections::HashMap::with_capacity(keys.len());
        for (index, task) in stored.board.tasks.iter().enumerate() {
            let key = keys
                .get(&task.id)
                .ok_or_else(|| review("a board identity is missing"))?;
            if positions.insert(key.as_str(), index).is_some() {
                return Err(review("a board identity is ambiguous"));
            }
        }

        // Resolve the entire receipt against the locked board before
        // changing either the durable receipt or task ownership.
        let mut resolved_changes = Vec::with_capacity(pending.changes.len());
        let mut records = std::collections::HashSet::new();
        let mut numbers = std::collections::HashSet::new();
        for change in &pending.changes {
            let key = change
                .task_key
                .as_deref()
                .filter(|key| !key.trim().is_empty())
                .ok_or_else(|| review("a stable task identity is missing"))?;
            let &index = positions
                .get(key)
                .ok_or_else(|| review("a stable task record is missing"))?;
            if !records.insert(index) || !numbers.insert(change.task) {
                return Err(review("a task occurs more than once"));
            }

            let task = &stored.board.tasks[index];
            if task.status == Status::Done || change.status == Status::Done {
                return Err(review("a task is already complete"));
            }
            if change.from.trim().is_empty()
                || change.to.trim().is_empty()
                || change.from == change.to
                || (task.owner.as_deref() != Some(change.from.as_str())
                    && task.owner.as_deref() != Some(change.to.as_str()))
            {
                return Err(review("task ownership is incompatible"));
            }
            // A former owner can return to the same stable task.
            // Validate the original assignment before changing the board.
            if task.owner.as_deref() == Some(change.from.as_str()) {
                let expected = change
                    .source_binding
                    .as_ref()
                    .ok_or_else(|| review("the source assignment is missing"))?;
                if current_bindings.get(&task.id) != Some(expected) {
                    return Err(review("the source assignment has changed"));
                }
            }
            resolved_changes.push(index);
        }

        // A crash can leave the receipt ahead of the board, or both
        // durable while the conversation acknowledgement is outstanding.
        let mut preview = stored.board.clone();
        let mut descriptions = Vec::with_capacity(pending.changes.len());
        let mut renumbered = false;
        for (change, index) in pending.changes.iter_mut().zip(resolved_changes) {
            let task = &mut preview.tasks[index];
            renumbered |= change.task != task.id;
            change.task = task.id;

            // Preserve subsequent progress on an already-applied transfer.
            if task.owner.as_deref() == Some(change.from.as_str()) {
                task.owner = Some(change.to.clone());
                task.status = change.status;
                task.note = change.note.clone();
                task.by = "consilium".into();
                task.updated = change.updated;
            }
            descriptions.push(describe(task, &change.from, &change.to));
        }

        // A legacy receipt uses its original text as its journal identity.
        // Check that identity under the board lock before changing the text.
        // A journal read failure must leave both receipt and board untouched.
        let board_changed = preview != stored.board;
        let before = std::mem::replace(&mut stored.board, preview);
        let (rebound, changed) = prepare_recipient_assignments(
            &mut stored,
            &before,
            &mut pending.changes,
        )?;
        if renumbered {
            let published_legacy = if pending.receipt_id.is_none() {
                let original = pending.publication_key();
                let store = crate::store::Store::new(conversations.to_path_buf())
                    .map_err(|error| error.to_string())?;
                store
                    .load_for_reassignment(conversation)?
                    .iter()
                    .any(|event| original.matches_event(conversation, event))
            } else {
                false
            };
            if !published_legacy {
                // Give an unpublished legacy transfer its own durable identity
                // before replacing the old display numbers in its summary.
                pending
                    .receipt_id
                    .get_or_insert_with(|| uuid::Uuid::new_v4().to_string());
                pending.note = summary(&stored.board, &descriptions);
            }
        }
        if renumbered || rebound {
            save_pending_reassignment(conversations, conversation, &pending)?;
        }
        if board_changed {
            record_workspace_tasks(conversations, conversation, changed)?;
            save_stored(conversations, &stored)?;
        }
        return Ok(Some(pending.publication_key()));
    }
    let Some(references) = references else {
        return Ok(None);
    };
    if unavailable.is_empty() || ready.is_empty() {
        return Ok(None);
    }

    let mut stored = load_stored(conversations)?;
    let keys = dispatch_keys(&stored)?;
    let mut outgoing_bindings = handoff::assignment_bindings(&stored, &keys)?;
    let prefix = format!("{}:", stored.id);
    let before = stored.board.clone();
    let board = &mut stored.board;
    let mut work: Vec<usize> = board
        .tasks
        .iter()
        .enumerate()
        .filter(|(_, task)| {
            task.status != Status::Done
                && task.owner.as_deref().is_some_and(|owner| unavailable.contains(owner))
        })
        .map(|(index, _)| index)
        .collect();
    work.sort_by_key(|index| {
        let task = &board.tasks[*index];
        (task.status != Status::Doing, task.priority, std::cmp::Reverse(task.effort.weight()), task.id)
    });
    if work.is_empty() {
        return Ok(None);
    }

    let ready: Vec<String> = ready.into_iter().map(str::to_owned).collect();
    let assignments = crate::task_balance::plan(board, &work, &ready, capacity);
    if assignments.is_empty() { return Ok(None); }
    let now = crate::store::now_ms();
    let mut changes = Vec::with_capacity(work.len());
    let receipt_id = uuid::Uuid::new_v4().to_string();
    let mut receipt_changes = Vec::with_capacity(work.len());
    for (offset, (task_index, target)) in assignments.into_iter().enumerate() {
        let target = target.as_str();
        let task = &mut board.tasks[task_index];
        let task_key = keys.get(&task.id).ok_or("A task is missing its stable identity")?;
        let record = task_key.strip_prefix(&prefix)
            .and_then(|key| stored.records.get(key))
            .ok_or(REASSIGNMENT_REVIEW)?;
        let previous = task.owner.replace(target.to_string()).unwrap_or_default();
        let source_binding = outgoing_bindings
            .remove(&task.id)
            .ok_or("Missing outgoing task assignment")?;
        if task.status != Status::Blocked {
            task.status = Status::Doing;
            task.note = references.latest(&previous, &source_binding);
        }
        task.by = "consilium".into();
        task.updated = now.saturating_add(offset as u64);
        receipt_changes.push(ReassignmentChange {
            source_binding: Some(source_binding),
            source_revision: Some(record.revision.clone()),
            recipient_binding: None,
            task: task.id,
            task_key: Some(task_key.clone()),
            from: previous.clone(),
            to: target.to_string(),
            status: task.status,
            note: task.note.clone(),
            updated: task.updated,
        });
        changes.push(describe(task, &previous, target));
    }
    let note = summary(board, &changes);
    let mut publication_receipt = PendingReassignment {
            receipt_id: Some(receipt_id),
            note: note.clone(),
            changes: receipt_changes,
        };
    let (_, changed) = prepare_recipient_assignments(
        &mut stored,
        &before,
        &mut publication_receipt.changes,
    )?;
    save_pending_reassignment(conversations, conversation, &publication_receipt)?;
    record_workspace_tasks(conversations, conversation, changed)?;
    save_stored(conversations, &stored)?;
    Ok(Some(publication_receipt.publication_key()))
}

/// Owner and author ids as seen from this computer, for a board kept on the computer `from`
/// (its handle slug, e.g. "msi-agent47"): that computer's own AIs ("claude") become
/// "claude-msi-agent47", and this computer's AIs ("claude-lukes-mbp") become "claude".
/// With `from` None only the second step runs, for ids written on this computer.
pub fn localize(board: &mut Board, here: &str, from: Option<&str>) {
    let fix = |id: &str| -> String {
        if let Some(from) = from {
            if crate::agents::by_id(id).is_some() {
                return format!("{id}-{from}");
            }
        }
        match split_remote(id) {
            Some((agent, computer)) if !here.is_empty() && computer == here => agent.to_string(),
            _ => id.to_string(),
        }
    };
    for t in &mut board.tasks {
        t.owner = t.owner.as_deref().map(fix);
        t.by = fix(&t.by);
    }
}

/// Converts canonical owners in an incoming replica to the handles used on this computer without
/// changing stable task keys or merge revisions.
pub fn localize_snapshot(snapshot: &mut ReplicaSnapshot, here: &str, from: &str) {
    let mut board = Board {
        tasks: snapshot
            .tasks
            .iter()
            .map(|record| record.task.clone())
            .collect(),
        next: snapshot.next_floor,
    };
    localize(&mut board, here, Some(from));
    for (record, task) in snapshot.tasks.iter_mut().zip(board.tasks) {
        record.task = task;
    }
}

/// The complete merge state sent to authenticated linked computers.
pub fn snapshot(conversations: &Path) -> Result<ReplicaSnapshot, String> {
    let _guard = lock_board(conversations)?;
    let stored = load_stored(conversations)?;
    Ok(ReplicaSnapshot {
        version: stored.version,
        id: stored.id,
        next_floor: stored.next_floor,
        preferred_floor: stored.preferred_floor,
        tasks: stored.records.into_values().collect(),
        tombstones: stored.tombstones.into_values().collect(),
    })
}

/// A replica can contain more unfinished tasks than one transport packet. Missing keys in a
/// snapshot never imply deletion, so these bounded upsert/tombstone chunks merge independently.
pub fn snapshot_chunks(snapshot: &ReplicaSnapshot) -> Result<Vec<ReplicaSnapshot>, String> {
    let empty = || ReplicaSnapshot {
        version: snapshot.version,
        id: snapshot.id.clone(),
        next_floor: snapshot.next_floor,
        preferred_floor: snapshot.preferred_floor,
        tasks: vec![],
        tombstones: vec![],
    };
    let mut chunk = empty();
    let overhead = serde_json::to_vec(&chunk).map_err(|error| error.to_string())?.len();
    let mut bytes = overhead;
    let mut chunks = Vec::new();
    for (record, tombstone) in snapshot.tasks.iter().map(|record| (Some(record), None))
        .chain(snapshot.tombstones.iter().map(|tombstone| (None, Some(tombstone))))
    {
        let size = match (record, tombstone) {
            (Some(record), _) => serde_json::to_vec(record),
            (_, Some(tombstone)) => serde_json::to_vec(tombstone),
            _ => unreachable!(),
        }.map_err(|error| error.to_string())?.len() + 1;
        if overhead + size > SNAPSHOT_CHUNK_BYTES {
            return Err("One task record exceeds the supported packet size.".into());
        }
        if chunk.tasks.len() + chunk.tombstones.len() == MAX_TASKS || bytes + size > SNAPSHOT_CHUNK_BYTES {
            validate_snapshot(&chunk)?;
            chunks.push(chunk);
            chunk = empty();
            bytes = overhead;
        }
        if let Some(record) = record { chunk.tasks.push(record.clone()); }
        if let Some(tombstone) = tombstone { chunk.tombstones.push(tombstone.clone()); }
        bytes += size;
    }
    if !chunk.tasks.is_empty() || !chunk.tombstones.is_empty() || chunks.is_empty() {
        validate_snapshot(&chunk)?;
        chunks.push(chunk);
    }
    Ok(chunks)
}

fn valid_replica_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_REPLICA_ID
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

fn valid_record_key(value: &str) -> bool {
    let Some((replica, counter)) = value.rsplit_once(':') else {
        return false;
    };
    valid_replica_id(replica)
        && counter.len() == 16
        && counter.bytes().all(|byte| byte.is_ascii_hexdigit())
        && u64::from_str_radix(counter, 16).is_ok_and(|counter| counter > 0 && counter < u64::MAX)
}

fn validate_snapshot(snapshot: &ReplicaSnapshot) -> Result<(), String> {
    if snapshot.version != NETWORK_BOARD_VERSION || snapshot.id != NETWORK_BOARD_ID {
        return Err("The linked computer sent an unsupported task-board version".into());
    }
    if snapshot.tasks.len().saturating_add(snapshot.tombstones.len()) > MAX_TASKS {
        return Err("The linked task board is larger than the supported limit".into());
    }
    let mut keys = HashSet::new();
    for record in &snapshot.tasks {
        let title = legacy_truncated_title(&record.task.title);
        if !valid_record_key(&record.key)
            || !valid_replica_id(&record.revision.replica)
            || record.revision.counter == 0
            || record.revision.counter == u64::MAX
            || !record.valid_assignment()
            || record.preferred_id == 0
            || record.task.id == 0
            || clean(title).as_deref() != Some(title)
            || record
                .task
                .owner
                .as_deref()
                .is_some_and(|owner| clean(owner).as_deref() != Some(owner))
            || record
                .task
                .note
                .as_deref()
                .is_some_and(|note| clean(note).as_deref() != Some(note))
            || clean(&record.task.by).as_deref() != Some(record.task.by.as_str())
            || !keys.insert(record.key.as_str())
        {
            return Err("The linked task board contains an invalid task record".into());
        }
    }
    for tombstone in &snapshot.tombstones {
        if !valid_record_key(&tombstone.key)
            || !valid_replica_id(&tombstone.revision.replica)
            || tombstone.revision.counter == 0
            || tombstone.revision.counter == u64::MAX
            || tombstone.preferred_id == 0
            || !keys.insert(tombstone.key.as_str())
        {
            return Err("The linked task board contains an invalid deletion record".into());
        }
    }
    Ok(())
}

fn trim_replica(stored: &mut StoredBoard) -> Result<(), String> {
    while stored.records.len() > MAX_TASKS {
        let Some(key) = stored
            .records
            .iter()
            .filter(|(_, record)| record.task.status == Status::Done)
            .min_by_key(|(key, record)| {
                (record.task.updated, *key)
            })
            .map(|(key, _)| key.clone())
        else {
            break;
        };
        let record = stored.records.remove(&key).expect("selected record exists");
        // Retiring completed history is not a new user deletion. Keeping its completion
        // revision lets a newer reopen in a later snapshot chunk restore the task.
        stored.tombstones.insert(
            key.clone(),
            Tombstone {
                key,
                preferred_id: record.preferred_id,
                revision: record.revision,
            },
        );
    }
    Ok(())
}

/// Merges a linked computer's full state. Task and deletion revisions are compared separately,
/// so snapshots can be replayed in any order and both computers converge after offline edits.
#[cfg_attr(not(test), allow(dead_code))]
pub fn merge_snapshot(conversations: &Path, snapshot: &ReplicaSnapshot) -> Result<bool, String> {
    Ok(merge_snapshot_with_delta(conversations, snapshot)?.changed)
}

pub fn merge_snapshot_with_delta(
    conversations: &Path,
    snapshot: &ReplicaSnapshot,
) -> Result<BoardDelta, String> {
    validate_snapshot(snapshot)?;
    let _guard = lock_board(conversations)?;
    let mut stored = load_stored(conversations)?;
    let before = stored.clone();

    stored.next_floor = stored.next_floor.max(snapshot.next_floor);
    stored.preferred_floor = stored.preferred_floor.max(snapshot.preferred_floor);
    for incoming in &snapshot.tasks {
        stored.counter = stored.counter.max(incoming.revision.counter);
        if stored
            .tombstones
            .get(&incoming.key)
            .is_some_and(|tombstone| tombstone.revision >= incoming.revision)
        {
            continue;
        }
        let newer = stored
            .records
            .get(&incoming.key)
            .is_none_or(|current| incoming.revision > current.revision);
        if newer {
            stored.tombstones.remove(&incoming.key);
            let mut record = incoming.clone();
            let title_len = legacy_truncated_title(&record.task.title).len();
            record.task.title.truncate(title_len);
            stored.records.insert(record.key.clone(), record);
        }
    }
    for incoming in &snapshot.tombstones {
        stored.counter = stored.counter.max(incoming.revision.counter);
        if stored
            .tombstones
            .get(&incoming.key)
            .is_some_and(|current| current.revision >= incoming.revision)
        {
            continue;
        }
        if stored
            .records
            .get(&incoming.key)
            .is_none_or(|record| incoming.revision >= record.revision)
        {
            stored.records.remove(&incoming.key);
            stored
                .tombstones
                .insert(incoming.key.clone(), incoming.clone());
        }
    }
    trim_replica(&mut stored)?;
    rebuild_board(&mut stored);
    if stored == before {
        return Ok(BoardDelta::default());
    }
    let added_titles = sorted_labels(
        stored
            .records
            .iter()
            .filter(|(key, _)| !before.records.contains_key(*key))
            .map(|(_, record)| &record.task),
    );
    let completed_titles = sorted_labels(
        stored
            .records
            .iter()
            .filter(|(key, record)| {
                record.task.status == Status::Done
                    && before
                        .records
                        .get(*key)
                        .is_some_and(|old| old.task.status != Status::Done)
            })
            .map(|(_, record)| &record.task),
    );
    let dropped_titles = sorted_labels(
        before
            .records
            .iter()
            .filter(|(key, _)| !stored.records.contains_key(*key) && stored.tombstones.contains_key(*key))
            .map(|(_, record)| &record.task),
    );
    save_stored(conversations, &stored)?;
    Ok(BoardDelta {
        added: added_titles.len(),
        completed: completed_titles.len(),
        dropped: dropped_titles.len(),
        changed: true,
        added_titles,
        completed_titles,
        dropped_titles,
    })
}

/// "claude-lukes-mbp" -> ("claude", "lukes-mbp"), for a known AI on another computer.
fn split_remote(id: &str) -> Option<(&str, &str)> {
    id.match_indices('-').find_map(|(i, _)| {
        let (agent, rest) = (&id[..i], &id[i + 1..]);
        (crate::agents::by_id(agent).is_some() && !rest.is_empty()).then_some((agent, rest))
    })
}

/// The known council member represented by a local id or a canonical cross-computer task owner.
pub fn owner_agent(id: &str) -> Option<&str> {
    crate::agents::by_id(id).map(|agent| agent.id).or_else(|| split_remote(id).map(|(agent, _)| agent))
}

fn tick(stored: &mut StoredBoard) -> Result<Revision, String> {
    stored.counter = stored
        .counter
        .checked_add(1)
        .ok_or("The task-board revision counter overflowed")?;
    Ok(Revision {
        counter: stored.counter,
        replica: stored.replica.clone(),
    })
}

fn new_key(stored: &StoredBoard, revision: &Revision) -> String {
    format!("{}:{:016x}", stored.replica, revision.counter)
}

/// Return the immutable identities touched by this mutation, before history pruning
/// or a display-number collision can hide which records actually changed.
fn record_local_changes(stored: &mut StoredBoard, before: &Board) -> Result<BTreeSet<String>, String> {
    record_changes_with_transfers(stored, before, &HashSet::new())
}

fn record_changes_with_transfers(
    stored: &mut StoredBoard,
    before: &Board,
    transferred: &HashSet<u32>,
) -> Result<BTreeSet<String>, String> {
    let mut changed = BTreeSet::new();
    let old_keys: BTreeMap<u32, String> = stored
        .records
        .iter()
        .map(|(key, record)| (record.task.id, key.clone()))
        .collect();
    let before_by_id: BTreeMap<u32, &Task> =
        before.tasks.iter().map(|task| (task.id, task)).collect();
    let after_ids: HashSet<u32> = stored.board.tasks.iter().map(|task| task.id).collect();

    for old in &before.tasks {
        if after_ids.contains(&old.id) {
            continue;
        }
        let Some(key) = old_keys.get(&old.id).cloned() else {
            continue;
        };
        let preferred_id = old.id;
        let revision = tick(stored)?;
        changed.insert(key.clone());
        stored.records.remove(&key);
        stored.tombstones.insert(
            key.clone(),
            Tombstone {
                key,
                preferred_id,
                revision,
            },
        );
    }

    for task in stored.board.tasks.clone() {
        if let Some(key) = old_keys.get(&task.id) {
            let owner_changed = transferred.contains(&task.id)
                || before_by_id.get(&task.id).is_some_and(|old| old.owner != task.owner);
            if !owner_changed && before_by_id.get(&task.id).is_some_and(|old| **old == task) {
                continue;
            }
            let revision = tick(stored)?;
            if let Some(record) = stored.records.get_mut(key) {
                if owner_changed {
                    record.checkpoint = None;
                }
                record.assignment = if owner_changed {
                    None
                } else {
                    Some(record.assignment_revision().clone())
                };
                changed.insert(key.clone());
                record.task = task;
                record.revision = revision;
            }
        } else {
            let revision = tick(stored)?;
            let key = new_key(stored, &revision);
            changed.insert(key.clone());
            stored.preferred_floor = stored.preferred_floor.max(task.id);
            stored.records.insert(
                key.clone(),
                ReplicaTask {
                    assignment: None,
                    checkpoint: None,
                    key,
                    preferred_id: task.id,
                    task,
                    revision,
                },
            );
        }
    }
    stored.next_floor = stored.next_floor.max(stored.board.next);
    // Record explicit local edits first: automatic pruning must preserve the completed
    // revision rather than being mistaken for a fresh, user-requested Drop above.
    trim_replica(stored)?;
    rebuild_board(stored);
    Ok(changed)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkspaceTasks {
    version: u32,
    conversation: String,
    keys: Vec<String>,
}

/// Called under the board lock before publishing the board. A failed board write can
/// leave an unresolved key, which must keep the chat workspace protected. Never infer
/// completion from a missing, deleted or pruned record, or reset damaged evidence.
fn record_workspace_tasks(conversations: &Path, conversation: &str, mut keys: BTreeSet<String>) -> Result<(), String> {
    if keys.is_empty() {
        return Ok(());
    }
    let Some(work) = crate::chat_workspace::existing(conversations, conversation) else { return Ok(()) };
    let slot = work.parent().ok_or("Invalid chat workspace location")?;
    let file = slot.join("tasks.json");
    match std::fs::symlink_metadata(&file) {
        Ok(_) => {
            crate::chat_workspace::plain(&file, false).map_err(|e| format!("Unsafe chat task evidence: {e}"))?;
            let bytes = std::fs::read(&file).map_err(|e| format!("Could not read chat task evidence: {e}"))?;
            let prior: WorkspaceTasks = serde_json::from_slice(&bytes)
                .map_err(|e| format!("Invalid chat task evidence: {e}"))?;
            if prior.version != 1 || prior.conversation != conversation || prior.keys.is_empty()
                || prior.keys.iter().any(|key| !valid_record_key(key))
                || prior.keys.iter().collect::<HashSet<_>>().len() != prior.keys.len()
            {
                return Err("Invalid chat task evidence, preserving the existing file".into());
            }
            keys.extend(prior.keys);
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("Could not inspect chat task evidence: {e}")),
    }
    let evidence = WorkspaceTasks { version: 1, conversation: conversation.to_owned(), keys: keys.into_iter().collect() };
    let bytes = serde_json::to_vec(&evidence).map_err(|e| e.to_string())?;
    // Unlike ordinary board saves, never fall back to overwriting an existing target in place.
    let tmp = slot.join(format!(".tasks-{}.tmp", uuid::Uuid::new_v4()));
    let mut output = std::fs::File::create_new(&tmp).map_err(|e| format!("Could not stage chat task evidence: {e}"))?;
    let result = (|| {
        use std::io::Write;
        output.write_all(&bytes)?;
        output.sync_all()?;
        drop(output);
        if crate::chat_workspace::existing(conversations, conversation).as_ref() != Some(&work) {
            return Err(std::io::Error::other("Chat workspace changed during task update"));
        }
        crate::store::rename_into_place(&tmp, &file)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    result.map_err(|e| format!("Could not save chat task evidence: {e}"))
}

/// Assigns human-facing numbers from stable keys. Existing preferred numbers win by key order;
/// simultaneous offline additions using the same number are placed after the highest reserved
/// number identically on every computer.
fn rebuild_board(stored: &mut StoredBoard) {
    stored.records.retain(|key, record| {
        !stored
            .tombstones
            .get(key)
            .is_some_and(|tombstone| tombstone.revision >= record.revision)
    });
    let mut groups: BTreeMap<u32, Vec<String>> = BTreeMap::new();
    for (key, record) in &stored.records {
        groups
            .entry(record.preferred_id)
            .or_default()
            .push(key.clone());
    }
    for keys in groups.values_mut() {
        keys.sort();
    }
    let deleted_ids: HashSet<u32> = stored
        .tombstones
        .values()
        .map(|tombstone| tombstone.preferred_id)
        .collect();
    let max_reserved = groups
        .keys()
        .copied()
        .chain(deleted_ids.iter().copied())
        .chain(std::iter::once(stored.preferred_floor))
        .max()
        .unwrap_or(0);
    let mut assigned = BTreeMap::<String, u32>::new();
    let mut overflow = Vec::new();
    for (preferred, keys) in groups {
        if preferred > 0 && !deleted_ids.contains(&preferred) {
            if let Some(winner) = keys.first() {
                assigned.insert(winner.clone(), preferred);
            }
            overflow.extend(keys.into_iter().skip(1));
        } else {
            overflow.extend(keys);
        }
    }
    overflow.sort();
    let mut next = max_reserved;
    for key in overflow {
        let Some(candidate) = next.checked_add(1) else {
            break;
        };
        next = candidate;
        assigned.insert(key, next);
    }
    let mut tasks = Vec::with_capacity(stored.records.len());
    for (key, record) in &mut stored.records {
        let Some(id) = assigned.get(key).copied() else {
            continue;
        };
        record.task.id = id;
        tasks.push(record.task.clone());
    }
    tasks.sort_by_key(|task| task.id);
    stored.next_floor = stored
        .next_floor
        .max(next)
        .max(tasks.iter().map(|task| task.id).max().unwrap_or(0));
    stored.board = Board {
        tasks,
        next: stored.next_floor,
    };
}

fn initialize_records(stored: &mut StoredBoard) -> Result<bool, String> {
    stored.next_floor = stored.next_floor.max(stored.board.next);
    if !stored.records.is_empty() {
        return Ok(false);
    }
    stored.preferred_floor = stored.preferred_floor.max(stored.board.next);
    if stored.board.tasks.is_empty() {
        return Ok(false);
    }
    for task in stored.board.tasks.clone() {
        let revision = tick(stored)?;
        let key = new_key(stored, &revision);
        stored.records.insert(
            key.clone(),
            ReplicaTask {
                assignment: None,
                checkpoint: None,
                key,
                preferred_id: task.id,
                task,
                revision,
            },
        );
    }
    rebuild_board(stored);
    Ok(true)
}

fn save_stored(conversations: &Path, stored: &StoredBoard) -> Result<(), String> {
    let text = serde_json::to_vec_pretty(stored).map_err(|e| e.to_string())?;
    crate::store::write_atomic(&path(conversations, ""), &text).map_err(|e| e.to_string())
}

/// The board is still private to this operation. Its records describe
/// the previous assignments until record_changes_with_transfers runs.
fn prepare_recipient_assignments(
    stored: &mut StoredBoard,
    before: &Board,
    changes: &mut [ReassignmentChange],
) -> Result<(bool, BTreeSet<String>), String> {
    let transferred = validate_reassignment_batch(stored, before, changes)?;
    if transferred.is_empty() {
        return Ok((false, BTreeSet::new()));
    }

    let changed = record_changes_with_transfers(stored, before, &transferred)?;
    let prepared_keys = dispatch_keys(stored)?;
    let prepared = handoff::assignment_bindings(stored, &prepared_keys)?;
    let mut rebound = false;
    for change in changes.iter_mut() {
        let id = change.task;
        if !transferred.contains(&id) {
            continue;
        }
        let key = prepared_keys.get(&id).ok_or(REASSIGNMENT_REVIEW)?;
        let recipient = prepared.get(&id).ok_or(REASSIGNMENT_REVIEW)?;
        if change.task_key.as_ref() != Some(key)
            || change.source_binding.as_ref() == Some(recipient)
        {
            return Err(REASSIGNMENT_REVIEW.into());
        }
        // Reservation keys include the board identity. Replica records
        // are indexed by the complete board-local key.
        let board_prefix = format!("{}:", stored.id);
        let local_key = key
            .strip_prefix(board_prefix.as_str())
            .ok_or(REASSIGNMENT_REVIEW)?;
        let record = stored.records.get_mut(local_key).ok_or(REASSIGNMENT_REVIEW)?;
        if record.key.as_str() != local_key
            || record.task.id != id
            || record.task.owner.as_deref() != Some(change.to.as_str())
            || record.task.status != change.status
            || record.task.note != change.note
        {
            return Err(REASSIGNMENT_REVIEW.into());
        }
        record.checkpoint = match change.note.as_ref() {
            Some(reference) if change.status == Status::Doing => {
                Some(TransferredCheckpoint {
                    source_binding: change.source_binding.clone().ok_or(REASSIGNMENT_REVIEW)?,
                    recipient_binding: recipient.clone(),
                    reference: reference.clone(),
                })
            }
            _ => None,
        };
        if change.recipient_binding.as_ref() != Some(recipient) {
            change.recipient_binding = Some(recipient.clone());
            rebound = true;
        }
    }
    Ok((rebound, changed))
}

pub(crate) const REASSIGNMENT_REVIEW: &str = "Pending task reassignment needs manual review.";

/// One warning per saved receipt across both engines. Never publish the unverified
/// transfer text or let a warning count as acknowledgement of the transfer.
pub(crate) fn warn_reassignment_review(
    store: &crate::store::Store,
    conversation: &str,
) -> Result<Option<crate::store::Event>, String> {
    use sha2::{Digest, Sha256};
    let _guard = lock_board(store.dir())?;
    let Some(pending) = load_pending_reassignment(store.dir(), conversation)? else {
        return Ok(None);
    };
    // A peer may have repaired or superseded the failed receipt before we got the lock.
    let stored = load_stored_with(store.dir(), false)?;
    if validate_reassignment_batch(&stored, &stored.board, &pending.changes).is_ok() {
        return Ok(None);
    }
    let bytes = serde_json::to_vec(&pending).map_err(|e| e.to_string())?;
    let fingerprint = crate::watchdog::hex_encode(&Sha256::digest(bytes));
    let marker = format!("task-transfer-review:{fingerprint}");
    if store.load_for_reassignment(conversation)?.iter().any(|event| {
        event.sender == crate::council::CONSILIUM && event.kind == "system"
            && event.seen.contains(&marker)
    }) {
        return Ok(None);
    }
    let text = format!(
        "Automatic handoff paused. Consilium could not match a saved transfer to the current tasks. \
         Check the owners and blockers on the task board against the chat. Keep the newer work. \
         After resolving the assignments, close Consilium and its CLI, rename \
         {conversation}.tasks-reassignment.json in the conversations folder to end in .saved, \
         then reopen Consilium. Keep the file for recovery."
    );
    store.append_note_about(conversation, crate::council::CONSILIUM, &text, vec![marker]).map(Some)
}

/// Validate every assignment before recovery or publication.
/// Returns the task IDs whose transfers have not yet been committed.
fn validate_reassignment_batch(
    stored: &StoredBoard,
    before: &Board,
    changes: &[ReassignmentChange],
) -> Result<std::collections::HashSet<u32>, String> {
    if changes.is_empty() {
        return Err(REASSIGNMENT_REVIEW.into());
    }
    let keys = dispatch_keys(stored)?;
    let bindings = handoff::assignment_bindings(stored, &keys)?;
    let owners: BTreeMap<_, _> = before
        .tasks
        .iter()
        .map(|task| (task.id, task.owner.as_deref()))
        .collect();
    let mut transferred = HashSet::new();
    let mut seen = HashSet::new();

    // Validate the complete batch before allocating any new revision.
    let prefix = format!("{}:", stored.id);
    for change in changes.iter() {
        let id = change.task;
        let key = keys.get(&id).ok_or(REASSIGNMENT_REVIEW)?;
        let current = bindings.get(&id).ok_or(REASSIGNMENT_REVIEW)?;
        let owner = owners.get(&id).copied().flatten().ok_or(REASSIGNMENT_REVIEW)?;
        let source = change.source_binding.as_ref().ok_or(REASSIGNMENT_REVIEW)?;
        if !seen.insert(id)
            || change.task_key.as_ref() != Some(key)
            || change.status == Status::Done
            || change.from.trim().is_empty()
            || change.to.trim().is_empty()
            || change.from == change.to
        {
            return Err(REASSIGNMENT_REVIEW.into());
        }
        if owner == change.from.as_str() {
            let record = key.strip_prefix(&prefix)
                .and_then(|key| stored.records.get(key))
                .ok_or(REASSIGNMENT_REVIEW)?;
            if source != current || change.source_revision.as_ref() != Some(&record.revision) {
                return Err(REASSIGNMENT_REVIEW.into());
            }
            transferred.insert(id);
        } else if owner != change.to.as_str()
            || change.recipient_binding.as_ref() != Some(current)
            || source == current
        {
            return Err(REASSIGNMENT_REVIEW.into());
        }
    }
    Ok(transferred)
}

/// Repairs legacy or partially-written local records before they are offered to another
/// computer. This path repairs state that this installation already owns. One bad local record
/// must never suppress the rest of the board.
fn repair_local_replica(stored: &mut StoredBoard) -> Result<bool, String> {
    let before_replica = stored.replica.clone();
    let before_counter = stored.counter;
    let before_records = stored.records.clone();
    let before_tombstones = stored.tombstones.clone();
    if !valid_replica_id(&stored.replica) {
        stored.replica = new_replica();
    }
    let mut next_id = stored
        .next_floor
        .max(stored.preferred_floor)
        .max(
            stored
                .records
                .values()
                // `task.id` is the materialized collision-free display number. Advancing the
                // preferred floor from it on every load would move an offline collision again
                // after each restart. Only stable preferred ids reserve repair allocations.
                .map(|record| record.preferred_id)
                .chain(
                    stored
                        .tombstones
                        .values()
                        .map(|tombstone| tombstone.preferred_id),
                )
                .max()
                .unwrap_or(0),
        );
    // A recovered revision must be newer than every readable local revision.
    let highest_valid_counter = stored
        .records
        .values()
        .map(|record| record.revision.counter)
        .chain(
            stored
                .tombstones
                .values()
                .map(|tombstone| tombstone.revision.counter),
        )
        .filter(|counter| *counter < u64::MAX)
        .max()
        .unwrap_or(0);
    stored.counter = if stored.counter == u64::MAX {
        highest_valid_counter
    } else {
        stored.counter.max(highest_valid_counter)
    };

    let mut allocated_id = false;
    let mut allocate_id = |next: &mut u32| -> Result<u32, String> {
        *next = next
            .checked_add(1)
            .ok_or("The task board ran out of task numbers while repairing local state")?;
        allocated_id = true;
        Ok(*next)
    };
    let mut records = BTreeMap::new();
    let mut used = HashSet::new();
    for (stored_key, mut record) in std::mem::take(&mut stored.records) {
        let title = clean(&record.task.title).unwrap_or_else(|| "Recovered task".into());
        // Both peers can repair the old truncation deterministically. Keep its revision so this
        // formatting change cannot take precedence over an edit made on another computer.
        let mut changed = title != legacy_truncated_title(&record.task.title);
        record.task.title = title;
        let owner = record.task.owner.as_deref().and_then(clean);
        let note = record.task.note.as_deref().and_then(clean);
        let by = clean(&record.task.by).unwrap_or_else(|| "consilium".into());
        if record.task.owner != owner || record.task.note != note || record.task.by != by {
            record.task.owner = owner;
            record.task.note = note;
            record.task.by = by;
            changed = true;
        }
        if record.preferred_id == 0 {
            record.preferred_id = if record.task.id > 0 {
                record.task.id
            } else {
                allocate_id(&mut next_id)?
            };
            changed = true;
        }
        let identity_ok = stored_key == record.key
            && valid_record_key(&record.key)
            && used.insert(record.key.clone());
        let revision_ok = valid_replica_id(&record.revision.replica)
            && record.revision.counter > 0
            && record.revision.counter < u64::MAX;
        let assignment_ok = record.valid_assignment();
        if !identity_ok || !revision_ok || !assignment_ok {
            record.assignment = None;
            record.checkpoint = None;
        }
        if !identity_ok {
            let revision = tick(stored)?;
            let key = new_key(stored, &revision);
            used.insert(key.clone());
            record.key = key;
            record.revision = revision;
        } else if changed || !revision_ok || !assignment_ok {
            record.revision = tick(stored)?;
        }
        // Rebuild assigns the display id from the stable preferred id.
        record.task.id = record.preferred_id;
        records.insert(record.key.clone(), record);
    }

    let mut tombstones = BTreeMap::new();
    for (stored_key, mut tombstone) in std::mem::take(&mut stored.tombstones) {
        // An invalid deletion key cannot identify what it deleted. Discard only that corrupt
        // tombstone; valid tasks and deletions continue to synchronize.
        if stored_key != tombstone.key || !valid_record_key(&tombstone.key) {
            continue;
        }
        if tombstone.preferred_id == 0 {
            tombstone.preferred_id = allocate_id(&mut next_id)?;
        }
        if !valid_replica_id(&tombstone.revision.replica)
            || tombstone.revision.counter == 0
            || tombstone.revision.counter == u64::MAX
        {
            tombstone.revision = tick(stored)?;
        }
        tombstones.insert(tombstone.key.clone(), tombstone);
    }
    // A key cannot be both live and deleted in a transmitted snapshot. Keep its newest state.
    for key in records
        .keys()
        .filter(|key| tombstones.contains_key(*key))
        .cloned()
        .collect::<Vec<_>>()
    {
        if tombstones[&key].revision >= records[&key].revision {
            records.remove(&key);
        } else {
            tombstones.remove(&key);
        }
    }
    stored.records = records;
    stored.tombstones = tombstones;
    if allocated_id {
        stored.next_floor = stored.next_floor.max(next_id);
        stored.preferred_floor = stored.preferred_floor.max(next_id);
    }
    Ok(stored.replica != before_replica
        || stored.counter != before_counter
        || stored.records != before_records
        || stored.tombstones != before_tombstones)
}

fn load_stored(conversations: &Path) -> Result<StoredBoard, String> {
    load_stored_with(conversations, true)
}

fn load_stored_with(conversations: &Path, persist_repairs: bool) -> Result<StoredBoard, String> {
    let board_path = path(conversations, "");
    let mut stored = match std::fs::read_to_string(&board_path) {
        Ok(text) => match serde_json::from_str::<StoredBoard>(&text) {
            Ok(stored) => stored,
            // Accept a development build that wrote a plain Board at the new path.
            Err(envelope_error) => serde_json::from_str::<Board>(&text)
                .map(|board| StoredBoard { board, ..StoredBoard::default() })
                .map_err(|_| format!("Could not read {}: {envelope_error}", board_path.display()))?,
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => StoredBoard::default(),
        Err(error) => return Err(format!("Could not read {}: {error}", board_path.display())),
    };
    if stored.version != NETWORK_BOARD_VERSION || stored.id != NETWORK_BOARD_ID {
        return Err(format!(
            "Unsupported task board {} version {} in {}",
            stored.id,
            stored.version,
            board_path.display()
        ));
    }
    let mut changed = false;
    if !stored.legacy_migrated {
        import_legacy(conversations, &mut stored)?;
        stored.legacy_migrated = true;
        changed = true;
    }
    changed |= initialize_records(&mut stored)?;
    changed |= repair_local_replica(&mut stored)?;
    let record_count = stored.records.len();
    trim_replica(&mut stored)?;
    changed |= record_count != stored.records.len();
    rebuild_board(&mut stored);
    if changed && persist_repairs {
        save_stored(conversations, &stored)?;
    }
    Ok(stored)
}

fn import_legacy(conversations: &Path, stored: &mut StoredBoard) -> Result<(), String> {
    let mirrors = legacy_mirror_ids(conversations);
    let mut files: Vec<PathBuf> = std::fs::read_dir(conversations)
        .map_err(|error| format!("Could not scan legacy task boards: {error}"))?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name != NETWORK_BOARD_FILE && name.ends_with(".tasks.json"))
        })
        .collect();
    files.sort();

    let mut legacy = Vec::new();
    for file in files {
        let Some(name) = file.file_name().and_then(|name| name.to_str()) else { continue };
        let conversation = name.trim_end_matches(".tasks.json");
        if mirrors.contains(conversation) {
            continue;
        }
        let text = std::fs::read_to_string(&file)
            .map_err(|error| format!("Could not read {}: {error}", file.display()))?;
        let board: Board = serde_json::from_str(&text)
            .map_err(|error| format!("Could not import {}: {error}", file.display()))?;
        legacy.push((name.to_string(), board));
    }

    // Reserve every legacy number before remapping collisions. That preserves all unique task
    // numbers and assigns collided tasks after the largest number from any source.
    let mut next = stored
        .board
        .tasks
        .iter()
        .map(|task| task.id)
        .chain(std::iter::once(stored.board.next))
        .chain(legacy.iter().flat_map(|(_, board)| {
            board.tasks.iter().map(|task| task.id).chain(std::iter::once(board.next))
        }))
        .max()
        .unwrap_or(0);
    let mut used: HashSet<u32> = stored.board.tasks.iter().map(|task| task.id).collect();
    for (source, board) in legacy {
        for mut task in board.tasks {
            if task.id == 0 || !used.insert(task.id) {
                loop {
                    next = next.checked_add(1).ok_or("The task board ran out of task numbers")?;
                    if used.insert(next) {
                        task.id = next;
                        break;
                    }
                }
            }
            stored.board.tasks.push(task);
        }
        stored.imported_legacy.insert(source);
    }
    stored.board.next = next.max(stored.board.tasks.iter().map(|task| task.id).max().unwrap_or(0));
    Ok(())
}

/// Mirror ids are durable in `link/mirrors.json`. Only the values are local conversation ids;
/// the keys identify their remote owners. Parsing just that field keeps task migration independent
/// from the peer-sync implementation.
fn legacy_mirror_ids(conversations: &Path) -> HashSet<String> {
    let Some(data) = conversations.parent() else { return HashSet::new() };
    let path = data.join("link").join("mirrors.json");
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|value| value.get("map").and_then(|map| map.as_object()).cloned())
        .into_iter()
        .flat_map(|map| map.into_values())
        .filter_map(|value| value.as_str().map(str::to_owned))
        .collect()
}

/// Applies `ops` by `who` to the universal board and saves it. Returns the note to post in the
/// originating chat, or none if nothing changed.
pub fn apply(
    conversations: &Path,
    conversation: &str,
    who: &str,
    ops: &[Op],
) -> Result<Option<String>, String> {
    apply_with_additions(conversations, conversation, who, ops, Additions::Direct).map(|(note, _)| note)
}

/// Keep refusal text bounded even when the model emits hundreds of TASK lines.
#[derive(Default)]
pub(crate) struct HeldAdditions {
    pub count: usize,
    pub reasons: Vec<String>,
}

impl HeldAdditions {
    fn hold(&mut self, title: &str, reason: &str) {
        self.count += 1;
        if self.reasons.len() < 3 {
            self.reasons.push(format!("“{title}” ({reason})"));
        }
    }
}

fn references(op: &Op) -> [Option<&str>; 2] {
    match op {
        Op::Add { .. } => [None, None],
        Op::Merge { task, into } => [Some(task), Some(into)],
        Op::Take { task } | Op::Done { task } | Op::Block { task, .. } | Op::Hand { task, .. }
        | Op::Reopen { task } | Op::Drop { task } | Op::Priority { task, .. } | Op::Effort { task, .. } => [Some(task), None],
    }
}

/// Require one unambiguous piece of work already being done by this author. A reply
/// cannot invent its own parent by claiming a task and creating more work in one batch.
fn follow_up_parent(board: &Board, who: &str, ops: &[Op]) -> Option<u32> {
    let active = board.tasks.iter().filter(|t| t.status == Status::Doing && t.owner.as_deref() == Some(who))
        .map(|t| t.id).collect::<HashSet<_>>();
    if active.len() == 1 { return active.into_iter().next(); }
    let referenced = ops.iter().flat_map(references).flatten().filter_map(exact_task_number)
        .filter(|id| active.contains(id)).collect::<HashSet<_>>();
    (referenced.len() == 1).then(|| *referenced.iter().next().unwrap())
}

/// A check can fail without identifying one current assignment. Keep that distinct from
/// an ordinary reply, which may legitimately update several tasks.
#[derive(Debug)]
pub enum CheckHandoff {
    Unresolved,
    Reserved { id: u32, binding: String },
}

impl CheckHandoff {
    pub(crate) fn number(&self) -> Option<u32> {
        match self {
            Self::Reserved { id, .. } => Some(*id),
            Self::Unresolved => None,
        }
    }

    /// The model can give a title for a blocker it already supplied. Use the same lookup
    /// as hand_over before the numbered-assignment filter, only for the reserved task.
    pub(crate) fn normalize(&self, board: &Board, ops: &mut [Op]) {
        let Some(id) = self.number() else { return };
        for op in ops {
            if let Op::Block { task, .. } | Op::Hand { task, .. } = op {
                if board.reference_matches(task, id) {
                    *task = format!("#{id}");
                }
            }
        }
    }

    fn current(&self, stored: &StoredBoard, who: &str) -> Result<Option<u32>, String> {
        let Self::Reserved { id, binding } = self else { return Ok(None) };
        if !stored.board.tasks.iter().any(|row| row.id == *id && row.status == Status::Doing
            && row.owner.as_deref() == Some(who)) {
            return Ok(None);
        }
        let assignments = handoff::assignment_bindings(stored, &dispatch_keys(stored)?)?;
        Ok(assignments.get(id).filter(|assignment| handoff::issued_binding(assignment, *id) == *binding).map(|_| *id))
    }
}

pub(crate) fn apply_with_additions(
    conversations: &Path,
    conversation: &str,
    who: &str,
    ops: &[Op],
    permission: Additions,
) -> Result<(Option<String>, HeldAdditions), String> {
    apply_reply(conversations, conversation, who, ops, permission, None)
        .map(|(update, held)| (update.note, held))
}

/// The recipient is known only after the checked transfer has been saved under the board lock.
#[derive(Default)]
pub struct TaskUpdate {
    pub note: Option<String>,
    pub checked_recipient: Option<String>,
}

/// Validate the original assignment under the same lock as the write. A correction to a
/// failed check may transfer or block that task once, never change another task.
pub(crate) fn apply_reply(
    conversations: &Path,
    conversation: &str,
    who: &str,
    ops: &[Op],
    permission: Additions,
    check: Option<&CheckHandoff>,
) -> Result<(TaskUpdate, HeldAdditions), String> {
    if ops.is_empty() {
        return Ok(Default::default());
    }
    let _g = lock_board(conversations)?;
    let mut stored = load_stored(conversations)?;
    let mut held = HeldAdditions::default();
    let ops = if let Some(check) = check {
        let current = check.current(&stored, who)?;
        let mut eligible = ops.iter().filter(|op| matches!(op,
            Op::Hand { task, .. } | Op::Block { task, .. }
                if current.is_some_and(|id| exact_task_number(task) == Some(id))));
        let (Some(selected), None) = (eligible.next(), eligible.next()) else {
            held.hold("failed check", "task assignment changed or handoff is ambiguous");
            return Ok((TaskUpdate::default(), held));
        };
        std::slice::from_ref(selected)
    } else {
        ops
    };
    let before = stored.board.clone();
    let board = &mut stored.board;
    let now = crate::store::now_ms();
    let mut said = Vec::new();
    let mut merges = Vec::new();
    let mut transferred = HashSet::new();
    let mut new_ids = HashSet::new();
    let parent = (permission == Additions::FollowUp).then(|| follow_up_parent(&before, who, ops)).flatten();
    for op in ops {
        if permission == Additions::FollowUp && !new_ids.is_empty() {
            let newly_added = references(op).into_iter().flatten().filter_map(clean)
                .filter_map(|r| board.find(&r)).map(|i| &board.tasks[i]).find(|t| new_ids.contains(&t.id));
            if let Some(row) = newly_added {
                held.hold(&row.title, "new tasks can only be changed in a later reply");
                continue;
            }
        }
        let candidate = match op {
            Op::Add { title, .. } => clean(title),
            Op::Take { task } | Op::Done { task } | Op::Block { task, .. } => clean(task)
                .filter(|reference| board.find(reference).is_none()),
            _ => None,
        };
        if let Some(title) = candidate.filter(|_| who != "human") {
            if permission == Additions::Hold {
                held.hold(&title, "new tasks are not allowed by this assignment");
                continue;
            }
            if !matches!(op, Op::Add { .. }) && title.trim_start_matches('#').trim_end_matches('.').parse::<u32>().is_ok() {
                held.hold(&title, "unknown task number");
                continue;
            }
            if permission == Additions::FollowUp {
                if matches!(op, Op::Done { .. } | Op::Block { .. }) {
                    held.hold(&title, "completion and blocker updates require an existing task");
                    continue;
                }
                if parent.is_none() {
                    held.hold(&title, "identify one current task you already own");
                    continue;
                }
            }
            if let Some(reason) = additions::limit(new_ids.len(), 0) {
                held.hold(&title, reason);
                continue;
            }
            let key = additions::title_key(&title);
            if key.is_empty() {
                held.hold(&title, "empty task title");
                continue;
            }
            let mut possible = None;
            let mut duplicate = None;
            let mut unfinished = 0;
            for row in &board.tasks {
                if row.by == who && matches!(row.status, Status::Todo | Status::Doing) { unfinished += 1; }
                let other = additions::title_key(&row.title);
                if key == other { duplicate = Some(row.id); break; }
                if possible.is_none() && row.status != Status::Done && additions::possible_duplicate(&key, &other) {
                    possible = Some(row.id);
                }
            }
            if let Some(id) = duplicate {
                held.hold(&title, &format!("already on the board as #{id}"));
                continue;
            }
            if let Some(reason) = additions::limit(new_ids.len(), unfinished) {
                held.hold(&title, reason);
                continue;
            }
            let follow_up = Op::Add { title, owner: None, priority: Priority::Normal };
            let proposed = if permission == Additions::FollowUp { &follow_up } else { op };
            if let Some(mut note) = board.apply(who, proposed, now) {
                let id = board.next;
                new_ids.insert(id);
                if let Some(parent) = parent { note.push_str(&format!(" (follow-up to #{parent})")); }
                if let Some(other) = possible {
                    note.push_str(&format!(" (possible duplicate of #{other}, please compare)"));
                }
                said.push(note);
            }
            continue;
        }
        if let Op::Drop { task } = op {
            if board.find(task).is_some_and(|index| board.can_update(index, who) && board.tasks[index].status != Status::Done) {
                return Err("Complete this task before removing it from the shared board.".into());
            }
        }
        if let Op::Merge { task, into } = op {
            if let Some((source, target)) = board.merge_indexes(who, task, into) {
                merges.push((board.tasks[source].clone(), board.tasks[target].clone()));
            }
        }
        if let Some(note) = board.apply_tracking_transfers(who, op, now, &mut transferred) {
            said.push(note);
        }
    }
    if said.is_empty() {
        return Ok((TaskUpdate::default(), held));
    }
    // A hand-off to "@claude-<this computer>" means this computer's own Claude.
    localize(board, &crate::prompt::here_slug(), None);
    let changed = record_changes_with_transfers(&mut stored, &before, &transferred)?;
    let progress = stored.board.progress();
    for (source, target) in merges { archive_merge(conversations, &source, &target, who, now)?; }
    record_workspace_tasks(conversations, conversation, changed)?;
    save_stored(conversations, &stored)?;
    let checked_recipient = check.and_then(CheckHandoff::number)
        .filter(|id| transferred.contains(id))
        .and_then(|id| stored.board.tasks.iter().find(|row| row.id == id)?.owner.clone());
    Ok((TaskUpdate {
        note: Some(format!("Tasks: {} {}. {}", name(who), said.join("; "), progress)),
        checked_recipient,
    }, held))
}

/// One change named in the note `apply` posts, as the scorecard counts it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NotedChange {
    Took(u32),
    Finished(u32),
    Blocked(u32),
    /// Given to the AI or person of this name.
    Handed { task: u32, to: String },
    Reopened(u32),
}

/// Who changed the board and what they did, read back from the note `apply` posts in the chat
/// (`Tasks: Claude took #3 Fix the pager; finished #2 Write the test. Progress: …`). The board
/// keeps only where each task stands now, so these notes are the one record of who took,
/// finished, handed on or reopened what, and only of changes that were really applied. `who`
/// is the name as written. None for any other note, including Consilium's own board upkeep.
pub(crate) fn noted_changes(note: &str) -> Option<(&str, Vec<NotedChange>)> {
    const VERBS: [&str; 9] = ["added", "took", "finished", "is blocked on", "handed", "reopened", "removed", "set", "merged duplicate"];
    let body = note.strip_prefix("Tasks: ")?;
    // The progress sentence always closes the note; a title can hold the same words earlier.
    let end = body.rfind(". Progress: ").or_else(|| body.rfind(". The task list is empty."))?;
    let body = &body[..end];
    let change = |piece: &str| VERBS.iter().any(|verb| piece.strip_prefix(verb).is_some_and(|rest| rest.starts_with(" #")));
    let start = VERBS.iter().filter_map(|verb| body.find(&format!(" {verb} #"))).min()?;
    let who = &body[..start];
    // A title can hold "; " itself: a piece that starts with no change belongs to the one before.
    let mut pieces: Vec<String> = Vec::new();
    for piece in body[start + 1..].split("; ") {
        match pieces.last_mut() {
            Some(last) if !change(piece) => {
                last.push_str("; ");
                last.push_str(piece);
            }
            _ => pieces.push(piece.to_string()),
        }
    }
    let changes = pieces
        .iter()
        .filter_map(|piece| {
            let (verb, rest) = VERBS.iter().find_map(|verb| Some((*verb, piece.strip_prefix(verb)?.strip_prefix(" #")?)))?;
            let task = rest.chars().take_while(char::is_ascii_digit).collect::<String>().parse().ok()?;
            match verb {
                "took" => Some(NotedChange::Took(task)),
                "finished" => Some(NotedChange::Finished(task)),
                "is blocked on" => Some(NotedChange::Blocked(task)),
                "reopened" => Some(NotedChange::Reopened(task)),
                "handed" => rest.rsplit_once(" to ").map(|(_, to)| NotedChange::Handed { task, to: to.to_string() }),
                _ => None,
            }
        })
        .collect();
    Some((who, changes))
}

/// The name a board note gives `id`, so a note's name can be matched back to the AI.
pub(crate) fn noted_name(id: &str) -> String {
    name(id)
}

/// Preserve both records before removing a reviewed duplicate. The normal board transaction
/// then creates a replica tombstone, so an offline computer cannot restore the duplicate.
fn archive_merge(conversations: &Path, source: &Task, target: &Task, who: &str, now: u64) -> Result<(), String> {
    use std::io::Write;
    let path = conversations.join("network.tasks-merged.jsonl");
    let record = serde_json::json!({"duplicate": source, "canonical": target, "reviewed_by": who,
        "reviewed_at_ms": now, "phase": "before_board_commit"});
    // A save may fail after the evidence has been archived. Retrying the same reviewed records
    // does not duplicate the archive, and the phase distinguishes evidence from a commit receipt.
    match std::fs::read_to_string(&path) {
        Ok(text) if text.lines().filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok()).any(|old|
            old.get("duplicate") == record.get("duplicate") && old.get("canonical") == record.get("canonical")
                && old.get("reviewed_by") == record.get("reviewed_by")) => return Ok(()),
        Ok(_) => {},
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {},
        Err(error) => return Err(error.to_string()),
    }
    let mut line = serde_json::to_vec(&record).map_err(|e| e.to_string())?;
    line.push(b'\n');
    let mut file = std::fs::OpenOptions::new().create(true).append(true)
        .open(path).map_err(|e| e.to_string())?;
    file.write_all(&line).and_then(|_| file.sync_data()).map_err(|e| e.to_string())
}

/// Only an explicit, unambiguous duplicate marker is eligible for automatic consolidation.
fn duplicate_reference(note: Option<&str>) -> Option<u32> {
    let note = note?.trim().to_ascii_lowercase();
    note.strip_prefix("duplicate of #")?.trim_end_matches('.').parse().ok()
}

pub(crate) fn exact_task_number(reference: &str) -> Option<u32> {
    reference.trim().strip_prefix('#')?.parse().ok()
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct TaskAudit {
    pub done: usize,
    pub doing: usize,
    pub blocked: usize,
    pub todo: usize,
    /// Equal titles are candidates, not proof: old titles can share a truncated prefix.
    pub matching_titles: Vec<Vec<u32>>,
    pub marked_duplicates: Vec<(u32, u32)>,
    pub other_duplicate_notes: Vec<u32>,
}

impl TaskAudit {
    fn from_board(board: &Board) -> Self {
        let mut titles = BTreeMap::<String, Vec<u32>>::new();
        let mut marked_duplicates = Vec::new();
        let mut other_duplicate_notes = Vec::new();
        for task in &board.tasks {
            titles.entry(task.title.to_lowercase()).or_default().push(task.id);
            if let Some(target) = duplicate_reference(task.note.as_deref()) {
                marked_duplicates.push((task.id, target));
            } else if task.note.as_deref().is_some_and(|note| note.trim().to_ascii_lowercase().starts_with("duplicate")) {
                other_duplicate_notes.push(task.id);
            }
        }
        Self {
            done: board.count(Status::Done), doing: board.count(Status::Doing),
            blocked: board.count(Status::Blocked), todo: board.count(Status::Todo),
            matching_titles: titles.into_values().filter(|ids| ids.len() > 1).collect(),
            marked_duplicates, other_duplicate_notes,
        }
    }

    fn prompt_summary(&self, hidden: &HashSet<u32>, reserved: &HashSet<u32>, compact: bool) -> String {
        let visible = |id: &u32| !hidden.contains(id) && !reserved.contains(id);
        let limit = if compact { 3 } else { 8 };
        let mut candidates = self.matching_titles.iter().filter(|ids| ids.iter().all(visible)).take(limit).map(|ids| {
            ids.iter().map(|id| format!("#{id}")).collect::<Vec<_>>().join(" / ")
        }).collect::<Vec<_>>();
        candidates.extend(self.marked_duplicates.iter().filter(|(source, target)| visible(source) && visible(target)).take(limit)
            .map(|(source, target)| format!("#{source} -> #{target}")));
        candidates.extend(self.other_duplicate_notes.iter().filter(|id| visible(id)).take(limit).map(|id| format!("#{id} (duplicate note)")));
        if candidates.is_empty() { String::new() } else {
            format!("\nTask audit candidates: {}. Check both tasks and their evidence. Merge verified duplicates with `TASK: merge #duplicate into #canonical`. For differing titles, the duplicate owner marks `Duplicate of #n.` and the canonical owner or human must confirm the merge. Keep distinct unfinished work.", candidates.join(", "))
        }
    }
}

/// The same read-only audit is available to AIs on demand and is run by the app periodically.
pub fn audit(conversations: &Path) -> Result<TaskAudit, String> {
    let _guard = lock_board(conversations)?;
    Ok(TaskAudit::from_board(&load_stored_with(conversations, false)?.board))
}

/// Consolidate only identical, already marked redundant, inactive tasks. Revalidate all pairs
/// under the normal board lock. Ambiguous duplicates remain in the audit for Council review.
pub fn maintain_duplicates(conversations: &Path) -> Result<Option<String>, String> {
    let _guard = lock_board(conversations)?;
    let mut stored = load_stored(conversations)?;
    let before = stored.board.clone();
    let now = crate::store::now_ms();
    let audit = TaskAudit::from_board(&before);
    let mut notes = Vec::new();
    let mut merges = Vec::new();
    for (source, target) in audit.marked_duplicates {
        let task = format!("#{source}");
        let into = format!("#{target}");
        let Some((i, j)) = stored.board.merge_indexes("consilium", &task, &into) else { continue };
        merges.push((stored.board.tasks[i].clone(), stored.board.tasks[j].clone()));
        if let Some(note) = stored.board.apply("consilium", &Op::Merge { task, into }, now) { notes.push(note); }
    }
    if notes.is_empty() { return Ok(None); }
    record_local_changes(&mut stored, &before)?;
    for (source, target) in merges { archive_merge(conversations, &source, &target, "consilium", now)?; }
    save_stored(conversations, &stored)?;
    Ok(Some(format!("Tasks: Consilium task review {}. {}", notes.join("; "), stored.board.progress())))
}

/// Task numbers a Consilium "Tasks:" note reports as newly added ("added #17 ...").
pub fn added_in_note(text: &str) -> Vec<u32> {
    if !text.starts_with("Tasks:") {
        return vec![];
    }
    text.match_indices("added #")
        .filter_map(|(at, marker)| {
            let digits: String = text[at + marker.len()..].chars().take_while(char::is_ascii_digit).collect();
            digits.parse().ok()
        })
        .collect()
}

/// Removes the unfinished tasks among `ids` because the human withdrew the message that started
/// them. Finished tasks stay: their work is already done. Unlike `TASK: drop`, this removes work in
/// progress, so only the human's own message deletion calls it.
pub fn cancel_for_deleted_message(conversations: &Path, ids: &[u32]) -> Result<Option<String>, String> {
    if ids.is_empty() {
        return Ok(None);
    }
    let _g = lock_board(conversations)?;
    let mut stored = load_stored(conversations)?;
    let before = stored.board.clone();
    let mut removed = Vec::new();
    stored.board.tasks.retain(|task| {
        let cancel = ids.contains(&task.id) && task.status != Status::Done;
        if cancel {
            removed.push(format!("#{} {}", task.id, task.title));
        }
        !cancel
    });
    if removed.is_empty() {
        return Ok(None);
    }
    record_local_changes(&mut stored, &before)?;
    let progress = stored.board.progress();
    save_stored(conversations, &stored)?;
    Ok(Some(format!(
        "Tasks: dropped {} because the human deleted the message that started {}. {}",
        removed.join("; "),
        if removed.len() == 1 { "it" } else { "them" },
        progress
    )))
}

/// Stage an unassigned task list as one board update. Repeated imports skip existing titles.
pub fn stage_plan(
    conversations: &Path,
    conversation: &str,
    plan: &str,
    priority: Priority,
) -> Result<(PlanReceipt, Option<String>), String> {
    if plan.len() > MAX_PLAN_BYTES {
        return Err("The task plan is too long. Split it into smaller lists.".into());
    }
    let titles: Vec<_> = plan.lines().filter_map(plan_title).take(MAX_PLAN_TASKS + 1).collect();
    if titles.is_empty() {
        return Err("Enter at least one task, one per line.".into());
    }
    if titles.len() > MAX_PLAN_TASKS {
        return Err(format!("Stage at most {MAX_PLAN_TASKS} tasks at a time."));
    }

    let _g = lock_board(conversations)?;
    let mut stored = load_stored(conversations)?;
    let before = stored.board.clone();
    let board = &mut stored.board;
    let mut known: std::collections::HashSet<_> = board.tasks.iter().map(|task| task.title.to_lowercase()).collect();
    let total = titles.len();
    let new: Vec<_> = titles.into_iter().filter(|title| known.insert(title.to_lowercase())).collect();
    let receipt = PlanReceipt { added: new.len(), skipped: total - new.len() };
    if new.is_empty() {
        return Ok((receipt, None));
    }

    let now = crate::store::now_ms();
    for title in &new {
        let index = board.add_clean(title.clone(), None, Status::Todo, "human", now)
            .ok_or("The board could not allocate another task number.")?;
        board.tasks[index].priority = priority;
    }
    let progress = board.progress();
    let changed = record_local_changes(&mut stored, &before)?;
    record_workspace_tasks(conversations, conversation, changed)?;
    save_stored(conversations, &stored)?;
    let noun = if receipt.added == 1 { "task" } else { "tasks" };
    let note = format!("Tasks: The human staged {} unassigned {noun}. {progress}", receipt.added);
    Ok((receipt, Some(note)))
}

fn plan_title(line: &str) -> Option<String> {
    let line = line.trim();
    let bullet = ["- ", "* ", "+ "].into_iter().find_map(|prefix| line.strip_prefix(prefix));
    let numbered = line.split_once(['.', ')'])
        .filter(|(number, _)| !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()))
        .and_then(|(_, title)| title.strip_prefix(' '));
    let title = bullet.or(numbered).unwrap_or(line).trim_start();
    clean(title.strip_prefix("[ ] ").unwrap_or(title))
}

impl Board {
    pub(crate) fn reference_matches(&self, reference: &str, id: u32) -> bool {
        self.find(reference).is_some_and(|index| self.tasks[index].id == id)
    }

    /// Resolve completion references as find_or_add does, and transfers as Op::Hand does.
    /// Compare the whole reply before either operation can change the task.
    pub(crate) fn handed_off_in(&self, completion: &str, ops: &[Op]) -> bool {
        let Some(completion) = clean(completion) else { return false };
        let row = self.find(&completion);
        ops.iter().any(|op| match op {
            Op::Hand { task, .. } => match row {
                Some(index) => self.find(task) == Some(index),
                None => task.eq_ignore_ascii_case(&completion),
            },
            _ => false,
        })
    }

    fn find(&self, reference: &str) -> Option<usize> {
        let r = reference.trim().trim_end_matches('.');
        let digits = r.strip_prefix('#').unwrap_or(r);
        if let Ok(n) = digits.parse::<u32>() {
            return self.tasks.iter().position(|t| t.id == n);
        }
        let lower = r.to_lowercase();
        if let Some(i) = self
            .tasks
            .iter()
            .position(|t| t.title.to_lowercase() == lower)
        {
            return Some(i);
        }
        // A shortened title works when it fits exactly one task.
        if lower.chars().count() >= 6 {
            let hits: Vec<usize> = self
                .tasks
                .iter()
                .enumerate()
                .filter(|(_, t)| t.title.to_lowercase().contains(&lower))
                .map(|(i, _)| i)
                .collect();
            if hits.len() == 1 {
                return Some(hits[0]);
            }
        }
        None
    }

    fn add_clean(
        &mut self, title: String, owner: Option<String>, status: Status, who: &str, now: u64,
    ) -> Option<usize> {
        self.next = self
            .next
            .max(self.tasks.iter().map(|t| t.id).max().unwrap_or(0))
            .checked_add(1)?;
        self.tasks.push(Task {
            id: self.next,
            title,
            owner,
            status,
            priority: Priority::Normal,
            effort: Effort::Normal,
            note: None,
            by: who.to_string(),
            updated: now,
        });
        Some(self.tasks.len() - 1)
    }

    /// Finds the task, or adds it with `status` when the reference is a title rather than a number.
    fn find_or_add(
        &mut self,
        reference: &str,
        status: Status,
        who: &str,
        now: u64,
    ) -> Option<(usize, bool)> {
        let cleaned = clean(reference)?;
        if let Some(i) = self.find(&cleaned) {
            return Some((i, false));
        }
        if reference
            .trim()
            .trim_start_matches('#')
            .parse::<u32>()
            .is_ok()
        {
            return None;
        }
        self.add_clean(cleaned, Some(who.to_string()), status, who, now)
            .map(|i| (i, true))
    }

    fn can_update(&self, index: usize, who: &str) -> bool {
        who == "human" || self.tasks[index].owner.as_deref().is_none_or(|owner| owner == who)
    }

    /// A merge may remove a redundant record only when the surviving record represents every
    /// outstanding requirement and the source has no independent blocking evidence.
    fn merge_indexes(&self, who: &str, task: &str, into: &str) -> Option<(usize, usize)> {
        let source_id = exact_task_number(task)?;
        let target_id = exact_task_number(into)?;
        // Consistent ordering also prevents two connected computers merging A into B and B into A.
        if source_id <= target_id { return None; }
        let i = self.tasks.iter().position(|task| task.id == source_id)?;
        let j = self.tasks.iter().position(|task| task.id == target_id)?;
        let (source, target) = (&self.tasks[i], &self.tasks[j]);
        let explicitly_marked = duplicate_reference(source.note.as_deref()) == Some(target_id);
        let same_title = source.title.to_lowercase() == target.title.to_lowercase();
        let stable_canonical = !target.note.as_deref().is_some_and(|note| note.trim().to_ascii_lowercase().starts_with("duplicate"));
        if who == "consilium" {
            if !same_title || source.status != Status::Blocked || !explicitly_marked || !stable_canonical { return None; }
        } else if !same_title {
            // A differently worded task needs an explicit duplicate marker from its owner and
            // confirmation from the canonical task owner or the human. Never infer equivalence
            // from title similarity or a note with multiple possible canonical tasks.
            if source.status != Status::Blocked || !explicitly_marked || !stable_canonical
                || (who != "human" && target.owner.as_deref() != Some(who)) {
                return None;
            }
        } else if !self.can_update(i, who) { return None; }
        if source.status == Status::Doing
            || (source.owner.is_some() && source.owner != target.owner && !explicitly_marked)
            || source.priority < target.priority || source.effort.weight() > target.effort.weight()
            || (source.note.is_some() && source.note != target.note && !explicitly_marked)
            || (source.status != target.status && source.status != Status::Todo && !(source.status == Status::Blocked && explicitly_marked)) {
            return None;
        }
        Some((i, j))
    }

    /// Applies one change; returns what happened, worded for the chat note.
    fn apply(&mut self, who: &str, op: &Op, now: u64) -> Option<String> {
        self.apply_tracking_transfers(who, op, now, &mut HashSet::new())
    }

    fn apply_tracking_transfers(
        &mut self,
        who: &str,
        op: &Op,
        now: u64,
        transferred: &mut HashSet<u32>,
    ) -> Option<String> {
        let (i, verb) = match op {
            Op::Add { title, owner, priority } => {
                let title = clean(title)?;
                let normalized = title.to_lowercase();
                if who != "human" && self.tasks.iter().any(|task| task.title.to_lowercase() == normalized) {
                    return None;
                }
                let owner = owner.clone().filter(|o| !o.is_empty());
                let status = if owner.is_some() {
                    Status::Doing
                } else {
                    Status::Todo
                };
                let i = self.add_clean(title, owner, status, who, now)?;
                self.tasks[i].priority = *priority;
                (i, "added")
            }
            Op::Take { task } => {
                let (i, new) = self.find_or_add(task, Status::Doing, who, now)?;
                let task = &self.tasks[i];
                let already_doing =
                    !new && task.status == Status::Doing && task.owner.as_deref() == Some(who);
                if !self.can_update(i, who) || already_doing || (who != "human" && task.status == Status::Done) {
                    return None;
                }
                let t = &mut self.tasks[i];
                if t.owner.as_deref() != Some(who) {
                    transferred.insert(t.id);
                }
                t.owner = Some(who.to_string());
                t.status = Status::Doing;
                t.note = None;
                (i, "took")
            }
            Op::Done { task } => {
                let (i, new) = self.find_or_add(task, Status::Done, who, now)?;
                if !self.can_update(i, who) || (!new && self.tasks[i].status == Status::Done) {
                    return None;
                }
                let t = &mut self.tasks[i];
                t.status = Status::Done;
                t.note = None;
                t.owner.get_or_insert_with(|| who.to_string());
                (i, "finished")
            }
            Op::Block { task, note } => {
                let (i, new) = self.find_or_add(task, Status::Blocked, who, now)?;
                let note = note.as_deref().and_then(clean);
                let task = &self.tasks[i];
                if !self.can_update(i, who) || (who != "human" && task.status == Status::Done)
                    || (!new && task.status == Status::Blocked && task.note == note && task.owner.is_some()) {
                    return None;
                }
                let t = &mut self.tasks[i];
                t.status = Status::Blocked;
                t.note = note;
                t.owner.get_or_insert_with(|| who.to_string());
                (i, "is blocked on")
            }
            Op::Hand { task, to } => {
                let i = self.find(task)?;
                let to = to.trim().trim_start_matches('@').to_lowercase();
                if to.is_empty() {
                    return None;
                }
                let task = &self.tasks[i];
                if !self.can_update(i, who) || (who != "human" && task.status == Status::Done)
                    || (task.status == Status::Doing && task.owner.as_deref() == Some(to.as_str()) && task.note.is_none()) {
                    return None;
                }
                let t = &mut self.tasks[i];
                if t.owner.as_deref() != Some(to.as_str()) {
                    transferred.insert(t.id);
                }
                t.owner = Some(to.clone());
                t.status = Status::Doing;
                t.note = None;
                t.by = who.to_string();
                t.updated = now;
                return Some(format!("handed #{} {} to {}", t.id, t.title, name(&to)));
            }
            Op::Reopen { task } => {
                let i = self.find(task)?;
                if !self.can_update(i, who) {
                    return None;
                }
                let t = &mut self.tasks[i];
                let status = if t.owner.is_some() { Status::Doing } else { Status::Todo };
                if t.status == status && t.note.is_none() { return None; }
                t.status = status;
                t.note = None;
                (i, "reopened")
            }
            Op::Drop { task } => {
                let i = self.find(task)?;
                if !self.can_update(i, who) || self.tasks[i].status != Status::Done {
                    return None;
                }
                let t = self.tasks.remove(i);
                return Some(format!("removed #{} {}", t.id, t.title));
            }
            Op::Effort { task, effort } => {
                let i = self.find(task)?;
                if !self.can_update(i, who) || self.tasks[i].effort == *effort { return None; }
                let t = &mut self.tasks[i];
                t.effort = *effort;
                t.by = who.to_string();
                t.updated = now;
                return Some(format!("set #{} {} to {} effort", t.id, t.title, effort.label()));
            }
            Op::Merge { task, into } => {
                let (i, j) = self.merge_indexes(who, task, into)?;
                let note = format!("merged duplicate #{} {} into #{}", self.tasks[i].id, self.tasks[i].title, self.tasks[j].id);
                self.tasks.remove(i);
                return Some(note);
            }
            Op::Priority { task, priority } => {
                let i = self.find(task)?;
                if !self.can_update(i, who) || self.tasks[i].priority == *priority {
                    return None;
                }
                let t = &mut self.tasks[i];
                t.priority = *priority;
                t.by = who.to_string();
                t.updated = now;
                return Some(format!("set #{} {} to {} priority", t.id, t.title, priority.label()));
            }
        };
        let t = &mut self.tasks[i];
        t.by = who.to_string();
        t.updated = now;
        let reason = t
            .note
            .as_deref()
            .map(|n| format!(" ({n})"))
            .unwrap_or_default();
        Some(format!("{verb} #{} {}{reason}", t.id, t.title))
    }

    /// Prunes finished history toward the soft limit; keeps every unfinished task above it.
    #[cfg(test)]
    fn trim(&mut self) {
        while self.tasks.len() > MAX_TASKS {
            let Some(oldest) = self
                .tasks
                .iter()
                .enumerate()
                .filter(|(_, t)| t.status == Status::Done)
                .min_by_key(|(_, t)| t.updated)
                .map(|(i, _)| i)
            else { break };
            self.tasks.remove(oldest);
        }
    }

    fn count(&self, s: Status) -> usize {
        self.tasks.iter().filter(|t| t.status == s).count()
    }

    /// "Progress: 3 of 7 done (43%), 2 in progress, 1 blocked."
    pub fn progress(&self) -> String {
        let total = self.tasks.len();
        if total == 0 {
            return "The task list is empty.".into();
        }
        let done = self.count(Status::Done);
        let mut s = format!("Progress: {done} of {total} done ({}%)", done * 100 / total);
        let doing = self.count(Status::Doing);
        if doing > 0 {
            s.push_str(&format!(", {doing} in progress"));
        }
        let blocked = self.count(Status::Blocked);
        if blocked > 0 {
            s.push_str(&format!(", {blocked} blocked"));
        }
        s.push('.');
        s
    }
}

fn clean(text: &str) -> Option<String> {
    let trim = |c: char| c.is_whitespace() || c == '`';
    let text = crate::redact::scrub(text.trim_matches(trim));
    let mut normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some((end, _)) = normalized.char_indices().nth(MAX_TITLE) {
        normalized.truncate(end);
    }
    normalized.truncate(normalized.trim_end_matches(trim).len());
    (!normalized.is_empty()).then_some(normalized)
}

/// Older peers could truncate a title immediately after a word separator. The caller still
/// validates the prefix, so other malformed titles stay outside the replica protocol.
fn legacy_truncated_title(title: &str) -> &str {
    match title.strip_suffix(' ') {
        Some(prefix) if title.chars().count() == MAX_TITLE => prefix,
        _ => title,
    }
}

fn name(id: &str) -> String {
    match id {
        "human" => "The human".into(),
        "consilium" => "Consilium".into(),
        _ => match (crate::agents::by_id(id), split_remote(id)) {
            (Some(a), _) => a.name.to_string(),
            (None, Some((agent, computer))) => format!("{} ({computer})", name(agent)),
            _ => id.to_string(),
        },
    }
}

/// Board actions, completion checks and checkpoints must agree about quoted examples.
/// The native command index uses a separate triple-backtick grammar. Preserve the
/// contents of shell and tool boxes even when mixed markers close a Markdown sample.
#[derive(Default)]
pub(crate) struct TaskFence {
    sample: Option<(u8, usize)>,
    // None outside an indexed block, Some(true) inside a shell or tool box.
    indexed: Option<bool>,
}

impl TaskFence {
    pub(crate) fn quoted(&mut self, line: &str) -> bool {
        let line = line.trim();
        let command = self.indexed == Some(true);
        if self.indexed.is_some() {
            if crate::runcmd::fenced_block_end(line) {
                self.indexed = None;
            }
        } else {
            self.indexed = crate::runcmd::fenced_block_start(line)
                .map(|lang| lang == "mcp" || crate::runcmd::shell_for(&lang).is_some());
        }
        self.example(line) || command
    }

    // A person's message has only Markdown examples, never indexed tool boxes.
    pub(crate) fn example(&mut self, line: &str) -> bool {
        let line = line.trim();
        if let Some((marker, width)) = self.sample {
            if line.len() >= width && line.bytes().all(|b| b == marker) {
                self.sample = None;
            }
            return true;
        }
        if let Some(marker @ (b'`' | b'~')) = line.bytes().next() {
            let width = line.bytes().take_while(|&b| b == marker).count();
            if width >= 3 {
                self.sample = Some((marker, width));
                return true;
            }
        }
        false
    }
}

/// The changes asked for on an answer's `TASK:` lines.
///
/// `TASK: take <title or #n>` · `TASK: done <title or #n>` · `TASK: blocked <#n> - <why>` ·
/// `TASK: hand <#n> to @name` · `TASK: add <title>` · `TASK: reopen <#n>` · `TASK: drop <#n>`.
/// Lines inside fenced code blocks are ignored, so examples don't change the board.
pub fn task_lines(text: &str) -> Vec<Op> {
    parse_task_lines(text, crate::prompt::handoff_target)
}

/// Defer the handles as written. Looking up an already resolved id as a
/// display name again can select a different member and clear the wrong wait.
pub(crate) fn handoff_targets(text: &str) -> impl Iterator<Item = String> {
    parse_task_lines(text, str::to_owned).into_iter().filter_map(|op| match op {
        Op::Hand { to, .. } => Some(to),
        _ => None,
    })
}

fn parse_task_lines(text: &str, resolve: fn(&str) -> String) -> Vec<Op> {
    let mut ops = Vec::new();
    let mut fence = TaskFence::default();
    for line in text.lines() {
        let t = line.trim_start();
        if fence.quoted(line) || !t.get(..5).is_some_and(|prefix| prefix.eq_ignore_ascii_case("TASK:")) {
            continue;
        }
        let rest = t[5..].trim();
        let (verb, arg) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        let arg = arg.trim();
        if arg.is_empty() {
            continue;
        }
        let task = arg.to_string();
        let op = match verb.to_lowercase().trim_end_matches(':') {
            "take" | "taking" | "took" | "claim" | "start" | "starting" | "doing" => {
                Op::Take { task }
            }
            "done" | "did" | "finished" | "finish" | "complete" | "completed" => Op::Done { task },
            "block" | "blocked" => {
                let (task, note) = split_reason(arg);
                Op::Block { task, note }
            }
            "hand" | "handoff" | "give" => match arg.rsplit_once(" to ") {
                Some((task, to)) => Op::Hand {
                    task: task.trim().into(),
                    to: resolve(to.trim()),
                },
                None => continue,
            },
            "add" | "todo" | "new" => Op::Add {
                title: task,
                owner: None,
                priority: Priority::Normal,
            },
            "effort" => {
                let Some((task, level)) = arg.rsplit_once(char::is_whitespace) else { continue };
                let effort = match level.to_ascii_lowercase().as_str() {
                    "light" => Effort::Light, "normal" => Effort::Normal, "heavy" => Effort::Heavy,
                    _ => continue,
                };
                Op::Effort { task: task.trim().into(), effort }
            }
            "priority" => {
                let Some((task, level)) = arg.rsplit_once(char::is_whitespace) else { continue };
                let priority = match level.to_ascii_lowercase().as_str() {
                    "high" => Priority::High,
                    "normal" => Priority::Normal,
                    "low" => Priority::Low,
                    _ => continue,
                };
                Op::Priority { task: task.trim().into(), priority }
            }
            "merge" => {
                let Some((task, into)) = arg.split_once(" into ") else { continue; };
                if exact_task_number(task).is_none() || exact_task_number(into).is_none() { continue; }
                Op::Merge { task: task.trim().into(), into: into.trim().into() }
            }
            "reopen" | "undo" => Op::Reopen { task },
            "drop" | "remove" | "cancel" => Op::Drop { task },
            _ => continue,
        };
        ops.push(op);
    }
    ops
}

/// The last `TITLE: <new title>` line outside code blocks: an AI renaming the conversation to fit
/// the project.
pub fn title_line(text: &str) -> Option<String> {
    let mut fence = TaskFence::default();
    let mut found = None;
    for line in text.lines() {
        let t = line.trim_start();
        if !fence.quoted(line) && t.get(..6).is_some_and(|prefix| prefix.eq_ignore_ascii_case("TITLE:")) {
            let title = t[6..].trim().trim_matches(|c| c == '"' || c == '`' || c == '*').trim();
            if !title.is_empty() {
                found = Some(title.to_string());
            }
        }
    }
    found
}

fn split_reason(arg: &str) -> (String, Option<String>) {
    // Prefer an explicit #n over separators in the evidence (e.g. cargo test -- ...).
    // For titles, keep the first match in the existing delimiter order.
    let parts = [" — ", " -- ", " - ", ": ", " because "].into_iter()
        .filter_map(|sep| arg.split_once(sep))
        .min_by_key(|(task, _)| exact_task_number(task).is_none());
    match parts {
        Some((task, why)) => (task.trim().into(), Some(why.trim().into())),
        None => (arg.into(), None),
    }
}

/// The board and how to change it, for an AI's instructions.
pub fn for_prompt(board: &Board, agent: &str, compact: bool) -> String {
    for_prompt_inner(board, agent, compact, &HashSet::new(), &HashSet::new())
}

pub fn for_prompt_excluding(board: &Board, agent: &str, compact: bool, hidden: &HashSet<u32>) -> String {
    if hidden.is_empty() { return for_prompt(board, agent, compact); }
    for_prompt_inner(board, agent, compact, hidden, &HashSet::new())
}

pub fn for_prompt_excluding_reserved(board: &Board, agent: &str, compact: bool,
    hidden: &HashSet<u32>, reserved: &HashSet<u32>) -> String {
    if reserved.is_empty() { return for_prompt_excluding(board, agent, compact, hidden); }
    for_prompt_inner(board, agent, compact, hidden, reserved)
}

fn for_prompt_inner(board: &Board, agent: &str, compact: bool, hidden: &HashSet<u32>,
    reserved: &HashSet<u32>) -> String {
    if compact && board.tasks.is_empty() {
        return "\n\nTASK BOARD (shared): empty. `TASK: add <title>` only for new work the human asked for.".into();
    }
    // A local model works one task at a time: it gets the few actions that needs, in a few words.
    let mut s = String::from(if compact {
        "\n\nTASK BOARD (shared). Use existing task numbers first. Change your or unassigned tasks: `TASK: take #n`, `TASK: done #n` after checks, `TASK: blocked #n - <why>`, `TASK: add <title>` for direct new work only. Completed tasks stay done."
    } else {
        "\n\nTASK BOARD (shared across chats and linked computers; human-editable). \
Use existing numbers, high first. Change yours or unassigned. Claim once. Finish after commit and checks. Reopen verified regressions. Drop done only. Unless the human forbids it, add distinct assigned work or in-scope follow-ups to your active #n (3/reply, 5 open/AI). Leave follow-ups unclaimed. No new permissions. \
One action per line: `TASK: take <title or #n>`, `TASK: done <title or #n>`, `TASK: blocked <#n> - <why>`, \
`TASK: hand <#n> to @name`, `TASK: add <title>`, `TASK: reopen <#n>`, `TASK: priority <#n> <high|normal|low>`, `TASK: effort <#n> <light|normal|heavy>`, `TASK: drop <#n>`. \
Numbers are shared; \"<AI> (<computer>)\" is remote. Rename with `TITLE: <text>` (max 60 chars)."
    });
    if board.tasks.is_empty() {
        s.push_str("\nThe board is empty.");
        return s;
    }
    s.push_str(&TaskAudit::from_board(board).prompt_summary(hidden, reserved, compact));
    let mut open: Vec<&Task> = board
        .tasks
        .iter()
        .filter(|t| t.status != Status::Done && !hidden.contains(&t.id))
        .collect();
    open.sort_by_key(|task| {
        let blocked = task.status == Status::Blocked;
        let priority = match task.owner.as_deref() {
            _ if reserved.contains(&task.id) => 0,
            Some(owner) if owner == agent && !blocked => 1,
            None if !blocked => 2,
            Some(owner) if owner == agent => 3,
            _ => 4,
        };
        (priority, blocked, task.priority, task.id)
    });
    let omitted_open = if compact {
        let omitted = open.len().saturating_sub(LOCAL_OPEN_IN_PROMPT);
        open.truncate(LOCAL_OPEN_IN_PROMPT);
        omitted
    } else {
        0
    };
    let mut done: Vec<&Task> = board
        .tasks
        .iter()
        .filter(|t| t.status == Status::Done && !hidden.contains(&t.id))
        .collect();
    done.sort_by_key(|t| std::cmp::Reverse(t.updated));
    for t in open.iter().chain(done.iter().take(DONE_IN_PROMPT)) {
        let state = match t.status {
            Status::Todo => "open".to_string(),
            Status::Doing => format!(
                "doing · {}",
                t.owner.as_deref().map(name).unwrap_or_default()
            ),
            Status::Blocked => format!(
                "blocked · {}",
                t.owner.as_deref().map(name).unwrap_or_default()
            ),
            Status::Done => format!(
                "done · {}",
                t.owner.as_deref().map(name).unwrap_or_default()
            ),
        };
        let note = t
            .note
            .as_deref()
            .map(|note| {
                if !compact {
                    return format!(" ({note})");
                }
                const LOCAL_NOTE_CHARS: usize = 160;
                let mut chars = note.chars();
                let excerpt: String = chars.by_ref().take(LOCAL_NOTE_CHARS).collect();
                let suffix = if chars.next().is_some() { "..." } else { "" };
                format!(" ({excerpt}{suffix})")
            })
            .unwrap_or_default();
        let priority = match t.priority {
            Priority::Normal => "",
            Priority::High => " [high priority]",
            Priority::Low => " [low priority]",
        };
        let effort = if t.effort == Effort::Normal { String::new() } else {
            format!(" [{} effort]", t.effort.label())
        };
        s.push_str(&format!("\n#{} [{state}]{priority}{effort} {}{note}", t.id, t.title));
    }
    if omitted_open > 0 {
        s.push_str(&format!("\n({omitted_open} open tasks omitted. The task board in the app shows every task.)"));
    }
    if done.len() > DONE_IN_PROMPT {
        s.push_str(&format!(
            "\n({} older finished tasks not shown)",
            done.len() - DONE_IN_PROMPT
        ));
    }
    s.push('\n');
    s.push_str(&board.progress());
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source_revision(d: &Path, id: u32) -> Revision {
        load_stored(d).unwrap().records.into_values()
            .find(|record| record.task.id == id).unwrap().revision
    }

    mod reassignment_journal_tests {
        use super::*;
        use crate::store::Store;
        use std::sync::Barrier;

        fn fixture() -> (PathBuf, Store, String, PendingReassignment) {
            let d = dir();
            let store = Store::new(d.clone()).unwrap();
            let c = store.create("Reassignment recovery").unwrap().id;
            let task = |id| Task {
                id,
                title: format!("Task {id}"),
                owner: Some("claude".into()),
                status: Status::Doing,
                priority: Priority::Normal,
                effort: Effort::Normal,
                note: None,
                by: "claude".into(),
                updated: 1,
            };
            replace(
                &d,
                &c,
                &Board {
                    tasks: vec![task(1), task(2)],
                    next: 3,
                },
            )
            .unwrap();
            let dispatch = crate::tasks::handoff::load_dispatch(&d).unwrap();
            let keys = dispatch.keys;
            let pending = PendingReassignment {
                receipt_id: Some(uuid::Uuid::new_v4().to_string()),
                note: "Tasks: fixture reassignment #2".into(),
                changes: vec![ReassignmentChange {
                    source_binding: Some(dispatch.bindings[&2].clone()),
                    source_revision: Some(source_revision(&d, 2)),
                    recipient_binding: None,
                    task: 2,
                    task_key: Some(keys[&2].clone()),
                    from: "claude".into(),
                    to: "gpt".into(),
                    status: Status::Doing,
                    note: None,
                    updated: 2,
                }],
            };
            save_pending_reassignment(&d, &c, &pending).unwrap();
            reassign_unavailable(&d, &c, &[], &[])
                .unwrap()
                .expect("prepare the transfer");
            let saved = load_pending_reassignment(&d, &c).unwrap().unwrap();
            (d, store, c, saved)
        }

        fn events(store: &Store, conversation: &str) -> Vec<crate::store::Event> {
            store.load(conversation).unwrap()
        }

        #[test]
        fn review_rejects_invalid_fields_even_with_current_recipient_binding() {
            let (d, store, c, pending) = fixture();
            let mut completed = pending.clone();
            completed.changes[0].status = Status::Done;
            let mut blank_owner = pending;
            blank_owner.changes[0].from = " ".into();
            for invalid in [completed, blank_owner] {
                save_pending_reassignment(&d, &c, &invalid).unwrap();
                assert!(reassign_unavailable(&d, &c, &[], &[]).is_err());
                assert!(warn_reassignment_review(&store, &c).unwrap().is_some());
                assert!(warn_reassignment_review(&store, &c).unwrap().is_none());
                assert!(invalid.publication_key().publish_reassignment(&store, &c).is_err());
            }
            assert_eq!(events(&store, &c).len(), 2);
            let _ = std::fs::remove_dir_all(d);
        }

        #[test]
        fn a_delayed_warning_does_not_flag_a_repaired_transfer() {
            let (d, store, c, pending) = fixture();
            assert!(warn_reassignment_review(&store, &c).unwrap().is_none());
            assert!(events(&store, &c).is_empty());
            assert!(pending.publication_key().publish_reassignment(&store, &c).unwrap().unwrap().appended);
            let _ = std::fs::remove_dir_all(d);
        }

        #[test]
        fn concurrent_publishers_append_one_durable_event() {
            let (d, store, c, pending) = fixture();
            let key = pending.publication_key();
            let gate = Barrier::new(2);
            let publish = || {
                let other = Store::new(d.clone()).unwrap();
                gate.wait();
                key.publish_reassignment(&other, &c).unwrap().unwrap()
            };
            let [first, second] = std::thread::scope(|scope| {
                let a = scope.spawn(publish);
                let b = scope.spawn(publish);
                [a.join().unwrap(), b.join().unwrap()]
            });
            assert_ne!(first.appended, second.appended);
            assert_eq!(first.event.id, second.event.id);
            assert_eq!(first.event.text, pending.note);
            let persisted = events(&store, &c);
            assert_eq!(
                persisted
                    .iter()
                    .filter(|e| key.matches_event(&c, e))
                    .count(),
                1
            );
            assert!(persisted.iter().any(|e| e.id == first.event.id));
            std::fs::remove_dir_all(d).unwrap();
        }

        #[test]
        fn later_transfer_with_identical_text_gets_its_own_event() {
            let (d, store, c, mut pending) = fixture();
            let first_key = pending.publication_key();
            let first = first_key.publish_reassignment(&store, &c).unwrap().unwrap();
            assert!(first.appended);

            pending.receipt_id = Some(uuid::Uuid::new_v4().to_string());
            save_pending_reassignment(&d, &c, &pending).unwrap();
            let next_key = pending.publication_key();
            assert_ne!(first_key, next_key);
            assert!(first_key.publish_reassignment(&store, &c).is_err());

            let next = next_key.publish_reassignment(&store, &c).unwrap().unwrap();
            assert!(next.appended);
            assert_ne!(first.event.id, next.event.id);
            assert_eq!(first.event.text, next.event.text);
            let retry = next_key.publish_reassignment(&store, &c).unwrap().unwrap();
            assert!(!retry.appended);
            assert_eq!(retry.event.id, next.event.id);
            let persisted = events(&store, &c);
            for key in [&first_key, &next_key] {
                assert_eq!(
                    persisted
                        .iter()
                        .filter(|e| key.matches_event(&c, e))
                        .count(),
                    1
                );
            }
            std::fs::remove_dir_all(d).unwrap();
        }

        #[test]
        fn recovery_after_renumber_keeps_published_text() {
            let (d, store, c, mut pending) = fixture();
            // The stable record is now #2, but the pre-reconciliation
            // receipt and its durable journal event still refer to #1.
            pending.changes[0].task = 1;
            pending.note = "Tasks: original transfer of #1".into();
            save_pending_reassignment(&d, &c, &pending).unwrap();
            let key = pending.publication_key();
            let original = store
                .append_note_about(&c, crate::council::CONSILIUM, &pending.note, key.seen())
                .unwrap();
            let before = load_dispatch_snapshot(&d).unwrap();

            reassign_unavailable(&d, &c, &[], &[]).unwrap().unwrap();
            let corrected = load_pending_reassignment(&d, &c).unwrap().unwrap();
            assert_eq!(corrected.changes[0].task, 2);
            assert_eq!(corrected.publication_key(), key);
            assert_ne!(corrected.note, original.text);

            let recovered = key.publish_reassignment(&store, &c).unwrap().unwrap();
            assert!(!recovered.appended);
            assert_eq!(recovered.event.id, original.id);
            assert_eq!(recovered.event.text, original.text);
            assert_eq!(load_dispatch_snapshot(&d).unwrap(), before);
            assert_eq!(
                events(&store, &c)
                    .iter()
                    .filter(|e| key.matches_event(&c, e))
                    .count(),
                1
            );
            std::fs::remove_dir_all(d).unwrap();
        }

        #[test]
        fn publication_retry_preserves_new_board_progress() {
            let (d, store, c, pending) = fixture();
            let key = pending.publication_key();
            let first = key.publish_reassignment(&store, &c).unwrap().unwrap();
            assert!(first.appended);
            let before = load_dispatch_snapshot(&d).unwrap();
            let (added, _) = stage_plan(
                &d,
                &c,
                "Unrelated work after journal publication",
                Priority::Normal,
            )
            .unwrap();
            assert_eq!(added.added, 1);
            let advanced = load_dispatch_snapshot(&d).unwrap();
            assert_ne!(before.0.progress(), advanced.0.progress());

            reassign_unavailable(&d, &c, &[], &[]).unwrap().unwrap();
            let retry = key.publish_reassignment(&store, &c).unwrap().unwrap();
            assert!(!retry.appended);
            assert_eq!(retry.event.id, first.event.id);
            assert_eq!(retry.event.text, first.event.text);
            assert_eq!(load_dispatch_snapshot(&d).unwrap(), advanced);
            std::fs::remove_dir_all(d).unwrap();
        }

        fn check_legacy_renumber_recovery(published: bool) {
            let (d, store, c, mut pending) = fixture();
            pending.receipt_id = None;
            pending.changes[0].task = 1;
            pending.note = "Tasks: original transfer of #1".into();
            save_pending_reassignment(&d, &c, &pending).unwrap();

            let original = published.then(|| {
                store
                    .append_note_about(&c, crate::council::CONSILIUM, &pending.note, vec![])
                    .unwrap()
            });
            let before = events(&store, &c).len();

            reassign_unavailable(&d, &c, &[], &[]).unwrap().unwrap();
            let recovered = load_pending_reassignment(&d, &c).unwrap().unwrap();
            assert_eq!(recovered.changes[0].task, 2);
            let key = recovered.publication_key();

            let first = key.publish_reassignment(&store, &c).unwrap().unwrap();
            if let Some(old) = original {
                assert!(!first.appended);
                assert_eq!(first.event.id, old.id);
                assert_eq!(first.event.text, old.text);
            } else {
                assert!(recovered.receipt_id.is_some());
                assert!(first.appended);
                assert!(key.matches_event(&c, &first.event));
                assert!(first.event.text.contains("#2"), "{}", first.event.text);
            }

            let reopened = Store::new(d.clone()).unwrap();
            let retry_key = reassign_unavailable(&d, &c, &[], &[]).unwrap().unwrap();
            assert_eq!(retry_key, key);
            let replay = retry_key.publish_reassignment(&reopened, &c).unwrap().unwrap();
            assert!(!replay.appended);
            assert_eq!(replay.event.id, first.event.id);
            assert_eq!(
                events(&store, &c).len(),
                before + if published { 0 } else { 1 }
            );
            std::fs::remove_dir_all(d).unwrap();
        }

        fn check_reassignment_journal_failure(legacy: bool) {
            use std::fs;

            let (d, store, c, mut pending) = fixture();
            if legacy {
                pending.receipt_id = None;
                pending.changes[0].task = 1;
                pending.note = "Tasks: original transfer of #1".into();
                save_pending_reassignment(&d, &c, &pending).unwrap();
            }

            let key = pending.publication_key();
            let original = store
                .append_note_about(&c, crate::council::CONSILIUM, &pending.note, key.seen())
                .unwrap();
            let journal = d.join(format!("{c}.jsonl"));
            let board = crate::tasks::path(&d, &c);
            let receipt = crate::tasks::reassignment_path(&d, &c);
            let good = fs::read(&journal).unwrap();
            let board_before = fs::read(&board).unwrap();
            let receipt_before = fs::read(&receipt).unwrap();
            assert_eq!(good.last(), Some(&b'\n'));

            let check = |reason: &str| {
                for _ in 0..2 {
                    if legacy {
                        assert!(
                            reassign_unavailable(&d, &c, &[], &[]).is_err(),
                            "{reason}"
                        );
                    } else {
                        assert!(
                            key.publish_reassignment(&store, &c).is_err(),
                            "{reason}"
                        );
                    }
                    assert_eq!(fs::read(&board).unwrap(), board_before, "{reason}");
                    assert_eq!(fs::read(&receipt).unwrap(), receipt_before, "{reason}");
                }
            };

            // A directory at the log path produces a real read error even
            // when tests run with permission to read ordinary files.
            let saved = journal.with_extension("jsonl.saved");
            fs::rename(&journal, &saved).unwrap();
            check("missing journal");
            assert!(!journal.exists());
            fs::create_dir(&journal).unwrap();
            check("unreadable journal");
            fs::remove_dir(&journal).unwrap();
            fs::rename(&saved, &journal).unwrap();

            let mut damaged = good.clone();
            damaged.extend_from_slice(b"invalid json\n");
            let mut invalid_utf8 = good.clone();
            invalid_utf8.extend_from_slice(&[0xff, b'\n']);

            for (reason, bytes) in [
                ("malformed journal", b"invalid json\n".to_vec()),
                ("malformed after matching event", damaged),
                ("invalid UTF-8 after matching event", invalid_utf8),
                ("unterminated final event", good[..good.len() - 1].to_vec()),
            ] {
                fs::write(&journal, &bytes).unwrap();
                check(reason);
                assert_eq!(fs::read(&journal).unwrap(), bytes, "{reason}");
            }

            fs::write(&journal, &good).unwrap();
            for _ in 0..2 {
                let reopened = Store::new(d.clone()).unwrap();
                let recovered = reassign_unavailable(&d, &c, &[], &[]).unwrap().unwrap();
                let replay = recovered.publish_reassignment(&reopened, &c).unwrap().unwrap();
                assert!(!replay.appended);
                assert_eq!(replay.event.id, original.id);
                assert_eq!(fs::read(&journal).unwrap(), good);
            }
            fs::remove_dir_all(d).unwrap();
        }

        #[test]
        fn legacy_renumber_preserves_state_on_journal_failure() {
            check_reassignment_journal_failure(true);
        }

        #[test]
        fn marked_publication_preserves_state_on_journal_failure() {
            check_reassignment_journal_failure(false);
        }

        #[test]
        fn legacy_renumber_preserves_published_event() {
            check_legacy_renumber_recovery(true);
        }

        #[test]
        fn legacy_renumber_publishes_current_number_once() {
            check_legacy_renumber_recovery(false);
        }

        #[test]
        fn legacy_redacted_receipt_reuses_published_event() {
            let (d, store, c, mut pending) = fixture();
            pending.receipt_id = None;
            let fixture_value = "a".repeat(40);
            pending.note.push_str(&r#" {"api_key": "[REDACTED value]"}"#.replace("[REDACTED value]", &fixture_value));
            assert!(pending.note.contains(fixture_value.as_str()));
            assert!(!crate::redact::scrub(&pending.note).contains(fixture_value.as_str()));
            save_pending_reassignment(&d, &c, &pending).unwrap();
            let key = pending.publication_key();
            let published = store
                .append_note_about(&c, crate::council::CONSILIUM, &pending.note, vec![])
                .unwrap();
            let journal = crate::redact::scrub(&pending.note);
            assert_ne!(journal, pending.note);
            assert_eq!(published.text, journal);

            let before = events(&store, &c).len();
            for _ in 0..2 {
                let replay = key.publish_reassignment(&store, &c).unwrap().unwrap();
                assert!(!replay.appended);
                assert_eq!(replay.event.id, published.id);
            }
            assert_eq!(events(&store, &c).len(), before);
            std::fs::remove_dir_all(d).unwrap();
        }

        #[test]
        fn legacy_redaction_collision_cannot_authorize_changed_receipt() {
            let (d, _store, c, mut pending) = fixture();
            pending.receipt_id = None;
            let fixture_value = "a".repeat(40);
            pending.note.push_str(&r#" {"api_key": "[REDACTED value]"}"#.replace("[REDACTED value]", &fixture_value));
            assert!(pending.note.contains(fixture_value.as_str()));
            assert!(!crate::redact::scrub(&pending.note).contains(fixture_value.as_str()));
            save_pending_reassignment(&d, &c, &pending).unwrap();
            let first = pending.publication_key();
            let original = pending.note.clone();

            pending.note = original.replace(fixture_value.as_str(), &"b".repeat(40));
            assert_ne!(original, pending.note);
            assert_eq!(
                crate::redact::scrub(&original),
                crate::redact::scrub(&pending.note)
            );
            save_pending_reassignment(&d, &c, &pending).unwrap();
            let error = first.with_pending(&d, &c, |_| Ok(())).unwrap_err();
            assert!(error.contains("receipt changed"));
            assert!(pending
                .publication_key()
                .with_pending(&d, &c, |_| Ok(()))
                .unwrap()
                .is_some());
            std::fs::remove_dir_all(d).unwrap();
        }

        #[test]
        fn legacy_receipt_recovers_only_exact_unmarked_system_note() {
            let (d, store, c, mut pending) = fixture();
            pending.receipt_id = None;
            save_pending_reassignment(&d, &c, &pending).unwrap();
            let key = pending.publication_key();
            let exact = store
                .append_note_about(&c, crate::council::CONSILIUM, &pending.note, vec![])
                .unwrap();
            store
                .append_note_about(
                    &c,
                    crate::council::CONSILIUM,
                    &format!("{} changed", pending.note),
                    vec![],
                )
                .unwrap();
            store
                .append_note_about(&c, "claude", &pending.note, vec![])
                .unwrap();
            store
                .append_note_about(
                    &c,
                    crate::council::CONSILIUM,
                    &pending.note,
                    vec![format!("task-reassignment:{}", uuid::Uuid::new_v4())],
                )
                .unwrap();

            let before = events(&store, &c).len();
            let result = key.publish_reassignment(&store, &c).unwrap().unwrap();
            assert!(!result.appended);
            assert_eq!(result.event.id, exact.id);
            assert_eq!(events(&store, &c).len(), before);
            std::fs::remove_dir_all(d).unwrap();
        }
    }

    #[test]
    fn reassignment_marker_survives_display_number_changes() {
        let id = uuid::Uuid::new_v4().to_string();
        let original = ReassignmentKey::new(Some(&id), "Tasks: #12 reassigned");
        let recovered = ReassignmentKey::new(Some(&id), "Tasks: #91 reassigned");
        assert_eq!(original, recovered);
        assert_eq!(original.seen(), vec![format!("task-reassignment:{id}")]);
        assert!(recovered.matches_note("Tasks: #12 reassigned", &original.seen()));
        assert!(!recovered.matches_note("Tasks: #91 reassigned", &[]));
        assert!(!recovered.matches_note("Tasks: #12 reassigned", &[id]));
    }

    #[test]
    fn identical_reassignment_text_does_not_merge_distinct_transfers() {
        let note = "Tasks: #12 reassigned";
        let first = ReassignmentKey::new(Some(&uuid::Uuid::new_v4().to_string()), note);
        let second = ReassignmentKey::new(Some(&uuid::Uuid::new_v4().to_string()), note);
        assert_ne!(first, second);
        assert!(!second.matches_note(note, &first.seen()));
        assert!(second.matches_note(note, &second.seen()));
    }

    #[test]
    fn legacy_reassignment_requires_exact_unmarked_note() {
        let note = "Tasks: #12 reassigned";
        let legacy = ReassignmentKey::new(None, note);
        let modern = ReassignmentKey::new(Some(&uuid::Uuid::new_v4().to_string()), note);
        assert!(legacy.seen().is_empty());
        assert!(legacy.matches_note(note, &[]));
        assert!(!legacy.matches_note("Tasks: #91 reassigned", &[]));
        assert!(!legacy.matches_note(note, &modern.seen()));
        assert!(!modern.matches_note(note, &[]));
    }

    #[test]
    fn local_models_take_only_light_owned_or_named_tasks() {
        let mut board = Board::default();
        for (title, owner) in [
            ("Tidy the changelog", None),
            ("Rewrite the scheduler", None),
            ("Measure startup memory", Some("qwen".to_string())),
            ("Port the audio driver", None),
        ] {
            board.apply("human", &Op::Add { title: title.into(), owner, priority: Priority::Normal }, 1).unwrap();
        }
        assert_eq!(board.tasks.len(), 4);
        board.tasks[0].effort = Effort::Light;
        let ids: Vec<u32> = board.tasks.iter().map(|t| t.id).collect();
        let named = HashSet::from([ids[3]]);
        let held = |op: Op| retain_light_ops(&mut vec![op], &board, "qwen", &named) == 1;
        let take = |id: u32| Op::Take { task: format!("#{id}") };
        let hand = |id: u32, to: &str| Op::Hand { task: format!("#{id}"), to: to.into() };
        let light = |id: u32| Op::Effort { task: format!("#{id}"), effort: Effort::Light };

        assert!(!held(take(ids[0])), "light");
        assert!(held(take(ids[1])), "not light");
        assert!(!held(take(ids[2])), "already theirs");
        assert!(!held(take(ids[3])), "named by the human");
        assert!(held(Op::Take { task: "Invent a brand new subsystem".into() }), "new title");
        assert!(held(hand(ids[1], "@Qwen")), "handed to itself");
        assert!(!held(hand(ids[1], "claude")), "handed to someone else");
        assert!(held(light(ids[1])), "relabelled as light");
        assert!(!held(light(ids[3])), "effort of a named task");
        let block = |task: String| Op::Block { task, note: None };
        let done = |task: String| Op::Done { task };
        let add = |owner: Option<&str>| Op::Add {
            title: "Another new subsystem".into(), owner: owner.map(str::to_string), priority: Priority::Normal,
        };
        assert!(!held(block(format!("#{}", ids[2]))), "blocks its own task");
        assert!(!held(done(format!("#{}", ids[2]))), "finishes its own task");
        assert!(held(done(format!("#{}", ids[1]))), "finishes an unowned normal task");
        assert!(held(block("Invent a blocked subsystem".into())), "blocked new title");
        assert!(held(done("Invent a finished subsystem".into())), "finished new title");
        assert!(held(add(Some("qwen"))), "adds a task for itself");
        assert!(!held(add(None)), "adds an unowned task");
        let held_with_lite = |op: Op| {
            retain_light_ops_with(&mut vec![op], &board, "qwen", &named, |id: &str| id == "qwen-lite") == 1
        };
        assert!(held_with_lite(hand(ids[1], "@Qwen-Lite")), "hands a normal task to a local AI");
        assert!(held_with_lite(hand(ids[2], "qwen-lite")), "hands its own normal task to a local AI");
        assert!(!held_with_lite(hand(ids[0], "qwen-lite")), "hands a light task to a local AI");
        assert!(!held_with_lite(hand(ids[3], "qwen-lite")), "hands a named task to a local AI");
        assert!(held_with_lite(add(Some("@Qwen-Lite"))), "adds a task for a local AI");
        assert!(!held_with_lite(add(Some("claude"))), "adds a task for a cloud AI");
        let mut claim = vec![block(format!("#{}", ids[1])), take(ids[1])];
        assert_eq!(retain_light_ops(&mut claim, &board, "qwen", &named), 2, "blocks, then takes");
    }

    fn dir() -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "consilium-tasks-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn delayed_receipt_cannot_match_a_later_note_free_recipient_assignment() {
        let d = std::env::temp_dir().join(format!(
            "consilium-stale-recipient-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&d).unwrap();
        apply(
            &d,
            "c",
            "human",
            &[Op::Add {
                title: "Reject an obsolete recipient receipt".into(),
                owner: Some("claude".into()),
                priority: Priority::Normal,
            }],
        )
        .unwrap();

        let receipt_path = reassignment_path(&d, "c");
        let transfer = |from: &str, to: &str| {
            let publication = reassign_with_capacity(
                &d,
                "c",
                &[from.to_owned()],
                &[to.to_owned()],
                &Default::default(),
                Some(&[]),
            )
            .unwrap()
            .unwrap();
            let bytes = std::fs::read(&receipt_path).unwrap();
            acknowledge_reassignment(&d, "c", &publication).unwrap();
            bytes
        };

        let delayed = transfer("claude", "gpt");
        let first = handoff::load_dispatch(&d).unwrap();
        assert!(first.board.tasks[0].note.is_none());

        transfer("gpt", "claude");
        transfer("claude", "gpt");

        let current = handoff::load_dispatch(&d).unwrap();
        assert_eq!(first.keys, current.keys);
        assert_ne!(first.bindings[&1], current.bindings[&1]);
        assert_eq!(current.board.tasks[0].owner.as_deref(), Some("gpt"));
        assert!(current.board.tasks[0].note.is_none());

        let before = load_dispatch_snapshot(&d).unwrap();
        std::fs::write(&receipt_path, &delayed).unwrap();

        let replay = reassign_with_capacity(
            &d,
            "c",
            &[],
            &[],
            &Default::default(),
            None,
        );
        assert!(
            replay.is_err(),
            "a later recipient assignment cannot authorize an old receipt"
        );
        assert_eq!(load_dispatch_snapshot(&d).unwrap(), before);
        assert_eq!(std::fs::read(&receipt_path).unwrap(), delayed);
        assert_eq!(
            handoff::load_dispatch(&d).unwrap().bindings,
            current.bindings
        );
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn delayed_receipt_cannot_transfer_a_returning_source_owner() {
        let d = std::env::temp_dir().join(format!(
            "consilium-stale-receipt-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&d).unwrap();
        apply(
            &d,
            "c",
            "human",
            &[Op::Add {
                title: "Reject a stale assignment receipt".into(),
                owner: Some("claude".into()),
                priority: Priority::Normal,
            }],
        )
        .unwrap();

        let original = handoff::load_dispatch(&d).unwrap();
        let binding = original.bindings[&1].clone();
        let issued_token = handoff::issued_binding(&binding, 1);
        let event: crate::store::Event = serde_json::from_value(serde_json::json!({
            "id": "old-assignment-checkpoint",
            "seq": 1, "ts": 1, "conversation": "c",
            "sender": "claude", "kind": "message", "to": [],
            "text": format!(
                "HANDOFF #1\nTask binding: {issued_token}\nRemaining steps: Old assignment\nEND HANDOFF"
            ),
            "via": null, "source_event": null,
        }))
        .unwrap();

        let first = reassign_with_capacity(
            &d,
            "c",
            &["claude".into()],
            &["gpt".into()],
            &Default::default(),
            Some(std::slice::from_ref(&event)),
        )
        .unwrap()
        .unwrap();
        let path = reassignment_path(&d, "c");
        let delayed = std::fs::read(&path).unwrap();
        let pending = load_pending_reassignment(&d, "c").unwrap().unwrap();
        assert_eq!(pending.changes[0].source_binding.as_ref(), Some(&binding));
        assert!(pending.changes[0].note.is_some());
        acknowledge_reassignment(&d, "c", &first).unwrap();

        let back = reassign_with_capacity(
            &d,
            "c",
            &["gpt".into()],
            &["claude".into()],
            &Default::default(),
            Some(&[]),
        )
        .unwrap()
        .unwrap();
        acknowledge_reassignment(&d, "c", &back).unwrap();

        let returned = handoff::load_dispatch(&d).unwrap();
        assert_eq!(returned.keys, original.keys);
        assert_ne!(returned.bindings[&1], binding);
        let before = load_dispatch_snapshot(&d).unwrap();
        assert_eq!(before.0.tasks[0].owner.as_deref(), Some("claude"));

        std::fs::write(&path, &delayed).unwrap();
        let error = reassign_with_capacity(
            &d,
            "c",
            &[],
            &[],
            &Default::default(),
            None,
        )
        .expect_err("a delayed receipt cannot transfer a new assignment");

        assert!(error.contains("source assignment"), "{error}");
        assert_eq!(load_dispatch_snapshot(&d).unwrap(), before);
        assert_eq!(std::fs::read(&path).unwrap(), delayed);
        assert_eq!(
            handoff::load_dispatch(&d).unwrap().bindings,
            returned.bindings
        );
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn assignment_survives_edits_and_rotates_on_same_batch_owner_return() {
        let d = dir();
        let title = "Assignment lifecycle regression";
        let hand = |owner: &str| Op::Hand {
            task: title.into(),
            to: owner.into(),
        };
        apply(&d, "c", "human", &[Op::Add {
            title: title.into(),
            owner: Some("claude".into()),
            priority: Priority::Normal,
        }]).unwrap();

        let read = || {
            let saved = snapshot(&d).unwrap();
            let record = &saved.tasks[0];
            (
                record.key.clone(),
                record.assignment_revision().clone(),
                record.task.owner.clone(),
            )
        };
        let initial = read();
        let (_, reservation_keys) = load_dispatch_snapshot(&d).unwrap();

        apply(&d, "c", "human", &[Op::Block {
            task: title.into(),
            note: Some("Waiting for verification".into()),
        }]).unwrap();
        assert_eq!(read(), initial);

        apply(&d, "c", "human", &[Op::Reopen {
            task: title.into(),
        }]).unwrap();
        assert_eq!(read(), initial);

        apply(&d, "c", "human", &[hand("gpt"), hand("claude")]).unwrap();
        let returned = read();
        assert_eq!(returned.0, initial.0);
        assert_eq!(returned.2, initial.2);
        assert_ne!(returned.1, initial.1);
        assert_eq!(load_dispatch_snapshot(&d).unwrap().1, reservation_keys);

        apply(&d, "c", "human", &[hand("claude")]).unwrap();
        assert_eq!(read(), returned);

        apply(&d, "c", "human", &[hand("gpt")]).unwrap();
        let next = read();
        assert_ne!(next.1, returned.1);
        assert_eq!(next.2.as_deref(), Some("gpt"));
        assert_eq!(load_dispatch_snapshot(&d).unwrap().1, reservation_keys);
    }

    #[test]
    fn a_board_note_is_read_back_as_who_changed_what() {
        use NotedChange::*;
        let d = dir();
        // The notes are the ones `apply` writes, so the reader cannot drift from the writer.
        let note = apply(&d, "c", "claude", &[
            Op::Take { task: "Fix the pager; then tidy up".into() },
            Op::Take { task: "Write the test".into() },
            Op::Done { task: "#2".into() },
            Op::Block { task: "Publish the notes".into(), note: Some("needs the signing key".into()) },
        ]).unwrap().unwrap();
        assert_eq!(noted_changes(&note), Some((noted_name("claude").as_str(), vec![Took(1), Took(2), Finished(2), Blocked(3)])), "{note}");
        let note = apply(&d, "c", "claude", &[Op::Hand { task: "#1".into(), to: "@gpt".into() }]).unwrap().unwrap();
        assert_eq!(noted_changes(&note), Some((noted_name("claude").as_str(), vec![Handed { task: 1, to: noted_name("gpt") }])), "{note}");
        let note = apply(&d, "c", "human", &[
            Op::Reopen { task: "#2".into() },
            Op::Priority { task: "#2".into(), priority: Priority::High },
            Op::Add { title: "Something new".into(), owner: None, priority: Priority::Normal },
        ]).unwrap().unwrap();
        assert_eq!(noted_changes(&note), Some((noted_name("human").as_str(), vec![Reopened(2)])), "{note}");
        // Every task finished, so the note closes with the other progress sentence.
        let alone = dir();
        let note = apply(&alone, "c", "gpt", &[Op::Done { task: "Only one. Progress: none".into() }]).unwrap().unwrap();
        assert_eq!(noted_changes(&note), Some((noted_name("gpt").as_str(), vec![Finished(1)])), "{note}");
        apply(&alone, "c", "gpt", &[Op::Drop { task: "#1".into() }]).unwrap();
        // Notes that name no change by anyone, and text that is not a board note.
        for other in [
            "Tasks: Consilium reassigned #3 Fix the pager from Claude to ChatGPT because the previous owner is unavailable. Progress: 0 of 1 done (0%).",
            "Tasks: The human staged 3 unassigned tasks. Progress: 0 of 3 done (0%).",
            "Tasks: the shared board was updated on PC.",
            "Claude took #4 elsewhere. Progress: 1 of 2 done (50%).",
        ] {
            assert_eq!(noted_changes(other), None, "{other}");
        }
        let _ = std::fs::remove_dir_all(d);
        let _ = std::fs::remove_dir_all(alone);
    }

    #[test]
    fn deleting_a_message_drops_only_the_unfinished_tasks_it_started() {
        assert_eq!(added_in_note("Tasks: Claude added #4 A; took #4 A; added #5 B. Progress"), vec![4, 5]);
        assert!(added_in_note("Claude added #4 elsewhere").is_empty(), "only Consilium task notes count");

        let d = dir();
        apply(&d, "c", "human", &[
            Op::Add { title: "Keep".into(), owner: None, priority: Priority::Normal },
            Op::Add { title: "Started".into(), owner: Some("gpt".into()), priority: Priority::Normal },
            Op::Add { title: "Finished".into(), owner: Some("gpt".into()), priority: Priority::Normal },
        ]).unwrap();
        apply(&d, "c", "gpt", &[Op::Done { task: "#3".into() }]).unwrap();

        let note = cancel_for_deleted_message(&d, &[2, 3]).unwrap().unwrap();
        assert!(note.contains("dropped #2 Started"), "{note}");
        assert!(!note.contains("Finished"), "{note}");
        let left: Vec<u32> = load(&d, "c").tasks.iter().map(|t| t.id).collect();
        assert_eq!(left, vec![1, 3]);
        assert_eq!(cancel_for_deleted_message(&d, &[2]).unwrap(), None);
        let _ = std::fs::remove_dir_all(d);
    }

    fn saved_task(id: u32, title: &str) -> Task {
        Task {
            id,
            title: title.into(),
            owner: Some("gpt".into()),
            status: Status::Doing,
            priority: Priority::Normal,
            effort: Effort::Normal,
            note: None,
            by: "gpt".into(),
            updated: id as u64,
        }
    }

    #[test]
    fn every_conversation_reads_and_updates_one_persistent_board() {
        let conversations = dir();
        assert_eq!(path(&conversations, "first"), path(&conversations, "second"));
        apply(
            &conversations,
            "first",
            "gpt",
            &task_lines("TASK: take Persist shared work"),
        )
        .unwrap();
        assert_eq!(load(&conversations, "second").tasks[0].title, "Persist shared work");

        apply(
            &conversations,
            "second",
            "gpt",
            &task_lines("TASK: done #1"),
        )
        .unwrap();
        assert_eq!(load(&conversations, "after-restart").tasks[0].status, Status::Done);
        assert!(conversations.join(NETWORK_BOARD_FILE).is_file());
        let _ = std::fs::remove_dir_all(conversations);
    }

    #[test]
    fn legacy_boards_migrate_once_with_stable_numbers_and_mirrors_skipped() {
        let data = dir();
        let conversations = data.join("conversations");
        let link = data.join("link");
        std::fs::create_dir_all(&conversations).unwrap();
        std::fs::create_dir_all(&link).unwrap();

        let first = Board { tasks: vec![saved_task(3, "First local task")], next: 3 };
        let second = Board {
            tasks: vec![saved_task(3, "Colliding local task"), saved_task(8, "Unique local task")],
            next: 8,
        };
        let mirror = Board { tasks: vec![saved_task(4, "Mirrored duplicate")], next: 4 };
        for (name, board) in [("a", &first), ("b", &second), ("mirror", &mirror)] {
            std::fs::write(
                conversations.join(format!("{name}.tasks.json")),
                serde_json::to_vec_pretty(board).unwrap(),
            )
            .unwrap();
        }
        std::fs::write(
            link.join("mirrors.json"),
            serde_json::to_vec_pretty(&serde_json::json!({
                "map": {"remote-node/remote-conversation": "mirror"}
            }))
            .unwrap(),
        )
        .unwrap();

        let migrated = migrate(&conversations).unwrap();
        assert_eq!(
            migrated.tasks.iter().map(|task| (task.id, task.title.as_str())).collect::<Vec<_>>(),
            vec![
                (3, "First local task"),
                (8, "Unique local task"),
                (9, "Colliding local task"),
            ]
        );
        assert_eq!(migrated.next, 9);
        assert!(!migrated.tasks.iter().any(|task| task.title == "Mirrored duplicate"));

        let stored: StoredBoard = serde_json::from_slice(
            &std::fs::read(conversations.join(NETWORK_BOARD_FILE)).unwrap(),
        )
        .unwrap();
        assert_eq!(stored.id, NETWORK_BOARD_ID);
        assert_eq!(stored.version, NETWORK_BOARD_VERSION);
        assert!(stored.legacy_migrated);
        assert_eq!(
            stored.imported_legacy,
            BTreeSet::from(["a.tasks.json".into(), "b.tasks.json".into()])
        );

        // A restart or a different conversation reads the same saved board and never imports a
        // modified legacy source twice.
        let mut changed_first = first;
        changed_first.tasks.push(saved_task(10, "Late legacy edit"));
        std::fs::write(
            conversations.join("a.tasks.json"),
            serde_json::to_vec_pretty(&changed_first).unwrap(),
        )
        .unwrap();
        assert_eq!(load(&conversations, "another-conversation"), migrated);
        assert!(!load(&conversations, "a").tasks.iter().any(|task| task.title == "Late legacy edit"));
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn replica_snapshots_converge_after_simultaneous_offline_additions() {
        let a = dir();
        let b = dir();
        apply(
            &a,
            "first",
            "human",
            &[Op::Add {
                title: "Shared base".into(),
                owner: None,
                priority: Priority::Normal,
            }],
        )
        .unwrap();
        merge_snapshot(&b, &snapshot(&a).unwrap()).unwrap();

        for (directory, title) in [(&a, "Mac offline task"), (&b, "PC offline task")] {
            apply(
                directory,
                "any-conversation",
                "human",
                &[Op::Add {
                    title: title.into(),
                    owner: None,
                    priority: Priority::Normal,
                }],
            )
            .unwrap();
        }

        let from_a = snapshot(&a).unwrap();
        let from_b = snapshot(&b).unwrap();
        assert!(merge_snapshot(&a, &from_b).unwrap());
        assert!(merge_snapshot(&b, &from_a).unwrap());

        let a_board = load(&a, "one");
        let b_board = load(&b, "two");
        assert_eq!(a_board, b_board);
        assert_eq!(
            a_board.tasks.iter().map(|task| task.id).collect::<Vec<_>>(),
            vec![1, 2, 3]
        );
        assert!(a_board
            .tasks
            .iter()
            .any(|task| task.title == "Mac offline task"));
        assert!(a_board
            .tasks
            .iter()
            .any(|task| task.title == "PC offline task"));
        assert_eq!(snapshot(&a).unwrap(), snapshot(&b).unwrap());
        let _ = std::fs::remove_dir_all(a);
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn concurrent_edits_use_one_deterministic_revision_on_every_replica() {
        let a = dir();
        let b = dir();
        apply(
            &a,
            "first",
            "human",
            &[Op::Add {
                title: "Resolve conflict".into(),
                owner: None,
                priority: Priority::Normal,
            }],
        )
        .unwrap();
        merge_snapshot(&b, &snapshot(&a).unwrap()).unwrap();

        apply(&a, "first", "human", &[Op::Done { task: "#1".into() }]).unwrap();
        apply(
            &b,
            "second",
            "human",
            &[Op::Priority {
                task: "#1".into(),
                priority: Priority::High,
            }],
        )
        .unwrap();

        let from_a = snapshot(&a).unwrap();
        let from_b = snapshot(&b).unwrap();
        merge_snapshot(&a, &from_b).unwrap();
        merge_snapshot(&b, &from_a).unwrap();
        assert_eq!(load(&a, "first"), load(&b, "second"));
        assert_eq!(snapshot(&a).unwrap(), snapshot(&b).unwrap());

        let task = load(&a, "first").tasks.remove(0);
        assert!(
            (task.status == Status::Done && task.priority == Priority::Normal)
                || (task.status == Status::Todo && task.priority == Priority::High)
        );
        let _ = std::fs::remove_dir_all(a);
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn deletion_tombstones_prevent_stale_snapshot_resurrection() {
        let a = dir();
        let b = dir();
        apply(
            &a,
            "first",
            "human",
            &[Op::Add {
                title: "Delete everywhere".into(),
                owner: None,
                priority: Priority::Normal,
            }],
        )
        .unwrap();
        let stale = snapshot(&a).unwrap();
        merge_snapshot(&b, &stale).unwrap();
        apply(&a, "first", "human", &[
            Op::Done { task: "#1".into() }, Op::Drop { task: "#1".into() },
        ]).unwrap();
        let deletion = snapshot(&a).unwrap();

        assert!(!merge_snapshot(&a, &stale).unwrap());
        assert!(merge_snapshot(&b, &deletion).unwrap());
        assert!(load(&a, "first").tasks.is_empty());
        assert!(load(&b, "second").tasks.is_empty());
        assert!(!merge_snapshot(&b, &stale).unwrap());
        assert_eq!(snapshot(&a).unwrap(), snapshot(&b).unwrap());
        let _ = std::fs::remove_dir_all(a);
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn owner_handles_round_trip_through_different_computer_views() {
        let a = dir();
        let b = dir();
        apply(
            &a,
            "first",
            "gpt",
            &[Op::Take {
                task: "Portable owner".into(),
            }],
        )
        .unwrap();

        let mut from_pc = snapshot(&a).unwrap();
        localize_snapshot(&mut from_pc, "macbook", "pc");
        merge_snapshot(&b, &from_pc).unwrap();
        assert_eq!(load(&b, "second").tasks[0].owner.as_deref(), Some("gpt-pc"));

        let mut from_mac = snapshot(&b).unwrap();
        localize_snapshot(&mut from_mac, "pc", "macbook");
        assert!(!merge_snapshot(&a, &from_mac).unwrap());
        assert_eq!(load(&a, "first").tasks[0].owner.as_deref(), Some("gpt"));
        let _ = std::fs::remove_dir_all(a);
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn empty_task_board_prompt_keeps_the_full_protocol_compact() {
        let prompt = for_prompt(&Board::default(), "gpt", false);
        assert!(prompt.contains("TASK: take <title or #n>"));
        assert!(prompt.contains("TASK: blocked <#n> - <why>"));
        assert!(prompt.contains("TITLE: <text>"));
        assert!(prompt.ends_with("The board is empty."));
        assert!(prompt.chars().count() < 800, "{} prompt characters", prompt.chars().count());
    }

    #[test]
    fn local_task_prompt_keeps_owned_work_and_limits_open_rows() {
        let mut board = Board::default();
        for id in 1..=30 {
            board.tasks.push(Task {
                id,
                title: format!("Assigned task {id}"),
                owner: Some(if id == 30 { "local" } else { "other" }.to_string()),
                status: Status::Doing,
                priority: Priority::Normal,
                effort: Effort::Normal,
                note: None,
                by: "human".into(),
                updated: 0,
            });
        }
        board.tasks[0].status = Status::Blocked;
        let prefix = "\u{00e9}".repeat(160);
        board.tasks[29].note = Some(format!("{prefix}remaining details"));
        let local = for_prompt(&board, "local", true);
        assert_eq!(local.lines().filter(|line| line.starts_with('#')).count(), LOCAL_OPEN_IN_PROMPT);
        assert!(local.contains("#30 [doing"));
        assert!(!local.contains("#1 [blocked"));
        assert!(!local.contains("#29 [doing"));
        assert!(local.contains("22 open tasks omitted"));
        assert!(local.contains("TASK: take #n") && !local.contains("TASK: priority"), "a local model gets the short protocol");
        assert!(for_prompt(&Board::default(), "local", true).chars().count() < 300);
        assert!(local.contains(&format!("{prefix}...")));
        assert!(!local.contains("remaining details"));
        let hosted = for_prompt(&board, "claude", false);
        assert!(hosted.contains("remaining details"));
        assert_eq!(hosted.lines().filter(|line| line.starts_with('#')).count(), 30);
    }

    #[test]
    fn local_fallback_compact_prompt_keeps_a_reserved_task_below_the_normal_cutoff() {
        let mut board = Board::default();
        for id in 1..=30 {
            board.tasks.push(Task {
                id,
                title: format!("Queued task {id}"),
                owner: None,
                status: Status::Todo,
                priority: Priority::Normal,
                effort: Effort::Normal,
                note: None,
                by: "human".into(),
                updated: 0,
            });
        }
        let prompt = for_prompt_excluding_reserved(
            &board,
            "qwenlite",
            true,
            &HashSet::new(),
            &HashSet::from([30]),
        );
        assert!(prompt.contains("#30 [open] Queued task 30"));
        assert_eq!(prompt.lines().filter(|line| line.starts_with('#')).count(), LOCAL_OPEN_IN_PROMPT);
    }

    #[test]
    fn active_and_available_tasks_precede_blockers_in_each_agents_prompt() {
        let mut board = Board::default();
        let setup = task_lines(
            "TASK: take Waiting on credentials\nTASK: blocked #1 - needs approval\nTASK: take Review tests",
        );
        for op in &setup {
            assert!(board.apply("claude", op, 1).is_some());
        }
        assert!(board.apply("gemini", &Op::Take { task: "Write docs".into() }, 2).is_some());
        assert!(board.apply("human", &Op::Add { title: "Check screenshots".into(), owner: None, priority: Priority::Normal }, 3).is_some());

        for (agent, expected) in [("claude", ["#2", "#4", "#1", "#3"]), ("gemini", ["#3", "#4", "#2", "#1"])] {
            for compact in [true, false] {
                let prompt = for_prompt(&board, agent, compact);
                let order: Vec<_> = prompt.lines()
                    .filter(|line| line.starts_with('#'))
                    .filter_map(|line| line.split_whitespace().next())
                    .collect();
                assert_eq!(order, expected);
            }
        }
    }

    #[test]
    fn priority_defaults_for_existing_boards_and_orders_ready_work_in_both_prompts() {
        let mut board: Board = serde_json::from_str(r#"{"tasks":[{"id":1,"title":"Existing task","status":"todo","by":"human","updated":0}],"next":1}"#).unwrap();
        assert_eq!(board.tasks[0].priority, Priority::Normal);
        for op in task_lines("TASK: add Test recovery\nTASK: priority #2 high\nTASK: take Check fixture") {
            assert!(board.apply("claude", &op, 1).is_some());
        }
        let priority = Op::Priority { task: "#3".into(), priority: Priority::Low };
        assert!(board.apply("gemini", &priority, 2).is_none());
        assert!(board.apply("human", &priority, 3).is_some());
        let saved = serde_json::to_string(&board).unwrap();
        assert_eq!(serde_json::from_str::<Board>(&saved).unwrap(), board);
        for compact in [true, false] {
            let prompt = for_prompt(&board, "claude", compact);
            assert!(prompt.contains("[high priority] Test recovery"));
            assert!(prompt.find("#3 [").unwrap() < prompt.find("#2 [").unwrap());
            assert!(prompt.find("#2 [").unwrap() < prompt.find("#1 [").unwrap());
        }
    }

    #[test]
    fn automatic_handoffs_record_workspace_keys_on_first_save_and_recovery() {
        let root = dir();
        let store = crate::store::Store::new(root.join("conversations")).unwrap();
        let d = store.dir();
        let id = store.create("Managed handoff").unwrap().id;
        let work = crate::chat_workspace::ensure(d, &id).unwrap();
        let file = work.parent().unwrap().join("tasks.json");
        let other = store.create("Original chat").unwrap().id;
        apply(d, &other, "claude", &task_lines("TASK: take Review changes")).unwrap();
        let before = load_stored(d).unwrap();
        let expected: Vec<_> = before.records.keys().cloned().collect();
        assert_eq!(expected.len(), 1);
        let key = reassign_unavailable(d, &id, &["claude".into()], &["gpt".into()])
            .unwrap().unwrap();
        let evidence = || serde_json::from_slice::<WorkspaceTasks>(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(evidence().keys, expected);

        // Reproduce an interrupted transfer whose workspace evidence cannot yet be saved.
        save_stored(d, &before).unwrap();
        std::fs::write(&file, b"{").unwrap();
        assert!(reassign_unavailable(d, &id, &[], &[]).is_err());
        assert_eq!(load_checked(d).unwrap(), before.board);
        assert_eq!(std::fs::read(&file).unwrap(), b"{");
        std::fs::remove_file(&file).unwrap();
        assert_eq!(reassign_unavailable(d, &id, &[], &[]).unwrap(), Some(key));
        assert_eq!(evidence().keys, expected);
        assert_eq!(load_checked(d).unwrap().tasks[0].owner.as_deref(), Some("gpt"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn managed_chats_accumulate_only_changed_record_keys_on_the_shared_board() {
        let root = dir();
        let store = crate::store::Store::new(root.join("conversations")).unwrap();
        let d = store.dir();
        let id = store.create("Managed").unwrap().id;
        let other = store.create("Another chat").unwrap().id;
        stage_plan(d, &other, "Unrelated\nTake this\nFinish this", Priority::Normal).unwrap();
        assert!(!root.join("chat-workspaces").join(&other).join("tasks.json").exists());

        let work = crate::chat_workspace::ensure(d, &id).unwrap();
        let file = work.parent().unwrap().join("tasks.json");
        let (receipt, _) = stage_plan(d, &id, "Unrelated\nNew plan", Priority::Normal).unwrap();
        assert_eq!(receipt, PlanReceipt { added: 1, skipped: 1 });
        let (_, held) = apply_with_additions(d, &id, "gpt",
            &task_lines("TASK: take #2\nTASK: done #3\nTASK: add Held task"), Additions::Hold).unwrap();
        assert_eq!(held.count, 1);
        apply(d, &id, "gpt", &task_lines("TASK: done #2\nTASK: add New request")).unwrap();
        let evidence: WorkspaceTasks = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        assert_eq!(evidence.version, 1);
        assert_eq!(evidence.conversation, id);
        let stored = load_stored(d).unwrap();
        assert_eq!(stored.board.tasks.len(), 5);
        let expected: Vec<_> = stored.records.values().filter(|record| record.task.title != "Unrelated")
            .map(|record| record.key.clone()).collect();
        assert_eq!(evidence.keys, expected);
        assert_eq!(load(d, &other), stored.board);
        assert!(!work.join("tasks.json").exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn managed_followups_record_only_accepted_keys_and_fail_closed_on_invalid_evidence() {
        let root = dir();
        let store = crate::store::Store::new(root.join("conversations")).unwrap();
        let d = store.dir();
        let id = store.create("Managed follow-ups").unwrap().id;
        let work = crate::chat_workspace::ensure(d, &id).unwrap();
        let file = work.parent().unwrap().join("tasks.json");
        apply(d, &id, "gpt", &task_lines("TASK: take Review parser")).unwrap();
        let initial = std::fs::read(&file).unwrap();
        let ops = task_lines("TASK: add Cover invalid input\nTASK: add Cover invalid input!\nTASK: done #2");
        let (_, held) = apply_with_additions(d, &id, "gpt", &ops, Additions::FollowUp).unwrap();
        assert_eq!(held.count, 2);
        let stored = load_stored(d).unwrap();
        let expected: Vec<_> = stored.records.keys().cloned().collect();
        let evidence: WorkspaceTasks = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(expected.len(), 2);
        assert_eq!(evidence.keys, expected);
        assert_eq!(stored.board.tasks[1].status, Status::Todo);
        assert!(stored.board.tasks[1].owner.is_none());
        assert_ne!(initial, std::fs::read(&file).unwrap());
        let before = std::fs::read(&file).unwrap();
        let retry = task_lines("TASK: add COVER   INVALID INPUT");
        assert!(apply_with_additions(d, &id, "gpt", &retry, Additions::FollowUp).unwrap().0.is_none());
        assert_eq!(std::fs::read(&file).unwrap(), before);
        std::fs::write(&file, "{").unwrap();
        let next = task_lines("TASK: add Check unicode input");
        assert!(apply_with_additions(d, &id, "gpt", &next, Additions::FollowUp).is_err());
        assert_eq!(load_checked(d).unwrap(), stored.board);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn invalid_chat_task_evidence_is_preserved_and_prevents_a_partial_board_commit() {
        let root = dir();
        let store = crate::store::Store::new(root.join("conversations")).unwrap();
        let d = store.dir();
        let id = store.create("Protected").unwrap().id;
        let work = crate::chat_workspace::ensure(d, &id).unwrap();
        let file = work.parent().unwrap().join("tasks.json");
        stage_plan(d, &id, "Original", Priority::Normal).unwrap();
        let before = load_checked(d).unwrap();
        let missing = "offline:0000000000000001";
        for invalid in [
            "{".to_owned(),
            serde_json::json!({"version":2,"conversation":id,"keys":[missing]}).to_string(),
            serde_json::json!({"version":1,"conversation":"other","keys":[missing]}).to_string(),
            serde_json::json!({"version":1,"conversation":id,"keys":["1"]}).to_string(),
            serde_json::json!({"version":1,"conversation":id,"keys":[missing,missing]}).to_string(),
        ] {
            std::fs::write(&file, &invalid).unwrap();
            assert!(apply(d, &id, "gpt", &task_lines("TASK: take #1")).is_err());
            assert!(stage_plan(d, &id, "New task", Priority::Normal).is_err());
            assert_eq!(std::fs::read_to_string(&file).unwrap(), invalid);
            assert_eq!(load_checked(d).unwrap(), before);
        }
        // A key left by an interrupted commit remains unresolved even after newer work.
        let prior = serde_json::json!({"version":1,"conversation":id,"keys":[missing]});
        std::fs::write(&file, prior.to_string()).unwrap();
        apply(d, &id, "gpt", &task_lines("TASK: done #1")).unwrap();
        let evidence: WorkspaceTasks = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(evidence.keys.len(), 2);
        assert!(evidence.keys.iter().any(|key| key == missing));
        let other = root.join("outside.json");
        std::fs::hard_link(&file, &other).unwrap();
        assert!(stage_plan(d, &id, "Another task", Priority::Normal).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), std::fs::read(&other).unwrap());
        assert_eq!(load_checked(d).unwrap().tasks.len(), 1);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn staging_a_plan_is_repeatable_and_keeps_tasks_unassigned() {
        let root = std::env::temp_dir().join(format!("consilium-plan-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let text = "1. Verify transport\r\n- [ ] Review tests\r\n\r\n* verify transport\r\n3) Write notes";
        let (first, note) = stage_plan(&root, "c1", text, Priority::High).unwrap();
        assert_eq!(first, PlanReceipt { added: 3, skipped: 1 });
        let note = note.unwrap();
        assert!(note.contains("staged 3 unassigned"));
        assert!(!note.contains("Verify transport"));
        let board = load(&root, "c1");
        assert_eq!(board.tasks.iter().map(|task| task.title.as_str()).collect::<Vec<_>>(),
            ["Verify transport", "Review tests", "Write notes"]);
        assert!(board.tasks.iter().all(|task| task.priority == Priority::High && task.status == Status::Todo && task.owner.is_none()));
        let (repeat, note) = stage_plan(&root, "c1", text, Priority::Low).unwrap();
        assert_eq!(repeat, PlanReceipt { added: 0, skipped: 4 });
        assert!(note.is_none());
        assert_eq!(load(&root, "c1"), board);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn staging_batches_keep_every_unfinished_task_beyond_one_packet() {
        let root = std::env::temp_dir().join(format!("consilium-plan-limit-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let range = |start, count| (start..start + count).map(|idx| format!("Task {idx}\n")).collect::<String>();
        let oversized = range(0, MAX_PLAN_TASKS + 1);
        assert!(stage_plan(&root, "c1", &oversized, Priority::Normal).unwrap_err().contains("100 tasks"));
        for start in [0, MAX_PLAN_TASKS] {
            stage_plan(&root, "c1", &range(start, MAX_PLAN_TASKS), Priority::Normal).unwrap();
        }
        let board = load(&root, "c1");
        assert_eq!(board.tasks.len(), MAX_TASKS);
        let (receipt, _) = stage_plan(&root, "c1", "Task 0\nExtra task", Priority::Normal).unwrap();
        assert_eq!(receipt, PlanReceipt { added: 1, skipped: 1 });
        let grown = load(&root, "c1");
        assert_eq!(grown.tasks.len(), MAX_TASKS + 1);
        assert_eq!(&grown.tasks[..MAX_TASKS], board.tasks.as_slice());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn exhausted_owners_work_is_balanced_across_ready_ais() {
        let d = dir();
        let task = |id, owner: &str, status, priority| Task {
            id,
            title: format!("Task {id}"),
            owner: Some(owner.into()),
            status,
            priority,
            effort: Effort::Normal,
            note: (status == Status::Blocked).then(|| "external dependency".into()),
            by: owner.into(),
            updated: id as u64,
        };
        let original = Board {
            tasks: vec![
                task(1, "claude", Status::Doing, Priority::High),
                task(2, "claude", Status::Doing, Priority::Normal),
                task(3, "claude", Status::Todo, Priority::Normal),
                task(4, "claude", Status::Blocked, Priority::Normal),
                task(5, "claude", Status::Done, Priority::Normal),
                task(6, "gpt", Status::Doing, Priority::Normal),
            ],
            next: 7,
        };
        replace(&d, "c", &original).unwrap();
        let transfer_key = reassign_unavailable(
            &d,
            "c",
            &["claude".into()],
            &["gpt".into(), "gemini".into()],
        )
        .unwrap()
        .expect("active work is reassigned");
        let note = transfer_key
            .with_pending(&d, "c", |text| Ok(text.to_owned()))
            .unwrap()
            .expect("the transfer must have a pending receipt");
        let reassigned = load(&d, "c");
        let owners: Vec<_> = reassigned.tasks.iter().map(|task| task.owner.as_deref()).collect();
        assert_eq!(owners, vec![
            Some("gemini"),
            Some("gpt"),
            Some("gemini"),
            Some("gpt"),
            Some("claude"),
            Some("gpt"),
        ]);
        assert!(note.contains("reassigned #1 Task 1 from Claude to Gemini"), "{note}");
        assert!(note.contains("reassigned #2 Task 2 from Claude to ChatGPT"), "{note}");
        assert!(note.contains("reassigned #4 Task 4 from Claude to ChatGPT"), "{note}");
        assert_eq!(reassigned.tasks[3].status, Status::Blocked);
        assert_eq!(reassigned.tasks[3].note.as_deref(), Some("external dependency"));
        assert_eq!(reassigned.tasks[4].status, Status::Done);
        assert_eq!(
            reassign_unavailable(
                &d,
                "c",
                &[],
                &[],
            )
            .unwrap()
            .as_ref(),
            Some(&transfer_key),
            "a retry finishes the saved publication even after ownership changed",
        );
        acknowledge_reassignment(&d, "c", &transfer_key).unwrap();
        assert!(reassign_unavailable(
            &d,
            "c",
            &["claude".into()],
            &["gpt".into(), "gemini".into()],
        )
        .unwrap()
        .is_none(), "a repeated failover is idempotent");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn checkpoint_survives_collision_before_transfer() {
        check_checkpoint_after_collision(false);
    }

    #[test]
    fn fresh_checkpoint_after_renumbering_survives_later_relabel() {
        check_checkpoint_after_collision(true);
    }

    fn check_checkpoint_after_collision(fresh_dispatch: bool) {
        let a = dir();
        let b = dir();

        let prepare = |d: &std::path::Path, title: &str| {
            apply(
                d,
                "c",
                "human",
                &[Op::Add {
                    title: title.into(),
                    owner: Some("claude".into()),
                    priority: Priority::Normal,
                }],
            )
            .unwrap();

            let issued = handoff::load_dispatch(d).unwrap();
            let binding = handoff::issued_binding(&issued.bindings[&1], 1);
            let event: crate::store::Event = serde_json::from_value(
                serde_json::json!({
                    "id": uuid::Uuid::new_v4().to_string(),
                    "seq": 1, "ts": 1, "conversation": "c",
                    "sender": "claude", "kind": "message", "to": [],
                    "text": format!(
                        "HANDOFF #1\nTask binding: {binding}\nRemaining steps: Resume original work\nEND HANDOFF"
                    ),
                    "via": null, "source_event": null,
                }),
            )
            .unwrap();
            (issued.keys[&1].clone(), event)
        };

        let (key_a, event_a) = prepare(&a, "Offline A");
        let (key_b, event_b) = prepare(&b, "Offline B");
        assert_ne!(key_a, key_b);

        let from_a = snapshot(&a).unwrap();
        let from_b = snapshot(&b).unwrap();
        assert!(merge_snapshot(&a, &from_b).unwrap());
        assert!(merge_snapshot(&b, &from_a).unwrap());

        let merged = load_dispatch_snapshot(&a).unwrap();
        assert_eq!(load_dispatch_snapshot(&b).unwrap(), merged);
        let (_, keys) = merged;

        // Use the replica whose original #1 has become #2.
        let (d, original) = if keys[&2] == key_a {
            assert_eq!(keys[&1], key_b);
            (&a, event_a)
        } else {
            assert_eq!(keys[&2], key_b);
            assert_eq!(keys[&1], key_a);
            (&b, event_b)
        };

        // A later packet cannot reuse the old dispatch token
        // under a number for which that token was never issued.
        let mut relabelled = original.clone();
        relabelled.id = uuid::Uuid::new_v4().to_string();
        relabelled.seq = 2;
        relabelled.ts = 2;
        relabelled.text = original
            .text
            .replacen("HANDOFF #1\n", "HANDOFF #2\n", 1)
            .replace("Resume original work", "Unrelated packet");
        let mut events = vec![original];
        let expected_steps = if fresh_dispatch {
            let current = handoff::load_dispatch(d).unwrap();
            assert_eq!(current.keys, keys);
            let assignment = &current.bindings[&2];
            let binding = handoff::issued_binding(assignment, 2);
            let prior = handoff::issued_binding(assignment, 1);
            assert_ne!(binding, prior);
            assert!(events[0].text.contains(&format!("Task binding: {prior}\n")));
            let mut fresh = events[0].clone();
            fresh.id = uuid::Uuid::new_v4().to_string();
            fresh.seq = 2;
            fresh.ts = 2;
            fresh.text = format!(
                "HANDOFF #2\nTask binding: {binding}\nRemaining steps: Resume newer work\nEND HANDOFF"
            );
            events.push(fresh);
            relabelled.seq = 3;
            relabelled.ts = 3;
            "Resume newer work"
        } else {
            "Resume original work"
        };
        events.push(relabelled);

        let receipt = reassign_with_capacity(
            d,
            "c",
            &["claude".into()],
            &["gpt".into()],
            &Default::default(),
            Some(&events),
        )
        .unwrap()
        .expect("transfer after reconciliation");

        acknowledge_reassignment(d, "c", &receipt).unwrap();
        assert!(!has_pending_reassignment(d, "c"));

        let restored = handoff::load_dispatch(d).unwrap();
        assert_eq!(restored.keys, keys);
        let reserved = std::collections::HashSet::from([1, 2]);
        let refs = handoff::owned(
            &restored.board,
            "gpt",
            &reserved,
            &restored.keys,
            &restored.bindings,
            &restored.incoming,
        );

        assert!(!refs.contains_key(&1));
        assert!(handoff::for_granted(&refs, &[1], &events).is_empty());
        let context = handoff::for_granted(&refs, &[2], &events);
        assert!(context.contains("Handoff #2 from claude"));
        assert!(context.contains(&format!("Remaining steps: {expected_steps}")));
        if fresh_dispatch {
            assert!(!context.contains("Resume original work"));
        }
        assert!(!context.contains("Unrelated packet"));
        assert_eq!(context.matches("Remaining steps:").count(), 1);

        std::fs::remove_dir_all(a).unwrap();
        std::fs::remove_dir_all(b).unwrap();
    }

    #[test]
    fn pending_reassignment_survives_real_replica_collision() {
        let a = dir();
        let b = dir();

        // Both replicas independently create #1 and persist a real
        // transfer before learning about the other replica.
        let mut offline_checkpoints = Vec::new();
        let mut prepare = |d: &std::path::Path, title: &str, target: &str| {
            apply(
                d,
                "c",
                "human",
                &[Op::Add {
                    title: title.into(),
                    owner: Some("claude".into()),
                    priority: Priority::Normal,
                }],
            )
            .unwrap();

            let (_, original_keys) = load_dispatch_snapshot(d).unwrap();
            let outgoing_dispatch = handoff::load_dispatch(d).unwrap();
            assert_eq!(outgoing_dispatch.keys, original_keys);
            let binding = outgoing_dispatch.bindings[&1].clone();
            let issued_token = handoff::issued_binding(&binding, 1);
            let event: crate::store::Event = serde_json::from_value(serde_json::json!({
                "id": format!("offline-{target}"),
                "seq": 1, "ts": 1, "conversation": "c",
                "sender": "claude", "kind": "message", "to": [],
                "text": format!(
                    "HANDOFF #1\nTask binding: {issued_token}\nRemaining steps: Resume {target}\nEND HANDOFF"
                ),
                "via": null, "source_event": null,
            }))
            .unwrap();
            let saved = handoff::references(
                std::slice::from_ref(&event),
                "c",
                &["claude".into()],
            )
            .latest("claude", &binding)
            .expect("the original owner supplied a bound checkpoint");

            let transfer = reassign_with_capacity(
                d,
                "c",
                &["claude".into()],
                &[target.into()],
                &Default::default(),
                Some(std::slice::from_ref(&event)),
            )
            .unwrap()
            .expect("offline reassignment must create a receipt");

            let (board, keys) = load_dispatch_snapshot(d).unwrap();
            assert_eq!(board.tasks.len(), 1);
            let task = board.tasks.into_iter().next().unwrap();
            assert_eq!(task.id, 1);
            assert_eq!(task.owner.as_deref(), Some(target));
            let pending = load_pending_reassignment(d, "c").unwrap().unwrap();
            offline_checkpoints.push(event);
            assert!(pending.receipt_id.is_some());
            assert_eq!(pending.changes.len(), 1);
            assert_eq!(task.note.as_ref(), Some(&saved));
            assert_eq!(pending.changes[0].note.as_ref(), Some(&saved));
            assert_eq!(pending.publication_key(), transfer);
            assert_eq!(pending.changes[0].task, 1);
            assert_eq!(pending.changes[0].task_key.as_ref(), Some(&keys[&1]));
            (keys[&1].clone(), task, transfer)
        };

        let (key_a, task_a, transfer_a) =
            prepare(&a, "Offline task from replica A", "gpt");
        let (key_b, task_b, transfer_b) =
            prepare(&b, "Offline task from replica B", "gemini");
        assert_ne!(key_a, key_b);
        assert_ne!(task_a.note, task_b.note);

        let from_a = snapshot(&a).unwrap();
        let from_b = snapshot(&b).unwrap();
        assert!(merge_snapshot(&a, &from_b).unwrap());
        assert!(merge_snapshot(&b, &from_a).unwrap());

        let merged = load_dispatch_snapshot(&a).unwrap();
        assert_eq!(load_dispatch_snapshot(&b).unwrap(), merged);
        let (board, keys) = &merged;
        assert_eq!(board.tasks.len(), 2);

        // Select the renumbered replica without assuming UUID ordering.
        let (d, mut moved, untouched, original, unrelated) = if keys[&2] == key_a {
            assert_eq!(keys[&1], key_b);
            (&a, task_a, task_b, transfer_a, transfer_b)
        } else {
            assert_eq!(keys[&2], key_b);
            assert_eq!(keys[&1], key_a);
            (&b, task_b, task_a, transfer_b, transfer_a)
        };

        moved.id = 2;
        assert_eq!(board.tasks.iter().find(|t| t.id == 2), Some(&moved));
        assert_eq!(board.tasks.iter().find(|t| t.id == 1), Some(&untouched));

        // The merged board has renumbered the task while the durable
        // receipt still identifies its original display number.
        let before_receipt = load_pending_reassignment(d, "c").unwrap().unwrap();
        assert_eq!(before_receipt.changes.len(), 1);
        assert_eq!(before_receipt.changes[0].task, 1);
        assert_eq!(before_receipt.changes[0].task_key.as_ref(), Some(&keys[&2]));
        assert_eq!(before_receipt.changes[0].note, moved.note);
        assert_eq!(before_receipt.publication_key(), original);
        assert!(before_receipt.note.contains("reassigned #1 "));
        assert_ne!(keys[&1], keys[&2]);

        let replacement_bytes = serde_json::to_vec(
            board.tasks.iter().find(|task| task.id == 1).unwrap(),
        )
        .unwrap();

        let current = reassign_unavailable(d, "c", &[], &[])
            .unwrap()
            .expect("renumbering must retain the pending transfer");
        let corrected = load_pending_reassignment(d, "c").unwrap().unwrap();
        assert_eq!(current, original);
        assert_eq!(corrected.publication_key(), current);
        assert_eq!(corrected.changes.len(), 1);
        assert_eq!(corrected.changes[0].task, 2);
        assert_eq!(corrected.changes[0].task_key.as_ref(), Some(&keys[&2]));
        assert!(corrected.note.contains("#2"));
        let change = &corrected.changes[0];
        assert_eq!(change.from, "claude");
        assert_eq!(Some(change.to.as_str()), moved.owner.as_deref());
        assert_eq!(change.status, moved.status);
        assert_eq!(change.updated, moved.updated);
        assert_eq!(change.note, moved.note);
        assert_ne!(change.note, untouched.note);
        let replay_text = current
            .with_pending(d, "c", |text| Ok(text.to_owned()))
            .unwrap();
        assert_eq!(replay_text.as_ref(), Some(&corrected.note));

        let recovered = load_dispatch_snapshot(d).unwrap();
        assert_eq!(recovered, merged);
        let (replayed_board, replayed_keys) = &recovered;
        let replacement = replayed_board.tasks.iter().find(|task| task.id == 1).unwrap();
        assert_eq!(serde_json::to_vec(replacement).unwrap(), replacement_bytes);
        assert_eq!(replayed_keys[&1], keys[&1]);
        assert_eq!(replayed_keys[&2], keys[&2]);

        let recovered_task = replayed_board.tasks.iter().find(|task| task.id == 2).unwrap();
        assert_eq!(recovered_task.owner, moved.owner);
        assert_eq!(recovered_task.note, moved.note);
        assert!(recovered_task.note.is_some());
        assert_ne!(recovered_task.note, replacement.note);
        assert_eq!(corrected.publication_key(), before_receipt.publication_key());

        // Exercise the engine's checkpoint lookup with both replica events.
        let recipient = recovered_task.owner.as_deref().unwrap();
        let reserved = std::collections::HashSet::from([2]);
        let replayed_dispatch = handoff::load_dispatch(d).unwrap();
        assert_eq!(&replayed_dispatch.board, replayed_board);
        assert_eq!(&replayed_dispatch.keys, replayed_keys);
        let refs = handoff::owned(
            &replayed_dispatch.board,
            recipient,
            &reserved,
            &replayed_dispatch.keys,
            &replayed_dispatch.bindings,
            &replayed_dispatch.incoming,
        );
        assert!(refs.contains_key(&2), "the recovered reservation must retain its checkpoint");
        assert_eq!(offline_checkpoints.len(), 2);
        assert!(handoff::for_granted(&refs, &[1], &offline_checkpoints).is_empty());

        let context = handoff::for_granted(&refs, &[2], &offline_checkpoints);
        assert!(context.contains("Handoff #2 from claude"));
        assert!(context.contains(&format!("Remaining steps: Resume {recipient}")));
        assert_eq!(context.matches("Remaining steps: Resume ").count(), 1);
        assert!(!context.contains("Handoff #1 from claude"));

        let path = reassignment_path(d, "c");
        let durable = std::fs::read(&path).unwrap();
        assert!(acknowledge_reassignment(d, "c", &unrelated).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), durable);

        for _ in 0..2 {
            assert_eq!(
                reassign_unavailable(d, "c", &[], &[]).unwrap().as_ref(),
                Some(&current)
            );
            assert_eq!(std::fs::read(&path).unwrap(), durable);
            assert_eq!(load_dispatch_snapshot(d).unwrap(), merged);
        }

        acknowledge_reassignment(d, "c", &current).unwrap();
        assert!(!has_pending_reassignment(d, "c"));

        // Create a genuine successor and reject the preceding worker.
        let successor = reassign_unavailable(
            d,
            "c",
            &[moved.owner.clone().unwrap()],
            &["claude".into()],
        )
        .unwrap()
        .expect("a later transfer must have its own receipt");
        assert_ne!(successor, current);
        let successor_bytes = std::fs::read(&path).unwrap();
        let stale: Result<Option<String>, _> = current.with_pending(d, "c", |_| {
            panic!("a superseded worker reached the publication callback")
        });
        assert!(stale.is_err(), "a superseded publication key must be rejected");
        assert_eq!(std::fs::read(&path).unwrap(), successor_bytes);
        let retained = load_pending_reassignment(d, "c").unwrap().unwrap();
        assert_eq!(retained.publication_key(), successor);
        assert_eq!(
            successor.with_pending(d, "c", |text| Ok(text.to_owned())).unwrap(),
            Some(retained.note)
        );
        assert!(acknowledge_reassignment(d, "c", &current).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), successor_bytes);
        acknowledge_reassignment(d, "c", &successor).unwrap();
        assert!(!has_pending_reassignment(d, "c"));

        std::fs::remove_dir_all(a).unwrap();
        std::fs::remove_dir_all(b).unwrap();
    }

    #[test]
    fn pending_reassignment_replay_follows_stable_identity_after_number_collision() {
        let d = dir();
        let task = |id| Task {
            id,
            title: format!("Task {id}"),
            owner: Some("claude".into()),
            status: Status::Doing,
            priority: Priority::Normal,
            effort: Effort::Normal,
            note: None,
            by: "claude".into(),
            updated: 1,
        };
        replace(&d, "c", &Board { tasks: vec![task(1), task(2)], next: 3 }).unwrap();
        let dispatch = crate::tasks::handoff::load_dispatch(&d).unwrap();
        let keys = dispatch.keys;
        // A saved receipt still names the old display number. Reconciliation
        // has moved its record to #2 and a different record now occupies #1.
        let pending = PendingReassignment {
            receipt_id: Some(uuid::Uuid::new_v4().to_string()),
            note: "Tasks: fixture reassignment".into(),
            changes: vec![ReassignmentChange {
                source_binding: Some(dispatch.bindings[&2].clone()),
                source_revision: Some(source_revision(&d, 2)),
                recipient_binding: None,
                task: 1,
                task_key: Some(keys[&2].clone()),
                from: "claude".into(),
                to: "gpt".into(),
                status: Status::Doing,
                note: None,
                updated: 2,
            }],
        };
        // Older receipts omit task_key when serialized. Neither an unbound
        // receipt nor a mixed batch may move tasks or publish a stale note.
        let mut legacy = pending.clone();
        legacy.receipt_id = None;
        legacy.changes[0].task_key = None;
        let mut mixed = legacy.clone();
        let mut valid = pending.changes[0].clone();
        valid.task = 2;
        mixed.changes.insert(0, valid);
        let mut empty = pending.clone();
        empty.changes.clear();
        let before = load_dispatch_snapshot(&d).unwrap();
        let path = reassignment_path(&d, "c");

        let mut unbound_source = pending.clone();
        unbound_source.changes[0].source_binding = None;
        let mut unversioned = pending.clone();
        unversioned.changes[0].source_revision = None;
        for receipt in [empty, legacy, mixed, unbound_source, unversioned] {
            save_pending_reassignment(&d, "c", &receipt).unwrap();
            let saved = std::fs::read(&path).unwrap();
            for _ in 0..2 {
                let error = reassign_unavailable(&d, "c", &[], &[])
                    .expect_err("invalid receipt must require review");
                assert!(error.contains("manual review"), "{error}");
                assert_eq!(load_dispatch_snapshot(&d).unwrap(), before);
                assert_eq!(std::fs::read(&path).unwrap(), saved);
            }
        }

        save_pending_reassignment(&d, "c", &pending).unwrap();
        let transfer_key = reassign_unavailable(&d, "c", &[], &[])
            .unwrap()
            .expect("recover the renumbered task");
        let receipt = transfer_key
            .with_pending(&d, "c", |text| Ok(text.to_owned()))
            .unwrap()
            .expect("the transfer must have a pending receipt");
        let recovered = load_pending_reassignment(&d, "c").unwrap().unwrap();
        assert_eq!(recovered.receipt_id, pending.receipt_id);
        assert!(recovered.receipt_id.is_some());
        let (after, current_keys) = load_dispatch_snapshot(&d).unwrap();
        assert_eq!(current_keys, keys);
        assert_eq!(
            after.tasks.iter().find(|task| task.id == 1),
            before.0.tasks.iter().find(|task| task.id == 1)
        );
        let moved = after.tasks.iter().find(|task| task.id == 2).unwrap();
        assert_eq!(moved.owner.as_deref(), Some("gpt"));
        assert_eq!(
            receipt,
            format!(
                "Tasks: Consilium reassigned #2 Task 2 from {} to {} because the previous owner is unavailable. {}",
                name("claude"),
                name("gpt"),
                after.progress()
            )
        );

        let corrected = load_pending_reassignment(&d, "c").unwrap().unwrap();
        assert_eq!(corrected.changes.len(), 1);
        assert_eq!(corrected.changes[0].task, 2);
        assert_eq!(corrected.changes[0].task_key.as_ref(), Some(&keys[&2]));
        assert_eq!(corrected.note, receipt);
        let durable = std::fs::read(&path).unwrap();
        // Renumbering preserves the transfer identity.
        assert_eq!(pending.publication_key(), transfer_key);
        // Matching text alone cannot acknowledge a marked receipt.
        let mut unmarked = load_pending_reassignment(&d, "c").unwrap().unwrap();
        unmarked.receipt_id = None;
        assert!(acknowledge_reassignment(&d, "c", &unmarked.publication_key()).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), durable);

        for _ in 0..2 {
            assert_eq!(
                reassign_unavailable(&d, "c", &[], &[]).unwrap().as_ref(),
                Some(&transfer_key)
            );
            assert_eq!(load_dispatch_snapshot(&d).unwrap().0, after);
            assert_eq!(std::fs::read(&path).unwrap(), durable);
        }

        // A separate planning operation changes the progress summary
        // while this transfer is waiting for acknowledgement.
        let (added, _) = stage_plan(
            &d,
            "c",
            "Unrelated task during receipt recovery",
            Priority::Normal,
        )
        .unwrap();
        assert_eq!(added.added, 1);
        let advanced = load_dispatch_snapshot(&d).unwrap();
        assert_ne!(advanced.0.progress(), after.progress());
        for _ in 0..2 {
            let replay = reassign_unavailable(&d, "c", &[], &[]).unwrap();
            assert_eq!(replay.as_ref(), Some(&transfer_key));
            assert_eq!(load_dispatch_snapshot(&d).unwrap(), advanced);
            assert_eq!(std::fs::read(&path).unwrap(), durable);
        }

        let mut successor = load_pending_reassignment(&d, "c").unwrap().unwrap();
        assert_eq!(successor.note, receipt);
        let prior_id = successor.receipt_id.clone().unwrap();
        acknowledge_reassignment(&d, "c", &transfer_key).unwrap();
        assert!(!has_pending_reassignment(&d, "c"));

        // Another worker completes the first transfer. A later transfer
        // has identical wording but a different durable identity.
        let next_id = uuid::Uuid::new_v4().to_string();
        assert_ne!(next_id, prior_id);
        successor.receipt_id = Some(next_id);
        save_pending_reassignment(&d, "c", &successor).unwrap();
        assert!(
            acknowledge_reassignment(&d, "c", &transfer_key).is_err(),
            "a stale worker must not acknowledge a newer receipt"
        );
        let retained = load_pending_reassignment(&d, "c").unwrap().unwrap();
        assert_eq!(retained.receipt_id, successor.receipt_id);
        assert_eq!(retained.note, successor.note);
        let latest = reassign_unavailable(&d, "c", &[], &[])
            .unwrap()
            .expect("newer transfer must remain recoverable");
        acknowledge_reassignment(&d, "c", &latest).unwrap();
        assert!(!has_pending_reassignment(&d, "c"));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn exhausted_work_stays_owned_until_another_ai_is_ready() {
        let d = dir();
        let original = Board {
            tasks: vec![Task {
                id: 1,
                title: "Keep going".into(),
                owner: Some("gpt".into()),
                status: Status::Doing,
                priority: Priority::Normal,
                effort: Effort::Normal,
                note: None,
                by: "gpt".into(),
                updated: 1,
            }],
            next: 2,
        };
        replace(&d, "c", &original).unwrap();
        assert!(reassign_unavailable(&d, "c", &["gpt".into()], &[]).unwrap().is_none());
        assert!(reassign_unavailable(&d, "c", &["gpt".into()], &["gpt".into()]).unwrap().is_none());
        assert_eq!(load(&d, "c"), original);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn owners_are_named_as_seen_from_each_computer() {
        let mut b = Board::default();
        let now = 1;
        b.apply("claude", &Op::Take { task: "Fix helper".into() }, now);
        b.apply("gemini-lukes-mbp", &Op::Take { task: "Shared board".into() }, now);
        b.apply("claude", &Op::Hand { task: "#1".into(), to: "@gpt-lukes-mbp".into() }, now);
        let mut copy = b.clone();
        localize(&mut copy, "lukes-mbp", Some("msi-agent47"));
        let owners: Vec<_> = copy.tasks.iter().map(|t| t.owner.clone().unwrap()).collect();
        assert_eq!(owners, vec!["gpt", "gemini"]);
        assert_eq!(copy.tasks[0].by, "claude-msi-agent47");
        assert_eq!(name("gemini-lukes-mbp"), "Gemini (lukes-mbp)");
    }

    #[test]
    fn numbered_blockers_keep_separators_inside_the_reason() {
        for sep in [" - ", " -- ", " — ", ": ", " because "] {
            let reason = "cargo test -- --nocapture — failed: check #1 - missing file";
            let arg = format!("#2{sep}{reason}");
            assert_eq!(split_reason(&arg), ("#2".into(), Some(reason.into())), "{arg}");
        }
        // A title can itself contain a colon or a hyphen.
        assert_eq!(split_reason("UI: editor - selection — needs review"),
            ("UI: editor - selection".into(), Some("needs review".into())));
    }

    #[test]
    fn checked_handoff_saves_the_same_recipient_as_the_mention() {
        let d = dir();
        let who = "qwen";
        apply(&d, "chat", who, &task_lines("TASK: take Review docs\nTASK: take Repair parser")).unwrap();
        let snapshot = handoff::load_dispatch(&d).unwrap();
        let guard = CheckHandoff::Reserved {
            id: 2, binding: handoff::issued_binding(&snapshot.bindings[&2], 2),
        };
        let ops = task_lines("TASK: hand #1 to @claude\nTASK: hand #2 to @ChatGPT");
        let (change, held) = apply_reply(&d, "chat", who, &ops, Additions::Hold, Some(&guard)).unwrap();
        let board = load(&d, "chat");
        assert_eq!(held.count, 0);
        assert_eq!(board.tasks[0], snapshot.board.tasks[0]);
        let mentioned = crate::prompt::mentioned_agents("@ChatGPT");
        assert_eq!(mentioned, ["gpt"]);
        assert_eq!(change.checked_recipient.as_ref(), mentioned.first());
        assert_eq!(board.tasks[1].owner, change.checked_recipient);
        let (retry, held) = apply_reply(&d, "chat", who, &ops, Additions::Hold, Some(&guard)).unwrap();
        assert!(retry.checked_recipient.is_none() && held.count == 1);
        assert_eq!(load(&d, "chat").tasks, board.tasks);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn handoff_mentions_use_original_handles_even_when_owner_ids_differ() {
        let text = "TASK: hand #1 to @ChatGPT\n```text\nTASK: give #2 to @claude\n```\nTASK: handoff #3 to @ChatGPT-Desk";
        assert_eq!(handoff_targets(text).collect::<Vec<_>>(), ["@ChatGPT", "@ChatGPT-Desk"]);
        assert_eq!(task_lines(text), task_lines("TASK: hand #1 to @gpt\nTASK: hand #3 to @gpt-desk"));
    }

    #[test]
    fn handoff_aliases_keep_the_linked_computer_and_leave_unknown_handles_alone() {
        let mut b = Board::default();
        b.apply("claude", &Op::Take { task: "Check linked build".into() }, 1);
        let hand = |to: &str| task_lines(&format!("TASK: hand #1 to {to}")).remove(0);
        b.apply("claude", &hand("@ChatGPT-other-host"), 2).unwrap();
        assert_eq!(b.tasks[0].owner.as_deref(), Some("gpt-other-host"));
        localize(&mut b, "other-host", Some("here"));
        assert_eq!(b.tasks[0].owner.as_deref(), Some("gpt"));
        b.apply("gpt", &hand("@externalmodel-other-host"), 3).unwrap();
        assert_eq!(b.tasks[0].owner.as_deref(), Some("externalmodel-other-host"));
    }

    #[test]
    fn failed_check_without_cloud_blocks_only_the_reserved_row_with_the_full_reason() {
        let d = dir();
        let who = "qwen";
        apply(&d, "chat", who, &task_lines("TASK: take Review docs\nTASK: take Repair parser")).unwrap();
        let snapshot = handoff::load_dispatch(&d).unwrap();
        let guard = CheckHandoff::Reserved {
            id: 2, binding: handoff::issued_binding(&snapshot.bindings[&2], 2),
        };
        let failed = crate::local_focus::check_gave_up("cargo test -- --nocapture", 3, "missing file", Some(2));
        let reply = crate::local_focus::hand_over(&failed, who, &snapshot.board, None, true, Some(&guard)).unwrap();
        let (change, held) = apply_reply(&d, "chat", who, &task_lines(&reply), Additions::Hold, Some(&guard)).unwrap();
        assert!(change.note.is_some() && held.count == 0, "{reply}");
        assert!(change.checked_recipient.is_none());
        let board = load(&d, "chat");
        assert_eq!(board.tasks.len(), 2);
        assert_eq!(board.tasks[0], snapshot.board.tasks[0]);
        assert_eq!(board.tasks[1].status, Status::Blocked);
        assert_eq!(board.tasks[1].note.as_deref(),
            Some("beyond a local model: `cargo test -- --nocapture` fails 3 times: missing file"));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn fenced_examples_cannot_change_ownership_or_rename_the_chat() {
        let mut board = Board::default();
        board.apply("claude", &Op::Take { task: "Review the guide".into() }, 1).unwrap();
        let original = board.clone();
        for example in [
            "~~~text\r\nTASK: hand #1 to @gpt\r\nTITLE: example\r\n~~~",
            "````markdown\n```\nTASK: hand #1 to @gpt\nTITLE: example\n````",
            "```text\n```not-a-close\nTASK: hand #1 to @gpt\nTITLE: example\n```",
            "~~~~\n~~~\nTASK: hand #1 to @gpt\nTITLE: example\n~~~~~",
        ] {
            for op in task_lines(example) {
                board.apply("claude", &op, 2);
            }
            assert_eq!(board, original, "{example}");
            assert_eq!(title_line(example), None, "{example}");
            assert!(handoff_targets(example).next().is_none(), "{example}");
            let reply = format!("{example}\nTITLE: actual\nTASK: give #1 to @gemini");
            assert_eq!(title_line(&reply).as_deref(), Some("actual"));
            assert_eq!(handoff_targets(&reply).collect::<Vec<_>>(), ["@gemini"]);
            assert_eq!(task_lines(&reply), task_lines("TASK: give #1 to @gemini"));
        }
    }

    #[test]
    fn unfinished_examples_and_mixed_command_markers_keep_task_lines_inert() {
        for reply in [
            "~~~\nTASK: done #1",
            "````\n~~~\nTASK: done #1\n```\nTASK: done #2",
            "~~~\n```bash\n~~~\nTASK: done #1\n```",
            "```bash\n````\nTASK: done #1\n```",
            "~~~\n```mcp\n~~~\nTASK: done #1\n```",
        ] {
            assert!(task_lines(reply).is_empty(), "{reply}");
        }
    }

    #[test]
    fn reads_task_lines_and_skips_code_blocks() {
        let ops = task_lines(
            "正在处理。\nTASK: take Signal relay\ntask: done #2\nTASK: blocked #3 - needs disk space\nTASK: hand #4 to @gemini\n```text\nTASK: take example\n```\nTASK: nonsense here",
        );
        assert_eq!(
            ops,
            vec![
                Op::Take {
                    task: "Signal relay".into()
                },
                Op::Done { task: "#2".into() },
                Op::Block {
                    task: "#3".into(),
                    note: Some("needs disk space".into())
                },
                Op::Hand {
                    task: "#4".into(),
                    to: "@gemini".into()
                },
            ]
        );
    }

    #[test]
    fn title_parser_accepts_unicode_replies() {
        assert_eq!(title_line("✅ 已验证所有测试"), None);
        assert_eq!(title_line("✅ 已验证所有测试\ntitle: 项目进度"), Some("项目进度".into()));
    }

    #[test]
    fn task_title_cleaning_is_idempotent_at_the_character_limit() {
        let prefix = "界".repeat(MAX_TITLE - 1);
        for suffix in [" next word", "`next word", "\t\nnext word"] {
            let title = clean(&format!("{prefix}{suffix}")).unwrap();
            assert_eq!(title, prefix);
            assert_eq!(clean(&title).as_ref(), Some(&title));
        }
    }

    #[test]
    fn a_second_agent_cannot_take_an_owned_task_without_a_handoff() {
        let mut board = Board::default();
        let take = Op::Take { task: "Review map".into() };
        assert!(board.apply("claude", &take, 1).is_some());
        assert!(board.apply("gemini", &take, 2).is_none());
        assert!(board.apply("claude", &Op::Block { task: "#1".into(), note: Some("Waiting for data".into()) }, 3).is_some());
        assert!(board.apply("gemini", &take, 4).is_none());
        assert_eq!(board.tasks[0].owner.as_deref(), Some("claude"));
        let handoff = Op::Hand { task: "#1".into(), to: "gemini".into() };
        assert!(board.apply("gemini", &handoff, 5).is_none());
        assert!(board.apply("claude", &handoff, 6).is_some());
        assert_eq!(board.tasks[0].owner.as_deref(), Some("gemini"));
        assert_eq!(board.tasks[0].status, Status::Doing);
    }

    #[test]
    fn task_changes_require_the_owner_or_human() {
        let mut board = Board::default();
        assert!(board.apply("claude-win", &Op::Take { task: "Review map".into() }, 1).is_some());
        let initial = board.clone();
        let changes = task_lines(
            "TASK: done #1\nTASK: blocked #1 - waiting\nTASK: reopen #1\nTASK: drop #1",
        );
        for op in &changes {
            assert!(board.apply("claude-mac", op, 2).is_none());
            assert_eq!(board, initial);
        }
        assert!(board.apply("claude-win", &changes[0], 3).is_some());
        assert!(board.apply("claude-mac", &Op::Take { task: "#1".into() }, 4).is_none());
        assert!(board.apply("human", &changes[2], 5).is_some());
        assert!(board.apply("human", &changes[3], 6).is_none(), "reopened work cannot be removed");
        assert!(board.apply("human", &changes[0], 7).is_some());
        assert!(board.apply("human", &changes[3], 8).is_some());
        assert!(board.tasks.is_empty());
    }

    #[test]
    fn continuation_updates_existing_work_without_creating_new_tasks() {
        let d = dir();
        let add = task_lines("TASK: take Existing task");
        apply(&d, "chat", "gpt", &add).unwrap();
        let ops = task_lines("TASK: done #1\nTASK: add Optional future feature\nTASK: take Unrequested work");
        let (note, held) = apply_with_additions(&d, "chat", "gpt", &ops, Additions::Hold).unwrap();
        assert_eq!(held.count, 2);
        assert!(note.unwrap().contains("finished #1"));
        assert_eq!(load(&d, "chat").tasks.len(), 1);
        assert_eq!(load(&d, "chat").tasks[0].status, Status::Done);
        assert!(apply_with_additions(&d, "chat", "gpt", &task_lines("TASK: add Newly assigned work"), Additions::Direct).unwrap().0.is_some());
        assert_eq!(load(&d, "chat").tasks.len(), 2);
    }

    #[test]
    fn followups_are_unassigned_and_cannot_be_started_or_promoted_in_the_creating_reply() {
        let d = dir();
        apply(&d, "chat", "gpt", &task_lines("TASK: take Review parser")).unwrap();
        let ops = task_lines("TASK: add Check invalid input\nTASK: take Compare unicode errors\nTASK: done Phantom finish\nTASK: blocked Phantom blocker - retry\nTASK: hand #2 to @claude\nTASK: priority #3 high\nTASK: done Check   invalid input\nTASK: take #99.\nTASK: done #1");
        let (note, held) = apply_with_additions(&d, "chat", "gpt", &ops, Additions::FollowUp).unwrap();
        assert!(note.unwrap().contains("follow-up to #1"));
        assert_eq!(held.count, 6);
        assert_eq!(held.reasons.len(), 3);
        let board = load(&d, "chat");
        assert_eq!(board.tasks.len(), 3);
        assert_eq!(board.tasks[0].status, Status::Done);
        assert!(board.tasks[1..].iter().all(|t| t.owner.is_none() && t.status == Status::Todo
            && t.priority == Priority::Normal && t.by == "gpt"));
        let more = task_lines("TASK: add Outside current work");
        assert!(apply_with_additions(&d, "chat", "gpt", &more, Additions::FollowUp).unwrap().0.is_none());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn followups_need_an_unambiguous_existing_assignment_and_cannot_bootstrap_a_parent() {
        let d = dir();
        apply(&d, "chat", "human", &task_lines("TASK: add Original work")).unwrap();
        let ops = task_lines("TASK: take #1\nTASK: add Independent work");
        let (_, held) = apply_with_additions(&d, "chat", "gpt", &ops, Additions::FollowUp).unwrap();
        assert_eq!(held.count, 1);
        apply(&d, "chat", "gpt", &task_lines("TASK: take Other work")).unwrap();
        let add = task_lines("TASK: add Follow-up");
        let (note, held) = apply_with_additions(&d, "chat", "gpt", &add, Additions::FollowUp).unwrap();
        assert!(note.is_none() && held.count == 1);
        let ops = task_lines("TASK: take #2\nTASK: add Follow-up");
        let (note, held) = apply_with_additions(&d, "chat", "gpt", &ops, Additions::FollowUp).unwrap();
        assert!(note.unwrap().contains("follow-up to #2"));
        assert_eq!(held.count, 0);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn addition_caps_cover_title_takes_across_replies_and_ignore_blocked_rows() {
        let d = dir();
        apply(&d, "chat", "gpt", &task_lines("TASK: take Current work\nTASK: blocked Existing blocker - waiting")).unwrap();
        let ops = task_lines("TASK: add One\nTASK: take Two\nTASK: add Three\nTASK: add Four");
        let (_, held) = apply_with_additions(&d, "chat", "gpt", &ops, Additions::FollowUp).unwrap();
        assert_eq!(held.count, 1);
        assert!(held.reasons[0].contains("three additions"));
        let ops = task_lines("TASK: add Four\nTASK: add Five");
        let (_, held) = apply_with_additions(&d, "chat", "gpt", &ops, Additions::FollowUp).unwrap();
        assert_eq!(held.count, 1);
        assert!(held.reasons[0].contains("five unfinished"));
        assert_eq!(load(&d, "chat").tasks.len(), 6);
        apply(&d, "chat", "human", &task_lines("TASK: add A\nTASK: add B\nTASK: add C\nTASK: add D")).unwrap();
        assert_eq!(load(&d, "chat").tasks.len(), 10);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn retry_of_a_linked_followup_is_refused_but_similar_titles_are_only_hints() {
        let a = dir();
        let b = dir();
        let start = task_lines("TASK: take Let AIs add new tasks to the board during existing work, with duplicate and flood protection");
        apply(&a, "chat", "gpt", &start).unwrap();
        let add = task_lines("TASK: add Allow AIs to add independent board tasks while existing work is in progress");
        let (note, held) = apply_with_additions(&a, "chat", "gpt", &add, Additions::FollowUp).unwrap();
        assert_eq!(held.count, 0);
        assert!(note.unwrap().contains("possible duplicate of #1"));
        merge_snapshot(&b, &snapshot(&a).unwrap()).unwrap();
        let retry = task_lines("TASK: add ALLOW AIs to add independent board tasks while existing work is in progress!");
        let (note, held) = apply_with_additions(&b, "elsewhere", "claude", &retry, Additions::Direct).unwrap();
        assert!(note.is_none());
        assert!(held.reasons[0].contains("already on the board as #2"));
        assert_eq!(load(&b, "elsewhere").tasks.len(), 2);
        std::fs::remove_dir_all(a).unwrap();
        std::fs::remove_dir_all(b).unwrap();
    }

    #[test]
    fn agent_retries_do_not_duplicate_or_reopen_completed_work() {
        let mut board = Board::default();
        let add = Op::Add { title: "Review link".into(), owner: Some("gpt".into()), priority: Priority::Normal };
        assert!(board.apply("gpt", &add, 1).is_some());
        assert!(board.apply("gpt", &add, 2).is_none());
        assert!(board.apply("claude", &Op::Add { title: "  REVIEW   LINK  ".into(), owner: None, priority: Priority::Normal }, 3).is_none());
        assert!(board.apply("gpt", &Op::Done { task: "#1".into() }, 4).is_some());
        let completed = board.clone();
        for op in task_lines("TASK: add Review link\nTASK: take #1\nTASK: blocked #1 - retry\nTASK: hand #1 to @claude") {
            assert!(board.apply("gpt", &op, 5).is_none());
            assert_eq!(board, completed);
        }
        assert!(board.apply("gpt", &Op::Reopen { task: "#1".into() }, 6).is_some());
        assert_eq!(board.tasks[0].status, Status::Doing);
        assert!(board.apply("gpt", &Op::Reopen { task: "#1".into() }, 7).is_none());
        assert!(board.apply("gpt", &Op::Hand { task: "#1".into(), to: "gpt".into() }, 7).is_none());
        let blocked = Op::Block { task: "#1".into(), note: Some("Waiting for acceptance".into()) };
        assert!(board.apply("gpt", &blocked, 7).is_some());
        assert!(board.apply("gpt", &blocked, 8).is_none());
        // A human may intentionally add separate work with an identical title.
        assert!(board.apply("human", &add, 7).is_some());
        assert_eq!(board.tasks.len(), 2);
    }

    #[test]
    fn local_numbered_assignment_cannot_update_unrelated_or_new_tasks() {
        let mut ops = task_lines("TASK: take #4703\nTASK: done #4753\nTASK: add Optional feature\nTASK: blocked Unrelated title - deferred\nTASK: merge #4703 into #1\nTASK: hand #4703 to @claude");
        assert_eq!(retain_numbered_ops(&mut ops, &HashSet::new()), 0);
        assert_eq!(retain_numbered_ops(&mut ops, &HashSet::from([4703])), 4);
        assert_eq!(ops, task_lines("TASK: take #4703\nTASK: hand #4703 to @claude"));
    }

    #[test]
    fn audit_of_legacy_board_does_not_persist_repairs() {
        let d = dir();
        let path = path(&d, "c1");
        let legacy = serde_json::to_vec(&Board { tasks: vec![saved_task(8, "Read-only audit")], next: 8 }).unwrap();
        std::fs::write(&path, &legacy).unwrap();
        assert_eq!(audit(&d).unwrap().doing, 1);
        assert_eq!(std::fs::read(&path).unwrap(), legacy);
    }

    #[test]
    fn housekeeping_merges_explicit_duplicates_but_preserves_conflicts_and_evidence() {
        let d = dir();
        let add = Op::Add { title: "Review link".into(), owner: Some("gpt".into()), priority: Priority::Normal };
        for _ in 0..4 { apply(&d, "c1", "human", std::slice::from_ref(&add)).unwrap(); }
        apply(&d, "c1", "gpt", &task_lines("TASK: blocked #1 - Waiting on acceptance\nTASK: blocked #3 - Independent verification pending")).unwrap();
        apply(&d, "c1", "human", &task_lines("TASK: hand #2 to @claude")).unwrap();
        apply(&d, "c1", "claude", &task_lines("TASK: blocked #2 - Duplicate of #1.")).unwrap();
        let audit = audit(&d).unwrap();
        assert_eq!(audit.marked_duplicates, vec![(2, 1)]);
        assert_eq!(audit.matching_titles, vec![vec![1, 2, 3, 4]]);
        assert!(maintain_duplicates(&d).unwrap().unwrap().contains("merged duplicate #2"));
        assert!(maintain_duplicates(&d).unwrap().is_none());
        let board = load(&d, "c1");
        assert_eq!(board.tasks.iter().map(|task| task.id).collect::<Vec<_>>(), vec![1, 3, 4]);
        assert_eq!(board.tasks[0].note.as_deref(), Some("Waiting on acceptance"));
        assert_eq!(board.tasks[0].owner.as_deref(), Some("gpt"));
        assert!(apply(&d, "c1", "gpt", &task_lines("TASK: merge #3 into #1\nTASK: merge #4 into #1")).unwrap().is_none());
        let archive = std::fs::read_to_string(d.join("network.tasks-merged.jsonl")).unwrap();
        let record: serde_json::Value = serde_json::from_str(archive.trim()).unwrap();
        assert_eq!(record["duplicate"]["id"], 2);
        assert_eq!(record["canonical"]["id"], 1);
    }

    #[test]
    fn differing_duplicate_titles_need_explicit_canonical_owner_review() {
        let d = dir();
        apply(&d, "c1", "claude", &task_lines("TASK: take Link the desktop apps")).unwrap();
        apply(&d, "c1", "gpt", &task_lines("TASK: take Configure companion application connection\nTASK: take Validate independent reconnect path")).unwrap();
        apply(&d, "c1", "claude", &task_lines("TASK: blocked #1 - External acceptance pending")).unwrap();
        apply(&d, "c1", "gpt", &task_lines("TASK: blocked #2 - Duplicate of #1.\nTASK: blocked #3 - Independent acceptance test")).unwrap();
        assert!(maintain_duplicates(&d).unwrap().is_none(), "different titles are never merged automatically");
        assert!(apply(&d, "c1", "gpt", &task_lines("TASK: merge #2 into #1")).unwrap().is_none());
        assert!(apply(&d, "c1", "claude", &task_lines("TASK: merge #3 into #1")).unwrap().is_none());
        assert!(apply(&d, "c1", "claude", &task_lines("TASK: merge #2 into #1")).unwrap().unwrap().contains("merged duplicate #2"));
        let board = load(&d, "c1");
        assert_eq!(board.tasks.iter().map(|task| task.id).collect::<Vec<_>>(), vec![1, 3]);
        assert_eq!(board.tasks[0].note.as_deref(), Some("External acceptance pending"));
        let archive = std::fs::read_to_string(d.join("network.tasks-merged.jsonl")).unwrap();
        let record: serde_json::Value = serde_json::from_str(archive.trim()).unwrap();
        assert_eq!(record["duplicate"]["title"], "Configure companion application connection");
        assert_eq!(record["canonical"]["title"], "Link the desktop apps");
        assert_eq!(record["reviewed_by"], "claude");
    }

    #[test]
    fn records_who_does_what_and_progress() {
        let d = dir();
        let note = apply(
            &d,
            "c1",
            "claude",
            &task_lines("TASK: take Task board\nTASK: add Review link fixes"),
        )
        .unwrap()
        .unwrap();
        assert!(note.contains("Claude took #1 Task board"), "{note}");
        assert!(note.contains("added #2 Review link fixes"), "{note}");
        assert!(note.contains("0 of 2 done (0%), 1 in progress"), "{note}");

        // Taking it again changes nothing, so no note.
        assert_eq!(
            apply(&d, "c1", "claude", &[Op::Take { task: "#1".into() }]).unwrap(),
            None
        );

        let note = apply(&d, "c1", "gemini", &task_lines("TASK: take review link"))
            .unwrap()
            .unwrap();
        assert!(note.contains("Gemini took #2"), "{note}");
        let note = apply(&d, "c1", "claude", &task_lines("TASK: done task board"))
            .unwrap()
            .unwrap();
        assert!(note.contains("1 of 2 done (50%)"), "{note}");

        let note = apply(
            &d,
            "c1",
            "human",
            &[Op::Hand {
                task: "#2".into(),
                to: "claude".into(),
            }],
        )
        .unwrap()
        .unwrap();
        assert!(
            note.contains("The human handed #2 Review link fixes to Claude"),
            "{note}"
        );

        let board = load(&d, "c1");
        assert_eq!(board.tasks[1].owner.as_deref(), Some("claude"));
        let p = for_prompt(&board, "claude", false);
        assert!(p.contains("#2 [doing · Claude] Review link fixes"), "{p}");
        assert!(p.contains("#1 [done · Claude] Task board"), "{p}");

        // An unknown number isn't invented.
        assert_eq!(
            apply(&d, "c1", "claude", &[Op::Done { task: "#9".into() }]).unwrap(),
            None
        );
        let note = apply(&d, "c1", "human", &[Op::Drop { task: "#1".into() }])
            .unwrap()
            .unwrap();
        assert!(note.contains("removed #1"), "{note}");
        assert_eq!(title_line("ok\nTITLE: \"Consilium 0.3.21\"\n"), Some("Consilium 0.3.21".into()));
        assert_eq!(title_line("```\nTITLE: example\n```"), None);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn migration_keeps_every_unfinished_task_above_the_packet_limit() {
        let data = dir();
        let conversations = data.join("conversations");
        std::fs::create_dir_all(&conversations).unwrap();
        for source in ["first", "second"] {
            let board = Board { tasks: (1..=130).map(|id| saved_task(id, &format!("{source} task {id}"))).collect(), next: 130 };
            std::fs::write(conversations.join(format!("{source}.tasks.json")), serde_json::to_vec(&board).unwrap()).unwrap();
        }
        let board = migrate(&conversations).unwrap();
        assert_eq!(board.tasks.len(), 260);
        assert!(board.tasks.iter().all(|task| task.status != Status::Done));
        assert_eq!(board.tasks.iter().map(|task| task.id).collect::<HashSet<_>>().len(), 260);
        assert_eq!(load(&conversations, "after-restart"), board);
        assert!(snapshot_chunks(&snapshot(&conversations).unwrap()).unwrap().len() >= 2);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn one_dirty_local_record_is_repaired_without_suppressing_the_board() {
        let directory = dir();
        apply(
            &directory,
            "chat",
            "human",
            &[
                Op::Add {
                    title: "Keep this task".into(),
                    owner: None,
                    priority: Priority::Normal,
                },
                Op::Add {
                    title: "Repair this task".into(),
                    owner: None,
                    priority: Priority::Normal,
                },
            ],
        )
        .unwrap();
        let board_path = path(&directory, "");
        let mut stored: StoredBoard =
            serde_json::from_slice(&std::fs::read(&board_path).unwrap()).unwrap();
        stored.replica = "not a valid replica id".into();
        stored.counter = u64::MAX;
        let (_, dirty) = stored.records.iter_mut().next_back().unwrap();
        dirty.task.title = "  `Repair   this task`  ".into();
        dirty.task.note = Some("  extra    detail  ".into());
        dirty.revision.counter = u64::MAX;
        std::fs::write(&board_path, serde_json::to_vec_pretty(&stored).unwrap()).unwrap();

        let snapshot = snapshot(&directory).unwrap();
        assert_eq!(snapshot.tasks.len(), 2);
        assert!(snapshot_chunks(&snapshot).is_ok());
        let repaired: StoredBoard =
            serde_json::from_slice(&std::fs::read(&board_path).unwrap()).unwrap();
        assert!(valid_replica_id(&repaired.replica));
        assert!(repaired.counter < u64::MAX);
        assert!(repaired
            .records
            .values()
            .all(|record| record.revision.counter > 0 && record.revision.counter < u64::MAX));
        assert!(repaired
            .records
            .values()
            .any(|record| record.task.title == "Repair this task"
                && record.task.note.as_deref() == Some("extra detail")));
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn legacy_truncated_title_keeps_its_identity_and_revision_across_restart_and_sync() {
        let (local, peer) = (dir(), dir());
        let title = "界".repeat(MAX_TITLE - 1);
        apply(
            &local,
            "chat",
            "human",
            &[Op::Add {
                title: format!("{title} next word"),
                owner: None,
                priority: Priority::Normal,
            }],
        )
        .unwrap();
        let original = snapshot(&local).unwrap();
        assert_eq!(original.tasks[0].task.title, title);
        let mut legacy = original.clone();
        legacy.tasks[0].task.title.push(' ');

        let board_path = path(&local, "");
        let mut stored: StoredBoard =
            serde_json::from_slice(&std::fs::read(&board_path).unwrap()).unwrap();
        stored
            .records
            .insert(legacy.tasks[0].key.clone(), legacy.tasks[0].clone());
        save_stored(&local, &stored).unwrap();
        assert_eq!(snapshot(&local).unwrap(), original);
        let persisted: StoredBoard =
            serde_json::from_slice(&std::fs::read(&board_path).unwrap()).unwrap();
        assert_eq!(persisted.records[&original.tasks[0].key], original.tasks[0]);
        assert_eq!(persisted.counter, stored.counter);

        assert!(merge_snapshot(&peer, &legacy).unwrap());
        assert_eq!(snapshot(&peer).unwrap(), original);
        assert!(!merge_snapshot(&peer, &legacy).unwrap(), "replayed legacy snapshot changes nothing");
        assert!(!merge_snapshot(&local, &snapshot(&peer).unwrap()).unwrap());

        // A stale legacy snapshot cannot supersede a real edit or deletion.
        apply(&peer, "chat", "human", &[Op::Done { task: "#1".into() }]).unwrap();
        assert!(!merge_snapshot(&peer, &legacy).unwrap());
        apply(&peer, "chat", "human", &[Op::Drop { task: "#1".into() }]).unwrap();
        assert!(!merge_snapshot(&peer, &legacy).unwrap());
        assert!(snapshot(&peer).unwrap().tasks.is_empty());

        legacy.tasks[0].task.title = "Invalid short title ".into();
        assert!(merge_snapshot(&local, &legacy).is_err(), "other malformed titles remain invalid");
        assert_eq!(snapshot(&local).unwrap(), original);
        for directory in [local, peer] {
            std::fs::remove_dir_all(directory).unwrap();
        }
    }

    #[test]
    fn merging_two_full_open_boards_preserves_all_work_and_replays_in_bounded_chunks() {
        let (a, b, c) = (dir(), dir(), dir());
        for (directory, prefix) in [(&a, "Mac"), (&b, "PC")] {
            let ops: Vec<_> = (0..MAX_TASKS).map(|id| Op::Add {
                title: format!("{prefix} task {id}"), owner: None, priority: Priority::Normal,
            }).collect();
            apply(directory, "any", "human", &ops).unwrap();
        }
        let (from_a, from_b) = (snapshot(&a).unwrap(), snapshot(&b).unwrap());
        merge_snapshot(&a, &from_b).unwrap();
        merge_snapshot(&b, &from_a).unwrap();
        assert_eq!(load(&a, "any").tasks.len(), MAX_TASKS * 2);
        assert_eq!(snapshot(&a).unwrap(), snapshot(&b).unwrap());
        let full = snapshot(&a).unwrap();
        assert!(merge_snapshot(&c, &full).is_err(), "the per-packet record bound remains enforced");
        let chunks = snapshot_chunks(&full).unwrap();
        for chunk in chunks.iter().rev().chain(chunks.iter()) {
            assert!(chunk.tasks.len() + chunk.tombstones.len() <= MAX_TASKS);
            assert!(serde_json::to_vec(chunk).unwrap().len() <= SNAPSHOT_CHUNK_BYTES);
            merge_snapshot(&c, chunk).unwrap();
        }
        assert_eq!(load(&c, "new-chat").tasks.len(), MAX_TASKS * 2);
        assert_eq!(snapshot(&c).unwrap(), full);
        for directory in [a, b, c] { std::fs::remove_dir_all(directory).unwrap(); }
    }

    #[test]
    fn both_trim_paths_remove_only_done_history_and_never_an_open_record() {
        let mut board = Board { tasks: (1..=203).map(|id| saved_task(id, &format!("Open {id}"))).collect(), next: 206 };
        for id in 204..=206 {
            let mut task = saved_task(id, &format!("Finished {id}"));
            task.status = Status::Done;
            board.tasks.push(task);
        }
        let mut stored = StoredBoard { board: board.clone(), ..StoredBoard::default() };
        initialize_records(&mut stored).unwrap();
        board.trim();
        assert_eq!(board.tasks.len(), 203);
        assert!(board.tasks.iter().all(|task| task.id <= 203 && task.status != Status::Done));
        trim_replica(&mut stored).unwrap();
        rebuild_board(&mut stored);
        assert_eq!(stored.board, board);
        assert_eq!(stored.tombstones.len(), 3);
        assert!(stored.tombstones.values().all(|tombstone| tombstone.preferred_id >= 204));
        trim_replica(&mut stored).unwrap();
        assert_eq!(stored.records.len(), 203, "an all-open overflow remains intact");
    }

    #[test]
    fn automatic_done_pruning_cannot_hide_a_newer_reopen_in_a_later_chunk() {
        for local_prune in [false, true] {
            let directory = dir();
            apply(&directory, "chat", "human", &[
                Op::Add { title: "Reopened work".into(), owner: None, priority: Priority::Normal },
                Op::Done { task: "#1".into() },
            ]).unwrap();
            let completed = snapshot(&directory).unwrap();
            let old = completed.tasks[0].clone();
            let mut reopened = old.clone();
            reopened.task.status = Status::Todo;
            reopened.revision.counter += 1;
            reopened.revision.replica = "remote".into();
            let mut remote = completed.clone();
            remote.next_floor = 201;
            remote.preferred_floor = 201;
            // Deliberately put the newer reopen after a full page of unrelated open tasks.
            remote.tasks = (0..MAX_TASKS).map(|index| ReplicaTask {
                assignment: None,
                checkpoint: None,
                key: format!("remote:{:016x}", index + 1), preferred_id: index as u32 + 2,
                task: saved_task(index as u32 + 2, &format!("Remote work {index}")),
                revision: Revision { counter: old.revision.counter + index as u64 + 2, replica: "remote".into() },
            }).collect();
            remote.tasks.push(reopened.clone());
            let chunks = snapshot_chunks(&remote).unwrap();
            assert_eq!(chunks.len(), 2);
            if local_prune {
                let ops: Vec<_> = (0..MAX_TASKS).map(|index| Op::Add {
                    title: format!("Local work {index}"), owner: None, priority: Priority::Normal,
                }).collect();
                apply(&directory, "chat", "human", &ops).unwrap();
            } else {
                merge_snapshot(&directory, &chunks[0]).unwrap();
            }
            let pruned = snapshot(&directory).unwrap();
            assert_eq!(pruned.tombstones.iter().find(|item| item.key == old.key).unwrap().revision, old.revision,
                "history pruning preserves the completion revision, including ordinary local edits");
            merge_snapshot(&directory, &chunks[1]).unwrap();
            let restored = snapshot(&directory).unwrap();
            assert!(restored.tasks.iter().any(|item| item.key == reopened.key && item.task.status == Status::Todo));
            assert!(!restored.tombstones.iter().any(|item| item.key == reopened.key));
            for chunk in chunks.iter().chain(chunks.iter().rev()) { merge_snapshot(&directory, chunk).unwrap(); }
            merge_snapshot(&directory, &completed).unwrap();
            assert!(snapshot(&directory).unwrap().tasks.iter().any(|item| item.key == reopened.key && item.task.status == Status::Todo),
                "replaying old completion state never deletes the reopened work");
            std::fs::remove_dir_all(directory).unwrap();
        }
    }

    #[test]
    fn unfinished_drops_and_replacements_fail_until_completion() {
        let directory = dir();
        apply(&directory, "chat", "human", &[
            Op::Add { title: "Keep todo".into(), owner: None, priority: Priority::Normal },
            Op::Take { task: "Keep doing".into() },
            Op::Block { task: "Keep blocked".into(), note: Some("waiting".into()) },
        ]).unwrap();
        let before = load(&directory, "chat");
        for id in 1..=3 {
            assert!(apply(&directory, "chat", "human", &[Op::Drop { task: format!("#{id}") }]).unwrap_err().contains("Complete"));
            assert_eq!(load(&directory, "chat"), before);
        }
        assert!(replace(&directory, "chat", &Board::default()).unwrap_err().contains("Complete"));
        assert_eq!(load(&directory, "chat"), before);
        let stale = snapshot(&directory).unwrap();
        apply(&directory, "chat", "human", &[Op::Done { task: "#1".into() }, Op::Drop { task: "#1".into() }]).unwrap();
        assert_eq!(load(&directory, "chat").tasks.len(), 2);
        assert!(!merge_snapshot(&directory, &stale).unwrap(), "old snapshots cannot restore a completed removal");
        assert_eq!(snapshot(&directory).unwrap().tombstones.len(), 1);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn large_deletion_history_is_transported_without_forgetting_tombstones() {
        let snapshot = ReplicaSnapshot {
            version: NETWORK_BOARD_VERSION, id: NETWORK_BOARD_ID.into(), next_floor: 5000, preferred_floor: 5000,
            tasks: vec![], tombstones: (1..=5000).map(|counter| Tombstone {
                key: format!("history:{counter:016x}"), preferred_id: counter as u32,
                revision: Revision { counter, replica: "history".into() },
            }).collect(),
        };
        let chunks = snapshot_chunks(&snapshot).unwrap();
        assert_eq!(chunks.len(), 25);
        assert_eq!(chunks.iter().map(|chunk| chunk.tombstones.len()).sum::<usize>(), 5000);
        assert!(chunks.iter().all(|chunk| chunk.tasks.len() + chunk.tombstones.len() <= MAX_TASKS));
        assert!(chunks.iter().all(|chunk| serde_json::to_vec(chunk).unwrap().len() <= SNAPSHOT_CHUNK_BYTES));
    }

    #[test]
    fn multiprocess_task_writer() {
        let Some(directory) = std::env::var_os("CONSILIUM_TASK_TEST_DIR") else { return };
        let producer = std::env::var("CONSILIUM_TASK_TEST_PRODUCER").unwrap();
        let count: usize = std::env::var("CONSILIUM_TASK_TEST_COUNT").unwrap().parse().unwrap();
        for index in 0..count {
            apply(Path::new(&directory), "test-chat", "human", &[Op::Add {
                title: format!("{producer} item {index}"), owner: None, priority: Priority::Normal,
            }]).unwrap();
        }
    }

    #[test]
    fn concurrent_cli_processes_preserve_all_titles_and_replica_counters() {
        let directory = dir();
        let executable = std::env::current_exe().unwrap();
        let spawn = |producer: &str| {
            std::process::Command::new(&executable)
                .args(["--exact", "tasks::tests::multiprocess_task_writer", "--test-threads=1", "--nocapture"])
                .env_clear()
                .env("CONSILIUM_TASK_TEST_DIR", &directory)
                .env("CONSILIUM_TASK_TEST_PRODUCER", producer)
                .env("CONSILIUM_TASK_TEST_COUNT", "120")
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn().unwrap()
        };
        let first = spawn("first");
        let second = spawn("second");
        for child in [first, second] {
            let output = child.wait_with_output().unwrap();
            assert!(output.status.success(), "child writer failed: {}", String::from_utf8_lossy(&output.stderr));
        }
        let stored = load_stored(&directory).unwrap();
        let titles: HashSet<_> = stored.board.tasks.iter().map(|task| task.title.as_str()).collect();
        assert_eq!(titles.len(), 240);
        assert_eq!(stored.records.len(), 240);
        assert_eq!(stored.counter, 240, "every accepted mutation advances one shared replica clock");
        for producer in ["first", "second"] {
            for index in 0..120 { assert!(titles.contains(format!("{producer} item {index}").as_str())); }
        }
        std::fs::remove_dir_all(directory).unwrap();
    }
}

#[cfg(test)]
mod effort_tests {
    use super::*;

    #[test]
    fn legacy_tasks_default_to_normal_and_effort_changes_respect_ownership() {
        let mut board = Board::default();
        board.apply("gpt", &Op::Take { task: "Build installers".into() }, 1).unwrap();
        let json = serde_json::to_string(&board).unwrap();
        assert!(!json.contains("\"effort\""));
        let mut board: Board = serde_json::from_str(&json).unwrap();
        assert_eq!(board.tasks[0].effort, Effort::Normal);
        let op = task_lines("TASK: effort #1 heavy").pop().unwrap();
        assert!(board.apply("claude", &op, 2).is_none());
        assert!(board.apply("gpt", &op, 3).is_some());
        assert!(board.apply("gpt", &op, 4).is_none());
        assert_eq!(board.tasks[0].effort, Effort::Heavy);
        assert!(for_prompt(&board, "gpt", false).contains("[heavy effort]"));
        assert!(task_lines("TASK: effort #1 enormous").is_empty());
    }

    #[test]
    fn effort_survives_replica_merge_and_replay() {
        let first = std::env::temp_dir().join(format!("consilium-effort-{}", uuid::Uuid::new_v4()));
        let second = std::env::temp_dir().join(format!("consilium-effort-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        apply(&first, "chat", "human", &task_lines("TASK: add Build installers\nTASK: effort #1 heavy")).unwrap();
        let source = snapshot(&first).unwrap();
        assert!(merge_snapshot(&second, &source).unwrap());
        assert_eq!(load(&second, "other").tasks[0].effort, Effort::Heavy);
        assert!(!merge_snapshot(&second, &source).unwrap());
        for directory in [first, second] { std::fs::remove_dir_all(directory).unwrap(); }
    }
}

#[cfg(test)]
mod dispatch_identity_tests {
    use super::*;
    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("consilium-dispatch-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }
    #[test]
    fn older_doing_receipt_cannot_overwrite_a_same_owner_blocker() {
        let temp = Temp::new();
        let d = &temp.0;
        apply(d, "c", "claude", &task_lines("TASK: take Review work")).unwrap();
        let before = load_stored(d).unwrap();
        let binding = handoff::load_dispatch(d).unwrap().bindings;
        reassign_unavailable(d, "c", &["claude".into()], &["gpt".into()]).unwrap().unwrap();
        let path = reassignment_path(d, "c");
        let receipt = std::fs::read(&path).unwrap();
        save_stored(d, &before).unwrap();
        apply(d, "c", "claude", &task_lines("TASK: blocked #1 - Waiting for approval")).unwrap();
        let blocked = load_stored(d).unwrap();
        assert_eq!(blocked.board.tasks[0].status, Status::Blocked);
        assert_eq!(handoff::load_dispatch(d).unwrap().bindings, binding);
        for _ in 0..2 {
            assert_eq!(reassign_unavailable(d, "c", &[], &[]).unwrap_err(), REASSIGNMENT_REVIEW);
            assert_eq!(load_stored(d).unwrap(), blocked);
            assert_eq!(std::fs::read(&path).unwrap(), receipt);
        }
    }

    #[test]
    fn invalid_reassignment_batch_preserves_board_and_receipt() {
        let temp = Temp::new();
        let d = temp.0.clone();
        let task = |id, owner: &str| Task {
            id,
            title: format!("Task {id}"),
            owner: Some(owner.into()),
            status: Status::Doing,
            priority: Priority::Normal,
            effort: Effort::Normal,
            note: None,
            by: owner.into(),
            updated: 1,
        };
        replace(
            &d,
            "c",
            &Board {
                tasks: vec![
                    task(1, "claude"),
                    task(2, "gemini"),
                    Task { status: Status::Done, ..task(3, "claude") },
                ],
                next: 4,
            },
        )
        .unwrap();
        let before = load_stored(&d).unwrap();
        let keys = dispatch_keys(&before).unwrap();

        // Generate a real transfer, then reproduce the crash window
        // between durable receipt creation and board persistence.
        reassign_with_capacity(
            &d,
            "c",
            &["claude".into()],
            &["gpt".into()],
            &std::collections::HashMap::new(),
            Some(&[]),
        )
        .unwrap()
        .expect("eligible recipient");
        let valid = load_pending_reassignment(&d, "c").unwrap().unwrap();
        assert_eq!(valid.changes.len(), 1);
        assert_eq!(valid.changes[0].task, 1);
        let snapshot = || serde_json::to_value(load_checked(&d).unwrap()).unwrap();
        let transferred = snapshot();
        save_stored(&d, &before).unwrap();
        let original = snapshot();
        assert_ne!(original, transferred);

        let mut wrong_owner = valid.changes[0].clone();
        wrong_owner.task = 2;
        wrong_owner.task_key = Some(keys[&2].clone());
        let mut missing = wrong_owner.clone();
        missing.from = "gemini".into();
        missing.task_key = Some("missing-replica-record".into());
        let mut duplicate = wrong_owner.clone();
        duplicate.task_key = valid.changes[0].task_key.clone();

        let mut completed = valid.changes[0].clone();
        completed.task = 3;
        completed.task_key = Some(keys[&3].clone());

        for (reason, invalid) in [
            ("completed task", completed),
            ("missing stable record", missing),
            ("duplicate stable record", duplicate),
            ("incompatible owner", wrong_owner),
        ] {
            let mut pending = valid.clone();
            pending.changes.push(invalid);
            save_pending_reassignment(&d, "c", &pending).unwrap();
            let path = reassignment_path(&d, "c");
            let saved = std::fs::read(&path).unwrap();

            for _ in 0..2 {
                let result = reassign_unavailable(&d, "c", &[], &[]);
                assert!(result.is_err(), "{reason}: {result:?}");
                assert_eq!(snapshot(), original, "{reason}");
                assert_eq!(std::fs::read(&path).unwrap(), saved, "{reason}");
            }
        }

        // A valid receipt must still recover the original transfer.
        save_pending_reassignment(&d, "c", &valid).unwrap();
        assert!(reassign_unavailable(&d, "c", &[], &[]).unwrap().is_some());
        assert_eq!(snapshot(), transferred);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn dispatch_keys_survive_replica_number_collisions() {
        let a = Temp::new();
        let b = Temp::new();
        for (directory, title) in [(&a.0, "A"), (&b.0, "B")] {
            apply(directory, "chat", "human", &task_lines(&format!("TASK: add {title}"))).unwrap();
        }
        let (a_before, a_keys) = load_dispatch_snapshot(&a.0).unwrap();
        let (b_before, b_keys) = load_dispatch_snapshot(&b.0).unwrap();
        assert_eq!(a_before.tasks[0].id, b_before.tasks[0].id);
        let stable_a = a_keys[&a_before.tasks[0].id].clone();
        let stable_b = b_keys[&b_before.tasks[0].id].clone();
        assert_ne!(stable_a, stable_b);
        let from_a = snapshot(&a.0).unwrap();
        let from_b = snapshot(&b.0).unwrap();
        merge_snapshot(&a.0, &from_b).unwrap();
        merge_snapshot(&b.0, &from_a).unwrap();
        let merged_a = load_dispatch_snapshot(&a.0).unwrap();
        let merged_b = load_dispatch_snapshot(&b.0).unwrap();
        assert_eq!(merged_a, merged_b);
        assert_eq!(merged_a.0.tasks.len(), 2);
        for task in &merged_a.0.tasks {
            assert_eq!(merged_a.1[&task.id], if task.title == "A" { stable_a.clone() } else { stable_b.clone() });
        }
        assert!(merged_a.0.tasks.iter().any(|task| task.id != a_before.tasks[0].id));
    }
    #[test]
    fn invalid_board_is_an_admission_error() {
        let dir = Temp::new();
        std::fs::write(path(&dir.0, ""), b"invalid board").unwrap();
        assert!(load_dispatch_snapshot(&dir.0).is_err());
    }
}
