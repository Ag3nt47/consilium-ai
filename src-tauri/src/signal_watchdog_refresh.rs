//! Runs in a WMI-detached worker copy, independently of the GUI's lifetime.

use super::{fingerprint, owner, ReadyRecord};
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::Read;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const REPARSE_POINT: u32 = 0x400;

#[derive(Serialize, Deserialize)]
pub(super) struct Report {
    pub(super) schema: u8,
    pub(super) attempt: String,
    pub(super) error: Option<String>,
}

pub(super) fn result_path(data: &Path, attempt: &str) -> PathBuf {
    data.join("watchdog")
        .join(format!("signal-refresh-{attempt}.json"))
}

pub(super) fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(16_385)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() <= 16_384)
        .then(|| serde_json::from_slice(&bytes).ok())
        .flatten()
}

fn regular(file: &File) -> Result<(), String> {
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file() || metadata.file_attributes() & REPARSE_POINT != 0 {
        return Err("expected an ordinary watchdog file".into());
    }
    Ok(())
}

pub(super) fn launch_lock(directory: &Path) -> Result<File, String> {
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(3)
        .custom_flags(OPEN_REPARSE_POINT)
        .open(directory.join("signal-launch.lock"))
        .map_err(|e| e.to_string())?;
    regular(&file)?;
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(std::fs::TryLockError::WouldBlock) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(error) => {
                return Err(format!(
                    "couldn't acquire the watchdog launch lock: {error}"
                ))
            }
        }
    }
}

fn matches_record(record: &ReadyRecord, expected: &ReadyRecord, fresh: bool) -> bool {
    record.schema == expected.schema
        && record.pid == expected.pid
        && record.started_ticks == expected.started_ticks
        && record.executable == expected.executable
        && record.sha256 == expected.sha256
        && record.profile == expected.profile
        && record.target == expected.target
        && uuid::Uuid::parse_str(&record.attempt).is_ok()
        && (!fresh || record.attempt == expected.attempt)
}

fn owner_record(
    owner: &owner::Owner,
    data: &Path,
    target: &Path,
    attempt: &str,
) -> Result<ReadyRecord, String> {
    Ok(ReadyRecord {
        schema: 1,
        pid: owner.process.identity.pid,
        started_ticks: owner.process.started_ticks()?,
        executable: owner.process.executable.clone(),
        sha256: owner.sha256.clone(),
        profile: data.to_owned(),
        target: target.to_owned(),
        attempt: attempt.to_owned(),
    })
}

fn initialized(owner: &owner::Owner, data: &Path, target: &Path) -> bool {
    let Ok(expected) = owner_record(owner, data, target, "") else {
        return false;
    };
    read_json::<ReadyRecord>(&data.join("watchdog/signal-worker-ready.json"))
        .is_some_and(|record| matches_record(&record, &expected, false))
}

