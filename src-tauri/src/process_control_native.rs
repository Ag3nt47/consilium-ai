//! Exact-process native actions for the human-approved Processes view.
//!
//! This module accepts an observed inventory row and returns an opaque identity for review.
//! A later Stop must match the newly captured identity and acts through the same retained
//! kernel process object that was verified. The caller owns all local/remote human consent.
//! No command strings, process-tree signals, elevation, or persistent OS policies are used.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::time::Duration;

const STOP_WAIT: Duration = Duration::from_secs(3);
const STALE: &str =
    "The selected process exited or changed; refresh its inventory before trying again.";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProcessTarget {
    pub pid: u32,
    pub name: String,
    pub start_time_secs: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProcessIdentity {
    pub pid: u32,
    pub name: String,
    pub start_time_secs: u64,
    /// Binds the native creation identity and executable to this process, without exposing its path.
    pub token: String,
}

/// A local, reversible rule can identify one version of an executable across process restarts.
/// The key contains no raw path or account information and is meaningful only on its owning host.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExecutableIdentity {
    pub key: String,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopOutcome {
    /// The OS accepted the stop and the exact original process was observed to have exited.
    Stopped,
    /// The OS accepted the stop but exit was not observed within the bounded wait.
    StopRequested,
}

/// Whether this platform has the necessary instance-bound primitive. Every target still has
/// its own OS permissions and critical-process checks.
pub fn stop_supported() -> bool {
    platform::supported()
}

fn validate(target: &ProcessTarget) -> Result<(), String> {
    if target.pid <= 4 || target.pid == std::process::id() {
        return Err(
            "System or Consilium processes cannot be stopped from the Processes view.".into(),
        );
    }
    if target.start_time_secs == 0
        || target.name.trim().is_empty()
        || target.name.chars().count() > 160
        || target.name.chars().any(char::is_control)
    {
        return Err("This process does not have an inspectable inventory identity.".into());
    }
    Ok(())
}

/// Observe only the two relevant PIDs, not the entire machine. Use the same name/start-time
/// representation as the pressure inventory. Deny other-account and protected Unix owner
/// transitions even when the OS would otherwise grant a signal to an elevated process.
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
fn current_target(pid: u32) -> Result<ProcessTarget, String> {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, System, UpdateKind};

    let selected = Pid::from_u32(pid);
    let own = Pid::from_u32(std::process::id());
    let mut system =
        System::new().map_err(|error| format!("Could not inspect process identity: {error}"))?;
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[selected, own]),
        true,
        ProcessRefreshKind::nothing()
            .with_user(UpdateKind::Always)
            .without_tasks(),
    );
    let process = system.process(selected).ok_or(STALE)?;
    let me = system
        .process(own)
        .ok_or("Could not verify this Consilium process's account.")?;
    if process.thread_kind().is_some()
        || process.status() == ProcessStatus::Zombie
        || !process.exists()
    {
        return Err(STALE.into());
    }
    if process.user_id().is_none() || process.user_id() != me.user_id() {
        return Err("The selected process does not belong to this Consilium account.".into());
    }
    #[cfg(unix)]
    if process.effective_user_id().is_none()
        || process.effective_user_id() != me.effective_user_id()
        || process.effective_user_id() != process.user_id()
    {
        return Err(
            "The selected process has an unverified or different effective account.".into(),
        );
    }
    let target = ProcessTarget {
        pid,
        name: process
            .name()
            .to_string_lossy()
            .chars()
            .filter(|c| !c.is_control())
            .take(160)
            .collect(),
        start_time_secs: process.start_time(),
    };
    validate(&target)?;
    Ok(target)
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn current_target(_pid: u32) -> Result<ProcessTarget, String> {
    Err("Instance-bound process control is unavailable on this platform.".into())
}

fn exact_token(pid: u32, generation: &str, image: &[u8]) -> String {
    let mut digest = Sha256::new();
    digest.update(b"consilium-process-stop-v1\0");
    digest.update(pid.to_le_bytes());
    digest.update(generation.as_bytes());
    digest.update([0]);
    digest.update(image);
    crate::watchdog::hex_encode(&digest.finalize())
}

fn capture_bound(
    target: &ProcessTarget,
    process: &platform::BoundProcess,
) -> Result<ProcessIdentity, String> {
    // Obtain native identity on either side of the fresh display/account observation.
    let token = process.token(target.pid)?;
    if current_target(target.pid)? != *target || process.token(target.pid)? != token {
        return Err(STALE.into());
    }
    Ok(ProcessIdentity {
        pid: target.pid,
        name: target.name.clone(),
        start_time_secs: target.start_time_secs,
        token,
    })
}

/// Prepare an exact current identity from a recent inventory row. The returned token, not
/// the row's coarse Unix-second time, must be reviewed by the human.
pub fn inspect(target: &ProcessTarget) -> Result<ProcessIdentity, String> {
    validate(target)?;
    if !stop_supported() {
        return Err("This computer cannot safely bind a native process handle for Stop.".into());
    }
    if current_target(target.pid)? != *target {
        return Err(STALE.into());
    }
    let bound = platform::BoundProcess::open(target.pid)?;
    capture_bound(target, &bound)
}

