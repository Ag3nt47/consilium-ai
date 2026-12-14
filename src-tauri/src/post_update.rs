//! Housekeeping after Consilium starts on a new version: removes files the update left behind
//! that the new version no longer needs.
//!
//! The installers already retire their own backups once the new version confirms it started, and
//! `update::sweep_stale` removes staged builds and download work folders at every startup. This
//! covers what builds up around them on a long-lived install:
//!
//! - data of features a later version retired (`RETIRED`);
//! - session-safety snapshots beyond the newest few, once they are a week old (the same rule as
//!   `scripts/clean.mjs --data`);
//! - the `update/source` checkout once it has been idle for two weeks. Only Linux rebuilds from
//!   it, and it clones again when the folder is missing, so an orphaned copy on macOS or Windows
//!   and an idle one on Linux are both only disk space;
//! - files left by a save that was interrupted, once they are a day old;
//! - update and watchdog logs that grew past `LOG_LIMIT`, trimmed to their newest lines.
//!
//! Conversations, task boards, memory, settings, link data and private reports are never touched.
//! Nothing runs while an install holds `update/installing.lock`.

use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// Matches `SAFETY_KEEP_NEWEST` and `SAFETY_MAX_AGE_MS` in `scripts/clean.mjs`.
const SAFETY_KEEP_NEWEST: usize = 3;
const SAFETY_MAX_AGE: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const SOURCE_IDLE: Duration = Duration::from_secs(14 * 24 * 60 * 60);
const LOG_LIMIT: u64 = 1024 * 1024;
const LOG_KEEP: u64 = 256 * 1024;
/// Gives the window and the AIs' first turns the machine before cleanup reads the disk.
const START_DELAY: Duration = Duration::from_secs(60);

/// Data folders and files of features a later version retired, relative to the data folder.
/// Private scan reports stay: they are the human's evidence, not the feature's working files.
const RETIRED: &[(&str, &str)] = &[
    ("security/zero-breach", "retired Zero Breach scanner"),
    ("security/last-scan.json", "retired Zero Breach scan status"),
];

/// Logs that only ever grow, relative to the data folder.
const LOGS: &[&str] = &[
    "update/follow.log",
    "update/install.log",
    "update/cleanup.log",
    "watchdog/relaunch.log",
    "stall.log",
    "clean.log",
];

/// What one cleanup removed or trimmed, and what it couldn't.
#[derive(Debug, Default)]
pub struct Report {
    pub removed: Vec<(PathBuf, u64, &'static str)>,
    pub trimmed: Vec<(PathBuf, u64)>,
    pub failed: Vec<String>,
}

impl Report {
    /// Bytes given back to the disk.
    pub fn freed(&self) -> u64 {
        self.removed.iter().map(|(_, bytes, _)| bytes).sum::<u64>()
            + self.trimmed.iter().map(|(_, bytes)| bytes).sum::<u64>()
    }

    pub fn summary(&self) -> String {
        format!(
            "removed {} item(s), trimmed {} log(s), freed {:.1} MB{}",
            self.removed.len(),
            self.trimmed.len(),
            self.freed() as f64 / 1_000_000.0,
            if self.failed.is_empty() { String::new() } else { format!(", {} failure(s)", self.failed.len()) },
        )
    }
}

/// Starts the cleanup in the background after an update from `from`, and records what it did in
/// `update/cleanup.log`.
pub fn spawn_after_update(data: PathBuf, from: String) {
    let _ = std::thread::Builder::new()
        .name("post-update-cleanup".into())
        .spawn(move || {
            std::thread::sleep(START_DELAY);
            let report = run(&data, SystemTime::now());
            record(&data, &from, &report);
        });
}

/// Removes what the update left behind and the running version no longer needs, as of `now`.
pub fn run(data: &Path, now: SystemTime) -> Report {
    let mut report = Report::default();
    if data.join("update").join("installing.lock").exists() {
        return report;
    }
    for (relative, reason) in RETIRED {
        let path = data.join(relative);
        if path.symlink_metadata().is_ok() {
            remove(&mut report, path, reason);
        }
    }
    old_safety_snapshots(data, now, &mut report);
    idle_source_checkout(data, now, &mut report);
    interrupted_saves(data, now, &mut report);
    for log in LOGS {
        trim_log(&mut report, &data.join(log));
    }
    report
}

fn old_safety_snapshots(data: &Path, now: SystemTime, report: &mut Report) {
    let Ok(entries) = fs::read_dir(data.join("safety")) else { return };
    let mut sessions: Vec<(u64, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name();
            let at = name.to_str()?.strip_prefix("session-")?.parse::<u64>().ok()?;
            Some((at, entry.path()))
        })
        .collect();
    sessions.sort_by_key(|session| std::cmp::Reverse(session.0));
    for (_, path) in sessions.into_iter().skip(SAFETY_KEEP_NEWEST) {
        if older_than(&path, now, SAFETY_MAX_AGE) {
            remove(report, path, "old session-safety snapshot");
        }
    }
}

