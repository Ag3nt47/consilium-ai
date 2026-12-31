//! The two kinds of file the measuring features keep in Consilium's data folder: a small JSON file
//! that is read often and changed now and then, and a log of one JSON value a line.
//!
//! Both belong to this computer. Nothing here is put into a prompt, sent to a linked computer or
//! added to an export by being saved.

use crate::file_cache::FileCache;
use serde::{de::DeserializeOwned, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// One JSON value, such as a feature's settings or the work it has under way.
pub(crate) struct JsonFile<T> {
    name: &'static str,
    write: Mutex<()>,
    cache: FileCache<T>,
}

impl<T: Clone + Default + Serialize + DeserializeOwned> JsonFile<T> {
    pub(crate) const fn new(name: &'static str) -> Self {
        Self { name, write: Mutex::new(()), cache: FileCache::new() }
    }

    pub(crate) fn read(&self, data: &Path) -> T {
        self.cache.get(&data.join(self.name), crate::saved::read_to_show)
    }

    /// Changes the value and saves it. When `change` gives an error nothing is saved.
    pub(crate) fn change<R>(&self, data: &Path, change: impl FnOnce(&mut T) -> Result<R, String>) -> Result<R, String> {
        let _one = self.write.lock().unwrap_or_else(|e| e.into_inner());
        let path = data.join(self.name);
        let mut value: T = crate::saved::read_to_change(&path)?;
        let result = change(&mut value)?;
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
        }
        let bytes = serde_json::to_vec_pretty(&value).map_err(|e| e.to_string())?;
        crate::store::write_atomic(&path, &bytes).map_err(|e| format!("{} could not be saved: {e}", self.name))?;
        self.cache.forget(&path);
        Ok(result)
    }
}

/// A log. Past `most` bytes it is set aside as `<name>.1` and a new one is started, so it never
/// takes more than twice that.
pub(crate) struct LineLog {
    name: &'static str,
    most: u64,
    write: Mutex<()>,
}

impl LineLog {
    pub(crate) const fn new(name: &'static str, most: u64) -> Self {
        Self { name, most, write: Mutex::new(()) }
    }

    fn paths(&self, data: &Path) -> [PathBuf; 2] {
        [data.join(format!("{}.1", self.name)), data.join(self.name)]
    }

    pub(crate) fn add<T: Serialize>(&self, data: &Path, value: &T) -> Result<(), String> {
        let _one = self.write.lock().unwrap_or_else(|e| e.into_inner());
        let [aside, path] = self.paths(data);
        let line = serde_json::to_vec(value).map_err(|e| e.to_string())?;
        let saved = || -> std::io::Result<()> {
            if let Some(folder) = path.parent() {
                std::fs::create_dir_all(folder)?;
            }
            if std::fs::metadata(&path).is_ok_and(|meta| meta.len() > self.most) {
                std::fs::rename(&path, &aside)?;
            }
            crate::saved::append_line(&path, &line)
        };
        saved().map_err(|e| format!("{} could not be written: {e}", self.name))
    }

    /// Every line, oldest first. One that cannot be read (written by a newer version, say) is
    /// skipped.
    pub(crate) fn all<T: DeserializeOwned>(&self, data: &Path) -> Vec<T> {
        self.paths(data).iter()
            .flat_map(|path| crate::saved::log_text(path).unwrap_or_default().lines()
                .filter_map(|line| serde_json::from_str(line).ok()).collect::<Vec<T>>())
            .collect()
    }

    pub(crate) fn clear(&self, data: &Path) -> Result<(), String> {
        let _one = self.write.lock().unwrap_or_else(|e| e.into_inner());
        for path in self.paths(data) {
            match std::fs::remove_file(&path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(format!("{} could not be deleted: {error}", self.name)),
                _ => {}
            }
        }
        Ok(())
    }
}

/// What features kept of a conversation outside its own files goes when the person deletes it,
/// alone or with all others. Work the person started in a panel (a repair, a worker's job, a map)
/// stays there until they remove it in that panel.
pub(crate) fn forget_conversation(data: &Path, conversation: &str) {
    crate::mission::forget(data, conversation);
    crate::night_shift::forget_conversation(data, conversation);
    crate::oscillation::forget(data, conversation);
    crate::command_guard::forget_conversation(data, conversation);
    crate::live_runs::forget_conversation(data, conversation);
    crate::council_rounds::forget_conversation(data, conversation);
    crate::mentor::forget_conversation(data, conversation);
    crate::preflight::forget_conversation(data, conversation);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::temp;

    #[test]
    fn a_refused_change_saves_nothing_and_a_kept_one_is_read_back() {
        static FILE: JsonFile<Vec<u32>> = JsonFile::new("sub/numbers.json");
        let data = temp("json-file");
        assert!(FILE.read(&data.0).is_empty());
        FILE.change(&data.0, |all| { all.push(1); Ok(()) }).unwrap();
        assert_eq!(FILE.change(&data.0, |all| -> Result<(), String> { all.push(2); Err("no".into()) }), Err("no".into()));
        assert_eq!(FILE.read(&data.0), [1]);
    }

    #[test]
    fn a_full_log_is_set_aside_once_and_a_broken_line_spoils_only_itself() {
        static LOG: LineLog = LineLog::new("sub/lines.jsonl", 40);
        let data = temp("line-log");
        for number in 0..60u32 {
            LOG.add(&data.0, &number).unwrap();
        }
        let kept: Vec<u32> = LOG.all(&data.0);
        assert_eq!(kept.last(), Some(&59));
        assert!(kept.len() < 60, "what is older than the part set aside is gone");
        assert!(kept.windows(2).all(|two| two[1] == two[0] + 1), "oldest first: {kept:?}");
        let path = data.0.join("sub/lines.jsonl");
        std::fs::write(&path, "1\nnot json\n2\n").unwrap();
        std::fs::remove_file(data.0.join("sub/lines.jsonl.1")).unwrap();
        assert_eq!(LOG.all::<u32>(&data.0), [1, 2]);
        LOG.clear(&data.0).unwrap();
        assert!(LOG.all::<u32>(&data.0).is_empty());
    }
}
