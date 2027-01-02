//! Conversation storage: one append-only event log per conversation.
//!
//! Each conversation is `<id>.jsonl` (one event per line) plus `<id>.json` (title and timestamps)
//! in the app's data folder. Events are only ever appended, so a crash can at worst leave one
//! half-written last line, which `load` skips.
//!
//! The app and the terminal command (`consilium`, see `cli`) can both have the same conversations
//! open. Appends lock the log file, so two processes never write the same sequence number, and a
//! conversation's AIs are run by one process at a time: the one holding its turn lock (see
//! `try_turn_lock`).

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Puts the finished temporary file `tmp` in place of `path`. A rename can fail for a moment on
/// Windows (another process reading the file, an antivirus scan), so it is retried. Some setups
/// refuse it outright (an app container, a virtualised or EFS-encrypted AppData folder, which
/// reports "not the same device"); then the contents are written over `path` in place. `path` is
/// never removed first, so a failed save leaves the old file, not none.
pub fn replace_file(tmp: &Path, path: &Path) -> std::io::Result<()> {
    if rename_into_place(tmp, path).is_ok() {
        return Ok(());
    }
    let data = fs::read(tmp)?;
    let mut f = OpenOptions::new().write(true).create(true).truncate(true).open(path)?;
    f.write_all(&data)?;
    f.sync_all()?;
    let _ = fs::remove_file(tmp);
    Ok(())
}

/// Renames `tmp` over `path`, retrying briefly, and never falls back to rewriting `path` in
/// place: a file whose old contents must survive an interrupted write (the peer inbox, whose
/// packets the sender already counts as delivered) is either replaced whole or left as it was.
pub fn rename_into_place(tmp: &Path, path: &Path) -> std::io::Result<()> {
    let mut last = None;
    for attempt in 0..5u64 {
        match fs::rename(tmp, path) {
            Ok(()) => return Ok(()),
            Err(e) => last = Some(e),
        }
        std::thread::sleep(std::time::Duration::from_millis(15 * (attempt + 1)));
    }
    Err(last.unwrap_or_else(|| std::io::Error::other("rename failed")))
}

/// Publishes a file or directory on the same volume without replacing any existing entry.
#[cfg(windows)]
pub(crate) fn rename_new(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::MoveFileExW;
    let wide = |path: &Path| path.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    let (from, to) = (wide(from), wide(to));
    // SAFETY: both buffers are NUL-terminated and live for the call. No replace or copy flag.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
pub(crate) fn rename_new(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let from = std::ffi::CString::new(from.as_os_str().as_bytes())?;
    let to = std::ffi::CString::new(to.as_os_str().as_bytes())?;
    // SAFETY: both paths are valid C strings for the duration of the call.
    #[cfg(target_os = "macos")]
    let result = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) };
    #[cfg(target_os = "linux")]
    let result = unsafe { libc::syscall(libc::SYS_renameat2, libc::AT_FDCWD, from.as_ptr(), libc::AT_FDCWD, to.as_ptr(), libc::RENAME_NOREPLACE) };
    if result != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
pub(crate) fn rename_new(_from: &Path, _to: &Path) -> std::io::Result<()> {
    Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
}

/// Writes `data` to a temporary file next to `path`, flushed to disk, and puts it in place. The
/// temporary name is unique to this write, so the app and the terminal saving the same file at
/// once can't take each other's temporary file away.
pub fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    write_synced_with(path, data, replace_file)
}

pub(crate) fn write_synced_with(
    path: &Path, data: &[u8], replace: impl FnOnce(&Path, &Path) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let tmp = path.with_file_name(format!("{name}.{}-{}.tmp", std::process::id(), &uuid::Uuid::new_v4().simple().to_string()[..8]));
    let written = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(data)?;
        // Flushed before it replaces anything: Consilium can be closed for an update straight
        // after a save, and an unflushed file could come back as zeros.
        f.sync_all()
    })();
    if let Err(e) = written.and_then(|_| replace(&tmp, path)) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

/// Provider-reported token counts for one AI turn. Cache and thinking counts stay separate so the
/// UI can explain the billable total without pretending every provider accounts for them alike.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct TokenUsage {
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
    #[serde(default)]
    pub cache_read_tokens: u64,
    #[serde(default)]
    pub cache_creation_tokens: u64,
    #[serde(default)]
    pub thinking_tokens: u64,
    #[serde(default)]
    pub total_tokens: u64,
    /// Provider-measured generation rate for this reply, in thousandths of a token per second.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_rate_milli: Option<u64>,
}

impl TokenUsage {
    pub(crate) fn add(&mut self, other: Self) {
        self.input_tokens = self.input_tokens.saturating_add(other.input_tokens);
        self.output_tokens = self.output_tokens.saturating_add(other.output_tokens);
        self.cache_read_tokens = self.cache_read_tokens.saturating_add(other.cache_read_tokens);
        self.cache_creation_tokens = self.cache_creation_tokens.saturating_add(other.cache_creation_tokens);
        self.thinking_tokens = self.thinking_tokens.saturating_add(other.thinking_tokens);
        self.total_tokens = self.total_tokens.saturating_add(other.total_tokens);
    }
}

/// Totals for the open conversation and for every conversation since the caller's local-day
/// boundary. Keys are agent ids; providers that did not report token counts are absent.
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct TokenUsageReport {
    pub conversation: HashMap<String, TokenUsage>,
    pub today: HashMap<String, TokenUsage>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Event {
    pub id: String,
    pub seq: u64,
    /// Milliseconds since the Unix epoch.
    pub ts: u64,
    pub conversation: String,
    /// "human", or an agent id such as "gpt" or "claude".
    pub sender: String,
    /// "message", "system" (status notes), or "error".
    pub kind: String,
    /// Who the message was addressed to (agent ids). Empty means nobody in particular.
    #[serde(default)]
    pub to: Vec<String>,
    pub text: String,
    /// Questions or actions for the human, from `REQUEST:` lines.
    #[serde(default)]
    pub requests: Vec<String>,
    /// AIs this message proposes adding to the council, from `ADD_AI:` lines (agent ids).
    #[serde(default)]
    pub add_ai: Vec<String>,
    /// Message ids handed to the sender, or the human context of a scoped reply, error or note.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seen: Vec<String>,
    /// Token counts reported by the provider for the turn that produced this event.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<TokenUsage>,
    /// Files the human attached to this message (see `attach`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<crate::attach::Attachment>,
    /// Transport or bridge the message arrived through (e.g. "Signal"), if not sent directly in-app.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<String>,
    /// Source node and event identity for a message imported from a linked computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_event: Option<String>,
    /// The exact event that dispatched this reply or produced this command result.
    /// References use a local journal ID, or a linked source identity pending local resolution.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger: Option<String>,
    /// Exact incoming Signal group recorded by the authenticated listener.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signal_group: Option<String>,
    /// The human ran a harness with this message: the AI it is for answers it by itself, also
    /// while the council is busy with something else (see `resume::Dispatch::is_harness`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub harness: bool,
    /// Local expectation for a harness started in a new chat. Never a permission grant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) harness_scope: Option<String>,
}

/// A linked author and its journal time belong to the same original message.
/// Legacy sources provide only an identity. Never use a transport retry time.
#[derive(Clone, Copy)]
pub(crate) struct JournalSource<'a> {
    pub id: &'a str,
    pub time: Option<u64>,
}

impl<'a> From<&'a str> for JournalSource<'a> {
    fn from(id: &'a str) -> Self {
        Self { id, time: None }
    }
}

#[derive(Default)]
pub(crate) struct DeliveryContext {
    pub trigger: Option<String>,
    pub signal_group: Option<String>,
}

/// A title edit's deterministic order, independent of messages and conversation sorting.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct TitleVersion {
    pub at: u64,
    pub id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ConversationMeta {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_version: Option<TitleVersion>,
    pub created: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) mirrored_at: Option<u64>,
    pub updated: u64,
    /// Project folder the AIs may work in (subject to each AI's access level), if any.
    #[serde(default)]
    pub workspace: Option<String>,
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn source_order_key(event: &Event) -> &str {
    event
        .source_event
        .as_deref()
        .and_then(|source| source.rsplit('/').next())
        .filter(|source| !source.is_empty())
        .unwrap_or(event.id.as_str())
}

/// Orders an in-memory transcript by the messages' original journal times. Reconnect imports are
/// appended to the local crash-safe log, so their local sequence numbers describe arrival order;
/// `ts` and the stable source identity describe the conversation order shared by both computers.
pub fn order_chronologically(events: &mut [Event]) {
    use std::cmp::Ordering;
    let by_time = |a: &Event, b: &Event| {
        a.ts.cmp(&b.ts)
            .then_with(|| source_order_key(a).cmp(source_order_key(b)))
            .then_with(|| a.seq.cmp(&b.seq))
    };
    if events.iter().all(|e| e.ts > 0) {
        events.sort_by(by_time);
        return;
    }
    // A zero `ts` (a clock before 1970 in `now_ms`, or an explicit "ts":0 in a journal) is anchored
    // to the nearest earlier timestamped event in log order and sorts directly after it, ahead of
    // any other event with the same time. Zeros with no such event sort first, in log order.
    // Comparing `ts` for some pairs and `seq` for others is not a total order (300, 0, 100 cycles).
    let mut by_seq: Vec<usize> = (0..events.len()).collect();
    by_seq.sort_by_key(|&i| events[i].seq);
    let mut anchor = vec![(None::<usize>, 0u64); events.len()];
    let (mut last, mut run) = (None::<usize>, 0u64);
    for i in by_seq {
        if events[i].ts > 0 {
            last = Some(i);
            run = 0;
        } else {
            run += 1;
        }
        anchor[i] = (last, run);
    }
    let mut order: Vec<usize> = (0..events.len()).collect();
    order.sort_by(|&a, &b| {
        let ((anchor_a, run_a), (anchor_b, run_b)) = (anchor[a], anchor[b]);
        let lead = match (anchor_a, anchor_b) {
            (Some(x), Some(y)) => by_time(&events[x], &events[y]),
            (None, Some(_)) => Ordering::Less,
            (Some(_), None) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        };
        lead.then(run_a.cmp(&run_b)).then_with(|| events[a].seq.cmp(&events[b].seq))
    });
    let sorted: Vec<Event> = order.iter().map(|&i| events[i].clone()).collect();
    events.clone_from_slice(&sorted);
}

/// Conversation ids are UUIDs we generate; anything else is refused so an id can never name a path.
pub fn valid_id(id: &str) -> bool {
    id.len() == 36
        && id.chars().enumerate().all(|(i, c)| {
            if [8, 13, 18, 23].contains(&i) {
                c == '-'
            } else {
                c.is_ascii_hexdigit()
            }
        })
}

/// Matches an ASCII directive while keeping the prefix and suffix on UTF-8 boundaries.
pub(crate) fn strip_prefix_ignore_ascii_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let (head, rest) = text.split_at_checked(prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then_some(rest)
}

/// Lines starting with `REQUEST:` (case-insensitive), which ask the human for a decision or action.
pub fn requests_in(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| {
            let rest = strip_prefix_ignore_ascii_case(line.trim_start(), "REQUEST:")?.trim();
            (!rest.is_empty()).then(|| rest.to_string())
        })
        .collect()
}

/// Agent ids named on `ADD_AI:` lines (by id or name, case-insensitive), e.g. `ADD_AI: Gemini`.
pub fn add_ai_in(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        let Some(rest) = strip_prefix_ignore_ascii_case(line.trim_start(), "ADD_AI:") else { continue };
        for word in rest.split(|c: char| c == ',' || c.is_whitespace()) {
            let w = word.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
            if let Some(a) = crate::agents::all().into_iter().find(|a| a.id == w || a.name.to_lowercase() == w) {
                if !out.iter().any(|x| x == a.id) {
                    out.push(a.id.to_string());
                }
            }
        }
    }
    out
}

pub struct Store {
    dir: PathBuf,
    #[cfg(test)]
    before_append_lock: std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

enum TurnProbe {
    Free(TurnLock),
    Held,
    Unknown,
}

/// Held while this process runs a conversation's AIs. The operating system releases it when the
/// file is closed, so a quit or crash can never leave a conversation locked.
pub struct TurnLock {
    file: fs::File,
}

impl Drop for TurnLock {
    /// Unlocks before closing. A program this process is starting at that moment briefly has its
    /// own copy of the file, and closing alone would leave the lock held until that copy is gone.
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

/// How many bytes before a mark are kept, to tell the marked log from another one.
const MARK_GUARD: usize = 1024;

/// Where one look at a conversation's log ended, so that the next look can read only the lines
/// added since (`Store::load_after`).
///
/// A log is only ever added to, at its end, one whole line at a time (`append_full_locked`), and
/// deleting a conversation removes it. The mark checks that rather than trusting it: a log that
/// is shorter than the mark, or whose bytes just before the mark are not the ones kept here, was
/// truncated, rewritten or replaced, and is read from its start again. What the check cannot see
/// is a log changed in place, before those bytes, to the very same length; nothing does that.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LogMark {
    /// The length of the whole lines read so far. The next look starts here, so a last line that
    /// was still being written is read again from its first byte, never from its middle.
    end: u64,
    /// The newest sequence number of any entry before `end`, deleted ones included. Whoever asks
    /// for entries after this number, or a later one, needs nothing from before `end`.
    newest: u64,
    /// The last bytes before `end`, as they were.
    before: Vec<u8>,
}

#[derive(Debug)]
pub(crate) enum ImportResult {
    Inserted(Event),
    Existing(Event),
    Deleted,
}

impl Store {
    pub fn new(dir: PathBuf) -> std::io::Result<Self> {
        fs::create_dir_all(&dir)?;
        Ok(Store {
            dir,
            #[cfg(test)]
            before_append_lock: std::sync::Mutex::new(None),
        })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Whether `agent` asked to sleep in this conversation until an external event arrives.
    /// Conversation scope matters: waiting in one chat must not disable the AI in another.
    pub fn is_waiting(&self, conversation: &str, agent: &str) -> bool {
        crate::waiting::is_waiting(&self.dir, conversation, agent)
    }

    /// Locked while a process appends to the conversation. A file of its own, not the log itself:
    /// Windows locks are mandatory, so a locked log couldn't be read meanwhile.
    fn append_lock_path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.append.lock"))
    }

