//! Files a card makes (a model, a table's numbers, a picture, a sound, a video), written to disk in
//! small pieces while they are made and moved to the place the person chose once they are whole.
//!
//! A 4K film can be hundreds of megabytes. Held in the window and handed over in one message it
//! needed several times that in memory, and the window could crash at the moment of saving, taking
//! an hour's work with it. Here no step holds more than one piece.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use base64::{engine::general_purpose::STANDARD, Engine as _};

use super::check_binary_destination;

/// The folder in Consilium's data where files being made are kept.
const FOLDER: &str = "exports-in-progress";
/// The most one file may be.
const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024 * 1024;
/// The most one piece may be, as base64: 16 MiB decoded.
const MAX_PIECE_CHARS: usize = 16 * 1024 * 1024 / 3 * 4 + 4;
/// Files being made or waiting for a place at one time.
const MAX_OPEN: usize = 16;

struct Staged {
    path: PathBuf,
    /// None once the file is finished: nothing more may be written to it.
    file: Option<File>,
    size: u64,
}

struct Exports {
    folder: PathBuf,
    open: Mutex<HashMap<String, Arc<Mutex<Staged>>>>,
}

fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

fn disk_error(error: &std::io::Error) -> String {
    if error.kind() == std::io::ErrorKind::StorageFull {
        "The disk is full, so the file could not be written.".into()
    } else {
        format!("Couldn't write the file: {error}")
    }
}

impl Exports {
    fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            open: Mutex::new(HashMap::new()),
        }
    }

    fn find(&self, id: &str) -> Result<Arc<Mutex<Staged>>, String> {
        held(&self.open)
            .get(id)
            .cloned()
            .ok_or_else(|| "That export is no longer open. Make it again.".into())
    }

    fn open(&self) -> Result<String, String> {
        let mut open = held(&self.open);
        if open.len() >= MAX_OPEN {
            return Err("Too many exports are waiting. Save or close some first.".into());
        }
        fs::create_dir_all(&self.folder).map_err(|error| disk_error(&error))?;
        let id = uuid::Uuid::new_v4().simple().to_string();
        let path = self.folder.join(format!("{id}.part"));
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|error| disk_error(&error))?;
        let staged = Staged {
            path,
            file: Some(file),
            size: 0,
        };
        open.insert(id.clone(), Arc::new(Mutex::new(staged)));
        Ok(id)
    }

    /// Writes one piece where it belongs. A video's header is filled in last, so a piece may go
    /// over what is already there, but never past the end: that would leave a hole.
    fn write(&self, id: &str, position: u64, piece: &str) -> Result<(), String> {
        if piece.len() > MAX_PIECE_CHARS {
            return Err("That piece of the file is too large.".into());
        }
        let bytes = STANDARD
            .decode(piece)
            .map_err(|_| "The file could not be read: a piece of it is not valid base64.")?;
        let staged = self.find(id)?;
        let mut staged = held(&staged);
        if position > staged.size {
            return Err("A piece of the file is missing.".into());
        }
        let end = position + bytes.len() as u64;
        if end > MAX_FILE_BYTES {
            return Err("The file is larger than 32 GiB.".into());
        }
        let file = staged
            .file
            .as_mut()
            .ok_or("That file is finished: nothing more can be added.")?;
        file.seek(SeekFrom::Start(position))
            .and_then(|_| file.write_all(&bytes))
            .map_err(|error| disk_error(&error))?;
        staged.size = staged.size.max(end);
        Ok(())
    }

    /// Moves the whole file to its place, or changes nothing there and keeps the file to try again.
    fn save_with(
        &self,
        id: &str,
        path: &Path,
        rename: impl Fn(&Path, &Path) -> std::io::Result<()>,
    ) -> Result<(), String> {
        check_binary_destination(path)?;
        let staged = self.find(id)?;
        let mut staged = held(&staged);
        if staged.size == 0 {
            return Err("There is nothing to save: the file is empty.".into());
        }
        if let Some(file) = &staged.file {
            file.sync_all().map_err(|error| disk_error(&error))?;
        }
        // Closed before it is moved: Windows does not move a file that is open.
        staged.file = None;
        // Another disk cannot take it by renaming: it is copied beside its place, then renamed.
        if rename(&staged.path, path).is_err() {
            copy_into_place(&staged.path, path, &rename)
                .map_err(|error| format!("Couldn't save the file: {}", disk_error(&error)))?;
            let _ = fs::remove_file(&staged.path);
        }
        drop(staged);
        held(&self.open).remove(id);
        Ok(())
    }

    fn discard(&self, id: &str) {
        let Some(staged) = held(&self.open).remove(id) else {
            return;
        };
        let mut staged = held(&staged);
        staged.file = None;
        let _ = fs::remove_file(&staged.path);
    }

    /// Removes what an earlier run left behind: files nobody can finish or save any more.
    fn tidy(&self) {
        let Ok(entries) = fs::read_dir(&self.folder) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|extension| extension == "part") {
                let _ = fs::remove_file(path);
            }
        }
    }
}

fn copy_into_place(
    from: &Path,
    to: &Path,
    rename: &impl Fn(&Path, &Path) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let name = to
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("export");
    let beside = to.with_file_name(format!(".{name}.{}.tmp", uuid::Uuid::new_v4().simple()));
    let result = (|| {
        let mut source = File::open(from)?;
        let mut copy = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&beside)?;
        std::io::copy(&mut source, &mut copy)?;
        copy.sync_all()?;
        drop(copy);
        rename(&beside, to)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&beside);
    }
    result
}

fn exports() -> Result<&'static Exports, String> {
    static EXPORTS: std::sync::OnceLock<Option<Exports>> = std::sync::OnceLock::new();
    EXPORTS
        .get_or_init(|| crate::data_dir().map(|data| Exports::new(data.join(FOLDER))))
        .as_ref()
        .ok_or_else(|| "Consilium's data folder could not be found.".into())
}

/// Called once as the app starts, before a window can make anything.
pub(crate) fn tidy() {
    if let Ok(exports) = exports() {
        exports.tidy();
    }
}

async fn off_the_window<T: Send + 'static>(
    work: impl FnOnce(&'static Exports) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(move || work(exports()?))
        .await
        .map_err(|error| format!("Couldn't write the file: {error}"))?
}

/// Begins a file a card is making, and gives the name to add to it by.
#[tauri::command]
pub(crate) async fn export_open() -> Result<String, String> {
    off_the_window(Exports::open).await
}

/// Adds one piece, as base64 in the standard alphabet, at its place in the file.
#[tauri::command]
pub(crate) async fn export_write(id: String, position: u64, piece: String) -> Result<(), String> {
    off_the_window(move |exports| exports.write(&id, position, &piece)).await
}

/// Moves the finished file to where the person chose in the system dialog.
#[tauri::command]
pub(crate) async fn export_save(id: String, path: String) -> Result<(), String> {
    off_the_window(move |exports| {
        exports.save_with(&id, Path::new(&path), |from, to| fs::rename(from, to))
    })
    .await
}

/// Gives a file up: the card was closed, or a newer video took its place.
#[tauri::command]
pub(crate) async fn export_discard(id: String) -> Result<(), String> {
    off_the_window(move |exports| {
        exports.discard(&id);
        Ok(())
    })
    .await
}

#[cfg(test)]
#[path = "staged_export_tests.rs"]
mod tests;