fn idle_source_checkout(data: &Path, now: SystemTime, report: &mut Report) {
    let source = data.join("update").join("source");
    if !source.is_dir() {
        return;
    }
    // A fetch or checkout touches one of these; the folder's own time alone misses edits inside.
    let newest = [
        source.clone(),
        source.join(".git"),
        source.join(".git").join("FETCH_HEAD"),
        source.join(".git").join("HEAD"),
        source.join(".git").join("index"),
    ]
    .iter()
    .filter_map(|path| path.symlink_metadata().and_then(|m| m.modified()).ok())
    .max();
    if newest.is_some_and(|at| now.duration_since(at).unwrap_or_default() > SOURCE_IDLE) {
        remove(report, source, "idle update source checkout");
    }
}

/// `store::write_atomic` names its temporary file `<name>.<pid>-<8 hex>.tmp`.
fn interrupted_save(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".tmp") else { return false };
    let Some((_, tag)) = stem.rsplit_once('.') else { return false };
    let Some((pid, hex)) = tag.split_once('-') else { return false };
    !pid.is_empty()
        && pid.bytes().all(|b| b.is_ascii_digit())
        && hex.len() == 8
        && hex.bytes().all(|b| b.is_ascii_hexdigit())
}

fn interrupted_saves(data: &Path, now: SystemTime, report: &mut Report) {
    for dir in [data.to_path_buf(), data.join("conversations")] {
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            let is_file = entry.file_type().is_ok_and(|kind| kind.is_file());
            if is_file
                && entry.file_name().to_str().is_some_and(interrupted_save)
                && older_than(&path, now, DAY)
            {
                remove(report, path, "interrupted save");
            }
        }
    }
}

/// Keeps the newest `LOG_KEEP` bytes of a log over `LOG_LIMIT`, starting at a whole line.
fn trim_log(report: &mut Report, path: &Path) {
    let Ok(meta) = path.symlink_metadata() else { return };
    if !meta.is_file() || meta.len() <= LOG_LIMIT {
        return;
    }
    let kept = (|| -> std::io::Result<Vec<u8>> {
        let mut file = fs::File::open(path)?;
        file.seek(SeekFrom::Start(meta.len() - LOG_KEEP))?;
        let mut tail = Vec::with_capacity(LOG_KEEP as usize);
        file.read_to_end(&mut tail)?;
        let start = tail.iter().position(|&b| b == b'\n').map_or(0, |i| i + 1);
        let mut out = b"... earlier lines removed by the post-update cleanup\n".to_vec();
        out.extend_from_slice(&tail[start..]);
        Ok(out)
    })()
    .and_then(|out| crate::store::write_atomic(path, &out).map(|_| out.len() as u64));
    match kept {
        Ok(bytes) => report.trimmed.push((path.to_path_buf(), meta.len().saturating_sub(bytes))),
        Err(error) => report.failed.push(format!("trim {}: {error}", path.display())),
    }
}

fn older_than(path: &Path, now: SystemTime, age: Duration) -> bool {
    path.symlink_metadata()
        .and_then(|meta| meta.modified())
        .is_ok_and(|at| now.duration_since(at).unwrap_or_default() > age)
}

/// Size on disk without following links, so a link can't make a folder elsewhere count.
fn size(path: &Path) -> u64 {
    let Ok(meta) = path.symlink_metadata() else { return 0 };
    if !meta.is_dir() {
        return meta.len();
    }
    fs::read_dir(path)
        .map(|entries| entries.filter_map(Result::ok).map(|entry| size(&entry.path())).sum())
        .unwrap_or(0)
}

/// Removes a file, a link (never what it points to) or a folder.
fn remove(report: &mut Report, path: PathBuf, reason: &'static str) {
    let bytes = size(&path);
    let is_dir = path.symlink_metadata().is_ok_and(|meta| meta.is_dir());
    let gone = if is_dir { fs::remove_dir_all(&path) } else { fs::remove_file(&path) };
    match gone {
        Ok(()) => report.removed.push((path, bytes, reason)),
        Err(error) => report.failed.push(format!("remove {}: {error}", path.display())),
    }
}

