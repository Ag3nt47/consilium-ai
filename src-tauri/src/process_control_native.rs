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
pub fn stop(identity: &ProcessIdentity) -> Result<StopOutcome, String> {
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
    bound.stop(target.pid, &identity.token)
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::Foundation::{FILETIME, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, IsProcessCritical, OpenProcess, QueryFullProcessImageNameW,
        TerminateProcess, WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION,
        PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
    };

    pub(super) fn supported() -> bool {
        true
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

        pub(super) fn token(&self, pid: u32) -> Result<String, String> {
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
            let image: Vec<u8> = image.iter().flat_map(|unit| unit.to_le_bytes()).collect();
            self.ensure_safe()?;
            Ok(exact_token(pid, &format!("windows:{birth}"), &image))
        }

        pub(super) fn stop(&self, _pid: u32, _token: &str) -> Result<StopOutcome, String> {
            self.ensure_safe()?;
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
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::{ffi::OsStrExt, fs::MetadataExt};
    use std::time::Instant;

    pub(super) fn supported() -> bool {
        // A pidfd is a harmless reference to our own process. Old kernels or a restricted
        // syscall policy fail closed without offering the numeric-PID kill alternative.
        static SUPPORTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *SUPPORTED.get_or_init(|| BoundProcess::open(std::process::id()).is_ok())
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

        pub(super) fn stop(&self, _pid: u32, _token: &str) -> Result<StopOutcome, String> {
            if self.exited(Duration::ZERO)? {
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

#[cfg(test)]
mod tests {
    use super::*;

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
        use std::process::{Child, Command, Stdio};
        use std::time::Instant;

        struct ChildGuard(Child);
        impl Drop for ChildGuard {
            fn drop(&mut self) {
                // This is a child created by this test, never an arbitrary inventory PID.
                if matches!(self.0.try_wait(), Ok(None)) {
                    let _ = self.0.kill();
                    let _ = self.0.wait();
                }
            }
        }

        let child = Command::new(std::env::current_exe().unwrap())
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
        let until = Instant::now() + Duration::from_secs(5);
        while child.0.try_wait().unwrap().is_none() {
            assert!(Instant::now() < until, "the test-owned child did not stop");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            stop(&identity).is_err(),
            "an exited identity never authorizes another Stop"
        );
    }
}
