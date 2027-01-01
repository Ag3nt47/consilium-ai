//! How Consilium's own small files are read before they are changed, and how one line is added to
//! a log. One rule for all of them: a file that cannot be read is not an empty file.
//!
//! - Missing: start from the defaults.
//! - Cannot be read just now (in use, no permission, a disk error): an error, and nothing is written.
//! - Read, but not understood (cut short, or from a later version): its bytes are kept beside it as
//!   `<name>.unreadable` before anything replaces it. Where a wrong answer would lose or reveal
//!   something for good, the caller refuses instead (`read_json`).
//!
//! What went wrong is told in the startup check, or as a note in the newest conversation when it
//! happens later. It names the file and never its contents: some of these files hold keys.

use std::collections::BTreeMap;
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde::de::DeserializeOwned;

/// Ownership of a short write, shared by the app and CLI.
/// Only a successful acquisition creates a guard. A failed contender must
/// never issue an unlock against the current owner's lock.
pub(crate) struct WriteLease(std::fs::File);

impl WriteLease {
    /// Wait for an exclusive lock when writers must serialize their changes.
    pub(crate) fn lock(file: std::fs::File) -> std::io::Result<Self> {
        file.lock()?;
        Ok(Self(file))
    }

    /// Try once and report a busy writer without waiting.
    pub(crate) fn acquire(path: &Path, busy: &'static str) -> std::io::Result<Self> {
        let file = std::fs::OpenOptions::new().create(true).truncate(false)
            .read(true).write(true).open(path)?;
        match file.try_lock() {
            Ok(()) => Ok(Self(file)),
            Err(std::fs::TryLockError::Error(error)) => Err(error),
            Err(std::fs::TryLockError::WouldBlock) => Err(std::io::Error::new(ErrorKind::WouldBlock, busy)),
        }
    }

    #[cfg(test)]
    pub(crate) fn duplicate(&self) -> std::fs::File {
        self.0.try_clone().unwrap()
    }
}

impl Drop for WriteLease {
    fn drop(&mut self) {
        // A process starting at the same time can inherit the file description
        // until exec. Closing our copy alone would leave the lock in place.
        let _ = self.0.unlock();
    }
}

/// Why a file gave no value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fault {
    /// It could not be read this time; trying again can work.
    Unavailable(ErrorKind),
    /// It was read, and is not what this version writes. Trying again gives the same.
    NotUnderstood,
}

impl Fault {
    pub fn of(self, path: &Path) -> String {
        let name = name_of(path);
        match self {
            Self::Unavailable(kind) => format!("{name} could not be read ({kind}). Nothing was changed; try again."),
            Self::NotUnderstood => format!("{name} is damaged, or was saved by a later version of Consilium. Nothing was changed."),
        }
    }
}

fn name_of(path: &Path) -> String {
    path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| "A saved file".into())
}

static PROBLEMS: Mutex<BTreeMap<PathBuf, String>> = Mutex::new(BTreeMap::new());

static TELL: OnceLock<Box<dyn Fn(String) + Send + Sync>> = OnceLock::new();

/// Tells the person, once for each different `text`, until `settled` is called for the same file.
pub(crate) fn problem(path: &Path, text: &str) {
    let known = PROBLEMS.lock().unwrap_or_else(|e| e.into_inner()).insert(path.to_path_buf(), text.to_string());
    if known.as_deref() == Some(text) {
        return;
    }
    eprintln!("[consilium] {text}");
    if TELL.get().is_some() {
        // Apart: the caller may hold the lock of the very file that telling has to read.
        let text = text.to_string();
        std::thread::spawn(move || if let Some(tell) = TELL.get() { tell(text) });
    }
}

/// Every problem so far, for the startup check. Each later one goes to `tell` as it happens.
pub(crate) fn report_to(tell: impl Fn(String) + Send + Sync + 'static) -> Vec<String> {
    let problems = PROBLEMS.lock().unwrap_or_else(|e| e.into_inner());
    let _ = TELL.set(Box::new(tell));
    problems.values().cloned().collect()
}

pub(crate) fn settled(path: &Path) {
    PROBLEMS.lock().unwrap_or_else(|e| e.into_inner()).remove(path);
}

/// The value saved at `path`; None when there is no such file.
pub(crate) fn read_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, Fault> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map(Some).map_err(|_| Fault::NotUnderstood),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(Fault::Unavailable(error.kind())),
    }
}

/// The value at `path` to show or to act on. When it cannot be read the defaults stand in, and the
/// person is told: what is on the screen then is not what was saved.
pub(crate) fn read_to_show<T: DeserializeOwned + Default>(path: &Path) -> T {
    match read_json(path) {
        Ok(value) => value.unwrap_or_default(),
        Err(fault) => {
            problem(path, &format!("{} Until then Consilium goes on without what it holds.", fault.of(path)));
            T::default()
        }
    }
}

