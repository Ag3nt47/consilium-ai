//! Evidence used to identify a worker before replacement.
//! No caller may select a process from its command-line text alone.

use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{ERROR_MORE_DATA, FILETIME, HANDLE, WAIT_TIMEOUT};
use windows_sys::Win32::System::RestartManager::{
    RmEndSession, RmGetList, RmRegisterResources, RmStartSession, RM_PROCESS_INFO,
};
use windows_sys::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, WaitForSingleObject,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
};

const SHARE_READ_WRITE: u32 = 3;
const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const BACKUP_SEMANTICS: u32 = 0x0200_0000;
const REPARSE_POINT: u32 = 0x400;
const DOTNET_EPOCH_OFFSET: u64 = 504_911_232_000_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Identity {
    pub(super) pid: u32,
    /// Raw Windows FILETIME, as supplied by Restart Manager.
    pub(super) started_filetime: u64,
}

fn failed(operation: &str) -> String {
    format!("{operation}: {}", io::Error::last_os_error())
}

fn filetime(value: FILETIME) -> u64 {
    (u64::from(value.dwHighDateTime) << 32) | u64::from(value.dwLowDateTime)
}

fn creation_time(handle: HANDLE) -> Result<u64, String> {
    let mut created = FILETIME::default();
    let mut exited = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // All output pointers refer to initialized, writable FILETIME values.
    if unsafe { GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user) } == 0 {
        return Err(failed("couldn't identify the watchdog process"));
    }
    Ok(filetime(created))
}

fn image_path(handle: HANDLE) -> Result<PathBuf, String> {
    let mut buffer = vec![0u16; 32_768];
    let mut count = buffer.len() as u32;
    // The supplied capacity matches the allocated UTF-16 buffer.
    if unsafe { QueryFullProcessImageNameW(handle, 0, buffer.as_mut_ptr(), &mut count) } == 0 {
        return Err(failed("couldn't inspect the watchdog executable"));
    }
    let path = PathBuf::from(OsString::from_wide(&buffer[..count as usize]));
    fs::canonicalize(path).map_err(|e| format!("couldn't resolve the watchdog executable: {e}"))
}

pub(super) struct PinnedProcess {
    handle: OwnedHandle,
    pub(super) identity: Identity,
    pub(super) executable: PathBuf,
}

impl PinnedProcess {
    fn open(identity: Identity) -> Result<Self, String> {
        // Termination permission is obtained now, rather than reopening the PID later.
        let handle = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE | PROCESS_TERMINATE,
                0,
                identity.pid,
            )
        };
        if handle.is_null() {
            return Err(failed("couldn't pin the watchdog process"));
        }
        // OpenProcess returned a newly owned, non-null handle.
        let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
        if creation_time(handle.as_raw_handle())? != identity.started_filetime {
            return Err("the watchdog process creation time changed".into());
        }
        let executable = image_path(handle.as_raw_handle())?;
        let process = Self {
            handle,
            identity,
            executable,
        };
        process.confirm()?;
        Ok(process)
    }

    fn handle(&self) -> HANDLE {
        self.handle.as_raw_handle()
    }

    pub(super) fn started_ticks(&self) -> Result<u64, String> {
        self.identity
            .started_filetime
            .checked_add(DOTNET_EPOCH_OFFSET)
            .ok_or_else(|| "invalid watchdog creation time".into())
    }

    fn confirm(&self) -> Result<(), String> {
        // A live process handle is unsignaled. WAIT_FAILED also fails closed.
        if unsafe { WaitForSingleObject(self.handle(), 0) } != WAIT_TIMEOUT {
            return Err("the observed watchdog process is no longer running".into());
        }
        if creation_time(self.handle())? != self.identity.started_filetime
            || image_path(self.handle())? != self.executable
        {
            return Err("the watchdog process identity changed".into());
        }
        Ok(())
    }
}