/// Execute the already-reviewed operation. Reopen the process, verify the exact token
/// against the retained handle, then stop through *that handle*, never by PID.
fn bind_reviewed(
    identity: &ProcessIdentity,
) -> Result<(ProcessTarget, platform::BoundProcess), String> {
    let target = ProcessTarget {
        pid: identity.pid,
        name: identity.name.clone(),
        start_time_secs: identity.start_time_secs,
    };
    validate(&target)?;
    if identity.token.len() != 64 || !identity.token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("The reviewed process token is invalid.".into());
    }
    if !stop_supported() {
        return Err("This computer cannot safely bind a native process handle for Stop.".into());
    }
    if current_target(target.pid)? != target {
        return Err(STALE.into());
    }
    let bound = platform::BoundProcess::open(target.pid)?;
    if capture_bound(&target, &bound)? != *identity {
        return Err(STALE.into());
    }
    Ok((target, bound))
}

pub fn stop(identity: &ProcessIdentity) -> Result<StopOutcome, String> {
    let (target, bound) = bind_reviewed(identity)?;
    bound.stop(target.pid, &identity.token)
}

/// Persistent rules require additional file identity evidence beyond the process instance.
/// macOS currently exposes exact task Stop, but not a proven backing executable file identity.
pub fn policy_supported() -> bool {
    cfg!(any(windows, target_os = "linux")) && stop_supported()
}

const POLICY_UNAVAILABLE: &str =
    "A stable executable policy cannot be safely verified on this platform.";