/// The value at `path` for a change that will be written back. A file that is not understood is
/// copied aside first, so the change can go ahead and nothing is lost.
pub(crate) fn read_to_change<T: DeserializeOwned + Default>(path: &Path) -> Result<T, String> {
    match read_json(path) {
        Ok(value) => Ok(value.unwrap_or_default()),
        Err(Fault::NotUnderstood) => {
            keep_aside(path)?;
            Ok(T::default())
        }
        Err(fault) => Err(fault.of(path)),
    }
}

/// Copies a file that is not understood to `<name>.unreadable`, readable by its owner only. An
/// earlier, different copy is kept too.
pub(crate) fn keep_aside(path: &Path) -> Result<(), String> {
    let failed = |error: std::io::Error| format!("{} is damaged and could not be set aside ({}). Nothing was changed.", name_of(path), error.kind());
    let bytes = std::fs::read(path).map_err(failed)?;
    let mut aside = path.with_file_name(format!("{}.unreadable", name_of(path)));
    for number in 2.. {
        match std::fs::read(&aside) {
            Ok(kept) if kept == bytes => break,
            Ok(_) => aside = path.with_file_name(format!("{}.{number}.unreadable", name_of(path))),
            Err(error) if error.kind() == ErrorKind::NotFound => {
                crate::link::write_private(&aside, &bytes).map_err(|_| Fault::NotUnderstood.of(path))?;
                break;
            }
            Err(error) => return Err(failed(error)),
        }
    }
    problem(path, &format!(
        "{} was damaged, or saved by a later version of Consilium. It was set aside as {} and a new one was started.",
        name_of(path), name_of(&aside)
    ));
    Ok(())
}

/// Text for a change that will be written back: "" when there is no such file, and an error for
/// one that is not UTF-8 text or cannot be read.
pub(crate) fn text_to_change(path: &Path) -> Result<String, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(String::new()),
        Err(error) if error.kind() == ErrorKind::InvalidData => Err(format!("{} is not saved as UTF-8 text, so it was left as it is", name_of(path))),
        Err(error) => Err(Fault::Unavailable(error.kind()).of(path)),
    }
}

/// Adds one whole line to a log and flushes it. A line that an earlier crash left half written is
/// removed first, or this one would join it and both would be lost. The caller holds whatever
/// lock keeps other writers away.
pub(crate) fn append_line(path: &Path, line: &[u8]) -> std::io::Result<()> {
    // Read and write, not append: Windows refuses to shorten a file opened for appending only.
    let mut file = std::fs::OpenOptions::new().create(true).truncate(false).read(true).write(true).open(path)?;
    append_line_to(&mut file, line)
}

pub(crate) fn append_line_to(file: &mut std::fs::File, line: &[u8]) -> std::io::Result<()> {
    drop_partial_line(file)?;
    let end = file.seek(SeekFrom::End(0))?;
    let mut whole = Vec::with_capacity(line.len() + 1);
    whole.extend_from_slice(line);
    whole.push(b'\n');
    if let Err(error) = file.write_all(&whole).and_then(|_| file.sync_data()) {
        // A full disk can take part of a line. Without this the part would wait for the next one.
        let _ = file.set_len(end);
        return Err(error);
    }
    Ok(())
}

/// Removes an unfinished last line. Whole lines before it are not touched.
fn drop_partial_line(file: &mut std::fs::File) -> std::io::Result<()> {
    let mut end = file.metadata()?.len();
    let mut last = [0u8; 1];
    if end == 0 {
        return Ok(());
    }
    file.seek(SeekFrom::Start(end - 1))?;
    file.read_exact(&mut last)?;
    if last[0] == b'\n' {
        return Ok(());
    }
    let mut chunk = [0u8; 8192];
    while end > 0 {
        let start = end.saturating_sub(chunk.len() as u64);
        let part = &mut chunk[..(end - start) as usize];
        file.seek(SeekFrom::Start(start))?;
        file.read_exact(part)?;
        if let Some(index) = part.iter().rposition(|&byte| byte == b'\n') {
            end = start + index as u64 + 1;
            break;
        }
        end = start;
    }
    if file.set_len(end).is_err() {
        // Closed instead: the broken line is then skipped by itself when the log is read.
        file.seek(SeekFrom::End(0))?;
        file.write_all(b"\n")?;
    }
    Ok(())
}

/// A log as text. A character that was only half written spoils its own line and no other.
pub(crate) fn log_text(path: &Path) -> std::io::Result<String> {
    let bytes = std::fs::read(path)?;
    Ok(String::from_utf8(bytes).unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned()))
}

#[cfg(test)]
#[path = "saved_tests.rs"]
mod tests;