    fn turn_lock_path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.turn.lock"))
    }

    /// Where this conversation's attached files are kept.
    pub fn files_dir(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.files"))
    }

    pub fn handoff_path(&self, id: &str) -> Option<PathBuf> {
        valid_id(id).then(|| self.dir.join(format!("{id}.HANDOFF.md")))
    }

    fn stop_path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.stop"))
    }

    /// Takes the right to run this conversation's AIs, unless a process (this one or another)
    /// already has it.
    pub fn try_turn_lock(&self, id: &str) -> Option<TurnLock> {
        Self::check(id).ok()?;
        match self.probe_turn_lock(id) {
            TurnProbe::Free(_) if !self.conversation_exists(id) => None,
            TurnProbe::Free(lock) => Some(lock),
            TurnProbe::Held | TurnProbe::Unknown => None,
        }
    }

    /// Tries to take the turn lock, telling "another holder" apart from a passing error (such as
    /// running short of file handles), which is retried a few times before giving up.
    fn probe_turn_lock(&self, id: &str) -> TurnProbe {
        self.try_turn_file(id, |file| match file.try_lock() {
            Ok(()) => Some(TurnProbe::Free(TurnLock { file })),
            // A turn's lock cannot be shared, a check's can (`turn_held`): that one is gone in a moment.
            Err(std::fs::TryLockError::WouldBlock) => match file.try_lock_shared() {
                Err(std::fs::TryLockError::WouldBlock) => Some(TurnProbe::Held),
                _ => None,
            },
            Err(std::fs::TryLockError::Error(_)) => None,
        })
        .unwrap_or(TurnProbe::Unknown)
    }

    /// Whether a turn holds the lock; `None` when that can't be told. Checks share the lock, so
    /// two at the same moment don't take each other for a running turn.
    fn turn_held(&self, id: &str) -> Option<bool> {
        self.try_turn_file(id, |file| match file.try_lock_shared() {
            Ok(()) => Some(false),
            Err(std::fs::TryLockError::WouldBlock) => Some(true),
            Err(std::fs::TryLockError::Error(_)) => None,
        })
    }

    /// Asks `ask` about the turn lock's file, a few times while it has no answer.
    fn try_turn_file<T>(&self, id: &str, ask: impl Fn(fs::File) -> Option<T>) -> Option<T> {
        let path = self.turn_lock_path(id);
        for attempt in 0..5 {
            if attempt > 0 {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            let file = OpenOptions::new().create(true).truncate(false).write(true).open(&path);
            if let Some(answer) = file.ok().and_then(&ask) {
                return Some(answer);
            }
        }
        None
    }

    /// Whether some process is running this conversation's AIs. (A process that holds the lock
    /// itself knows that already: this probe reports its own lock as held too.) Only a lock that is
    /// really held counts: an error while checking doesn't make the conversation look busy.
    pub fn turn_locked(&self, id: &str) -> bool {
        // No lock file yet means no turn has ever run (and the probe doesn't create one).
        valid_id(id) && self.turn_lock_path(id).exists() && self.turn_held(id) == Some(true)
    }

    /// Like `turn_locked`, but a failed probe is `None` rather than "free", for callers that must
    /// not mistake an unreadable lock for an idle conversation (see `hivemind_status`).
    pub fn turn_lock_state(&self, id: &str) -> Option<bool> {
        if !valid_id(id) {
            return Some(false);
        }
        match self.turn_lock_path(id).try_exists() {
            Ok(true) => {}
            Ok(false) => return Some(false),
            Err(_) => return None,
        }
        self.turn_held(id)
    }

    /// Asks whichever process is running this conversation's AIs to stop them (see `take_stop_request`).
    pub fn request_stop(&self, id: &str) -> Result<(), String> {
        Self::check(id)?;
        fs::write(self.stop_path(id), now_ms().to_string()).map_err(|e| e.to_string())
    }

    /// Whether a stop was asked for since `since` (ms). The request is used up either way, so an old
    /// one left behind by a process that has gone can't stop a later turn.
    pub fn take_stop_request(&self, id: &str, since: u64) -> bool {
        let path = self.stop_path(id);
        let Ok(text) = fs::read_to_string(&path) else { return false };
        let _ = fs::remove_file(&path);
        text.trim().parse::<u64>().is_ok_and(|t| t >= since)
    }

    fn stopped_peer_receipts_path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.stopped-peer-receipts.json"))
    }

    /// Records the exact local peer receipts cancelled by Stop, even if the turn journal is unavailable.
    pub(crate) fn record_stopped_peer_receipts(
        &self, conversation: &str, receipts: impl IntoIterator<Item = String>,
    ) -> Result<(), String> {
        let mut receipts = receipts.into_iter().peekable();
        if receipts.peek().is_none() {
            return Ok(());
        }
        let _lock = self.lock_metadata(conversation)?;
        let mut stopped = self.stopped_peer_receipts(conversation)?;
        let previous_count = stopped.len();
        stopped.extend(receipts);
        if stopped.len() == previous_count {
            return Ok(());
        }
        let data = serde_json::to_vec(&stopped).map_err(|error| error.to_string())?;
        write_synced_with(&self.stopped_peer_receipts_path(conversation), &data, rename_into_place)
            .map_err(|error| error.to_string())
    }

    pub(crate) fn stopped_peer_receipts(&self, conversation: &str) -> Result<HashSet<String>, String> {
        Self::check(conversation)?;
        match fs::read(self.stopped_peer_receipts_path(conversation)) {
            Ok(data) => serde_json::from_slice(&data).map_err(|error| error.to_string()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(HashSet::new()),
            Err(error) => Err(error.to_string()),
        }
    }

    /// Size of the conversation's log, to notice cheaply when another process has added to it.
    pub fn log_len(&self, id: &str) -> u64 {
        fs::metadata(self.log_path(id)).map(|m| m.len()).unwrap_or(0)
    }

    fn log_path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.jsonl"))
    }

    /// A conversation's message log as written, for a cheap look before it is parsed (`search`).
    pub(crate) fn raw_log(&self, id: &str) -> Option<String> {
        Self::check(id).ok()?;
        crate::saved::log_text(&self.log_path(id)).ok()
    }

    /// Where a conversation's message log is kept, to notice when it changes (`file_cache`).
    pub(crate) fn log_file(&self, id: &str) -> Option<PathBuf> {
        Self::check(id).ok()?;
        Some(self.log_path(id))
    }

    /// The end of a conversation's message log as written: all of it when it is no longer than
    /// `max` bytes, else its last `max` bytes from the start of a line, and `true` to say the
    /// beginning was left out. The scorecard reads logs this way, so one very long conversation
    /// cannot make it slow.
    pub(crate) fn raw_log_tail(&self, id: &str, max: u64) -> Option<(String, bool)> {
        use std::io::{Read, Seek, SeekFrom};
        Self::check(id).ok()?;
        let mut file = fs::File::open(self.log_path(id)).ok()?;
        let len = file.metadata().ok()?.len();
        let start = len.saturating_sub(max);
        file.seek(SeekFrom::Start(start)).ok()?;
        let mut tail = Vec::new();
        file.take(max).read_to_end(&mut tail).ok()?;
        // The cut can fall inside a line, or inside one character of it: the first line is dropped.
        let whole = if start == 0 { &tail[..] } else { tail.iter().position(|&b| b == b'\n').map_or(&tail[..0], |i| &tail[i + 1..]) };
        Some((String::from_utf8_lossy(whole).into_owned(), start > 0))
    }

    fn meta_path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    fn conversation_exists(&self, id: &str) -> bool {
        self.meta_path(id).is_file() || self.log_path(id).is_file()
    }

    fn check(id: &str) -> Result<(), String> {
        if valid_id(id) {
            Ok(())
        } else {
            Err("invalid conversation id".into())
        }
    }

    /// Every conversation, newest first. One whose title file is missing or damaged is still
    /// listed, rebuilt from its own message log (see `meta`), so it can never silently disappear.
    pub fn list(&self) -> Vec<ConversationMeta> {
        let mut ids: Vec<String> = fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let path = e.path();
                let ext = path.extension()?.to_str()?;
                (ext == "json" || ext == "jsonl").then(|| path.file_stem()?.to_str().map(str::to_string)).flatten()
            })
            .filter(|id| valid_id(id))
            .collect();
        ids.sort();
        ids.dedup();
        let mut out: Vec<ConversationMeta> = ids.iter().filter_map(|id| self.meta(id).ok()).filter(|m| valid_id(&m.id)).collect();
        out.sort_by_key(|m| std::cmp::Reverse(m.updated));
        out
    }

    /// Rebuilds the title file of a conversation whose `<id>.json` is missing or unreadable: from a
    /// temporary copy a save left behind, else from its message log (title from the first thing the
    /// human wrote, times from the first and last events). Saved again, so it is done once. None if
    /// there is no log, so a conversation is only ever recovered, never invented.
    fn recover_meta(&self, id: &str) -> Option<ConversationMeta> {
        let log = self.log_path(id);
        if !log.is_file() {
            return None;
        }
        let events = read_events(&log);
        let left_behind = fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_name().to_str().is_some_and(|n| n.starts_with(&format!("{id}.json")) && n.ends_with(".tmp")))
            .filter_map(|e| serde_json::from_slice::<ConversationMeta>(&fs::read(e.path()).ok()?).ok())
            .filter(|m| m.id == id)
            .max_by(|a, b| a.updated.cmp(&b.updated).then(a.title_version.cmp(&b.title_version)));
        let file_time = || {
            fs::metadata(&log).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64)
        };
        let last = events.last().map(|e| e.ts).unwrap_or_else(file_time);
        let meta = match left_behind {
            Some(mut m) => {
                m.updated = m.updated.max(last);
                m
            }
            None => ConversationMeta {
                id: id.to_string(),
                title: events
                    .iter()
                    .find(|e| e.sender == "human" && e.kind == "message")
                    .map(|e| clean_title(&e.text))
                    .unwrap_or_else(|| "Recovered conversation".into()),
                title_version: None,
                created: events.first().map(|e| e.ts).unwrap_or_else(file_time),
                mirrored_at: None,
                updated: last,
                workspace: None,
            },
        };
        let _ = self.write_meta(&meta);
        Some(meta)
    }

    pub fn create(&self, title: &str) -> Result<ConversationMeta, String> {
        let now = now_ms();
        self.create_at(title, now, None)
    }

    pub(crate) fn create_mirror(&self, title: &str, created: u64) -> Result<ConversationMeta, String> {
        self.create_at(title, created, Some(now_ms()))
    }

    fn create_at(&self, title: &str, created: u64, mirrored_at: Option<u64>) -> Result<ConversationMeta, String> {
        let meta = ConversationMeta {
            id: uuid::Uuid::new_v4().to_string(),
            title: clean_title(title),
            title_version: None,
            created,
            mirrored_at,
            updated: mirrored_at.unwrap_or(created),
            workspace: None,
        };
        self.write_meta(&meta)?;
        fs::File::create(self.log_path(&meta.id)).map_err(|e| e.to_string())?;
        Ok(meta)
    }

    fn write_meta(&self, meta: &ConversationMeta) -> Result<(), String> {
        let data = serde_json::to_vec_pretty(meta).map_err(|e| e.to_string())?;
        write_atomic(&self.meta_path(&meta.id), &data).map_err(|e| e.to_string())
    }

    pub fn meta(&self, id: &str) -> Result<ConversationMeta, String> {
        Self::check(id)?;
        if let Some(meta) = self.read_meta(id) {
            return Ok(meta);
        }
        let _lock = self.lock_metadata(id)?;
        self.meta_locked(id)
    }

    fn read_meta(&self, id: &str) -> Option<ConversationMeta> {
        fs::read_to_string(self.meta_path(id)).ok().and_then(|text| serde_json::from_str(&text).ok())
    }

    fn meta_locked(&self, id: &str) -> Result<ConversationMeta, String> {
        // Re-read under the append lock before rebuilding a missing sidecar. Deletion may have
        // removed the journal while we waited, in which case there is nothing to recover.
        self.read_meta(id).or_else(|| self.recover_meta(id)).ok_or_else(|| "no such conversation".to_string())
    }

    /// Protocol authorization uses the persisted assignment only. Never recover a missing title
    /// file or treat a partially deleted conversation as available while serving an asset.
    pub(crate) fn saved_workspace(&self, id: &str) -> Result<Option<String>, String> {
        Self::check(id)?;
        if !self.log_path(id).is_file() {
            return Err("no such conversation".into());
        }
        let file = fs::File::open(self.meta_path(id)).map_err(|error| error.to_string())?;
        let meta: ConversationMeta = serde_json::from_reader(std::io::BufReader::new(file))
            .map_err(|error| error.to_string())?;
        if meta.id != id {
            return Err("conversation metadata does not match".into());
        }
        Ok(meta.workspace)
    }

    pub fn rename(&self, id: &str, title: &str) -> Result<ConversationMeta, String> {
        let _lock = self.lock_metadata(id)?;
        let mut meta = self.meta_locked(id)?;
        let title = clean_title(title);
        if meta.title == title {
            return Ok(meta);
        }
        let at = match &meta.title_version {
            Some(previous) => now_ms().max(previous.at.checked_add(1).ok_or("title revision exhausted")?),
            None => now_ms(),
        };
        meta.title = title;
        meta.title_version = Some(TitleVersion { at, id: uuid::Uuid::new_v4().to_string() });
        self.write_meta(&meta)?;
        Ok(meta)
    }

    /// Merges a peer title without moving the conversation in the recent-chat list. A legacy
    /// owner may normalize another legacy copy, but cannot overwrite an explicit title edit.
    pub fn merge_title(
        &self,
        id: &str,
        title: &str,
        version: Option<TitleVersion>,
        authoritative: bool,
    ) -> Result<bool, String> {
        let _lock = self.lock_metadata(id)?;
        let mut meta = self.meta_locked(id)?;
        let newer = match (&version, &meta.title_version) {
            (Some(incoming), Some(local)) => incoming > local,
            (Some(_), None) => true,
            (None, None) => authoritative,
            (None, Some(_)) => false,
        };
        if !newer {
            return Ok(false);
        }
        let title = clean_title(title);
        if meta.title == title && meta.title_version == version {
            return Ok(false);
        }
        meta.title = title;
        meta.title_version = version;
        self.write_meta(&meta)?;
        Ok(true)
    }

    /// Serializes metadata rewrites with message appends, including writers in other processes.
    fn lock_metadata(&self, id: &str) -> Result<fs::File, String> {
        Self::check(id)?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.append_lock_path(id))
            .map_err(|e| e.to_string())?;
        lock.lock().map_err(|e| e.to_string())?;
        Ok(lock)
    }

    /// Try to freeze the conversation log and its metadata for a stopped-cursor decision.
    /// Never wait for an appender while the Engine holds its running and mine mutexes.
    pub(crate) fn try_append_lock(&self, id: &str) -> Result<fs::File, String> {
        Self::check(id)?;
        let lock = OpenOptions::new().create(true).truncate(false).write(true)
            .open(self.append_lock_path(id)).map_err(|error| error.to_string())?;
        match lock.try_lock() {
            Ok(()) => Ok(lock),
            Err(std::fs::TryLockError::WouldBlock) => Err("The conversation is appending a message.".into()),
            Err(std::fs::TryLockError::Error(error)) => Err(error.to_string()),
        }
    }

    /// Sets or clears the project folder. Only existing folders are accepted.
    pub fn set_workspace(&self, id: &str, folder: Option<&str>) -> Result<ConversationMeta, String> {
        let _lock = self.lock_metadata(id)?;
        let mut meta = self.meta_locked(id)?;
        let workspace = match folder {
            None => None,
            Some(f) => {
                let p = std::fs::canonicalize(f).map_err(|_| format!("{f} doesn't exist"))?;
                if !p.is_dir() {
                    return Err(format!("{f} isn't a folder"));
                }
                Some(p.display().to_string())
            }
        };
        if meta.workspace != workspace {
            crate::auto_run::clear_project(&self.dir, id)?;
            meta.workspace = workspace;
        }
        self.write_meta(&meta)?;
        Ok(meta)
    }

    pub fn delete(&self, id: &str) -> Result<(), String> {
        self.delete_many(&[id.to_string()]).map(|_| ())
    }

    fn delete_files(&self, id: &str) -> Result<(), String> {
        let _append = self.lock_metadata(id)?;
        // A surviving log is rediscovered by list(), so do not hide it by deleting metadata after
        // its removal failed. Missing files are harmless: either half may already have been lost
        // or removed, and deleting the remaining half should still complete the cleanup.
        for path in [self.log_path(id), self.meta_path(id)] {
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(format!("Could not delete {}: {error}", path.display())),
            }
        }
        // A process may already have either lock file open. Preserve the files so those handles
        // and future opens still refer to the same locks.
        let _ = fs::remove_file(self.stop_path(id));
        let _ = fs::remove_file(self.stopped_peer_receipts_path(id));
        let _ = fs::remove_dir_all(self.files_dir(id));
        let _ = fs::remove_file(self.dir.join(format!("{id}.tasks.json")));
        let _ = fs::remove_file(self.dir.join(format!("{id}.tasks-reassignment.json")));
        let _ = fs::remove_file(self.attachment_repairs_path(id));
        let _ = fs::remove_file(self.retracted_path(id));
        let _ = crate::waiting::clear_conversation(&self.dir, id);
        if let Some(path) = self.handoff_path(id) {
            let _ = fs::remove_file(path);
        }
        crate::meaning::deleted_something();
        Ok(())
    }

    /// Deletes a group of conversations only when none of them is running. Checking every turn
    /// lock before removing the first file prevents a bulk cleanup from stopping halfway because
    /// one of the conversations is still being answered in the app or terminal.
    pub fn delete_many(&self, ids: &[String]) -> Result<usize, String> {
        const BUSY: &str = "stop every running conversation before deleting them all";
        for id in ids {
            Self::check(id)?;
        }
        let mut seen = HashSet::new();
        let unique: Vec<&String> = ids.iter().filter(|id| seen.insert(id.as_str())).collect();
        // Probe one lock at a time. Holding every conversation's lock file open at once runs a
        // long-lived profile into the per-process open-file limit (256 for a macOS app), and the
        // failed opens then read as running conversations on every retry.
        for id in &unique {
            if self.turn_held(id) != Some(false) {
                return Err(BUSY.into());
            }
        }
        if !ids.is_empty() {
            // Legacy task boards belong to the user's network. Import them before deleting chats.
            crate::tasks::migrate(&self.dir)?;
        }
        let mut busy = false;
        for id in unique {
            // Each conversation stays locked while its own files go, so no turn can start in it.
            // One that started since the check above is kept, and the caller's retry removes it.
            match self.probe_turn_lock(id) {
                TurnProbe::Free(_turn) => self.delete_files(id)?,
                TurnProbe::Held | TurnProbe::Unknown => busy = true,
            }
        }
        if busy {
            return Err(BUSY.into());
        }
        Ok(ids.len())
    }

    pub fn load(&self, id: &str) -> Result<Vec<Event>, String> {
        let mut events = self.load_including_retracted(id)?;
        let retracted = self.retracted(id);
        events.retain(|event| !retracted.contains(&event.id));
        Ok(events)
    }

    /// Identity lookup for peer recovery only; deleted records must never reach a transcript.
    pub(crate) fn load_including_retracted(&self, id: &str) -> Result<Vec<Event>, String> {
        Self::check(id)?;
        self.with_attachment_repairs(id, read_events(&self.log_path(id)))
    }

    /// `load`, for a caller that looks at the same log again and again and acts only on entries
    /// newer than `after`: the watcher, every 400 ms for as long as a turn runs. Reading and
    /// parsing a long conversation's whole log for each look was most of what the watcher did.
    ///
    /// Returns what `load` returns, except that it may leave out the oldest entries, every one
    /// of them numbered `after` or lower. That happens when `mark`, from an earlier look, shows
    /// that everything before it is that old: then only the lines added since are read. Without
    /// a mark, with a newer entry before it, or when the log is not the one that was marked
    /// (see `LogMark`), the whole log is read exactly as `load` reads it.
    ///
    /// Also returns the mark for the next look, or none when the log could not be read. A caller
    /// that did not finish with what it was given keeps its old mark, and is given it all again.
    pub(crate) fn load_after(&self, id: &str, after: u64, mark: Option<&LogMark>) -> Result<(Vec<Event>, Option<LogMark>), String> {
        Self::check(id)?;
        let path = self.log_path(id);
        let (events, mark) = mark
            .filter(|mark| after >= mark.newest)
            .and_then(|mark| read_added(&path, mark))
            .unwrap_or_else(|| read_marked(&path));
        let mut events = self.with_attachment_repairs(id, events)?;
        let retracted = self.retracted(id);
        events.retain(|event| !retracted.contains(&event.id));
        Ok((events, mark))
    }

    /// Check the immutable journal (including deleted messages), without loading attachments.
    /// A peer recovery must not infer absence from an unreadable matching record.
    pub(crate) fn has_peer_source(&self, id: &str, source: &str) -> Result<bool, String> {
        Self::check(id)?;
        let data = match crate::saved::log_text(&self.log_path(id)) {
            Ok(data) => data,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(format!("Could not read the conversation log: {error}")),
        };
        for line in complete_event_lines(&data).filter(|line| line.contains(source)) {
            let event: Event = serde_json::from_str(line).map_err(|error| format!("Could not read a peer source event: {error}"))?;
            if event.source_event.as_deref() == Some(source) { return Ok(true); }
        }
        Ok(false)
    }

    /// A stopped cursor can only be retired after a successful read of the recovery inputs.
    /// The ordinary transcript tolerates damaged logs and sidecars for display, but recovery
    /// must distinguish unreadable state from an empty or deleted conversation.
    /// A caller deciding to retire or replace the cursor holds the append lock across this read
    /// and the journal decision.
    pub(crate) fn load_for_stopped_recovery(&self, id: &str) -> Result<Option<Vec<Event>>, String> {
        Self::check(id)?;
        let path = self.log_path(id);
        let data = match fs::read_to_string(&path) {
            Ok(data) => data,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                if fs::metadata(&self.dir).is_ok_and(|metadata| metadata.is_dir())
                    && fs::symlink_metadata(&path)
                        .is_err_and(|log_error| log_error.kind() == std::io::ErrorKind::NotFound)
                    && fs::symlink_metadata(self.meta_path(id))
                        .is_err_and(|meta_error| meta_error.kind() == std::io::ErrorKind::NotFound)
                {
                    return Ok(None);
                }
                return Err(format!("Could not read the conversation log: {error}"));
            }
            Err(error) => return Err(format!("Could not read the conversation log: {error}")),
        };
        self.parse_recovery_events(id, &data).map(Some)
    }

    /// A missing event can trigger publication. Require an intact journal,
    /// including its final record, before making that decision.
    pub(crate) fn load_for_reassignment(&self, id: &str) -> Result<Vec<Event>, String> {
        // This guard is released before append_note_about acquires its lock.
        let _guard = self.try_append_lock(id)?;
        let data = fs::read_to_string(self.log_path(id))
            .map_err(|error| format!("Could not read the conversation log: {error}"))?;
        if !data.is_empty() && !data.ends_with('\n') {
            return Err("The conversation log ends with an incomplete event.".into());
        }
        self.parse_recovery_events(id, &data)
    }

    fn parse_recovery_events(&self, id: &str, data: &str) -> Result<Vec<Event>, String> {
        let mut events = complete_event_lines(data)
            .map(|line| serde_json::from_str(line).map_err(|error| format!("Could not read a complete conversation event: {error}")))
            .collect::<Result<Vec<Event>, String>>()?;
        let retracted = self.retracted_checked(id)?;
        events.retain(|event| !retracted.contains(&event.id));
        self.with_attachment_repairs(id, events)
    }

    fn with_attachment_repairs(&self, id: &str, mut events: Vec<Event>) -> Result<Vec<Event>, String> {
        let repairs = self.attachment_repairs(id)?;
        for event in &mut events {
            if let Some(attachments) = repairs.get(&event.id) {
                event.attachments = attachments.clone();
            }
        }
        Ok(events)
    }

    pub(crate) fn retracted_path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.retracted.json"))
    }

    /// Ids of the human messages deleted from this conversation. The log itself stays
    /// append-only; `load` leaves these out, so neither the window nor any AI's transcript has them.
    pub fn retracted(&self, id: &str) -> HashSet<String> {
        self.retracted_checked(id).unwrap_or_default()
    }

    fn retracted_checked(&self, id: &str) -> Result<HashSet<String>, String> {
        match fs::read(self.retracted_path(id)) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|error| format!("Could not read deleted messages: {error}")),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(HashSet::new()),
            Err(error) => Err(format!("Could not read deleted messages: {error}")),
        }
    }

    /// The human's deleted messages, as they were written, oldest first. Linked computers are
    /// told about these again on every reconnect, so a deletion made while one was offline (or
    /// with the link switched off) still reaches it.
    pub fn retracted_events(&self, id: &str) -> Vec<Event> {
        let retracted = self.retracted(id);
        if retracted.is_empty() || Self::check(id).is_err() {
            return vec![];
        }
        read_events(&self.log_path(id)).into_iter().filter(|event| retracted.contains(&event.id)).collect()
    }

    /// Deletes one of the human's own messages and returns it. Only the human's messages can be
    /// deleted: an AI reply or a Consilium note is part of the shared record.
    pub fn retract(&self, id: &str, event_id: &str) -> Result<Event, String> {
        Self::check(id)?;
        let lock = OpenOptions::new().create(true).truncate(false).write(true)
            .open(self.append_lock_path(id)).map_err(|error| error.to_string())?;
        lock.lock().map_err(|error| error.to_string())?;
        let event = self.load(id)?.into_iter().find(|event| event.id == event_id)
            .ok_or("That message is already deleted or no longer exists.")?;
        if event.sender != "human" || event.kind != "message" {
            return Err("Only your own messages can be deleted.".into());
        }
        // An unreadable list is not an empty one: saving over it would bring back every message in it.
        let mut retracted = self.retracted_checked(id)?;
        retracted.insert(event.id.clone());
        let bytes = serde_json::to_vec(&retracted).map_err(|error| error.to_string())?;
        write_atomic(&self.retracted_path(id), &bytes).map_err(|error| error.to_string())?;
        crate::meaning::deleted_something();
        Ok(event)
    }

    fn attachment_repairs_path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.attachment-repairs.json"))
    }

    /// Reconnected peers can supply files omitted by an older history import. Keep these
    /// repairs separate so neither the original event log nor its immutable IDs are rewritten.
    pub(crate) fn attachment_repairs(&self, id: &str) -> Result<HashMap<String, Vec<crate::attach::Attachment>>, String> {
        Self::check(id)?;
        match fs::read(self.attachment_repairs_path(id)) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|error| format!("Could not read linked file repairs: {error}")),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(HashMap::new()),
            Err(error) => Err(format!("Could not read linked file repairs: {error}")),
        }
    }

    pub(crate) fn repair_attachments(
        &self, id: &str, event_id: &str,
        take: impl FnOnce(&Event) -> Result<Option<Vec<crate::attach::Attachment>>, String>,
    ) -> Result<Option<Event>, String> {
        Self::check(id)?;
        let lock = OpenOptions::new().create(true).truncate(false).write(true)
            .open(self.append_lock_path(id)).map_err(|error| error.to_string())?;
        lock.lock().map_err(|error| error.to_string())?;
        if self.retracted(id).contains(event_id) { return Ok(None); }
        let mut event = self.load(id)?.into_iter().find(|event| event.id == event_id)
            .ok_or("The linked message to repair is missing")?;
        // The callback saves files only after deletion has been excluded under the append lock.
        let Some(attachments) = take(&event)? else { return Ok(None) };
        if attachments.is_empty() || attachments.iter().any(|attachment| {
            !crate::attach::belongs(&self.files_dir(id), attachment) || !Path::new(&attachment.path).is_file()
        }) {
            return Err("Linked file repairs must reference saved conversation files".into());
        }
        if event.attachments != attachments {
            let mut repairs = self.attachment_repairs(id)?;
            repairs.insert(event.id.clone(), attachments.clone());
            let bytes = serde_json::to_vec(&repairs).map_err(|error| error.to_string())?;
            write_atomic(&self.attachment_repairs_path(id), &bytes).map_err(|error| error.to_string())?;
            event.attachments = attachments;
        }
        Ok(Some(event))
    }

    /// The sequence number of the conversation's newest entry, or 0 when it has none. Read from
    /// the end of the log, so asking costs the same however long the conversation is.
    pub fn last_seq(&self, id: &str) -> u64 {
        if Self::check(id).is_err() {
            return 0;
        }
        last_seq(&self.log_path(id))
    }

    pub fn token_usage_report(&self, id: &str, day_start: u64) -> Result<TokenUsageReport, String> {
        Self::check(id)?;
        let mut report = TokenUsageReport::default();
        add_usage(&mut report.conversation, self.load(id)?.into_iter());
        // A conversation's `updated` is the time of its newest message, so one last touched
        // before today holds nothing from today and is not read at all. Reading every
        // conversation in full each time the panel refreshed grew with all the history kept.
        for conversation in self.list().into_iter().filter(|c| c.updated >= day_start) {
            let events = self
                .load(&conversation.id)?
                .into_iter()
                .filter(|event| event.ts >= day_start);
            add_usage(&mut report.today, events);
        }
        Ok(report)
    }

    pub fn append(
        &self,
        id: &str,
        sender: &str,
        kind: &str,
        to: Vec<String>,
        text: &str,
    ) -> Result<Event, String> {
        self.append_with_usage(id, sender, kind, to, text, None)
    }

    /// A message from the human with attached files (already saved in `files_dir`).
    pub fn append_with_attachments(
        &self,
        id: &str,
        to: Vec<String>,
        text: &str,
        attachments: Vec<crate::attach::Attachment>,
    ) -> Result<Event, String> {
        self.append_with_attachments_via(id, to, text, attachments, None)
    }

    /// A message from the human with attached files and an optional delivery transport (e.g. "Signal").
    pub fn append_with_attachments_via(
        &self,
        id: &str,
        to: Vec<String>,
        text: &str,
        attachments: Vec<crate::attach::Attachment>,
        via: Option<&str>,
    ) -> Result<Event, String> {
        self.append_with_attachments_via_source(id, to, text, attachments, via, None)
    }

    /// Records a relayed human message's stable source in the same journal write as its text.
    /// The engine may publish the returned event immediately, so this cannot be a later edit.
    pub fn append_with_attachments_via_source(
        &self,
        id: &str,
        to: Vec<String>,
        text: &str,
        attachments: Vec<crate::attach::Attachment>,
        via: Option<&str>,
        source_event: Option<&str>,
    ) -> Result<Event, String> {
        self.append_human_with_context(id, to, text, attachments, via, source_event.map(Into::into), DeliveryContext::default())
    }

    /// The bridge and command runner add trusted routing information in the original journal write.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn append_human_with_context(
        &self,
        id: &str,
        to: Vec<String>,
        text: &str,
        attachments: Vec<crate::attach::Attachment>,
        via: Option<&str>,
        source_event: Option<JournalSource<'_>>,
        context: DeliveryContext,
    ) -> Result<Event, String> {
        self.append_full(
            id, "human", "message", to, text, None, attachments, vec![],
            via.map(String::from), false, source_event.map(|s| s.id.to_string()), source_event.and_then(|s| s.time), context,
        )
    }

    #[cfg(test)]
    pub(crate) fn append_harness_run(&self, id: &str, agent: &str, text: &str) -> Result<Event, String> {
        self.append_harness_request(id, agent, text, None)
    }

    /// Mark the request and its optional destination in the same journal write.
    pub(crate) fn append_harness_request(&self, id: &str, agent: &str, text: &str, scope: Option<String>) -> Result<Event, String> {
        Self::check(id)?;
        let text = &crate::redact::scrub(text);
        let _lock = self.lock_event_append(id)?;
        self.append_event_locked(
            id, "human", "message", vec![agent.into()], text, None, vec![], vec![],
            None, false, None, None, DeliveryContext::default(), true, scope,
        )
    }

    /// A note of Consilium's that carries files it made itself, such as pictures of a page. They
    /// are saved in `files_dir` first.
    pub(crate) fn append_note_with_files(&self, id: &str, to: Vec<String>, text: &str, files: Vec<crate::attach::Attachment>) -> Result<Event, String> {
        self.append_full(id, crate::council::CONSILIUM, "system", to, text, None, files, vec![], None, false, None, None, DeliveryContext::default())
    }

    /// A Consilium note written for the turn answering the human messages `about` (their event
    /// ids), so later actions on those messages (deleting one) can find what the turn did even
    /// when newer messages arrived before the note.
    pub fn append_note_about(&self, id: &str, sender: &str, text: &str, about: Vec<String>) -> Result<Event, String> {
        self.append_full(
            id,
            sender,
            "system",
            vec![],
            text,
            None,
            vec![],
            about,
            None,
            false,
            None,
            None,
            DeliveryContext::default(),
        )
    }

    /// The usual task-board note doubles as a durable routing receipt. A
    /// checked proposal without this exact local receipt grants no peer wake.
    pub(crate) fn append_handoff_note(
        &self, answer: &Event, note: &str, about: Vec<String>, owner: Option<String>,
    ) -> Result<Event, String> {
        self.append_full(
            &answer.conversation, crate::council::CONSILIUM, "system", owner.into_iter().collect(),
            &format!("{note}{}", crate::prompt::HANDOFF_RECORDED), None, vec![], about, None, false, None, None,
            DeliveryContext { trigger: Some(answer.id.clone()), signal_group: None },
        )
    }

    pub fn append_with_usage(
        &self,
        id: &str,
        sender: &str,
        kind: &str,
        to: Vec<String>,
        text: &str,
        usage: Option<TokenUsage>,
    ) -> Result<Event, String> {
        self.append_full(id, sender, kind, to, text, usage, vec![], vec![], None, false, None, None, DeliveryContext::default())
    }

    /// Persists the delivery trigger independently of the visible human context.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn append_answer_with_trigger(
        &self,
        id: &str,
        sender: &str,
        to: Vec<String>,
        text: &str,
        usage: Option<TokenUsage>,
        about: Vec<String>,
        trigger: Option<String>,
    ) -> Result<Event, String> {
        self.append_full(
            id, sender, "message", to, text, usage, vec![], about, None, false, None, None,
            DeliveryContext { trigger, signal_group: None },
        )
    }

    /// A message copied from a linked computer. Its REQUEST lines get no buttons here: the
    /// computer it came from owns that turn.
    #[allow(clippy::too_many_arguments)]
    pub fn append_imported(
        &self,
        id: &str,
        sender: &str,
        kind: &str,
        to: Vec<String>,
        text: &str,
        via: Option<String>,
        source_event: Option<String>,
    ) -> Result<Event, String> {
        self.append_imported_with_trigger(id, sender, kind, to, text, via, source_event, None, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn append_imported_with_trigger(
        &self,
        id: &str,
        sender: &str,
        kind: &str,
        to: Vec<String>,
        text: &str,
        via: Option<String>,
        source_event: Option<String>,
        trigger: Option<String>,
        signal_group: Option<String>,
    ) -> Result<Event, String> {
        self.append_full(
            id, sender, kind, to, text, None, vec![], vec![], via, true, source_event, None,
            DeliveryContext { trigger, signal_group },
        )
    }


    /// A provider error scoped to the human message in the request's transcript.
    #[cfg(test)]
    pub fn append_request_error(&self, id: &str, sender: &str, text: &str, context: Vec<String>) -> Result<Event, String> {
        self.append_error_with_trigger(id, sender, text, None, context, None)
    }

    pub(crate) fn append_error_with_trigger(
        &self,
        id: &str,
        sender: &str,
        text: &str,
        usage: Option<TokenUsage>,
        context: Vec<String>,
        trigger: Option<String>,
    ) -> Result<Event, String> {
        self.append_full(
            id, sender, "error", vec![], text, usage, vec![], context, None, false, None, None,
            DeliveryContext { trigger, signal_group: None },
        )
    }

    /// Records the messages that were handed to an AI in one compact, hidden receipt event.
    pub fn append_seen(&self, id: &str, sender: &str, seen: Vec<String>) -> Result<Event, String> {
        self.append_full(id, sender, "seen", vec![], "", None, vec![], seen, None, false, None, None, DeliveryContext::default())
    }

    /// Records the provider usage for a deliberately hidden reply such as `WAIT:`. Reusing the
    /// hidden receipt kind keeps it out of the UI and AI transcript while usage reports still sum
    /// it. An empty `seen` list distinguishes it from a read receipt.
    pub fn append_hidden_usage(&self, id: &str, sender: &str, usage: Option<TokenUsage>) -> Result<Event, String> {
        self.append_hidden_usage_with_trigger(id, sender, usage, None)
    }

    pub(crate) fn append_hidden_usage_with_trigger(
        &self, id: &str, sender: &str, usage: Option<TokenUsage>, trigger: Option<String>,
    ) -> Result<Event, String> {
        self.append_full(id, sender, "seen", vec![], "", usage, vec![], vec![], None, false, None, None,
            DeliveryContext { trigger, signal_group: None })
    }

    /// Source lookup and append share the deletion lock. Files are copied only for a new source.
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn import_once(
        &self, id: &str, sender: &str, kind: &str, to: Vec<String>, text: &str,
        via: Option<String>, source: &str, local_node: Option<&str>,
        take: impl FnOnce() -> Result<Vec<crate::attach::Attachment>, String>,
    ) -> Result<ImportResult, String> {
        self.import_once_at(id, sender, kind, to, text, via, source, local_node, None, take)
    }

    /// Appends a peer event after its caller durably recorded a pending source marker and checked
    /// crash recovery. Unlike `import_once`, this path only rescans the log when the conversation
    /// has deletions, so a lost receipt cannot resurrect a retracted peer message.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn import_new_with_trigger<'a>(
        &self, id: &str, sender: &str, kind: &str, to: Vec<String>, text: &str,
        via: Option<String>, source: impl Into<JournalSource<'a>>, trigger: Option<String>, signal_group: Option<String>,
        take: impl FnOnce() -> Result<Vec<crate::attach::Attachment>, String>,
    ) -> Result<ImportResult, String> {
        Self::check(id)?;
        let source = source.into();
        let text = crate::redact::scrub(text);
        let lock = OpenOptions::new().create(true).truncate(false).write(true)
            .open(self.append_lock_path(id)).map_err(|error| error.to_string())?;
        lock.lock().map_err(|error| error.to_string())?;
        if !self.conversation_exists(id) {
            return Ok(ImportResult::Deleted);
        }
        let retracted = self.retracted(id);
        if !retracted.is_empty() {
            if let Some(event) = read_events(&self.log_path(id)).into_iter()
                .find(|event| event.source_event.as_deref() == Some(source.id))
            {
                if event.sender != sender || event.text.trim() != text.trim() {
                    return Err("chat source identity changed its message".into());
                }
                if retracted.contains(&event.id) {
                    return Ok(ImportResult::Deleted);
                }
                return Ok(ImportResult::Existing(event));
            }
        }
        let attachments = take()?;
        self.append_full_locked(id, sender, kind, to, &text, None, attachments, vec![],
            via, true, Some(source.id.to_string()), source.time, DeliveryContext { trigger, signal_group }).map(ImportResult::Inserted)
    }

    /// Historical imports retain their original time under the same deletion lock.
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn import_once_at(
        &self, id: &str, sender: &str, kind: &str, to: Vec<String>, text: &str,
        via: Option<String>, source: &str, local_node: Option<&str>, timestamp: Option<u64>,
        take: impl FnOnce() -> Result<Vec<crate::attach::Attachment>, String>,
    ) -> Result<ImportResult, String> {
        self.import_once_at_with_trigger(id, sender, kind, to, text, via, source, local_node, timestamp, None, None, take)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn import_once_at_with_trigger(
        &self, id: &str, sender: &str, kind: &str, to: Vec<String>, text: &str,
        via: Option<String>, source: &str, local_node: Option<&str>, timestamp: Option<u64>,
        trigger: Option<String>, signal_group: Option<String>,
        take: impl FnOnce() -> Result<Vec<crate::attach::Attachment>, String>,
    ) -> Result<ImportResult, String> {
        Self::check(id)?;
        let text = crate::redact::scrub(text);
        let lock = OpenOptions::new().create(true).truncate(false).write(true)
            .open(self.append_lock_path(id)).map_err(|error| error.to_string())?;
        lock.lock().map_err(|error| error.to_string())?;
        if !self.conversation_exists(id) {
            return Ok(ImportResult::Deleted);
        }
        if let Some(mut event) = read_events(&self.log_path(id)).into_iter()
            .find(|event| event.source_event.as_deref() == Some(source)
                || local_node.is_some_and(|node| !node.is_empty() && event.source_event.is_none()
                    && source == format!("ev:{node}/{}", event.id)))
        {
            if event.sender != sender || event.text.trim() != text.trim() {
                return Err("chat source identity changed its message".into());
            }
            if self.retracted(id).contains(&event.id) { return Ok(ImportResult::Deleted); }
            if let Some(attachments) = self.attachment_repairs(id)?.remove(&event.id) {
                event.attachments = attachments;
            }
            return Ok(ImportResult::Existing(event));
        }
        let attachments = take()?;
        self.append_full_locked(id, sender, kind, to, &text, None, attachments, vec![],
            via, true, Some(source.to_string()), timestamp, DeliveryContext { trigger, signal_group }).map(ImportResult::Inserted)
    }

    #[allow(clippy::too_many_arguments)]
    fn append_full(
        &self,
        id: &str,
        sender: &str,
        kind: &str,
        to: Vec<String>,
        text: &str,
        usage: Option<TokenUsage>,
        attachments: Vec<crate::attach::Attachment>,
        seen: Vec<String>,
        via: Option<String>,
        foreign: bool,
        source_event: Option<String>,
        timestamp: Option<u64>,
        context: DeliveryContext,
    ) -> Result<Event, String> {
        Self::check(id)?;
        // Everything in a conversation is sent to every AI's provider, so secrets are masked first.
        let text = &crate::redact::scrub(text);
        let _lock = self.lock_event_append(id)?;
        self.append_full_locked(id, sender, kind, to, text, usage, attachments, seen, via, foreign, source_event, timestamp, context)
    }

    /// Record a decision only if the conversation still matches the reviewed snapshot.
    /// A concurrent denial, withdrawal or other append requires a fresh decision.
    pub(crate) fn append_system_if_unchanged(
        &self,
        id: &str,
        sender: &str,
        to: Vec<String>,
        text: &str,
        through: u64,
        authorized: impl FnOnce() -> bool,
    ) -> Result<Option<Event>, String> {
        Self::check(id)?;
        let text = crate::redact::scrub(text);
        let _lock = self.lock_event_append(id)?;
        if last_seq(&self.log_path(id)) != through
            || crate::held::is_held(self.dir(), id)
            || self.approval_stop_through(id)?.is_some_and(|cutoff| through <= cutoff)
            || !authorized()
        {
            return Ok(None);
        }
        self.append_full_locked(
            id, sender, "system", to, &text, None, vec![], vec![],
            None, false, None, None, DeliveryContext::default(),
        ).map(Some)
    }

    /// A decision and the requests it cites must both be newer than the last Stop.
    /// Use only for approval selection and replay. Normal chat views retain all events.
    pub(crate) fn approval_events(&self, id: &str) -> Result<Vec<Event>, String> {
        let mut events = self.load(id)?;
        if let Some(cutoff) = self.approval_stop_through(id)? {
            events.retain(|event| event.seq > cutoff);
        }
        Ok(events)
    }

    /// A released Hold must not revive work cancelled by an earlier Stop.
    pub(crate) fn approval_stop_through(&self, id: &str) -> Result<Option<u64>, String> {
        Self::check(id)?;
        let path = self.log_path(id).with_extension("approval-stop");
        match std::fs::read_to_string(path) {
            Ok(value) => value.trim().parse::<u64>().map(Some)
                .map_err(|_| "invalid approval cancellation cutoff".to_owned()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }

    pub(crate) fn record_approval_stop(&self, id: &str) -> Result<(), String> {
        Self::check(id)?;
        // Serialize with conditional approval appends across GUI and CLI processes.
        let _lock = self.lock_event_append(id)?;
        let log = self.log_path(id);
        let through = last_seq(&log);
        if through == 0 {
            match std::fs::metadata(&log) {
                Ok(meta) if meta.len() > 0 => {
                    return Err("could not establish approval cancellation cutoff".into());
                }
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    return Err(error.to_string());
                }
                _ => {}
            }
        }
        if self.approval_stop_through(id)?.is_some_and(|old| old >= through) {
            return Ok(());
        }
        write_atomic(
            &log.with_extension("approval-stop"),
            through.to_string().as_bytes(),
        ).map_err(|error| error.to_string())
    }

    fn lock_event_append(&self, id: &str) -> Result<fs::File, String> {
        // The conversation's OS lock serializes same-log writers, in this process and across
        // processes. Waiting for it must leave appends to other conversations independent.
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.append_lock_path(id))
            .map_err(|e| e.to_string())?;
        #[cfg(test)]
        {
            let hook = self.before_append_lock.lock().unwrap().take();
            if let Some(hook) = hook { hook(); }
        }
        lock.lock().map_err(|e| e.to_string())?;
        Ok(lock)
    }

    #[cfg(test)]
    pub(crate) fn before_append_lock_for_test(&self, hook: impl FnOnce() + Send + 'static) {
        *self.before_append_lock.lock().unwrap() = Some(Box::new(hook));
    }

    // The caller already holds append_lock_path(id); never acquire it again here.
    #[allow(clippy::too_many_arguments)]
    fn append_full_locked(
        &self,
        id: &str,
        sender: &str,
        kind: &str,
        to: Vec<String>,
        text: &str,
        usage: Option<TokenUsage>,
        attachments: Vec<crate::attach::Attachment>,
        seen: Vec<String>,
        via: Option<String>,
        foreign: bool,
        source_event: Option<String>,
        timestamp: Option<u64>,
        context: DeliveryContext,
    ) -> Result<Event, String> {
        self.append_event_locked(id, sender, kind, to, text, usage, attachments, seen, via, foreign, source_event, timestamp, context, false, None)
    }

    #[allow(clippy::too_many_arguments)]
    fn append_event_locked(
        &self,
        id: &str,
        sender: &str,
        kind: &str,
        to: Vec<String>,
        text: &str,
        usage: Option<TokenUsage>,
        attachments: Vec<crate::attach::Attachment>,
        seen: Vec<String>,
        via: Option<String>,
        foreign: bool,
        source_event: Option<String>,
        timestamp: Option<u64>,
        context: DeliveryContext,
        harness: bool,
        harness_scope: Option<String>,
    ) -> Result<Event, String> {
        if !self.conversation_exists(id) {
            return Err("no such conversation".into());
        }
        // Another process may have appended since this one last looked. Read both fields
        // under the same lock. An explicit source timestamp always survives import unchanged.
        let (last, last_ts) = last_entry_within(&self.log_path(id), TAIL_WINDOW);
        let event = Event {
            id: uuid::Uuid::new_v4().to_string(),
            seq: last + 1,
            ts: timestamp.unwrap_or_else(|| after_entry(last_ts, now_ms())),
            conversation: id.to_string(),
            sender: sender.to_string(),
            kind: kind.to_string(),
            to,
            text: text.to_string(),
            // An AI's blocked turn ("error") can carry a REQUEST, e.g. an elevated command awaiting approval.
            // Kept on copies from another computer too: answering one there sends the answer back.
            requests: if kind == "message" || (kind == "error" && sender != "human") { requests_in(text) } else { vec![] },
            add_ai: if kind == "message" && sender != "human" && !foreign { add_ai_in(text) } else { vec![] },
            seen,
            usage,
            attachments,
            via,
            source_event,
            trigger: context.trigger,
            signal_group: context.signal_group,
            harness,
            harness_scope,
        };
        let line = serde_json::to_vec(&event).map_err(|e| e.to_string())?;
        crate::saved::append_line(&self.log_path(id), &line).map_err(|e| format!("The message could not be saved: {e}"))?;
        if let Ok(mut meta) = self.meta_locked(id) {
            meta.updated = meta.updated.max(event.ts);
            if meta.title == "New conversation" && sender == "human" {
                meta.title = clean_title(text);
            }
            let _ = self.write_meta(&meta);
        }
        Ok(event)
    }
}

/// What two answers of one turn used together, at the speed of the later one.
pub(crate) fn usage_of_both(first: Option<TokenUsage>, second: Option<TokenUsage>) -> Option<TokenUsage> {
    match (first, second) {
        (Some(mut total), Some(again)) => {
            let rate = again.output_rate_milli.or(total.output_rate_milli);
            total.add(again);
            total.output_rate_milli = rate;
            Some(total)
        }
        (first, second) => second.or(first),
    }
}

fn add_usage(events: &mut HashMap<String, TokenUsage>, source: impl Iterator<Item = Event>) {
    for event in source {
        if let Some(usage) = event.usage {
            events.entry(event.sender).or_default().add(usage);
        }
    }
}

fn clean_title(text: &str) -> String {
    let first = text.lines().next().unwrap_or("").trim();
    let t: String = first.chars().filter(|c| !c.is_control()).take(60).collect();
    if t.is_empty() {
        "New conversation".into()
    } else {
        t
    }
}

fn read_events(path: &Path) -> Vec<Event> {
    read_marked(path).0
}

/// Every entry of the log at `path`, and the mark of where its whole lines end. A log that
/// cannot be read has no entries and no mark; a damaged line costs only itself.
fn read_marked(path: &Path) -> (Vec<Event>, Option<LogMark>) {
    let Ok(data) = fs::read(path) else { return (vec![], None) };
    let events = events_in(&data);
    let end = complete_len(&data);
    let mark = LogMark {
        end: end as u64,
        newest: events.iter().map(|event| event.seq).max().unwrap_or(0),
        before: data[end.saturating_sub(MARK_GUARD)..end].to_vec(),
    };
    (events, Some(mark))
}

/// The entries in the lines added to the log at `path` since `mark`, and the mark after them.
/// None when the log is not the marked one with lines added, and so has to be read whole:
/// it is shorter than the mark, or the bytes before the mark are not the ones kept.
fn read_added(path: &Path, mark: &LogMark) -> Option<(Vec<Event>, Option<LogMark>)> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = fs::File::open(path).ok()?;
    file.seek(SeekFrom::Start(mark.end - mark.before.len() as u64)).ok()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    let added = bytes.strip_prefix(mark.before.as_slice())?;
    let events = events_in(added);
    // Only whole lines move the mark. A line still being written is read again next time.
    let whole = complete_len(added);
    let read = mark.before.len() + whole;
    let next = LogMark {
        end: mark.end + whole as u64,
        newest: events.iter().map(|event| event.seq).fold(mark.newest, u64::max),
        before: bytes[read.saturating_sub(MARK_GUARD)..read].to_vec(),
    };
    Some((events, Some(next)))
}