#[cfg(any(windows, target_os = "linux"))]
pub fn executable_identity(identity: &ProcessIdentity) -> Result<ExecutableIdentity, String> {
    if !policy_supported() {
        return Err(POLICY_UNAVAILABLE.into());
    }
    let (target, bound) = bind_reviewed(identity)?;
    let proof = bound.executable(&target)?;
    if capture_bound(&target, &bound)? != *identity {
        return Err(STALE.into());
    }
    proof.confirm()?;
    Ok(proof.identity)
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn executable_identity(_identity: &ProcessIdentity) -> Result<ExecutableIdentity, String> {
    Err(POLICY_UNAVAILABLE.into())
}

/// The owning host invokes this only for a persisted, human-approved Block rule. Keep the
/// executable pinned and recheck its file evidence and the exact process immediately before
/// using the retained kernel process object. A replaced version cannot inherit the rule.
#[cfg(any(windows, target_os = "linux"))]
pub fn stop_if_executable(
    identity: &ProcessIdentity,
    expected: &ExecutableIdentity,
) -> Result<StopOutcome, String> {
    if !policy_supported() {
        return Err(POLICY_UNAVAILABLE.into());
    }
    let (target, bound) = bind_reviewed(identity)?;
    let proof = bound.executable(&target)?;
    if proof.identity.key != expected.key {
        return Err(
            "The executable does not match the approved version; no process was stopped.".into(),
        );
    }
    if capture_bound(&target, &bound)? != *identity {
        return Err(STALE.into());
    }
    proof.confirm()?;
    let result = bound.stop(target.pid, &identity.token);
    drop(proof);
    result
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn stop_if_executable(
    _identity: &ProcessIdentity,
    _expected: &ExecutableIdentity,
) -> Result<StopOutcome, String> {
    Err(POLICY_UNAVAILABLE.into())
}

// A local policy must not continuously read an unbounded executable. Targets larger than this
// cannot receive a version rule, although exact-instance Stop remains available.
#[cfg(any(windows, target_os = "linux"))]
const MAX_EXECUTABLE_BYTES: u64 = 512 * 1024 * 1024;

#[cfg(any(windows, target_os = "linux"))]
fn executable_digest(file: &mut std::fs::File, size: u64) -> Result<String, String> {
    use std::io::Read;
    if size == 0 || size > MAX_EXECUTABLE_BYTES {
        return Err("The executable size cannot be safely hashed for a version rule.".into());
    }
    let mut digest = Sha256::new();
    let mut buffer = vec![0_u8; 64 * 1024];
    let mut remaining = size;
    while remaining > 0 {
        let n = remaining.min(buffer.len() as u64) as usize;
        file.read_exact(&mut buffer[..n])
            .map_err(|_| "The executable could not be read consistently.")?;
        digest.update(&buffer[..n]);
        remaining -= n as u64;
    }
    Ok(crate::watchdog::hex_encode(&digest.finalize()))
}

#[cfg(any(windows, target_os = "linux"))]
fn executable_key(
    platform: &str,
    path: &[u8],
    file_id: &[u8],
    digest: &str,
) -> Result<String, String> {
    let account = policy_account()?;
    let mut key = Sha256::new();
    key.update(b"consilium-executable-policy-v1");
    for part in [
        platform.as_bytes(),
        account.as_bytes(),
        path,
        file_id,
        digest.as_bytes(),
    ] {
        key.update((part.len() as u64).to_le_bytes());
        key.update(part);
    }
    Ok(crate::watchdog::hex_encode(&key.finalize()))
}

#[cfg(target_os = "linux")]
fn policy_account() -> Result<String, String> {
    Ok(format!("uid:{}", unsafe { libc::geteuid() }))
}

#[cfg(windows)]
fn policy_account() -> Result<String, String> {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let pid = Pid::from_u32(std::process::id());
    let mut system = System::new().map_err(|_| "Could not verify the local policy account.")?;
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing()
            .with_user(UpdateKind::Always)
            .without_tasks(),
    );
    let account = system
        .process(pid)
        .and_then(|process| process.user_id())
        .ok_or("Could not verify the local policy account.")?;
    // Only the final rule digest leaves this function; the SID is never serialized.
    Ok(format!("{account:?}"))
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::fs::{File, OpenOptions};
    use std::os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    };
    use std::path::{Path, PathBuf};
    use windows_sys::Win32::Foundation::{FILETIME, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows_sys::Win32::Storage::FileSystem::{
        FileBasicInfo, FileIdInfo, GetDriveTypeW, GetFileInformationByHandleEx,
        GetFinalPathNameByHandleW, GetVolumeInformationByHandleW, FILE_BASIC_INFO, FILE_ID_INFO,
        FILE_SHARE_READ,
    };
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, IsProcessCritical, OpenProcess, QueryFullProcessImageNameW,
        TerminateProcess, WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION,
        PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
    };

    pub(super) fn supported() -> bool {
        true
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    struct FileVersion {
        volume: u64,
        id: [u8; 16],
        created: i64,
        written: i64,
        changed: i64,
        size: u64,
    }

    /// A file handle opened with read sharing only prevents writes or replacement while it
    /// is fingerprinted and used for enforcement. ChangeTime covers normal metadata changes
    /// such as a rename; if any creation/write/change time postdates process birth, we cannot
    /// establish that this path version was the process's executable.
    fn file_version(file: &File, birth: u64) -> Result<FileVersion, String> {
        let mut identity = FILE_ID_INFO::default();
        let mut basic = FILE_BASIC_INFO::default();
        let handle = file.as_raw_handle();
        if unsafe {
            GetFileInformationByHandleEx(
                handle,
                FileIdInfo,
                (&mut identity as *mut FILE_ID_INFO).cast(),
                std::mem::size_of::<FILE_ID_INFO>() as u32,
            )
        } == 0
            || unsafe {
                GetFileInformationByHandleEx(
                    handle,
                    FileBasicInfo,
                    (&mut basic as *mut FILE_BASIC_INFO).cast(),
                    std::mem::size_of::<FILE_BASIC_INFO>() as u32,
                )
            } == 0
            || identity.VolumeSerialNumber == 0
            || identity.FileId.Identifier.iter().all(|byte| *byte == 0)
        {
            return Err(
                "Windows could not verify the executable file identity and change times.".into(),
            );
        }
        if [basic.CreationTime, basic.LastWriteTime, basic.ChangeTime]
            .iter()
            .any(|&time| time <= 0 || time as u64 > birth)
        {
            return Err("The executable's file identity may have changed since this process started; no version rule can be applied.".into());
        }
        let metadata = file
            .metadata()
            .map_err(|_| "Could not verify the pinned executable.")?;
        if !metadata.is_file() {
            return Err("The executable is not a regular file.".into());
        }
        Ok(FileVersion {
            volume: identity.VolumeSerialNumber,
            id: identity.FileId.Identifier,
            created: basic.CreationTime,
            written: basic.LastWriteTime,
            changed: basic.ChangeTime,
            size: metadata.len(),
        })
    }

    fn pinned_path(file: &File) -> Result<PathBuf, String> {
        let mut path = vec![0_u16; 32_768];
        let len = unsafe {
            GetFinalPathNameByHandleW(
                file.as_raw_handle(),
                path.as_mut_ptr(),
                path.len() as u32,
                0,
            )
        };
        if len == 0 || len as usize >= path.len() {
            return Err("Windows could not resolve the pinned executable path.".into());
        }
        path.truncate(len as usize);
        Ok(PathBuf::from(std::ffi::OsString::from_wide(&path)))
    }

    fn stable_local_volume(path: &Path, file: &File) -> Result<(), String> {
        let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
        if wide.len() < 7 || wide[..4] != [92, 92, 63, 92] || wide[5] != 58 || wide[6] != 92 {
            return Err("This executable does not resolve to a local drive path.".into());
        }
        let root = [wide[4], 58, 92, 0];
        // DRIVE_FIXED is the documented value 3. Network/removable volumes have different
        // identity and time guarantees and are outside an app-running local file rule.
        const DRIVE_FIXED: u32 = 3;
        if unsafe { GetDriveTypeW(root.as_ptr()) } != DRIVE_FIXED {
            return Err("Only a fixed local executable volume supports this policy.".into());
        }
        let mut filesystem = [0_u16; 64];
        if unsafe {
            GetVolumeInformationByHandleW(
                file.as_raw_handle(),
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                filesystem.as_mut_ptr(),
                filesystem.len() as u32,
            )
        } == 0
        {
            return Err("Could not verify the executable filesystem.".into());
        }
        let end = filesystem
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(filesystem.len());
        let filesystem = String::from_utf16_lossy(&filesystem[..end]);
        if !filesystem.eq_ignore_ascii_case("NTFS") && !filesystem.eq_ignore_ascii_case("ReFS") {
            return Err(
                "A stable executable policy requires NTFS or ReFS file identity and change times."
                    .into(),
            );
        }
        Ok(())
    }

    pub(super) struct ExecutableProof {
        pub(super) identity: ExecutableIdentity,
        file: File,
        path: PathBuf,
        birth: u64,
        version: FileVersion,
    }

    impl ExecutableProof {
        pub(super) fn confirm(&self) -> Result<(), String> {
            if pinned_path(&self.file)? != self.path
                || file_version(&self.file, self.birth)? != self.version
            {
                return Err(
                    "The pinned executable version changed; no process was stopped.".into(),
                );
            }
            Ok(())
        }
    }

    pub(super) struct BoundProcess(OwnedHandle);

    impl BoundProcess {
        pub(super) fn open(pid: u32) -> Result<Self, String> {
            // Acquire termination rights only on this exact kernel object. The same handle is
            // used to query its raw creation FILETIME and later terminate it.
            let handle = unsafe {
                OpenProcess(
                    PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE | PROCESS_TERMINATE,
                    0,
                    pid,
                )
            };
            if handle.is_null() {
                return Err(format!(
                    "Windows could not bind the selected process: {}",
                    std::io::Error::last_os_error()
                ));
            }
            let bound = Self(unsafe { OwnedHandle::from_raw_handle(handle) });
            bound.ensure_safe()?;
            Ok(bound)
        }

        fn handle(&self) -> HANDLE {
            self.0.as_raw_handle()
        }

        fn exited(&self, timeout: Duration) -> Result<bool, String> {
            let ms = timeout.as_millis().min(u32::MAX as u128 - 1) as u32;
            match unsafe { WaitForSingleObject(self.handle(), ms) } {
                WAIT_OBJECT_0 => Ok(true),
                WAIT_TIMEOUT => Ok(false),
                _ => Err(format!(
                    "Could not determine whether the selected process exited: {}",
                    std::io::Error::last_os_error()
                )),
            }
        }

        fn ensure_safe(&self) -> Result<(), String> {
            if self.exited(Duration::ZERO)? {
                return Err(STALE.into());
            }
            let mut critical = 0;
            if unsafe { IsProcessCritical(self.handle(), &mut critical) } == 0 || critical != 0 {
                return Err(
                    "Windows regards this process as critical or could not verify its safety."
                        .into(),
                );
            }
            Ok(())
        }

        fn image(&self) -> Result<(u64, Vec<u16>), String> {
            self.ensure_safe()?;
            let mut creation = FILETIME::default();
            let mut exit = FILETIME::default();
            let mut kernel = FILETIME::default();
            let mut user = FILETIME::default();
            if unsafe {
                GetProcessTimes(
                    self.handle(),
                    &mut creation,
                    &mut exit,
                    &mut kernel,
                    &mut user,
                )
            } == 0
            {
                return Err(format!(
                    "Could not read native process creation time: {}",
                    std::io::Error::last_os_error()
                ));
            }
            let birth =
                (u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime);
            let mut image = vec![0_u16; 32_768];
            let mut len = image.len() as u32;
            if unsafe { QueryFullProcessImageNameW(self.handle(), 0, image.as_mut_ptr(), &mut len) }
                == 0
                || len == 0
            {
                return Err(format!(
                    "Could not verify the process executable: {}",
                    std::io::Error::last_os_error()
                ));
            }
            image.truncate(len as usize);
            self.ensure_safe()?;
            Ok((birth, image))
        }

        pub(super) fn token(&self, pid: u32) -> Result<String, String> {
            let (birth, image) = self.image()?;
            let image: Vec<u8> = image.iter().flat_map(|unit| unit.to_le_bytes()).collect();
            Ok(exact_token(pid, &format!("windows:{birth}"), &image))
        }

        pub(super) fn executable(&self, target: &ProcessTarget) -> Result<ExecutableProof, String> {
            let (birth, image) = self.image()?;
            let image_path = PathBuf::from(std::ffi::OsString::from_wide(&image));
            let canonical = std::fs::canonicalize(&image_path)
                .map_err(|_| "Could not resolve the executable's local file.")?;
            let mut file = OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ)
                .open(&canonical)
                .map_err(|_| "Could not pin the executable file against writes or replacement.")?;
            let path = pinned_path(&file)?;
            if path != canonical {
                return Err("The executable path changed during inspection.".into());
            }
            stable_local_volume(&path, &file)?;
            let version = file_version(&file, birth)?;
            let digest = executable_digest(&mut file, version.size)?;
            let image_bytes: Vec<u8> = path
                .as_os_str()
                .encode_wide()
                .flat_map(u16::to_le_bytes)
                .collect();
            let mut file_id = version.volume.to_le_bytes().to_vec();
            file_id.extend_from_slice(&version.id);
            let key = executable_key("windows", &image_bytes, &file_id, &digest)?;
            let proof = ExecutableProof {
                identity: ExecutableIdentity {
                    key,
                    name: target.name.clone(),
                },
                file,
                path,
                birth,
                version,
            };
            proof.confirm()?;
            Ok(proof)
        }

        pub(super) fn stop(&self, pid: u32, token: &str) -> Result<StopOutcome, String> {
            if self.token(pid)? != token {
                return Err(STALE.into());
            }
            if unsafe { TerminateProcess(self.handle(), 1) } == 0 {
                return Err(format!(
                    "Windows did not accept a Stop for the verified process: {}",
                    std::io::Error::last_os_error()
                ));
            }
            Ok(if self.exited(STOP_WAIT) == Ok(true) {
                StopOutcome::Stopped
            } else {
                StopOutcome::StopRequested
            })
        }
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use std::fs::File;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::{ffi::OsStrExt, fs::MetadataExt};
    use std::path::{Path, PathBuf};
    use std::time::Instant;

    pub(super) fn supported() -> bool {
        // A pidfd is a harmless reference to our own process. Old kernels or a restricted
        // syscall policy fail closed without offering the numeric-PID kill alternative.
        static SUPPORTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *SUPPORTED.get_or_init(|| BoundProcess::open(std::process::id()).is_ok())
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    struct FileVersion {
        device: u64,
        inode: u64,
        size: u64,
        modified: (i64, i64),
        changed: (i64, i64),
    }

    fn version(metadata: std::fs::Metadata) -> Result<FileVersion, String> {
        if !metadata.is_file() || metadata.ino() == 0 {
            return Err("The selected executable does not have a regular file identity.".into());
        }
        Ok(FileVersion {
            device: metadata.dev(),
            inode: metadata.ino(),
            size: metadata.len(),
            modified: (metadata.mtime(), metadata.mtime_nsec()),
            changed: (metadata.ctime(), metadata.ctime_nsec()),
        })
    }

    fn path_version(path: &Path) -> Result<FileVersion, String> {
        version(
            std::fs::metadata(path)
                .map_err(|_| "The executable no longer resolves to the verified file.")?,
        )
    }

    pub(super) struct ExecutableProof {
        pub(super) identity: ExecutableIdentity,
        file: File,
        path: PathBuf,
        version: FileVersion,
    }

    impl ExecutableProof {
        pub(super) fn confirm(&self) -> Result<(), String> {
            if version(
                self.file
                    .metadata()
                    .map_err(|_| "Could not verify the mapped executable.")?,
            )? != self.version
                || path_version(&self.path)? != self.version
            {
                return Err("The mapped executable or its current path version changed; no process was stopped.".into());
            }
            Ok(())
        }
    }

    pub(super) struct BoundProcess(OwnedFd);

    impl BoundProcess {
        pub(super) fn open(pid: u32) -> Result<Self, String> {
            let pid = i32::try_from(pid).map_err(|_| "Invalid Linux PID.")?;
            let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0_u32) };
            if fd < 0 {
                return Err(format!(
                    "Linux could not bind the selected process using pidfd: {}",
                    std::io::Error::last_os_error()
                ));
            }
            Ok(Self(unsafe { OwnedFd::from_raw_fd(fd as i32) }))
        }

        fn exited(&self, timeout: Duration) -> Result<bool, String> {
            let deadline = Instant::now() + timeout;
            loop {
                let mut poll = libc::pollfd {
                    fd: self.0.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                };
                let remaining = deadline
                    .saturating_duration_since(Instant::now())
                    .as_millis()
                    .min(i32::MAX as u128) as i32;
                match unsafe { libc::poll(&mut poll, 1, remaining) } {
                    0 => return Ok(false),
                    count if count > 0 => {
                        if poll.revents & (libc::POLLIN | libc::POLLHUP) != 0 {
                            return Ok(true);
                        }
                        return Err(
                            "Could not verify the selected Linux process's exit state.".into()
                        );
                    }
                    _ => {
                        let error = std::io::Error::last_os_error();
                        if error.kind() != std::io::ErrorKind::Interrupted {
                            return Err(format!(
                                "Could not verify the selected Linux process's exit state: {error}"
                            ));
                        }
                        if Instant::now() >= deadline {
                            return Ok(false);
                        }
                    }
                }
            }
        }

        pub(super) fn token(&self, pid: u32) -> Result<String, String> {
            if self.exited(Duration::ZERO)? {
                return Err(STALE.into());
            }
            let process = crate::unix_handoff::capture(pid)?.ok_or(STALE)?;
            // Linux start ticks are relative to the current boot. Bind the boot as well as
            // the exact executable inode, and refuse unreadable identities.
            let boot = std::fs::read_to_string("/proc/sys/kernel/random/boot_id")
                .map_err(|_| "Could not verify the Linux boot generation.")?;
            let boot =
                uuid::Uuid::parse_str(boot.trim()).map_err(|_| "Invalid Linux boot generation.")?;
            let metadata = std::fs::metadata(format!("/proc/{pid}/exe"))
                .map_err(|_| "Could not verify the selected Linux executable.")?;
            let mut image = process.exe.as_os_str().as_bytes().to_vec();
            image.extend_from_slice(&metadata.dev().to_le_bytes());
            image.extend_from_slice(&metadata.ino().to_le_bytes());
            if self.exited(Duration::ZERO)? {
                return Err(STALE.into());
            }
            Ok(exact_token(
                pid,
                &format!("{boot}:{}", process.generation),
                &image,
            ))
        }

        pub(super) fn executable(&self, target: &ProcessTarget) -> Result<ExecutableProof, String> {
            if self.exited(Duration::ZERO)? {
                return Err(STALE.into());
            }
            let process = crate::unix_handoff::capture(target.pid)?.ok_or(STALE)?;
            // /proc/PID/exe opens the mapped file itself, even when its old pathname
            // no longer denotes it. Require both references to identify the same file.
            let mut file = File::open(format!("/proc/{}/exe", target.pid))
                .map_err(|_| "Could not open the actual mapped executable.")?;
            let version = version(
                file.metadata()
                    .map_err(|_| "Could not verify the mapped executable.")?,
            )?;
            if path_version(&process.exe)? != version {
                return Err(
                    "The executable was replaced or renamed; no persistent rule can be applied."
                        .into(),
                );
            }
            let digest = executable_digest(&mut file, version.size)?;
            let mut file_id = version.device.to_le_bytes().to_vec();
            file_id.extend_from_slice(&version.inode.to_le_bytes());
            let key = executable_key(
                "linux",
                process.exe.as_os_str().as_bytes(),
                &file_id,
                &digest,
            )?;
            let proof = ExecutableProof {
                identity: ExecutableIdentity {
                    key,
                    name: target.name.clone(),
                },
                file,
                path: process.exe,
                version,
            };
            proof.confirm()?;
            if self.exited(Duration::ZERO)? {
                return Err(STALE.into());
            }
            Ok(proof)
        }

        pub(super) fn stop(&self, pid: u32, token: &str) -> Result<StopOutcome, String> {
            if self.token(pid)? != token {
                return Err(STALE.into());
            }
            // SIGTERM is a normal Stop request. Do not automatically escalate to SIGKILL
            // or signal the process group if the selected application chooses not to exit.
            let result = unsafe {
                libc::syscall(
                    libc::SYS_pidfd_send_signal,
                    self.0.as_raw_fd(),
                    libc::SIGTERM,
                    std::ptr::null::<libc::siginfo_t>(),
                    0_u32,
                )
            };
            if result != 0 {
                return Err(format!(
                    "Linux did not accept a Stop for the verified process: {}",
                    std::io::Error::last_os_error()
                ));
            }
            Ok(if self.exited(STOP_WAIT) == Ok(true) {
                StopOutcome::Stopped
            } else {
                StopOutcome::StopRequested
            })
        }
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use std::os::unix::ffi::OsStrExt;
    use std::time::Instant;

    unsafe extern "C" {
        #[link_name = "mach_task_self_"]
        static MACH_TASK_SELF: libc::mach_port_t;
        fn mach_port_deallocate(
            task: libc::mach_port_t,
            name: libc::mach_port_t,
        ) -> libc::kern_return_t;
        fn pid_for_task(task: libc::mach_port_t, pid: *mut libc::pid_t) -> libc::kern_return_t;
    }

    pub(super) fn supported() -> bool {
        // Per-target task_for_pid permission is checked again during prepare and action.
        // The availability of our own task port does not authorize any other process.
        static SUPPORTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *SUPPORTED.get_or_init(|| BoundProcess::open(std::process::id()).is_ok())
    }

    pub(super) struct BoundProcess(libc::mach_port_t);

    impl BoundProcess {
        pub(super) fn open(pid: u32) -> Result<Self, String> {
            let pid = i32::try_from(pid).map_err(|_| "Invalid macOS PID.")?;
            let mut task = 0;
            let result = unsafe { libc::task_for_pid(MACH_TASK_SELF, pid, &mut task) };
            if result != libc::KERN_SUCCESS || task == 0 {
                return Err(format!("macOS did not grant an instance-bound task handle ({result}). Stop is unavailable for this process."));
            }
            Ok(Self(task))
        }

        pub(super) fn token(&self, pid: u32) -> Result<String, String> {
            let mut actual_pid = 0;
            if unsafe { pid_for_task(self.0, &mut actual_pid) } != libc::KERN_SUCCESS
                || u32::try_from(actual_pid) != Ok(pid)
            {
                return Err(STALE.into());
            }
            let process = crate::unix_handoff::capture(pid)?.ok_or(STALE)?;
            Ok(exact_token(
                pid,
                &process.generation,
                process.exe.as_os_str().as_bytes(),
            ))
        }

        pub(super) fn stop(&self, pid: u32, token: &str) -> Result<StopOutcome, String> {
            let before = crate::unix_handoff::capture(pid)?.ok_or(STALE)?;
            if exact_token(pid, &before.generation, before.exe.as_os_str().as_bytes()) != token
                || self.token(pid)? != token
            {
                return Err(STALE.into());
            }
            let result = unsafe { libc::task_terminate(self.0) };
            if result != libc::KERN_SUCCESS {
                return Err(format!(
                    "macOS did not accept a Stop for the verified task ({result})."
                ));
            }
            // The port names the original Mach task. A replacement PID can never receive
            // this operation. Recheck the original generation only to observe its exit.
            let until = Instant::now() + STOP_WAIT;
            loop {
                match crate::unix_handoff::capture(pid) {
                    Ok(None) => return Ok(StopOutcome::Stopped),
                    Ok(Some(current)) if current.generation != before.generation => {
                        return Ok(StopOutcome::Stopped)
                    }
                    _ => {}
                }
                if Instant::now() >= until {
                    return Ok(StopOutcome::StopRequested);
                }
                std::thread::sleep(Duration::from_millis(30));
            }
        }
    }

    impl Drop for BoundProcess {
        fn drop(&mut self) {
            unsafe {
                mach_port_deallocate(MACH_TASK_SELF, self.0);
            }
        }
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
mod platform {
    use super::*;
    pub(super) fn supported() -> bool {
        false
    }
    pub(super) struct BoundProcess;
    impl BoundProcess {
        pub(super) fn open(_pid: u32) -> Result<Self, String> {
            Err("Instance-bound process Stop is unavailable.".into())
        }
        pub(super) fn token(&self, _pid: u32) -> Result<String, String> {
            Err("Instance-bound process Stop is unavailable.".into())
        }
        pub(super) fn stop(&self, _pid: u32, _token: &str) -> Result<StopOutcome, String> {
            Err("Instance-bound process Stop is unavailable.".into())
        }
    }
}

/// On Linux `spawn` can return once the child has its new memory map but before the kernel
/// gives it the new executable's name. A test that observes it in that gap records the old
/// name, so every later identity check correctly reports a changed process. Wait it out.
/// Systems without `/proc/PID/comm` have no such gap and return at once.
#[cfg(test)]
pub(crate) fn wait_for_exec(pid: u32, image: &std::path::Path) {
    let name = image.file_name().unwrap().to_str().unwrap();
    // The kernel keeps at most 15 bytes of the executable's file name.
    let expected = &name.as_bytes()[..name.len().min(15)];
    let until = std::time::Instant::now() + Duration::from_secs(5);
    while let Ok(comm) = std::fs::read(format!("/proc/{pid}/comm")) {
        if comm.strip_suffix(b"\n").unwrap_or(&comm) == expected {
            return;
        }
        assert!(
            std::time::Instant::now() < until,
            "the test-owned child never took its executable's name"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    struct ChildGuard(std::process::Child);

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    impl ChildGuard {
        fn wait_for_exit(&mut self) {
            let until = std::time::Instant::now() + Duration::from_secs(5);
            while self.0.try_wait().unwrap().is_none() {
                assert!(
                    std::time::Instant::now() < until,
                    "the test-owned child did not stop"
                );
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    impl Drop for ChildGuard {
        fn drop(&mut self) {
            // This exact child was created by our test; never kill an already reaped PID.
            if matches!(self.0.try_wait(), Ok(None)) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
    }

    #[cfg(any(windows, target_os = "linux"))]
    fn owned_tool(path: &std::path::Path) -> ChildGuard {
        use std::process::{Command, Stdio};
        let mut command = Command::new(path);
        #[cfg(windows)]
        command
            .args(["/D", "/Q", "/C", "set /p consilium_fixture="])
            .stdin(Stdio::piped());
        #[cfg(target_os = "linux")]
        command.arg("40").stdin(Stdio::null());
        command.stdout(Stdio::null()).stderr(Stdio::null());
        // Another test's child can briefly inherit the handle that wrote this copy, and Linux
        // refuses to run a file that is open for writing. Retry that start error only.
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let child = loop {
            match command.spawn() {
                Err(error)
                    if error.kind() == std::io::ErrorKind::ExecutableFileBusy
                        && std::time::Instant::now() < deadline =>
                {
                    std::thread::sleep(Duration::from_millis(20));
                }
                started => break ChildGuard(started.unwrap()),
            }
        };
        wait_for_exec(child.0.id(), path);
        child
    }

    /// A copied tiny executable is used so the fixture never hashes the full Consilium
    /// test binary or operates on an unrelated process on the machine.
    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn policy_identity_survives_restart_and_rejects_replacement_at_same_path() {
        if !policy_supported() {
            return;
        }
        let folder = std::env::temp_dir().join(format!(
            "consilium-policy-fixture-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&folder).unwrap();
        #[cfg(windows)]
        let source = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap())
            .join("System32")
            .join("cmd.exe");
        #[cfg(target_os = "linux")]
        let source = std::path::PathBuf::from("/bin/sleep");
        let image = folder.join(if cfg!(windows) {
            "fixture.exe"
        } else {
            "fixture"
        });
        std::fs::copy(&source, &image).unwrap();

        let mut first = owned_tool(&image);
        let identity = inspect(&current_target(first.0.id()).unwrap()).unwrap();
        let original = executable_identity(&identity).expect("verify the first executable version");
        let mut wrong = original.clone();
        wrong.key = "0".repeat(64);
        assert!(stop_if_executable(&identity, &wrong).is_err());
        assert!(
            first.0.try_wait().unwrap().is_none(),
            "a different file key cannot stop this child"
        );
        stop_if_executable(&identity, &original).unwrap();
        first.wait_for_exit();

        let mut second = owned_tool(&image);
        let identity = inspect(&current_target(second.0.id()).unwrap()).unwrap();
        assert_eq!(
            executable_identity(&identity).unwrap(),
            original,
            "the same executable retains its policy key after a fresh process starts"
        );
        stop_if_executable(&identity, &original).unwrap();
        second.wait_for_exit();

        // Create the replacement while the original still exists to ensure a distinct
        // file ID even if the filesystem would otherwise reuse deleted inode numbers.
        let replacement = folder.join("replacement");
        std::fs::copy(&source, &replacement).unwrap();
        std::fs::remove_file(&image).unwrap();
        std::fs::rename(&replacement, &image).unwrap();
        let mut third = owned_tool(&image);
        let identity = inspect(&current_target(third.0.id()).unwrap()).unwrap();
        let updated =
            executable_identity(&identity).expect("verify the new executable file identity");
        assert_ne!(
            updated.key, original.key,
            "same pathname and bytes cannot inherit old policy after replacement"
        );
        assert!(stop_if_executable(&identity, &original).is_err());
        assert!(
            third.0.try_wait().unwrap().is_none(),
            "the old rule cannot stop the replacement"
        );
        // If the OS allows renaming a currently mapped image, replace its old pathname
        // while it is still alive. A prior rule must not attach to that ambiguous path.
        let retired = folder.join("retired");
        if std::fs::rename(&image, &retired).is_ok() {
            eprintln!("The filesystem permitted renaming the running synthetic executable; checking the stale rule.");
            std::fs::copy(&source, &image).unwrap();
            assert!(stop_if_executable(&identity, &updated).is_err());
            assert!(
                third.0.try_wait().unwrap().is_none(),
                "a stale path/version must not stop a running child"
            );
            let exact = inspect(&current_target(third.0.id()).unwrap()).unwrap();
            stop(&exact).unwrap();
            third.wait_for_exit();
            std::fs::remove_file(&retired).unwrap();
        } else {
            // Some Windows filesystems deny renaming an active image altogether.
            eprintln!("The filesystem refused renaming the running synthetic executable.");
            stop_if_executable(&identity, &updated).unwrap();
            third.wait_for_exit();
        }
        std::fs::remove_file(&image).unwrap();
        std::fs::remove_dir(&folder).unwrap();
    }

    #[test]
    fn malformed_and_self_targets_are_never_admitted() {
        let target = |pid, start_time_secs| ProcessTarget {
            pid,
            name: "fixture".into(),
            start_time_secs,
        };
        assert!(inspect(&target(0, 1)).is_err());
        assert!(inspect(&target(std::process::id(), 1)).is_err());
        assert!(inspect(&target(5000, 0)).is_err());
        let malformed = ProcessIdentity {
            pid: 5000,
            name: "fixture".into(),
            start_time_secs: 1,
            token: "invalid".into(),
        };
        assert!(stop(&malformed).is_err());
    }

    #[test]
    #[ignore = "synthetic child entry point, explicitly launched by process-control test"]
    fn child_fixture() {
        if std::env::var_os("CONSILIUM_PROCESS_ACTION_FIXTURE").is_some() {
            std::thread::sleep(Duration::from_secs(45));
        }
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn only_exact_identity_of_a_synthetic_child_can_be_stopped() {
        use std::process::{Command, Stdio};

        let image = std::env::current_exe().unwrap();
        let child = Command::new(&image)
            .args([
                "--ignored",
                "--exact",
                "process_control_native::tests::child_fixture",
            ])
            .env("CONSILIUM_PROCESS_ACTION_FIXTURE", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut child = ChildGuard(child);
        let pid = child.0.id();
        wait_for_exec(pid, &image);
        let target = current_target(pid).expect("observe the test-owned child");
        let identity = match inspect(&target) {
            Ok(identity) => identity,
            Err(error) if !stop_supported() || cfg!(target_os = "macos") => {
                // Hardened macOS runners may deny task_for_pid even for this child.
                assert!(child.0.try_wait().unwrap().is_none(), "{error}");
                eprintln!("Instance-bound Stop unavailable for the synthetic child: {error}");
                return;
            }
            Err(error) => panic!("could not prepare the synthetic child: {error}"),
        };
        let mut stale = identity.clone();
        stale.token = "0".repeat(64);
        assert!(stop(&stale).is_err());
        assert!(
            child.0.try_wait().unwrap().is_none(),
            "a stale token must not stop the process"
        );
        let mut wrong_name = identity.clone();
        wrong_name.name = "wrong fixture".into();
        assert!(stop(&wrong_name).is_err());
        assert!(child.0.try_wait().unwrap().is_none());
        let outcome = stop(&identity).expect("stop the exact synthetic child");
        assert!(matches!(
            outcome,
            StopOutcome::Stopped | StopOutcome::StopRequested
        ));
        child.wait_for_exit();
        assert!(
            stop(&identity).is_err(),
            "an exited identity never authorizes another Stop"
        );
    }
}
