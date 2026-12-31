//! How `link/mirrors.json` is kept, so that one message from a linked computer costs one short
//! line and not the whole file again.
//!
//! - `mirrors.json` is a checkpoint: the whole state, in the form every earlier release reads,
//!   with one more key, `journal`. That key names the journal that goes on from this checkpoint.
//! - `mirrors.journal.jsonl` holds what changed since, one line for each save. Only the sets that
//!   grow with every message are kept there (`Journaled`). A change to anything else writes a new
//!   checkpoint at once, so the other readers of `mirrors.json` always see it.
//!
//! What a crash can leave, and what is read back:
//! - half a last line: it is left out. That save never said it was done, so its packet is still in
//!   the durable inbox and is offered again.
//! - a new checkpoint beside the old journal: the names differ, so the journal is left out. The
//!   checkpoint already holds what it said.
//! - a whole line that makes no sense: nothing is read and sync pauses, as for a damaged
//!   `mirrors.json`. Starting from less than what was saved would file messages twice.
//!
//! An earlier release reads the checkpoint and does not know the journal. `fold` therefore writes
//! a checkpoint when it has been quiet for a moment and when the app ends, which leaves nothing in
//! the journal. After a hard stop an earlier release misses at most what was saved since the last
//! checkpoint: `FOLD_AFTER` lines. It can then show those messages twice; it loses none. When it
//! saves, the key goes away, and this release leaves the journal out when it comes back.
//!
//! The file as the last release without a journal wrote it is kept once as `mirrors.before-journal.json`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The form of the journal's lines. A journal with a higher number is not read.
const FORM: u32 = 1;
/// Lines after which the journal is folded into a new checkpoint.
pub(crate) const FOLD_AFTER: usize = 512;

/// A set of text that remembers what changed since it was last saved. It is written and read as a
/// plain list, so the checkpoint looks as it always did.
#[derive(Default)]
pub(crate) struct Journaled {
    items: HashSet<String>,
    /// What differs from the saved set: true for an item that is new, false for one that is gone.
    /// Adding and taking away the same item before a save leaves nothing here, which is what a
    /// caller does that undoes its change after a failed save.
    unsaved: Mutex<HashMap<String, bool>>,
    /// Set while everything but the journaled sets is written out for comparison.
    left_out: AtomicBool,
}

impl Journaled {
    pub fn insert(&mut self, item: String) -> bool {
        if self.items.contains(&item) {
            return false;
        }
        self.note(&item, true);
        self.items.insert(item)
    }

    pub fn remove(&mut self, item: &str) -> bool {
        if !self.items.remove(item) {
            return false;
        }
        self.note(item, false);
        true
    }

    pub fn extend(&mut self, items: impl IntoIterator<Item = String>) {
        for item in items {
            self.insert(item);
        }
    }

    #[cfg(test)]
    pub fn retain(&mut self, keep: impl Fn(&String) -> bool) {
        let gone: Vec<String> = self.items.iter().filter(|item| !keep(item)).cloned().collect();
        for item in gone {
            self.remove(&item);
        }
    }

    #[cfg(test)]
    pub fn clear(&mut self) {
        self.retain(|_| false);
    }

    fn note(&mut self, item: &str, here: bool) {
        let unsaved = self.unsaved.get_mut().unwrap_or_else(|e| e.into_inner());
        // The opposite change was not saved yet, so the two together change nothing.
        if unsaved.remove(item).is_none() {
            unsaved.insert(item.to_string(), here);
        }
    }

    fn pending(&self) -> std::sync::MutexGuard<'_, HashMap<String, bool>> {
        self.unsaved.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Puts a saved line back. It is part of what is saved, so nothing is noted.
    fn replay(&mut self, add: Vec<String>, remove: &[String]) {
        for item in remove {
            self.items.remove(item);
        }
        self.items.extend(add);
    }
}

impl std::ops::Deref for Journaled {
    type Target = HashSet<String>;
    fn deref(&self) -> &HashSet<String> {
        &self.items
    }
}

impl Serialize for Journaled {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.left_out.load(Ordering::Relaxed) {
            serializer.collect_seq(std::iter::empty::<&str>())
        } else {
            self.items.serialize(serializer)
        }
    }
}

impl<'de> Deserialize<'de> for Journaled {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self { items: HashSet::deserialize(deserializer)?, ..Self::default() })
    }
}

