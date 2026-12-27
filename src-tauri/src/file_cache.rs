//! Small files that are read far more often than they change.
//!
//! The switched-off list, the list of AIs the human added and each runbook are read for every
//! council member on every request, and parsed again each time. A `FileCache` keeps the parsed
//! value and reads the file again only when its modified time or length changes, which costs one
//! look at the file's details instead of a read and a parse.
//!
//! Another program can change these files (a second copy of Consilium, the command line, a
//! person with an editor), so nothing here trusts memory over the disk:
//! - the file's details are looked at on every call;
//! - a file changed in the last few seconds is always read again, so two changes inside one tick
//!   of a coarse clock (some disks keep whole seconds) cannot leave an old value behind;
//! - the details are taken before the read, so a change that lands between the two is noticed on
//!   the next call.
//!
//! Code that reads a file in order to change it and write it back must read the file itself and
//! then call `forget`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

/// A file changed more recently than this is read again whatever its details say.
const SETTLE: Duration = Duration::from_secs(3);
/// Files remembered by one cache. Past it the cache starts again; it holds a handful in practice.
const MAX_FILES: usize = 256;

struct Entry<T> {
    modified: SystemTime,
    len: u64,
    value: T,
}

pub struct FileCache<T> {
    entries: Mutex<BTreeMap<PathBuf, Entry<T>>>,
}

impl<T: Clone> FileCache<T> {
    pub const fn new() -> Self {
        Self { entries: Mutex::new(BTreeMap::new()) }
    }

    /// The value `read` makes of the file at `path`, from memory when the file has not changed.
    /// `read` is given the path and decides what a missing or unreadable file means.
    pub fn get(&self, path: &Path, read: impl FnOnce(&Path) -> T) -> T {
        self.get_at(path, SystemTime::now(), read)
    }

    fn get_at(&self, path: &Path, now: SystemTime, read: impl FnOnce(&Path) -> T) -> T {
        let details = std::fs::metadata(path).ok().and_then(|m| Some((m.modified().ok()?, m.len())));
        let Some((modified, len)) = details else {
            // Missing, or a disk that keeps no times: nothing to compare, so nothing is kept.
            self.forget(path);
            return read(path);
        };
        let settled = now.duration_since(modified).is_ok_and(|age| age >= SETTLE);
        if settled {
            let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(entry) = entries.get(path) {
                if entry.modified == modified && entry.len == len {
                    return entry.value.clone();
                }
            }
        }
        let value = read(path);
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if entries.len() >= MAX_FILES && !entries.contains_key(path) {
            entries.clear();
        }
        entries.insert(path.to_path_buf(), Entry { modified, len, value: value.clone() });
        value
    }

    /// Drops what is remembered for `path`, after this program has written it.
    pub fn forget(&self, path: &Path) {
        self.entries.lock().unwrap_or_else(|e| e.into_inner()).remove(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    struct Folder(PathBuf);
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn folder() -> Folder {
        let dir = std::env::temp_dir().join(format!("consilium-file-cache-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Folder(dir)
    }

    fn text(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap_or_default()
    }

    /// A moment well after the file was written, so its details are trusted.
    fn later() -> SystemTime {
        SystemTime::now() + SETTLE * 2
    }

    #[test]
    fn an_unchanged_file_is_read_once() {
        let folder = folder();
        let path = folder.0.join("list.json");
        std::fs::write(&path, "one").unwrap();
        let cache = FileCache::new();
        let reads = Cell::new(0);
        let read = |p: &Path| {
            reads.set(reads.get() + 1);
            text(p)
        };
        for _ in 0..5 {
            assert_eq!(cache.get_at(&path, later(), read), "one");
        }
        assert_eq!(reads.get(), 1);
    }

    #[test]
    fn a_change_made_by_another_program_is_seen() {
        let folder = folder();
        let path = folder.0.join("list.json");
        std::fs::write(&path, "one").unwrap();
        let cache = FileCache::new();
        assert_eq!(cache.get_at(&path, later(), text), "one");
        // A different length is enough, whatever the clock says.
        std::fs::write(&path, "three").unwrap();
        assert_eq!(cache.get_at(&path, later(), text), "three");
        // The same length at a different time is enough too.
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        std::fs::write(&path, "THREE").unwrap();
        file.set_modified(SystemTime::now() + Duration::from_secs(60)).unwrap();
        assert_eq!(cache.get_at(&path, later() + Duration::from_secs(120), text), "THREE");
    }

    #[test]
    fn a_file_changed_a_moment_ago_is_always_read_again() {
        let folder = folder();
        let path = folder.0.join("list.json");
        std::fs::write(&path, "aaa").unwrap();
        let cache = FileCache::new();
        let stamp = std::fs::metadata(&path).unwrap().modified().unwrap();
        assert_eq!(cache.get(&path, text), "aaa");
        // Same length, and the clock is put back to the same tick: details alone cannot tell.
        std::fs::write(&path, "bbb").unwrap();
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(stamp).unwrap();
        assert_eq!(cache.get(&path, text), "bbb");
        // Once the file has settled, the newest value read is the one kept.
        assert_eq!(cache.get_at(&path, later(), |_| "not read".to_string()), "bbb");
    }

    #[test]
    fn a_missing_file_is_never_remembered() {
        let folder = folder();
        let path = folder.0.join("list.json");
        let cache = FileCache::new();
        assert_eq!(cache.get_at(&path, later(), text), "");
        std::fs::write(&path, "now here").unwrap();
        assert_eq!(cache.get_at(&path, later(), text), "now here");
        std::fs::remove_file(&path).unwrap();
        assert_eq!(cache.get_at(&path, later(), text), "");
    }

    #[test]
    fn forget_drops_one_file_and_the_cache_stays_bounded() {
        let folder = folder();
        let path = folder.0.join("list.json");
        std::fs::write(&path, "one").unwrap();
        let cache = FileCache::new();
        assert_eq!(cache.get_at(&path, later(), text), "one");
        cache.forget(&path);
        assert_eq!(cache.get_at(&path, later(), |_| "read again".to_string()), "read again");
        for n in 0..(MAX_FILES + 10) {
            let other = folder.0.join(format!("{n}.txt"));
            std::fs::write(&other, "x").unwrap();
            cache.get_at(&other, later(), text);
        }
        assert!(cache.entries.lock().unwrap().len() <= MAX_FILES);
    }
}