/// Read creation time from the retained child handle, without reopening its PID.
pub(super) fn child_started_ticks(child: &std::process::Child) -> Result<u64, String> {
    creation_time(child.as_raw_handle())?
        .checked_add(DOTNET_EPOCH_OFFSET)
        .ok_or_else(|| "invalid child creation time".into())
}

impl Owner {
    /// Revalidate and terminate through the same retained process handle.
    pub(super) fn terminate_and_wait(&self, timeout: std::time::Duration) -> Result<(), String> {
        use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
        use windows_sys::Win32::System::Threading::TerminateProcess;

        let timeout_ms = u32::try_from(timeout.as_millis())
            .ok()
            .filter(|milliseconds| *milliseconds < u32::MAX)
            .ok_or("invalid watchdog termination timeout")?;
        let handle = self.process.handle();
        if unsafe { WaitForSingleObject(handle, 0) } == WAIT_OBJECT_0 {
            return Ok(());
        }
        if let Err(error) = self.confirm() {
            if unsafe { WaitForSingleObject(handle, 0) } == WAIT_OBJECT_0 {
                return Ok(());
            }
            return Err(error);
        }
        if unsafe { TerminateProcess(handle, 0) } == 0
            && unsafe { WaitForSingleObject(handle, 0) } != WAIT_OBJECT_0
        {
            return Err(failed("couldn't stop the verified watchdog"));
        }
        if unsafe { WaitForSingleObject(handle, timeout_ms) } != WAIT_OBJECT_0 {
            return Err("the verified watchdog did not exit within its termination timeout".into());
        }
        Ok(())
    }
}
struct Session(u32);

impl Drop for Session {
    fn drop(&mut self) {
        unsafe { RmEndSession(self.0) };
    }
}

fn resource_users(path: &Path) -> Result<Vec<Identity>, String> {
    let mut session = 0;
    let mut key = [0u16; 33];
    let status = unsafe { RmStartSession(&mut session, 0, key.as_mut_ptr()) };
    if status != 0 {
        return Err(format!(
            "couldn't start the resource query (Windows error {status})"
        ));
    }
    let session = Session(session);

    // Use ordinary drive/UNC spelling, matching the successful live RM probe.
    let mut name: Vec<u16> = path.as_os_str().encode_wide().collect();
    if name.starts_with(&[92, 92, 63, 92, 85, 78, 67, 92]) {
        name.splice(..8, [92, 92]);
    } else if name.starts_with(&[92, 92, 63, 92]) {
        name.drain(..4);
    }
    if name.contains(&0) {
        return Err("invalid watchdog lock path".into());
    }
    name.push(0);
    let names = [name.as_ptr()];
    let status = unsafe {
        RmRegisterResources(
            session.0,
            1,
            names.as_ptr(),
            0,
            std::ptr::null(),
            0,
            std::ptr::null(),
        )
    };
    if status != 0 {
        return Err(format!(
            "couldn't register the lock path (Windows error {status})"
        ));
    }

    let mut entries = Vec::<RM_PROCESS_INFO>::new();
    for _ in 0..4 {
        let mut needed = 0;
        let mut count = entries.len() as u32;
        let mut reasons = 0;
        let output = if entries.is_empty() {
            std::ptr::null_mut()
        } else {
            entries.as_mut_ptr()
        };
        let status = unsafe { RmGetList(session.0, &mut needed, &mut count, output, &mut reasons) };
        if status == 0 {
            if count as usize > entries.len() {
                return Err("the resource query returned an invalid count".into());
            }
            return Ok(entries[..count as usize]
                .iter()
                .map(|entry| Identity {
                    pid: entry.Process.dwProcessId,
                    started_filetime: filetime(entry.Process.ProcessStartTime),
                })
                .collect());
        }
        if status != ERROR_MORE_DATA {
            return Err(format!(
                "couldn't query the lock users (Windows error {status})"
            ));
        }
        if needed == 0 || needed > 4096 {
            return Err("the resource query returned an invalid required count".into());
        }
        entries.resize(needed as usize, RM_PROCESS_INFO::default());
    }
    Err("the lock users changed repeatedly during identification".into())
}