fn events_in(data: &[u8]) -> Vec<Event> {
    let whole = &data[..complete_len(data)];
    match std::str::from_utf8(whole) {
        // Checked once, all together: a quarter faster than line by line.
        Ok(text) => text.lines().filter_map(|line| serde_json::from_str(line).ok()).collect(),
        // Damaged somewhere: each line by itself, so that only the damaged one is lost.
        Err(_) => whole.split(|&byte| byte == b'\n').filter_map(|line| serde_json::from_slice(line).ok()).collect(),
    }
}

/// How much of `data` is whole lines: everything up to and including its last line end.
fn complete_len(data: &[u8]) -> usize {
    data.iter().rposition(|&byte| byte == b'\n').map_or(0, |last| last + 1)
}

fn complete_event_lines(data: &str) -> impl Iterator<Item = &str> {
    // Only newline-terminated lines are complete; a trailing partial line is ignored.
    let complete = match data.rfind('\n') {
        Some(i) => &data[..=i],
        None => "",
    };
    complete.lines()
}

/// How much of the end of a log is read first to find its last entry. Entries are a few kilobytes
/// at most in practice; a longer one is found by reading further back.
const TAIL_WINDOW: u64 = 64 * 1024;

/// The sequence number of the last complete entry in the log at `path`, or 0 for a log without one.
///
/// Every append needs this number. Reading the whole log for it made each message cost more as a
/// conversation grew: after days of council work a 15 MB log was parsed in full, under the
/// conversation's lock, for every message, read receipt and note. Only the end is read here.
fn last_seq(path: &Path) -> u64 {
    last_entry_within(path, TAIL_WINDOW).0
}