fn stop_child(child: &mut Child) -> Result<(), String> {
    if child.try_wait().map_err(|e| e.to_string())?.is_some() {
        return Ok(());
    }
    if let Err(error) = child.kill() {
        if child.try_wait().map_err(|e| e.to_string())?.is_none() {
            return Err(format!("couldn't stop the replacement child: {error}"));
        }
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if child.try_wait().map_err(|e| e.to_string())?.is_some() {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err("replacement child exit could not be confirmed".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

struct LaunchFailure {
    message: String,
    exited: bool,
}

fn launch_verified(
    data: &Path,
    target: &Path,
    executable: &Path,
    sha256: &str,
    attempt: &str,
    require_ready: bool,
) -> Result<owner::Owner, LaunchFailure> {
    let launch = || -> Result<Child, String> {
        let stderr = OpenOptions::new()
            .create(true)
            .append(true)
            .open(data.join("watchdog/signal-worker.stderr.log"))
            .map_err(|e| e.to_string())?;
        Command::new(executable)
            .arg("--signal-watchdog-worker")
            .arg(target)
            .env("CONSILIUM_DATA", data)
            .env("CONSILIUM_SIGNAL_START_TOKEN", attempt)
            .current_dir(
                target
                    .parent()
                    .ok_or("missing installed-program directory")?,
            )
            .creation_flags(0x0800_0000)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(stderr)
            .spawn()
            .map_err(|e| format!("couldn't start the watchdog worker: {e}"))
    };
    let mut child = launch().map_err(|message| LaunchFailure {
        message,
        exited: true,
    })?;
    let result = (|| {
        let expected = ReadyRecord {
            schema: 1,
            pid: child.id(),
            started_ticks: owner::child_started_ticks(&child)?,
            executable: executable.to_owned(),
            sha256: sha256.to_owned(),
            profile: data.to_owned(),
            target: target.to_owned(),
            attempt: attempt.to_owned(),
        };
        let ready_path = data.join("watchdog/signal-worker-ready.json");
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                return Err(format!(
                    "the watchdog child exited before readiness ({status})"
                ));
            }
            let ready = !require_ready
                || read_json::<ReadyRecord>(&ready_path)
                    .is_some_and(|record| matches_record(&record, &expected, true));
            // Avoid hashing the worker repeatedly while its initialization is pending.
            if ready {
                if let Some(observed) = owner::inspect(data)? {
                    let actual = owner_record(&observed, data, target, attempt)?;
                    if !matches_record(&actual, &expected, true) {
                        return Err("the lock owner differs from the retained child".into());
                    }
                    observed.confirm()?;
                    if !require_ready
                        || read_json::<ReadyRecord>(&ready_path)
                            .is_some_and(|record| matches_record(&record, &expected, true))
                    {
                        observed.confirm()?;
                        return Ok(observed);
                    }
                }
            }
            if Instant::now() >= deadline {
                return Err("the watchdog child did not initialize within twenty seconds".into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    })();
    match result {
        Ok(owner) => Ok(owner),
        Err(message) => match stop_child(&mut child) {
            Ok(()) => Err(LaunchFailure {
                message,
                exited: true,
            }),
            Err(cleanup) => Err(LaunchFailure {
                message: format!("{message}; {cleanup}"),
                exited: false,
            }),
        },
    }
}

fn delete_pinned(path: &Path) -> bool {
    use windows_sys::Win32::Storage::FileSystem::{
        FileDispositionInfo, SetFileInformationByHandle, DELETE, FILE_DISPOSITION_INFO,
        FILE_READ_ATTRIBUTES,
    };
    let Ok(file) = OpenOptions::new()
        .access_mode(DELETE | FILE_READ_ATTRIBUTES)
        .share_mode(3)
        .custom_flags(OPEN_REPARSE_POINT)
        .open(path)
    else {
        return false;
    };
    if regular(&file).is_err() {
        return false;
    }
    let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
    // Delete the validated object. Ordinary disposition leaves in-use images alone.
    unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileDispositionInfo,
            (&disposition as *const FILE_DISPOSITION_INFO).cast(),
            std::mem::size_of_val(&disposition) as u32,
        ) != 0
    }
}

fn prune(directory: &Path, current: &Path, previous: Option<&Path>) -> usize {
    let Ok(entries) = fs::read_dir(directory) else {
        return 0;
    };
    let mut candidates = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if owner::worker_digest(&path, directory).is_err() {
            continue;
        }
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !metadata.is_file() || metadata.file_attributes() & REPARSE_POINT != 0 {
            continue;
        }
        candidates.push((metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH), path));
    }
    candidates.sort();
    let previous = previous
        .filter(|path| *path != current)
        .map(Path::to_owned)
        .or_else(|| {
            candidates
                .iter()
                .rev()
                .find(|(_, path)| path != current)
                .map(|(_, path)| path.clone())
        });
    candidates
        .into_iter()
        .filter(|(_, path)| {
            path != current && Some(path.as_path()) != previous.as_deref() && delete_pinned(path)
        })
        .count()
}

fn coordinate(data: &Path, target: &Path, attempt: &str) -> Result<(), String> {
    let data = fs::canonicalize(data).map_err(|e| e.to_string())?;
    let target = fs::canonicalize(target).map_err(|e| e.to_string())?;
    let directory = fs::canonicalize(data.join("watchdog")).map_err(|e| e.to_string())?;
    if directory.parent() != Some(data.as_path()) {
        return Err("the watchdog directory resolves outside its profile".into());
    }
    let _paths = owner::pin_directories(&directory)?;
    let _target_paths = owner::pin_directories(
        target
            .parent()
            .ok_or("missing installed-program directory")?,
    )?;
    let _launch_lock = launch_lock(&directory)?;
    let profile_guard = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(3)
        .custom_flags(OPEN_REPARSE_POINT)
        .open(data.join("signal-watchdog.lock"))
        .map_err(|e| e.to_string())?;
    regular(&profile_guard)?;
    let current = fs::canonicalize(std::env::current_exe().map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let mut binaries = Vec::new();
    for path in [&current, &target] {
        let file = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .custom_flags(OPEN_REPARSE_POINT)
            .open(path)
            .map_err(|e| e.to_string())?;
        regular(&file)?;
        binaries.push(file);
    }
    let sha256 = fingerprint(&current).map_err(|e| e.to_string())?;
    if owner::worker_digest(&current, &directory)? != sha256
        || fingerprint(&target).map_err(|e| e.to_string())? != sha256
    {
        return Err("the coordinator does not match the installed Consilium build".into());
    }
    if !crate::signal_watchdog::configured(&data) {
        return Err("the Signal watchdog configuration changed before refresh".into());
    }

    let previous = owner::inspect(&data)?;
    let previous_ready = previous
        .as_ref()
        .is_some_and(|old| initialized(old, &data, &target));
    if let Some(old) = previous.as_ref() {
        if old.sha256 == sha256 && previous_ready {
            old.confirm()?;
            prune(&directory, &current, None);
            return Ok(());
        }
        old.terminate_and_wait(Duration::from_secs(5))?;
    }

    match launch_verified(&data, &target, &current, &sha256, attempt, true) {
        Ok(_new_owner) => {
            prune(
                &directory,
                &current,
                previous
                    .as_ref()
                    .map(|old| old.process.executable.as_path()),
            );
            Ok(())
        }
        Err(failure) => {
            if !failure.exited {
                return Err(format!(
                    "{}; rollback skipped because child exit is uncertain",
                    failure.message
                ));
            }
            let Some(old) = previous.as_ref() else {
                return Err(failure.message);
            };
            if owner::inspect(&data)?.is_some() {
                return Err(format!(
                    "{}; rollback skipped because the profile lock is occupied",
                    failure.message
                ));
            }
            let rollback_attempt = uuid::Uuid::new_v4().to_string();
            match launch_verified(
                &data,
                &target,
                &old.process.executable,
                &old.sha256,
                &rollback_attempt,
                previous_ready,
            ) {
                Ok(_restored) => {
                    let evidence = if previous_ready {
                        "previous worker initialization verified"
                    } else {
                        "previous worker identity and lock restored; legacy initialization unverified"
                    };
                    Err(format!("{}; {evidence}; pruning skipped", failure.message))
                }
                Err(rollback) => Err(format!(
                    "{}; rollback failed: {}; pruning skipped",
                    failure.message, rollback.message
                )),
            }
        }
    }
}

pub(super) fn run(data: &Path, target: &Path, attempt: &str) -> Result<(), String> {
    let parsed = uuid::Uuid::parse_str(attempt).map_err(|_| "invalid refresh attempt")?;
    if parsed.to_string() != attempt {
        return Err("noncanonical refresh attempt".into());
    }
    let result = coordinate(data, target, attempt);
    let report = Report {
        schema: 1,
        attempt: attempt.to_owned(),
        error: result.as_ref().err().cloned(),
    };
    let bytes = serde_json::to_vec(&report).map_err(|e| e.to_string())?;
    crate::link::write_private(&result_path(data, attempt), &bytes)?;
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> ReadyRecord {
        ReadyRecord {
            schema: 1,
            pid: 123,
            started_ticks: 456,
            executable: PathBuf::from("worker.exe"),
            sha256: "a".repeat(64),
            profile: PathBuf::from("profile"),
            target: PathBuf::from("consilium.exe"),
            attempt: uuid::Uuid::new_v4().to_string(),
        }
    }

    #[test]
    fn readiness_requires_every_identity_field_and_a_fresh_attempt() {
        let expected = fixture();
        assert!(matches_record(&expected, &expected, true));
        let changes: [fn(&mut ReadyRecord); 9] = [
            |r| r.schema += 1,
            |r| r.pid += 1,
            |r| r.started_ticks += 1,
            |r| r.executable = "other.exe".into(),
            |r| r.sha256 = "b".repeat(64),
            |r| r.profile = "other-profile".into(),
            |r| r.target = "other-target.exe".into(),
            |r| r.attempt = uuid::Uuid::new_v4().to_string(),
            |r| r.attempt = "invalid".into(),
        ];
        for change in changes {
            let mut actual = expected.clone();
            change(&mut actual);
            assert!(!matches_record(&actual, &expected, true));
        }
        let mut existing = expected.clone();
        existing.attempt = uuid::Uuid::new_v4().to_string();
        assert!(matches_record(&existing, &expected, false));
        existing.attempt.clear();
        assert!(!matches_record(&existing, &expected, false));
    }

    #[test]
    fn pruning_preserves_current_previous_busy_and_unrelated_files() {
        let directory =
            std::env::temp_dir().join(format!("consilium-prune-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&directory).unwrap();
        let paths: Vec<_> = ['a', 'b', 'c', 'd']
            .into_iter()
            .map(|letter| directory.join(format!("worker-{}.exe", letter.to_string().repeat(64))))
            .collect();
        for path in &paths {
            fs::write(path, b"fixture").unwrap();
        }
        let unrelated = directory.join("notes.txt");
        fs::write(&unrelated, b"keep").unwrap();
        let busy = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&paths[3])
            .unwrap();
        assert_eq!(prune(&directory, &paths[0], Some(&paths[1])), 1);
        assert!(paths[0].exists() && paths[1].exists() && paths[3].exists());
        assert!(!paths[2].exists());
        assert!(unrelated.exists());
        drop(busy);
        for path in [&paths[0], &paths[1], &paths[3], &unrelated] {
            fs::remove_file(path).unwrap();
        }
        fs::remove_dir(directory).unwrap();
    }
}