fn sole_other_user(users: &[Identity], own_pid: u32) -> Result<Identity, String> {
    let mut others = users.iter().copied().filter(|user| user.pid != own_pid);
    let first = others
        .next()
        .ok_or("no other process was reported for the busy lock")?;
    if first.pid == 0 || first.started_filetime == 0 || others.next().is_some() {
        return Err("the busy lock has ambiguous process ownership".into());
    }
    Ok(first)
}

fn lock_is_busy(file: &File) -> Result<bool, String> {
    match file.try_lock() {
        Ok(()) => {
            file.unlock()
                .map_err(|e| format!("couldn't release the lock probe: {e}"))?;
            Ok(false)
        }
        Err(TryLockError::WouldBlock) => Ok(true),
        Err(TryLockError::Error(e)) => Err(format!("couldn't probe the watchdog lock: {e}")),
    }
}

pub(super) fn pin_directories(directory: &Path) -> Result<Vec<File>, String> {
    let mut ancestors: Vec<_> = directory.ancestors().collect();
    ancestors.reverse();
    let mut guards = Vec::new();
    // Pin from the volume root downward so an already-open ancestor cannot move.
    for ancestor in ancestors {
        let guard = OpenOptions::new()
            .read(true)
            .share_mode(SHARE_READ_WRITE)
            .custom_flags(BACKUP_SEMANTICS | OPEN_REPARSE_POINT)
            .open(ancestor)
            .map_err(|e| format!("couldn't pin the watchdog directory chain: {e}"))?;
        let metadata = guard.metadata().map_err(|e| e.to_string())?;
        if !metadata.is_dir() || metadata.file_attributes() & REPARSE_POINT != 0 {
            return Err("the watchdog directory chain changed or contains a reparse point".into());
        }
        guards.push(guard);
    }
    Ok(guards)
}

pub(super) fn worker_digest<'a>(executable: &'a Path, directory: &Path) -> Result<&'a str, String> {
    if executable.parent() != Some(directory) {
        return Err("the lock user is outside this profile's watchdog directory".into());
    }
    let digest = executable
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix("worker-"))
        .and_then(|name| name.strip_suffix(".exe"))
        .filter(|value| {
            value.len() == 64
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        })
        .ok_or("the lock user does not have a recognized worker filename")?;
    Ok(digest)
}

pub(super) struct Owner {
    pub(super) process: PinnedProcess,
    pub(super) sha256: String,
    lock_path: PathBuf,
    profile_guard: File,
    _binary: File,
    _directories: Vec<File>,
}

impl Owner {
    pub(super) fn confirm(&self) -> Result<(), String> {
        self.process.confirm()?;
        let current = sole_other_user(&resource_users(&self.lock_path)?, std::process::id())?;
        if current != self.process.identity || !lock_is_busy(&self.profile_guard)? {
            return Err("the watchdog lock owner changed".into());
        }
        self.process.confirm()
    }
}