/// Equal timestamps sort by source ID on every computer. Keep consecutive local
/// entries (such as an approval and its handoff) ordered even within a millisecond.
/// Fall back to wall time for larger differences from an import or a clock adjustment.
fn after_entry(last: u64, now: u64) -> u64 {
    const BURST_MS: u64 = 1_000;
    if last >= now && last - now < BURST_MS { last.saturating_add(1) } else { now }
}

/// The sequence number and time of the last entry, or zeros for an empty log.
fn last_entry_within(path: &Path, first_window: u64) -> (u64, u64) {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut file) = fs::File::open(path) else { return (0, 0) };
    let Ok(len) = file.metadata().map(|m| m.len()) else { return (0, 0) };
    let mut window = first_window.max(1);
    loop {
        let start = len.saturating_sub(window);
        let mut tail = Vec::new();
        if file.seek(SeekFrom::Start(start)).is_err() || Read::by_ref(&mut file).take(len - start).read_to_end(&mut tail).is_err() {
            return read_events(path).last().map_or((0, 0), |e| (e.seq, e.ts));
        }
        // Only newline-terminated lines are complete; a trailing partial line is ignored.
        let complete = match tail.iter().rposition(|&b| b == b'\n') {
            Some(i) => &tail[..=i],
            None => &tail[..0],
        };
        // Unless the window reaches the start of the file, its first line may be cut off.
        let whole = if start == 0 {
            complete
        } else {
            match complete.iter().position(|&b| b == b'\n') {
                Some(i) => &complete[i + 1..],
                None => &complete[..0],
            }
        };
        // As in `read_events`, a line that is not an event is skipped.
        let newest = whole
            .split(|&b| b == b'\n')
            .rev()
            .filter(|line| !line.is_empty())
            .find_map(|line| serde_json::from_slice::<Event>(line).ok());
        if let Some(event) = newest {
            return (event.seq, event.ts);
        }
        if start == 0 {
            return (0, 0);
        }
        window = window.saturating_mul(4);
    }
}