/// A saved state with sets that are journaled. The names are written in the journal, so they never
/// change.
pub(crate) trait Kept: Serialize + DeserializeOwned + Default {
    fn sets(&self) -> Vec<(&'static str, &Journaled)>;
    fn set_mut(&mut self, name: &str) -> Option<&mut Journaled>;
}

#[derive(Serialize)]
struct Checkpoint<'a, T> {
    #[serde(flatten)]
    state: &'a T,
    journal: &'a str,
}

#[derive(Default, Deserialize)]
struct Goes {
    #[serde(default)]
    journal: String,
}

#[derive(Serialize, Deserialize)]
struct Header {
    journal: u32,
    generation: String,
}

/// One save: for each set, what came and what went.
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Line {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    add: BTreeMap<String, Vec<String>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    remove: BTreeMap<String, Vec<String>>,
}

#[derive(Default)]
struct Saved {
    /// Everything but the journaled sets, as last saved. Saves that change nothing are common, and
    /// this keeps them away from the disk.
    rest: Vec<u8>,
    /// The journal that goes on from the checkpoint. Empty: the next save writes a checkpoint.
    generation: String,
    lines: usize,
    /// The checkpoint as this process left it. When it is no longer that file, somebody replaced or
    /// removed it, and lines would go on from something else.
    left: Option<(u64, SystemTime)>,
    last_line: Option<Instant>,
    /// The file on disk was written by a release without a journal and is to be kept once.
    keep_old: bool,
}

pub(crate) struct MirrorFile {
    path: PathBuf,
    journal: PathBuf,
    saved: Mutex<Saved>,
}

fn stamp(path: &Path) -> Option<(u64, SystemTime)> {
    let metadata = std::fs::metadata(path).ok().filter(|metadata| metadata.is_file())?;
    Some((metadata.len(), metadata.modified().ok()?))
}

/// Everything but the journaled sets.
fn rest_of<T: Kept>(state: &T) -> Result<Vec<u8>, String> {
    let hide = |hidden: bool| state.sets().iter().for_each(|(_, set)| set.left_out.store(hidden, Ordering::Relaxed));
    hide(true);
    let bytes = serde_json::to_vec(state);
    hide(false);
    bytes.map_err(|e| e.to_string())
}