/// None means the current lock file was acquirable. An ambiguous busy lock is an error.
pub(super) fn inspect(data: &Path) -> Result<Option<Owner>, String> {
    let profile = fs::canonicalize(data).map_err(|e| e.to_string())?;
    let directory = fs::canonicalize(profile.join("watchdog")).map_err(|e| e.to_string())?;
    if directory.parent() != Some(profile.as_path()) {
        return Err("the watchdog directory resolves outside its profile".into());
    }
    let directories = pin_directories(&directory)?;
    if fs::canonicalize(data).map_err(|e| e.to_string())? != profile {
        return Err("the watchdog profile changed during identification".into());
    }

    let lock_path = profile.join("signal-watchdog.lock");
    let profile_guard = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(SHARE_READ_WRITE)
        .custom_flags(OPEN_REPARSE_POINT)
        .open(&lock_path)
        .map_err(|e| format!("couldn't pin the profile lock: {e}"))?;
    let metadata = profile_guard.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file() || metadata.file_attributes() & REPARSE_POINT != 0 {
        return Err("the profile lock is not a regular file".into());
    }
    if !lock_is_busy(&profile_guard)? {
        return Ok(None);
    }

    let identity = sole_other_user(&resource_users(&lock_path)?, std::process::id())?;
    let process = PinnedProcess::open(identity)?;
    let expected = worker_digest(&process.executable, &directory)?.to_owned();
    let mut binary = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .custom_flags(OPEN_REPARSE_POINT)
        .open(&process.executable)
        .map_err(|e| format!("couldn't pin the worker executable: {e}"))?;
    let metadata = binary.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file() || metadata.file_attributes() & REPARSE_POINT != 0 {
        return Err("the worker executable is not a regular file".into());
    }

    let mut digest = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let count = binary.read(&mut buffer).map_err(|e| e.to_string())?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
    }
    let sha256 = crate::watchdog::hex_encode(&digest.finalize());
    if sha256 != expected {
        return Err("the worker executable does not match its content-addressed filename".into());
    }
    let owner = Owner {
        process,
        sha256,
        lock_path,
        profile_guard,
        _binary: binary,
        _directories: directories,
    };
    owner.confirm()?;
    Ok(Some(owner))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_missing_ambiguous_and_invalid_resource_users() {
        let worker = Identity {
            pid: 100,
            started_filetime: 200,
        };
        let own = Identity {
            pid: 300,
            started_filetime: 400,
        };
        assert_eq!(sole_other_user(&[own, worker], own.pid).unwrap(), worker);
        for users in [
            vec![],
            vec![own],
            vec![worker, worker],
            vec![
                worker,
                Identity {
                    pid: 101,
                    started_filetime: 201,
                },
            ],
            vec![Identity {
                pid: 0,
                started_filetime: 200,
            }],
            vec![Identity {
                pid: 100,
                started_filetime: 0,
            }],
        ] {
            assert!(sole_other_user(&users, own.pid).is_err());
        }
    }

    #[test]
    fn creation_time_distinguishes_reused_pids() {
        let first = Identity {
            pid: 100,
            started_filetime: 200,
        };
        let reused = Identity {
            pid: 100,
            started_filetime: 201,
        };
        assert_ne!(first, reused);
    }

    #[test]
    fn requires_exact_directory_and_lowercase_content_address() {
        let directory = Path::new("profile").join("watchdog");
        let digest = "a".repeat(64);
        let valid = directory.join(format!("worker-{digest}.exe"));
        assert_eq!(worker_digest(&valid, &directory).unwrap(), digest);
        assert!(worker_digest(
            &Path::new("other").join(valid.file_name().unwrap()),
            &directory
        )
        .is_err());
        for name in [
            "consilium.exe".to_owned(),
            format!("worker-{}.exe", "a".repeat(63)),
            format!("worker-{}.exe", "A".repeat(64)),
            format!("worker-{}.exe", "g".repeat(64)),
            format!("worker-{digest}.exe.bak"),
        ] {
            assert!(worker_digest(&directory.join(name), &directory).is_err());
        }
    }

    #[test]
    fn pins_current_process_without_launching_or_stopping_any_process() {
        let pid = std::process::id();
        let ticks = crate::restart::windows::started_ticks(pid).unwrap();
        let process = PinnedProcess::open(Identity {
            pid,
            started_filetime: ticks.checked_sub(DOTNET_EPOCH_OFFSET).unwrap(),
        })
        .unwrap();
        assert_eq!(process.started_ticks().unwrap(), ticks);
        assert_eq!(
            process.executable,
            fs::canonicalize(std::env::current_exe().unwrap()).unwrap()
        );
        process.confirm().unwrap();
    }
}