#[path = "log_pages.rs"]
pub(crate) mod log_pages;

#[cfg(test)]
#[path = "store_open_file_limit_tests.rs"]
mod open_file_limit_tests;

#[cfg(test)]
#[path = "store_log_mark_tests.rs"]
mod log_mark_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stopped_recovery_requires_complete_readable_events_and_deletion_state() {
        let (store, dir) = temp_store();
        let c = store.create("Stopped recovery").unwrap().id;
        let first = store.append(&c, "human", "message", vec![], "Deleted").unwrap();
        let second = store.append(&c, "human", "message", vec![], "Keep").unwrap();
        store.retract(&c, &first.id).unwrap();
        let log = store.log_path(&c);
        let original = fs::read(&log).unwrap();
        let deleted = store.retracted_path(&c);
        let tombstones = fs::read(&deleted).unwrap();

        fs::write(&deleted, b"{unreadable").unwrap();
        assert!(store.load_for_stopped_recovery(&c).is_err());
        fs::write(&deleted, tombstones).unwrap();
        let mut damaged = original.clone();
        damaged.extend_from_slice(b"{unreadable}\n");
        fs::write(&log, damaged).unwrap();
        assert!(store.load_for_stopped_recovery(&c).is_err());

        // A partial trailing write is ignored as in the ordinary transcript.
        let mut partial = original;
        partial.extend_from_slice(b"{incomplete");
        fs::write(&log, partial).unwrap();
        assert_eq!(store.load_for_stopped_recovery(&c).unwrap(), Some(vec![second]));
        fs::remove_file(&log).unwrap();
        assert!(store.load_for_stopped_recovery(&c).is_err());
        fs::remove_file(store.meta_path(&c)).unwrap();
        assert_eq!(store.load_for_stopped_recovery(&c).unwrap(), None);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn deletion_wins_over_stale_import_and_attachment_repair() {
        let (store, dir) = temp_store();
        let c = store.create("deleted import").unwrap().id;
        let source = "ev:other/stable";
        let event = store.append_imported(&c, "human", "message", vec![], "Gone",
            Some("Other computer".into()), Some(source.into())).unwrap();
        let stale = store.load_including_retracted(&c).unwrap();
        store.retract(&c, &event.id).unwrap();
        let before = fs::read(store.log_path(&c)).unwrap();
        let result = store.import_once(&c, "human", "message", vec![], "Gone",
            Some("Other computer".into()), source, None, || panic!("deleted files must not be saved")).unwrap();
        assert!(matches!(result, ImportResult::Deleted));
        assert!(store.repair_attachments(&c, &stale[0].id,
            |_| panic!("deleted files must not be repaired")).unwrap().is_none());
        assert_eq!(fs::read(store.log_path(&c)).unwrap(), before);
        assert!(store.load(&c).unwrap().is_empty());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn deletion_wins_over_an_owner_source_created_after_the_snapshot() {
        let (store, dir) = temp_store();
        let c = store.create("owner source race").unwrap().id;
        let snapshot = store.load_including_retracted(&c).unwrap();
        assert!(snapshot.is_empty());
        let writer = Store::new(dir.clone()).unwrap();
        let original = writer.append(&c, "human", "message", vec![], "Owner message").unwrap();
        assert!(original.source_event.is_none());
        let source = format!("ev:owner-node/{}", original.id);
        let existing = store.import_once(&c, "human", "history", vec![], "Owner message",
            None, &source, Some("owner-node"), || panic!("existing source must not save files")).unwrap();
        assert!(matches!(existing, ImportResult::Existing(ref event) if event.id == original.id));
        writer.retract(&c, &original.id).unwrap();
        let before = fs::read(store.log_path(&c)).unwrap();
        let result = store.import_once(&c, "human", "message", vec![], "Owner message",
            None, &source, Some("owner-node"), || panic!("deleted owner source must not save files")).unwrap();
        assert!(matches!(result, ImportResult::Deleted));
        assert_eq!(fs::read(store.log_path(&c)).unwrap(), before);
        assert!(store.load(&c).unwrap().is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reconnect_transcripts_use_original_time_instead_of_arrival_sequence() {
        let (store, dir) = temp_store();
        let c = store.create("Offline edits").unwrap().id;
        for (source, text, timestamp) in [
            ("ev:pc/c", "arrived first", 300),
            ("ev:pc/a", "arrived second", 100),
            ("ev:pc/b", "arrived third", 200),
        ] {
            let result = store.import_once_at(&c, "human", "message", vec![], text,
                Some("PC".into()), source, None, Some(timestamp), || Ok(vec![])).unwrap();
            assert!(matches!(result, ImportResult::Inserted(ref event) if event.ts == timestamp));
        }
        let mut events = store.load(&c).unwrap();
        order_chronologically(&mut events);
        assert_eq!(events.iter().map(|event| event.text.as_str()).collect::<Vec<_>>(),
            vec!["arrived second", "arrived third", "arrived first"]);
        let replay = store.import_once_at(&c, "human", "message", vec![], "arrived second",
            Some("PC".into()), "ev:pc/a", None, Some(900),
            || panic!("a replay must not copy files")).unwrap();
        assert!(matches!(replay, ImportResult::Existing(ref event) if event.ts == 100));
        store.retract(&c, &events[0].id).unwrap();
        let before = fs::read(store.log_path(&c)).unwrap();
        let deleted = store.import_once_at(&c, "human", "message", vec![], "arrived second",
            Some("PC".into()), "ev:pc/a", None, Some(900),
            || panic!("deleted files must not be copied")).unwrap();
        assert!(matches!(deleted, ImportResult::Deleted));
        assert_eq!(fs::read(store.log_path(&c)).unwrap(), before);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn deletion_wins_import_check_is_atomic_across_store_handles() {
        use std::sync::{Arc, Barrier, atomic::{AtomicUsize, Ordering}};
        let (store, dir) = temp_store();
        let c = store.create("concurrent import").unwrap().id;
        let gate = Arc::new(Barrier::new(2));
        let saves = Arc::new(AtomicUsize::new(0));
        let import = || {
            let other = Store::new(dir.clone()).unwrap();
            gate.wait();
            other.import_once(&c, "human", "message", vec![], "Once",
                Some("Other computer".into()), "ev:other/once", None, || {
                    saves.fetch_add(1, Ordering::SeqCst);
                    Ok(vec![])
                }).unwrap()
        };
        let results = std::thread::scope(|scope| {
            let first = scope.spawn(import);
            let second = scope.spawn(import);
            [first.join().unwrap(), second.join().unwrap()]
        });
        assert_eq!(results.iter().filter(|result| matches!(result, ImportResult::Inserted(_))).count(), 1);
        assert_eq!(results.iter().filter(|result| matches!(result, ImportResult::Existing(_))).count(), 1);
        assert_eq!(saves.load(Ordering::SeqCst), 1);
        assert_eq!(store.load_including_retracted(&c).unwrap().len(), 1);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_deleted_human_message_leaves_every_load_but_not_the_log() {
        let (store, dir) = temp_store();
        let c = store.create("retract").unwrap().id;
        let kept = store.append(&c, "human", "message", vec![], "keep this").unwrap();
        let gone = store.append(&c, "human", "message", vec![], "never mind this").unwrap();
        let reply = store.append(&c, "claude", "message", vec![], "on it").unwrap();

        assert!(store.retract(&c, &reply.id).is_err(), "an AI's reply is not the human's to delete");
        assert_eq!(store.retract(&c, &gone.id).unwrap().text, "never mind this");
        assert!(store.retract(&c, &gone.id).is_err(), "already deleted");

        let ids: Vec<String> = store.load(&c).unwrap().into_iter().map(|e| e.id).collect();
        assert_eq!(ids, vec![kept.id, reply.id]);
        // The log stays append-only, and new entries keep counting from its real end.
        assert_eq!(store.last_seq(&c), 3);
        assert_eq!(store.append(&c, "human", "message", vec![], "next").unwrap().seq, 4);

        store.delete(&c).unwrap();
        assert!(!store.retracted_path(&c).exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn the_next_sequence_number_comes_from_the_end_of_the_log() {
        let (store, dir) = temp_store();
        let c = store.create("long").unwrap().id;
        assert_eq!(store.last_seq(&c), 0, "an empty conversation");
        let path = store.log_path(&c);
        // Longer than the first window, so the end is read without the start.
        let filler = "x".repeat(900);
        for n in 1..=200u64 {
            let event = store.append(&c, "human", "message", vec![], &format!("{n} {filler}")).unwrap();
            assert_eq!(event.seq, n);
        }
        assert!(fs::metadata(&path).unwrap().len() > TAIL_WINDOW * 2);
        assert_eq!(store.last_seq(&c), 200);
        assert_eq!(store.load(&c).unwrap().last().unwrap().seq, 200);

        // Every window size gives the whole-log answer, including ones smaller than an entry.
        for window in [1, 7, 512, 1024, 4096, u64::MAX] {
            assert_eq!(last_entry_within(&path, window).0, 200, "window {window}");
        }

        // An entry far longer than the window is still found.
        let huge = "y".repeat((TAIL_WINDOW * 3) as usize);
        let event = store.append(&c, "gpt", "message", vec![], &huge).unwrap();
        assert_eq!(event.seq, 201);
        assert_eq!(store.last_seq(&c), 201);

        // A half-written last line and a line that is not an event are both skipped.
        let mut log = OpenOptions::new().append(true).open(&path).unwrap();
        log.write_all(b"not an event\n{\"id\":\"cut").unwrap();
        drop(log);
        assert_eq!(store.last_seq(&c), 201);
        assert_eq!(last_entry_within(&path, 3), (201, event.ts));
        assert_eq!(store.load(&c).unwrap().last().unwrap().seq, 201);

        assert_eq!(store.last_seq("../outside"), 0, "an id that could name a path");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn replace_file_overwrites_and_removes_the_temporary_file() {
        let dir = std::env::temp_dir().join(format!("consilium-replace-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let (tmp, path) = (dir.join("a.json.tmp"), dir.join("a.json"));
        fs::write(&path, "old").unwrap();
        fs::write(&tmp, "new").unwrap();
        replace_file(&tmp, &path).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
        assert!(!tmp.exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_conversation_with_a_missing_or_zeroed_title_file_is_recovered_not_lost() {
        let (s, dir) = temp_store();
        let m = s.create("Plans").unwrap();
        s.append(&m.id, "human", "message", vec![], "Please install the tools").unwrap();
        s.append(&m.id, "claude", "message", vec![], "on it").unwrap();
        // A save cut off by a restart: the title file is all zeros.
        fs::write(s.meta_path(&m.id), vec![0u8; 202]).unwrap();
        let listed = s.list();
        assert_eq!(listed.len(), 1, "still listed");
        assert_eq!(listed[0].id, m.id);
        assert_eq!(listed[0].title, "Please install the tools");
        assert!(serde_json::from_str::<ConversationMeta>(&fs::read_to_string(s.meta_path(&m.id)).unwrap()).is_ok(), "rewritten once");
        // Missing, with the copy a failed save left behind: that copy wins.
        let mut renamed = s.meta(&m.id).unwrap();
        renamed.title = "Named by the human".into();
        fs::write(dir.join(format!("{}.json.tmp", m.id)), serde_json::to_vec(&renamed).unwrap()).unwrap();
        fs::remove_file(s.meta_path(&m.id)).unwrap();
        assert_eq!(s.meta(&m.id).unwrap().title, "Named by the human");
        // A title file with no log is not invented into a conversation.
        assert!(s.meta("0b1c2d3e-0000-4000-8000-000000000000").is_err());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn title_renames_advance_the_revision_without_reordering_the_chat() {
        let (s, dir) = temp_store();
        let created = s.create("Plans").unwrap();
        assert!(created.title_version.is_none());
        assert!(serde_json::to_value(&created).unwrap().get("title_version").is_none());
        assert_eq!(s.rename(&created.id, " Plans ").unwrap(), created, "a normalized no-op creates no revision");

        let prior = TitleVersion { at: u64::MAX - 2, id: "earlier-edit".into() };
        assert!(s.merge_title(&created.id, "From another computer", Some(prior.clone()), false).unwrap());
        let renamed = s.rename(&created.id, "Next plan").unwrap();
        let version = renamed.title_version.as_ref().unwrap();
        assert_eq!(version.at, prior.at + 1, "a future peer clock cannot make the next edit older");
        assert!(uuid::Uuid::parse_str(&version.id).is_ok());
        assert_eq!(renamed.updated, created.updated);
        assert_eq!(s.rename(&created.id, "Next plan").unwrap(), renamed);

        let exhausted = TitleVersion { at: u64::MAX, id: "last-edit".into() };
        assert!(s.merge_title(&created.id, "Last plan", Some(exhausted), false).unwrap());
        assert!(s.rename(&created.id, "Cannot wrap around").is_err());
        assert_eq!(s.meta(&created.id).unwrap().title, "Last plan");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn offline_title_conflicts_converge_independent_of_delivery_order() {
        let (s, dir) = temp_store();
        let a = s.create("Initial A").unwrap();
        let b = s.create("Initial B").unwrap();
        let first = TitleVersion { at: 42, id: "edit-a".into() };
        let winner = TitleVersion { at: 42, id: "edit-b".into() };
        assert!(s.merge_title(&a.id, "Title A", Some(first.clone()), false).unwrap());
        assert!(s.merge_title(&a.id, "Title B", Some(winner.clone()), false).unwrap());
        assert!(s.merge_title(&b.id, "Title B", Some(winner.clone()), false).unwrap());
        assert!(!s.merge_title(&b.id, "Title A", Some(first), true).unwrap());
        assert!(!s.merge_title(&a.id, "Different text for the same edit", Some(winner.clone()), true).unwrap());
        for id in [&a.id, &b.id] {
            let meta = s.meta(id).unwrap();
            assert_eq!(meta.title, "Title B");
            assert_eq!(meta.title_version.as_ref(), Some(&winner));
            assert!(!s.merge_title(id, "Old owner title", None, true).unwrap());
        }
        assert_eq!(s.meta(&a.id).unwrap().updated, a.updated);
        assert_eq!(s.meta(&b.id).unwrap().updated, b.updated);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn only_an_authoritative_legacy_title_can_normalize_an_unversioned_copy() {
        let (s, dir) = temp_store();
        let copy = s.create("Plans (Old computer name)").unwrap();
        assert!(!s.merge_title(&copy.id, "Untrusted legacy title", None, false).unwrap());
        assert!(s.merge_title(&copy.id, "Plans", None, true).unwrap());
        assert!(!s.merge_title(&copy.id, "Plans", None, true).unwrap());
        let normalized = s.meta(&copy.id).unwrap();
        assert_eq!(normalized.title, "Plans");
        assert!(normalized.title_version.is_none());
        assert_eq!(normalized.updated, copy.updated);

        let revision = TitleVersion { at: 1, id: "first-versioned-edit".into() };
        assert!(s.merge_title(&copy.id, "Plans", Some(revision.clone()), false).unwrap(), "an unchanged title still records a newer receipt");
        assert!(!s.merge_title(&copy.id, "Plans", Some(revision), false).unwrap());
        assert!(!s.merge_title(&copy.id, "Legacy replay", None, true).unwrap());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn metadata_recovery_keeps_the_newest_title_receipt_when_chat_times_tie() {
        let (s, dir) = temp_store();
        let c = s.create("Plans").unwrap();
        for (at, title) in [(2, "Newest title"), (1, "Stale title")] {
            let mut candidate = c.clone();
            candidate.title = title.into();
            candidate.title_version = Some(TitleVersion { at, id: format!("edit-{at}") });
            fs::write(
                dir.join(format!("{}.json-{at}.tmp", c.id)),
                serde_json::to_vec(&candidate).unwrap(),
            ).unwrap();
        }
        fs::remove_file(s.meta_path(&c.id)).unwrap();
        let recovered = s.meta(&c.id).unwrap();
        assert_eq!(recovered.title, "Newest title");
        assert_eq!(recovered.title_version, Some(TitleVersion { at: 2, id: "edit-2".into() }));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn title_receipts_survive_concurrent_message_and_workspace_metadata_updates() {
        let (s, dir) = temp_store();
        let c = s.create("Plans").unwrap();
        let s = std::sync::Arc::new(s);
        let threads: Vec<_> = (0..8)
            .map(|worker| {
                let (s, id) = (s.clone(), c.id.clone());
                std::thread::spawn(move || {
                    for step in 0..12 {
                        let edit = worker * 12 + step + 1;
                        s.append(&id, "human", "message", vec![], "A concurrent message").unwrap();
                        s.merge_title(
                            &id,
                            &format!("Plan {edit}"),
                            Some(TitleVersion { at: edit, id: format!("edit-{edit}") }),
                            false,
                        ).unwrap();
                        s.set_workspace(&id, None).unwrap();
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        let final_meta = s.meta(&c.id).unwrap();
        assert_eq!(final_meta.title, "Plan 96");
        assert_eq!(final_meta.title_version, Some(TitleVersion { at: 96, id: "edit-96".into() }));
        assert_eq!(s.last_seq(&c.id), 96);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn saves_from_two_processes_at_once_never_lose_the_file() {
        let (s, dir) = temp_store();
        let m = s.create("Plans").unwrap();
        let s = std::sync::Arc::new(s);
        let threads: Vec<_> = (0..8)
            .map(|i| {
                let (s, id) = (s.clone(), m.id.clone());
                std::thread::spawn(move || {
                    for j in 0..20 {
                        let _ = s.rename(&id, &format!("title {i}-{j}"));
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        assert!(s.meta(&m.id).unwrap().title.starts_with("title "));
        let leftovers = fs::read_dir(&dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".tmp")).count();
        assert_eq!(leftovers, 0, "no temporary files left behind");
        let _ = fs::remove_dir_all(dir);
    }

    fn temp_store() -> (Store, PathBuf) {
        let dir = std::env::temp_dir().join(format!("consilium-test-{}", uuid::Uuid::new_v4()));
        (Store::new(dir.clone()).unwrap(), dir)
    }

    #[test]
    fn a_blocked_ai_turn_keeps_its_request_so_it_can_be_approved() {
        let (store, dir) = temp_store();
        let c = store.create("x").unwrap();
        let blocked = store
            .append(&c.id, "gpt", "error", vec![], "GPT couldn't answer: approval required.\nREQUEST: Run it? ELEVATED_COMMAND_JSON: \"sudo true\"")
            .unwrap();
        assert_eq!(blocked.requests, vec![r#"Run it? ELEVATED_COMMAND_JSON: "sudo true""#.to_string()]);
        let mine = store.append(&c.id, "human", "error", vec![], "REQUEST: not an AI").unwrap();
        assert!(mine.requests.is_empty());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn blocked_append_leaves_other_conversations_writable() {
        use std::sync::{mpsc, Arc};
        use std::time::Duration;

        let (store, dir) = temp_store();
        let blocked_id = store.create("Held").unwrap().id;
        let available_id = store.create("Independent").unwrap().id;
        let held = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(store.append_lock_path(&blocked_id))
            .unwrap();
        held.lock().unwrap();
        let store = Arc::new(store);

        let (entered, waiting) = mpsc::channel();
        let (writer, id) = (store.clone(), blocked_id.clone());
        let blocked = std::thread::spawn(move || {
            let _ = entered.send(());
            writer.append(&id, "human", "message", vec![], "Wait for this conversation")
        });
        let started = waiting.recv_timeout(Duration::from_secs(5)).is_ok();
        // Give the first writer time to reach the deliberately held OS lock.
        std::thread::sleep(Duration::from_millis(100));

        let (completed, finished) = mpsc::channel();
        let (writer, id) = (store.clone(), available_id.clone());
        let independent = std::thread::spawn(move || {
            let result = writer.append(&id, "human", "message", vec![], "This can be written");
            let _ = completed.send(result);
        });
        let other_append = finished.recv_timeout(Duration::from_secs(5));
        let first_still_waiting = !blocked.is_finished();

        // Release the lock and finish both workers before asserting, even on a regression.
        drop(held);
        let first = blocked.join().unwrap();
        independent.join().unwrap();
        for id in [&blocked_id, &available_id] {
            let _ = fs::remove_file(store.log_path(id));
            let _ = fs::remove_file(store.meta_path(id));
            let _ = fs::remove_file(store.append_lock_path(id));
        }
        let _ = fs::remove_dir(dir);

        assert!(started, "the first append did not start");
        assert!(first_still_waiting, "the first append bypassed its held file lock");
        assert_eq!(first.unwrap().seq, 1);
        assert_eq!(other_append.expect("the unrelated append was blocked").unwrap().seq, 1);
    }

    #[test]
    fn two_processes_appending_never_share_a_sequence_number() {
        // Two stores on one folder stand for the app and the terminal command.
        let (a, dir) = temp_store();
        let b = Store::new(dir.clone()).unwrap();
        let c = a.create("x").unwrap();
        let (a, b) = (std::sync::Arc::new(a), std::sync::Arc::new(b));
        let threads: Vec<_> = [a.clone(), b.clone()]
            .into_iter()
            .map(|s| {
                let id = c.id.clone();
                std::thread::spawn(move || {
                    for i in 0..25 {
                        s.append(&id, "human", "message", vec![], &format!("m{i}")).unwrap();
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        let seqs: Vec<u64> = a.load(&c.id).unwrap().iter().map(|e| e.seq).collect();
        assert_eq!(seqs, (1..=50).collect::<Vec<u64>>());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn one_process_at_a_time_runs_a_conversation() {
        let (a, dir) = temp_store();
        let b = Store::new(dir.clone()).unwrap();
        let c = a.create("x").unwrap();
        let lock = a.try_turn_lock(&c.id).expect("free at first");
        assert!(b.try_turn_lock(&c.id).is_none());
        assert!(b.turn_locked(&c.id));
        drop(lock);
        assert!(!b.turn_locked(&c.id));
        assert!(b.try_turn_lock(&c.id).is_some());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn checks_at_the_same_moment_do_not_take_each_other_for_a_turn() {
        let (store, dir) = temp_store();
        let store = std::sync::Arc::new(store);
        let id = store.create("x").unwrap().id;
        drop(store.try_turn_lock(&id).expect("free at first"));
        let checks: Vec<_> = (0..4)
            .map(|_| {
                let (store, id) = (store.clone(), id.clone());
                std::thread::spawn(move || (0..500).filter(|_| store.turn_locked(&id) || store.turn_lock_state(&id) == Some(true)).count())
            })
            .collect();
        let wrong: usize = checks.into_iter().map(|check| check.join().unwrap()).sum();
        assert_eq!(wrong, 0, "no turn was running");

        // A turn that starts during a check waits for it, instead of finding "another turn".
        let check = OpenOptions::new().write(true).open(store.turn_lock_path(&id)).unwrap();
        check.lock_shared().unwrap();
        assert!(matches!(store.probe_turn_lock(&id), TurnProbe::Unknown), "a check is no turn");
        assert!(!store.turn_locked(&id));
        drop(check);
        let turn = store.try_turn_lock(&id).expect("free once the check is over");
        assert!(matches!(store.probe_turn_lock(&id), TurnProbe::Held));
        assert_eq!(store.turn_lock_state(&id), Some(true));
        drop(turn);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_released_turn_lock_is_free_even_while_a_starting_program_has_a_copy() {
        let (store, dir) = temp_store();
        let c = store.create("x").unwrap();
        let lock = store.try_turn_lock(&c.id).expect("free at first");
        // Stands in for the copy a child process holds between fork and exec.
        let copy = lock.file.try_clone().unwrap();
        drop(lock);
        assert!(!store.turn_locked(&c.id));
        drop(copy);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bulk_delete_reports_a_log_removal_failure_without_hiding_the_conversation() {
        let (store, dir) = temp_store();
        let conversation = store.create("cannot remove log").unwrap();
        store.append(&conversation.id, "human", "message", vec![], "retained").unwrap();
        let log = store.log_path(&conversation.id);
        fs::remove_file(&log).unwrap();
        // A directory at the log path makes remove_file fail consistently on every supported OS.
        fs::create_dir(&log).unwrap();

        let error = store.delete_many(std::slice::from_ref(&conversation.id)).unwrap_err();
        assert!(error.contains(&format!("{}.jsonl", conversation.id)), "{error}");
        assert!(
            store.meta_path(&conversation.id).exists(),
            "a failed log removal must leave the conversation visible for retry"
        );
        assert_eq!(store.list().len(), 1);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bulk_delete_tolerates_a_missing_log_or_metadata_file() {
        let (store, dir) = temp_store();
        let without_log = store.create("missing log").unwrap();
        store.append(&without_log.id, "human", "message", vec![], "remove metadata").unwrap();
        fs::remove_file(store.log_path(&without_log.id)).unwrap();
        let without_meta = store.create("missing metadata").unwrap();
        store.append(&without_meta.id, "human", "message", vec![], "remove log").unwrap();
        fs::remove_file(store.meta_path(&without_meta.id)).unwrap();

        let ids = vec![without_log.id.clone(), without_meta.id.clone()];
        assert_eq!(store.delete_many(&ids).unwrap(), 2);
        assert!(!store.meta_path(&without_log.id).exists());
        assert!(!store.log_path(&without_meta.id).exists());
        assert!(store.list().is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn late_writers_cannot_recreate_a_deleted_conversation() {
        let (store, dir) = temp_store();
        let id = store.create("Deleted chat").unwrap().id;
        let stale = Store::new(dir.clone()).unwrap();
        store.delete(&id).unwrap();

        assert!(stale.try_turn_lock(&id).is_none());
        assert!(stale.append(&id, "gpt", "message", vec![], "Stale reply").is_err());
        let replay = stale.import_once(&id, "human", "message", vec![], "Late message", None,
            "ev:peer/event", None, || panic!("deleted chats must not import attachments"));
        assert!(matches!(replay.unwrap(), ImportResult::Deleted));
        let live = stale.import_new_with_trigger(&id, "human", "message", vec![], "Late message", None,
            "ev:peer/live", None, None, || panic!("deleted chats must not import live attachments"));
        assert!(matches!(live.unwrap(), ImportResult::Deleted));
        assert!(!store.log_path(&id).exists());
        assert!(store.list().is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bulk_delete_is_all_or_nothing_while_a_conversation_is_running() {
        let (store, dir) = temp_store();
        let one = store.create("one").unwrap();
        let two = store.create("two").unwrap();
        store.append(&one.id, "human", "message", vec![], "first").unwrap();
        store.append(&two.id, "human", "message", vec![], "second").unwrap();
        fs::create_dir_all(store.files_dir(&one.id)).unwrap();
        fs::write(store.files_dir(&one.id).join("attachment.txt"), "kept until confirmed").unwrap();
        fs::write(
            store.dir.join(format!("{}.tasks.json", one.id)),
            r#"{"tasks":[{"id":7,"title":"Survive deletion","status":"doing","owner":"gpt","by":"gpt","updated":1}],"next":7}"#,
        )
        .unwrap();
        fs::write(store.handoff_path(&one.id).unwrap(), "handoff").unwrap();
        crate::waiting::set_ci(store.dir(), &one.id, "gpt", "abcdef1").unwrap();
        let ids = vec![one.id.clone(), two.id.clone()];

        let running = store.try_turn_lock(&two.id).unwrap();
        assert!(store.delete_many(&ids).is_err());
        assert_eq!(store.list().len(), 2, "a busy conversation leaves every conversation intact");
        assert!(store.files_dir(&one.id).is_dir());

        drop(running);
        assert_eq!(store.delete_many(&ids).unwrap(), 2);
        assert!(store.list().is_empty());
        assert!(!store.files_dir(&one.id).exists());
        assert!(!store.dir.join(format!("{}.tasks.json", one.id)).exists());
        assert!(store.dir.join("network.tasks.json").exists());
        assert_eq!(
            crate::tasks::load(store.dir(), &two.id).tasks[0].title,
            "Survive deletion"
        );
        assert!(!store.handoff_path(&one.id).unwrap().exists());
        assert!(!store.is_waiting(&one.id, "gpt"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_stop_request_counts_once_and_only_for_a_later_turn() {
        let (s, dir) = temp_store();
        let c = s.create("x").unwrap();
        s.request_stop(&c.id).unwrap();
        assert!(!s.take_stop_request(&c.id, now_ms() + 60_000), "older than the turn: ignored");
        assert!(!s.take_stop_request(&c.id, 0), "and used up");
        s.request_stop(&c.id).unwrap();
        assert!(s.take_stop_request(&c.id, 0));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn stopped_peer_receipts_survive_the_stop_request_and_merge_across_store_handles() {
        let (store, dir) = temp_store();
        let conversation = store.create("Stopped receipts").unwrap().id;
        let path = store.stopped_peer_receipts_path(&conversation);
        store.record_stopped_peer_receipts(&conversation, []).unwrap();
        assert!(!path.exists());

        store.request_stop(&conversation).unwrap();
        store.record_stopped_peer_receipts(&conversation, ["first".into()]).unwrap();
        assert!(store.take_stop_request(&conversation, 0));
        let reopened = Store::new(dir.clone()).unwrap();
        reopened.record_stopped_peer_receipts(&conversation, ["first".into(), "second".into()]).unwrap();
        let stopped = store.stopped_peer_receipts(&conversation).unwrap();
        assert_eq!(stopped, HashSet::from(["first".into(), "second".into()]));

        let before = fs::read(&path).unwrap();
        store.record_stopped_peer_receipts(&conversation, stopped).unwrap();
        assert_eq!(fs::read(&path).unwrap(), before);
        store.delete(&conversation).unwrap();
        assert!(reopened.stopped_peer_receipts(&conversation).unwrap().is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn secrets_are_masked_before_they_are_saved_or_shared() {
        let (s, dir) = temp_store();
        let c = s.create("Keys").unwrap();
        let key = format!("ghp_{}", "A1b2".repeat(10));
        let e = s
            .append(
                &c.id,
                "gpt",
                "message",
                vec![],
                &format!("Found {key} in .env"),
            )
            .unwrap();
        assert_eq!(e.text, "Found [REDACTED GitHub token] in .env");
        let raw = fs::read_to_string(s.log_path(&c.id)).unwrap();
        assert!(!raw.contains(&key));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_relayed_human_source_is_present_in_the_first_durable_event() {
        let (store, dir) = temp_store();
        let conversation = store.create("Shared plans").unwrap().id;
        let source = "ev:remote-node/remote-human-message";
        let event = store.append_with_attachments_via_source(
            &conversation, vec!["claude".into()], "A linked reply", vec![], Some("PC"), Some(source),
        ).unwrap();
        assert_eq!(event.source_event.as_deref(), Some(source));
        assert_eq!(event.via.as_deref(), Some("PC"));
        assert_eq!(event.sender, "human");
        let reopened = Store::new(dir.clone()).unwrap();
        assert_eq!(reopened.load(&conversation).unwrap(), vec![event]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn append_and_load_round_trip_with_sequence_numbers() {
        let (s, dir) = temp_store();
        let c = s.create("New conversation").unwrap();
        s.append(&c.id, "human", "message", vec!["gpt".into()], "Plan the app\nREQUEST: no").unwrap();
        let e2 = s.append(&c.id, "gpt", "message", vec![], "Sure.\nREQUEST: pick a name").unwrap();
        let events = s.load(&c.id).unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].seq, 1);
        assert_eq!(e2.seq, 2);
        assert_eq!(events[1].requests, vec!["pick a name".to_string()]);
        assert_eq!(s.meta(&c.id).unwrap().title, "Plan the app");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn entries_saved_in_one_millisecond_keep_their_order() {
        assert_eq!(after_entry(100, 100), 101);
        assert_eq!(after_entry(103, 100), 104, "a burst runs slightly ahead of the clock");
        assert_eq!(after_entry(99, 100), 100);
        assert_eq!(after_entry(0, 0), 1);
        assert_eq!(after_entry(1_100, 100), 100, "another computer's clock is not followed");

        let (s, dir) = temp_store();
        let c = s.create("Burst").unwrap();
        for at in 0..40 {
            s.append(&c.id, "human", "message", vec![], &format!("{at}")).unwrap();
        }
        let mut events = s.load(&c.id).unwrap();
        assert!(events.windows(2).all(|pair| pair[0].ts < pair[1].ts));
        order_chronologically(&mut events);
        assert!(events.windows(2).all(|pair| pair[0].seq < pair[1].seq));

        let ts = events.last().unwrap().ts;
        for source in ["ev:pc/z", "ev:pc/a"] {
            let imported = s.import_once_at(&c.id, "human", "message", vec![], "linked",
                Some("PC".into()), source, None, Some(ts), || Ok(vec![])).unwrap();
            assert!(matches!(imported, ImportResult::Inserted(e) if e.ts == ts));
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn todays_usage_counts_only_conversations_touched_today() {
        let (s, dir) = temp_store();
        let (old, new) = (s.create("old").unwrap(), s.create("new").unwrap());
        let usage = TokenUsage { input_tokens: 10, output_tokens: 5, total_tokens: 15, ..TokenUsage::default() };
        let before = s.append_with_usage(&old.id, "gpt", "message", vec![], "a", Some(usage)).unwrap();
        let today = s.append_with_usage(&new.id, "claude", "message", vec![], "b", Some(usage)).unwrap();

        // The day begins at the newer message: the older conversation is left unread.
        let day_start = today.ts.max(before.ts + 1);
        let report = s.token_usage_report(&old.id, day_start).unwrap();
        assert_eq!(report.conversation["gpt"].total_tokens, 15, "the open conversation is always whole");
        if today.ts >= day_start {
            assert_eq!(report.today["claude"].total_tokens, 15);
        }
        assert!(!report.today.contains_key("gpt"), "nothing from before today is counted");
        // A message written exactly as the day begins belongs to today.
        let all = s.token_usage_report(&old.id, before.ts).unwrap();
        assert_eq!(all.today["gpt"].total_tokens, 15);
        assert_eq!(all.today["claude"].total_tokens, 15);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_logs_tail_starts_on_a_whole_line_and_says_when_the_beginning_was_left_out() {
        let (s, dir) = temp_store();
        let c = s.create("long").unwrap();
        // A character of several bytes, so a cut by bytes can land inside it.
        for n in 0..40 {
            s.append(&c.id, "human", "message", vec![], &format!("message {n} \u{2026}\u{00e9}")).unwrap();
        }
        let whole = s.raw_log(&c.id).unwrap();
        assert_eq!(s.raw_log_tail(&c.id, u64::MAX), Some((whole.clone(), false)));
        assert_eq!(s.raw_log_tail(&c.id, whole.len() as u64), Some((whole.clone(), false)));
        for max in [257, 1_000, whole.len() as u64 - 1] {
            let (tail, cut) = s.raw_log_tail(&c.id, max).unwrap();
            assert!(cut && tail.len() as u64 <= max && whole.ends_with(&tail), "{max}");
            assert!(tail.lines().all(|line| serde_json::from_str::<Event>(line).is_ok()), "{max}: {tail}");
        }
        // Shorter than one line: nothing whole fits.
        assert_eq!(s.raw_log_tail(&c.id, 1), Some((String::new(), true)));
        assert_eq!(s.raw_log_tail("not-an-id", 100), None);
        assert_eq!(s.raw_log_tail(&uuid::Uuid::new_v4().to_string(), 100), None);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn token_usage_round_trips_and_aggregates_by_agent() {
        let (s, dir) = temp_store();
        let one = s.create("one").unwrap();
        let two = s.create("two").unwrap();
        let usage = TokenUsage {
            input_tokens: 10,
            output_tokens: 5,
            cache_read_tokens: 3,
            total_tokens: 15,
            output_rate_milli: Some(48_200),
            ..TokenUsage::default()
        };
        s.append_with_usage(&one.id, "gpt", "message", vec![], "a", Some(usage))
            .unwrap();
        s.append_with_usage(&one.id, "gpt", "message", vec![], "b", Some(usage))
            .unwrap();
        s.append_with_usage(&two.id, "claude", "message", vec![], "c", Some(usage))
            .unwrap();

        let report = s.token_usage_report(&one.id, 0).unwrap();
        assert_eq!(report.conversation["gpt"].total_tokens, 30);
        assert_eq!(report.conversation["gpt"].output_rate_milli, None);
        assert_eq!(report.conversation["gpt"].cache_read_tokens, 6);
        assert_eq!(report.today["gpt"].total_tokens, 30);
        assert_eq!(report.today["claude"].total_tokens, 15);
        assert_eq!(s.load(&one.id).unwrap()[0].usage, Some(usage));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn old_events_without_usage_still_load() {
        let line = r#"{"id":"x","seq":1,"ts":0,"conversation":"c","sender":"human","kind":"message","to":[],"text":"hi","requests":[],"add_ai":[]}"#;
        let event: Event = serde_json::from_str(line).unwrap();
        assert_eq!(event.usage, None);
    }

    #[test]
    fn partial_last_line_is_ignored() {
        let (s, dir) = temp_store();
        let c = s.create("x").unwrap();
        s.append(&c.id, "human", "message", vec![], "hello").unwrap();
        let mut f = OpenOptions::new().append(true).open(s.log_path(&c.id)).unwrap();
        f.write_all(b"{\"id\":\"half-writ").unwrap();
        assert_eq!(s.load(&c.id).unwrap().len(), 1);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn ids_that_could_name_paths_are_refused() {
        let (s, dir) = temp_store();
        assert!(s.load("../../etc/passwd").is_err());
        assert!(s.append("..", "human", "message", vec![], "x").is_err());
        assert!(valid_id("123e4567-e89b-12d3-a456-426614174000"));
        assert!(!valid_id("123e4567-e89b-12d3-a456-42661417400/"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn add_ai_lines_are_parsed_by_id_or_name() {
        assert_eq!(add_ai_in("Let's bring in help.\nADD_AI: Gemini\nadd_ai: claude, nobody"), vec!["gemini", "claude"]);
        assert!(add_ai_in("we could ADD_AI: gemini later").is_empty(), "only at the start of a line");
    }

    #[test]
    fn unicode_lines_and_directives_append_without_interrupting_conversations() {
        let (store, dir) = temp_store();
        let chat = store.create("Unicode test").unwrap();
        let message = "abcdefg🚀 ordinary text\nabcdefé ordinary text\n  request: Verify café\nADD_AI: Gemini";
        let event = store.append(&chat.id, "claude", "message", vec![], message).unwrap();
        assert_eq!(event.requests, vec!["Verify café"]);
        assert_eq!(event.add_ai, vec!["gemini"]);

        let following = store.append(&chat.id, "human", "message", vec![], "Continue").unwrap();
        assert_eq!(following.seq, event.seq + 1);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn linked_file_repairs_survive_restart_without_rewriting_history_or_sequence() {
        let (store, dir) = temp_store();
        let chat = store.create("Linked file repair").unwrap();
        let event = store.append_imported(&chat.id, "human", "message", vec![], "A historical document",
            Some("Mac".into()), Some("ev:owner/document".into())).unwrap();
        let original = fs::read(store.log_path(&chat.id)).unwrap();
        let attachment = crate::attach::save(&store.files_dir(&chat.id), "recovered.txt", b"kept document").unwrap();
        let repaired = store.repair_attachments(&chat.id, &event.id, |_| Ok(Some(vec![attachment.clone()]))).unwrap().unwrap();
        assert_eq!(repaired.id, event.id);
        assert_eq!(repaired.source_event, event.source_event);
        assert_eq!(fs::read(store.log_path(&chat.id)).unwrap(), original);
        let restarted = Store::new(dir.clone()).unwrap();
        let loaded = restarted.load(&chat.id).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].attachments, vec![attachment]);
        let next = restarted.append(&chat.id, "human", "message", vec![], "After repair").unwrap();
        assert_eq!(next.seq, event.seq + 1);
        assert!(restarted.load(&chat.id).unwrap()[1].attachments.is_empty());
        restarted.delete(&chat.id).unwrap();
        assert!(!restarted.attachment_repairs_path(&chat.id).exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn linked_file_repairs_reject_foreign_paths_and_corruption_is_not_silently_ignored() {
        let (store, dir) = temp_store();
        let chat = store.create("Repair validation").unwrap();
        let event = store.append(&chat.id, "human", "message", vec![], "Keep my files").unwrap();
        let other = store.create("Other chat").unwrap();
        let foreign = crate::attach::save(&store.files_dir(&other.id), "foreign.txt", b"elsewhere").unwrap();
        assert!(store.repair_attachments(&chat.id, &event.id, |_| Ok(Some(vec![foreign]))).is_err());
        assert!(!store.attachment_repairs_path(&chat.id).exists());
        fs::write(store.attachment_repairs_path(&chat.id), b"incomplete repair metadata").unwrap();
        assert!(store.load(&chat.id).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn request_lines_are_parsed() {
        assert_eq!(
            requests_in("a\n  request: one\nREQUEST:\nREQUEST: two "),
            vec!["one".to_string(), "two".to_string()]
        );
    }
    #[test]
    fn zero_timestamps_keep_a_total_order_after_their_predecessor() {
        let event = |seq: u64, ts: u64| -> Event {
            serde_json::from_value(serde_json::json!({
                "id": format!("e{seq}"), "seq": seq, "ts": ts, "conversation": "c",
                "sender": "human", "kind": "message", "text": format!("{seq}"),
            }))
            .unwrap()
        };
        let seqs = |events: &[Event]| events.iter().map(|e| e.seq).collect::<Vec<u64>>();
        let mut events = vec![event(1, 300), event(2, 0), event(3, 100)];
        order_chronologically(&mut events);
        assert_eq!(seqs(&events), vec![3, 1, 2], "a zero ts follows the event logged before it");
        let mut events = vec![event(1, 300), event(2, 0), event(3, 300)];
        order_chronologically(&mut events);
        assert_eq!(seqs(&events), vec![1, 2, 3], "a zero ts sits right after its predecessor, before equal times");
        // Same 300/0/300 run with the source IDs swapped: the anchor's ID now sorts after its
        // same-time sibling, and the zero run must still follow the anchor rather than the sibling.
        let named = |id: &str, seq: u64, ts: u64| -> Event {
            serde_json::from_value(serde_json::json!({
                "id": id, "seq": seq, "ts": ts, "conversation": "c",
                "sender": "human", "kind": "message", "text": format!("{seq}"),
            }))
            .unwrap()
        };
        let mut events = vec![named("b", 1, 300), named("z", 2, 0), named("a", 3, 300)];
        order_chronologically(&mut events);
        assert_eq!(seqs(&events), vec![3, 1, 2], "a zero ts stays with its anchor when sibling IDs reverse");
        let mut events = vec![event(1, 0), event(2, 0), event(3, 50), event(4, 0), event(5, 20)];
        order_chronologically(&mut events);
        assert_eq!(seqs(&events), vec![1, 2, 5, 3, 4], "leading zeros stay first, in log order");
    }
}