/// The bytes at `path`; None when there is no such file. Another program can hold a file for a
/// moment, a virus scanner for one, so it is tried for half a second.
fn read_patiently(path: &Path) -> Result<Option<Vec<u8>>, String> {
    let mut tries = 0;
    loop {
        match std::fs::read(path) {
            Ok(bytes) => return Ok(Some(bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) if tries < 10 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(error) => return Err(paused(path, &format!("could not be read ({}).", error.kind()))),
        }
    }
}

fn paused(path: &Path, why: &str) -> String {
    format!("Sync with linked computers is paused: {} {why} It was left as it is. Restart Consilium to try again.", path.display())
}

const DAMAGED: &str = "is damaged, or was saved by a later version.";

/// Adds to `state` what the journal says came after the checkpoint. Returns how many lines did.
fn replay<T: Kept>(state: &mut T, bytes: &[u8], generation: &str) -> Result<usize, ()> {
    // What follows the last line end was being written when the app stopped.
    let whole = &bytes[..bytes.iter().rposition(|&byte| byte == b'\n').map_or(0, |at| at + 1)];
    let mut lines = whole.split_inclusive(|&byte| byte == b'\n');
    let Some(first) = lines.next() else { return Ok(0) };
    let header: Header = serde_json::from_slice(first).map_err(|_| ())?;
    if header.generation != generation {
        return Ok(0);
    }
    if header.journal != FORM {
        return Err(());
    }
    let mut count = 0;
    for line in lines {
        let mut line: Line = serde_json::from_slice(line).map_err(|_| ())?;
        let names: std::collections::BTreeSet<String> = line.add.keys().chain(line.remove.keys()).cloned().collect();
        for name in names {
            let set = state.set_mut(&name).ok_or(())?;
            set.replay(line.add.remove(&name).unwrap_or_default(), &line.remove.remove(&name).unwrap_or_default());
        }
        count += 1;
    }
    Ok(count)
}

impl MirrorFile {
    /// For a state that could not be read. Its owner refuses to save.
    pub fn closed(path: &Path) -> Self {
        Self { path: path.to_path_buf(), journal: path.with_file_name("mirrors.journal.jsonl"), saved: Mutex::default() }
    }

    /// Reads what was saved. Nothing is written here, whatever is found.
    pub fn open<T: Kept>(path: &Path) -> Result<(T, Self), String> {
        let file = Self::closed(path);
        let Some(bytes) = read_patiently(path)? else { return Ok((T::default(), file)) };
        let damaged = |path: &Path| paused(path, DAMAGED);
        let mut state: T = serde_json::from_slice(&bytes).map_err(|_| damaged(path))?;
        let goes: Goes = serde_json::from_slice(&bytes).map_err(|_| damaged(path))?;
        let mut lines = 0;
        if !goes.journal.is_empty() {
            if let Some(journal) = read_patiently(&file.journal)? {
                lines = replay(&mut state, &journal, &goes.journal).map_err(|_| damaged(&file.journal))?;
            }
        }
        *file.saved.lock().unwrap_or_else(|e| e.into_inner()) = Saved {
            rest: rest_of(&state)?,
            // The next save writes a checkpoint, so a journal is only ever added to by the process
            // that started it.
            generation: String::new(),
            lines,
            left: None,
            last_line: None,
            keep_old: goes.journal.is_empty(),
        };
        Ok((state, file))
    }

    /// Saves `state`. What it said was saved survives a crash.
    pub fn save<T: Kept>(&self, state: &T) -> Result<(), String> {
        let rest = rest_of(state)?;
        let mut saved = self.saved.lock().unwrap_or_else(|e| e.into_inner());
        let same = saved.rest == rest;
        if same && state.sets().iter().all(|(_, set)| set.pending().is_empty()) {
            return Ok(());
        }
        if same && !saved.generation.is_empty() && saved.lines < FOLD_AFTER && saved.left.is_some() && saved.left == stamp(&self.path) {
            if self.add_line(state, &mut saved).is_ok() {
                state.sets().iter().for_each(|(_, set)| set.pending().clear());
                return Ok(());
            }
            // A line that could not be written, or perhaps could: the journal is given up and the
            // whole state is written, which is what every save did before there was a journal.
            saved.generation.clear();
        }
        self.checkpoint(state, rest, &mut saved)
    }

    fn add_line<T: Kept>(&self, state: &T, saved: &mut Saved) -> std::io::Result<()> {
        let mut line = Line::default();
        for (name, set) in state.sets() {
            for (item, here) in set.pending().iter() {
                let side = if *here { &mut line.add } else { &mut line.remove };
                side.entry(name.to_string()).or_default().push(item.clone());
            }
        }
        let line = serde_json::to_vec(&line)?;
        if saved.lines == 0 {
            // Written whole and put in place, which also replaces the journal of the last checkpoint.
            let mut bytes = serde_json::to_vec(&Header { journal: FORM, generation: saved.generation.clone() })?;
            bytes.push(b'\n');
            bytes.extend_from_slice(&line);
            bytes.push(b'\n');
            crate::store::write_atomic(&self.journal, &bytes)?;
        } else {
            crate::saved::append_line(&self.journal, &line)?;
        }
        saved.lines += 1;
        saved.last_line = Some(Instant::now());
        Ok(())
    }

    fn checkpoint<T: Kept>(&self, state: &T, rest: Vec<u8>, saved: &mut Saved) -> Result<(), String> {
        if saved.keep_old {
            let kept = self.path.with_file_name("mirrors.before-journal.json");
            // The checkpoint is in the old form too, so a copy that cannot be made stops nothing.
            if !kept.exists() {
                let _ = std::fs::read(&self.path).and_then(|bytes| crate::store::write_atomic(&kept, &bytes));
            }
            saved.keep_old = false;
        }
        let generation = uuid::Uuid::new_v4().to_string();
        let bytes = serde_json::to_vec(&Checkpoint { state, journal: &generation }).map_err(|e| e.to_string())?;
        crate::store::write_atomic(&self.path, &bytes).map_err(|e| e.to_string())?;
        // Where a folder can be flushed this makes the new name last before a journal follows it.
        if let Some(folder) = self.path.parent() {
            let _ = std::fs::File::open(folder).and_then(|folder| folder.sync_all());
        }
        state.sets().iter().for_each(|(_, set)| set.pending().clear());
        *saved = Saved { rest, generation, lines: 0, left: stamp(&self.path), last_line: None, keep_old: false };
        Ok(())
    }

    /// Writes a checkpoint when the journal holds something and nothing was added for `quiet`.
    pub fn fold<T: Kept>(&self, state: &T, quiet: Duration) -> Result<(), String> {
        let mut saved = self.saved.lock().unwrap_or_else(|e| e.into_inner());
        if saved.lines == 0 || saved.last_line.is_some_and(|at| at.elapsed() < quiet) {
            return Ok(());
        }
        let rest = rest_of(state)?;
        self.checkpoint(state, rest, &mut saved)
    }
}