fn record(data: &Path, from: &str, report: &Report) {
    let dir = data.join("update");
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    let mut lines = format!(
        "{} after the update from {from} to {}: {}\n",
        crate::store::now_ms(),
        env!("CARGO_PKG_VERSION"),
        report.summary()
    );
    for (path, bytes, reason) in &report.removed {
        lines.push_str(&format!("  removed {reason}: {} ({bytes} bytes)\n", path.display()));
    }
    for (path, bytes) in &report.trimmed {
        lines.push_str(&format!("  trimmed log: {} ({bytes} bytes)\n", path.display()));
    }
    for failure in &report.failed {
        lines.push_str(&format!("  couldn't {failure}\n"));
    }
    if let Ok(mut log) = fs::OpenOptions::new().create(true).append(true).open(dir.join("cleanup.log")) {
        let _ = log.write_all(lines.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("consilium-post-update-{name}-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(path: &Path, bytes: &[u8]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    fn later(days: u64) -> SystemTime {
        SystemTime::now() + DAY * days as u32
    }

    #[test]
    fn keeps_the_newest_safety_snapshots_and_young_ones() {
        let data = data_dir("safety");
        for at in [100, 200, 300, 400, 500] {
            write(&data.join(format!("safety/session-{at}/ledger.json")), b"{}");
        }
        write(&data.join("safety/notes.txt"), b"not a session");

        assert!(run(&data, SystemTime::now()).removed.is_empty(), "a week must pass first");
        let report = run(&data, later(8));
        let mut gone: Vec<_> = report.removed.iter().map(|(p, _, _)| p.file_name().unwrap().to_owned()).collect();
        gone.sort();
        assert_eq!(gone, ["session-100", "session-200"]);
        for kept in ["session-300", "session-400", "session-500", "notes.txt"] {
            assert!(data.join("safety").join(kept).exists(), "{kept} must stay");
        }
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn removes_an_idle_source_checkout_only() {
        let data = data_dir("source");
        write(&data.join("update/source/.git/HEAD"), b"ref: refs/heads/main\n");
        write(&data.join("update/source/node_modules/pkg/index.js"), &[0; 2048]);

        assert!(run(&data, later(3)).removed.is_empty(), "a recently used checkout stays");
        let report = run(&data, later(15));
        assert_eq!(report.removed.len(), 1);
        assert!(report.removed[0].1 >= 2048, "its size is counted");
        assert!(!data.join("update/source").exists());
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn retires_feature_data_but_keeps_private_reports() {
        let data = data_dir("retired");
        write(&data.join("security/zero-breach/zero-breach-toolkit.py"), b"tool");
        write(&data.join("security/last-scan.json"), b"{}");
        write(&data.join("security/reports/zero-breach-1.json"), b"evidence");

        let report = run(&data, SystemTime::now());
        assert_eq!(report.removed.len(), 2);
        assert!(!data.join("security/zero-breach").exists());
        assert!(!data.join("security/last-scan.json").exists());
        assert!(data.join("security/reports/zero-breach-1.json").exists());
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn removes_day_old_interrupted_saves_and_nothing_else() {
        let data = data_dir("saves");
        let tmp = data.join("conversations/abc.jsonl.4242-0a1b2c3d.tmp");
        write(&tmp, b"partial");
        write(&data.join("conversations/abc.jsonl"), b"{}\n");
        write(&data.join("council.json.77-deadbeef.tmp"), b"partial");
        write(&data.join("notes.tmp"), b"someone else's");
        write(&data.join("x.12-nothex!!.tmp"), b"not ours");

        assert!(run(&data, SystemTime::now()).removed.is_empty(), "a save may still be running");
        let report = run(&data, later(2));
        assert_eq!(report.removed.len(), 2);
        assert!(!tmp.exists() && !data.join("council.json.77-deadbeef.tmp").exists());
        for kept in ["conversations/abc.jsonl", "notes.tmp", "x.12-nothex!!.tmp"] {
            assert!(data.join(kept).exists(), "{kept} must stay");
        }
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn trims_a_long_log_to_its_newest_whole_lines() {
        let data = data_dir("logs");
        let line = "0123456789 update step finished\n";
        let mut text = String::new();
        while (text.len() as u64) <= LOG_LIMIT {
            text.push_str(line);
        }
        text.push_str("last line\n");
        write(&data.join("update/install.log"), text.as_bytes());
        write(&data.join("stall.log"), b"short\n");

        let report = run(&data, SystemTime::now());
        assert_eq!(report.trimmed.len(), 1);
        let kept = fs::read_to_string(data.join("update/install.log")).unwrap();
        assert!(kept.len() as u64 <= LOG_KEEP + 64);
        assert!(kept.starts_with("... earlier lines removed"));
        assert!(kept.ends_with("last line\n"));
        assert!(kept.lines().skip(1).all(|l| l == line.trim_end() || l == "last line"), "only whole lines stay");
        assert_eq!(fs::read_to_string(data.join("stall.log")).unwrap(), "short\n");
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn does_nothing_while_an_install_runs() {
        let data = data_dir("locked");
        write(&data.join("update/installing.lock"), b"");
        write(&data.join("security/zero-breach/zero-breach-toolkit.py"), b"tool");
        assert!(run(&data, later(30)).removed.is_empty());
        assert!(data.join("security/zero-breach").exists());
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn summary_reports_what_was_freed() {
        let report = Report {
            removed: vec![(PathBuf::from("a"), 1_500_000, "x")],
            trimmed: vec![(PathBuf::from("b"), 500_000)],
            failed: vec![],
        };
        assert_eq!(report.summary(), "removed 1 item(s), trimmed 1 log(s), freed 2.0 MB");
    }
}
