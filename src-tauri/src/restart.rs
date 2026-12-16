use std::path::Path;

struct RestartLease {
    file: std::fs::File,
    creator_pid: u32,
}

impl Drop for RestartLease {
    fn drop(&mut self) {
        if self.creator_pid == std::process::id() {
            // A duplicated or fork-inherited descriptor must not extend this lease.
            // If unlocking fails, closing our handle leaves any inherited lock intact.
            let _ = self.file.unlock();
        }
    }
}

fn lock_file(path: &Path) -> Result<RestartLease, String> {
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(|e| format!("couldn't open Consilium's restart lock: {e}"))?;
    lock.try_lock().map_err(|error| match error {
        std::fs::TryLockError::WouldBlock => {
            "Consilium is already preparing an update or restart".into()
        }
        std::fs::TryLockError::Error(error) => {
            format!("couldn't lock Consilium's restart state: {error}")
        }
    })?;
    Ok(RestartLease {
        file: lock,
        creator_pid: std::process::id(),
    })
}

/// The detached helper holds its own lock after the original process's exit lock is released.
#[cfg(windows)]
pub(crate) fn windows_handoff_script(data: &Path) -> String {
    let data = crate::profile_instance::windows_path(data);
    let path = crate::update::ps_quote(&data.join("watchdog").join("detached-exit.lock"));
    let profile = crate::update::ps_quote(&data);
    format!(
        "$ErrorActionPreference = 'Stop'\n\
        $env:CONSILIUM_DATA = {profile}\n\
        $handoff = [IO.File]::Open({path}, 'OpenOrCreate', 'ReadWrite', 'ReadWrite')\n\
        $handoff.Lock(0, 1)\n"
    )
}

/// An installer and a relaunch must never both be armed for the same app exit.
pub(crate) struct ExitClaim {
    _lock: RestartLease,
}

impl ExitClaim {
    pub(crate) fn take(data: &Path) -> Result<Self, String> {
        let dir = data.join("watchdog");
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("couldn't prepare Consilium's restart lock: {e}"))?;
        let lock = lock_file(&dir.join("exit.lock"))?;
        drop(lock_file(&dir.join("detached-exit.lock"))?);
        Ok(Self { _lock: lock })
    }

    pub(crate) fn commit(self) {
        std::mem::forget(self);
    }
}

pub(crate) fn request(app: &tauri::AppHandle, data: &Path, stalled: bool) -> Result<(), String> {
    let claim = ExitClaim::take(data)?;
    crate::watchdog::can_relaunch(data).map_err(str::to_owned)?;
    #[cfg(windows)]
    {
        let pid = std::process::id();
        let target = std::env::current_exe().map_err(|e| format!("can't locate Consilium: {e}"))?;
        windows::arm(data, &target, pid, stalled, false)?;
    }
    #[cfg(unix)]
    {
        let (target, appimage) = restart_executable()?;
        let payload = serde_json::to_value(RestartPayload {
            target,
            appimage,
            build: crate::build_id::Build::this(),
        })
        .map_err(|e| format!("can't encode the restart target: {e}"))?;
        crate::unix_handoff::spawn(data, "restart", payload, stalled)?;
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = stalled;
        return Err("detached restart is unavailable on this platform".into());
    }
    claim.commit();
    #[cfg(unix)]
    crate::unix_handoff::schedule_stalled_self_exit(stalled);
    let app = app.clone();
    std::thread::spawn(move || {
        // Give the manual command time to return its acknowledgement.
        std::thread::sleep(std::time::Duration::from_millis(300));
        app.exit(0);
    });
    Ok(())
}

#[cfg(unix)]
fn restart_executable() -> Result<(std::path::PathBuf, bool), String> {
    #[cfg(target_os = "linux")]
    let appimage = std::env::var_os("APPIMAGE")
        .filter(|value| !value.is_empty())
        .map(std::path::PathBuf::from);
    #[cfg(not(target_os = "linux"))]
    let appimage: Option<std::path::PathBuf> = None;
    let executable = std::env::current_exe().map_err(|e| format!("can't locate Consilium: {e}"))?;
    restart_target(&executable, appimage.as_deref())
}

#[cfg(unix)]
fn restart_target(
    executable: &Path,
    appimage: Option<&Path>,
) -> Result<(std::path::PathBuf, bool), String> {
    if let Some(image) = appimage {
        if !image.is_absolute() {
            return Err("the running AppImage path must be absolute".into());
        }
        let image = std::fs::canonicalize(image)
            .map_err(|e| format!("can't locate the running AppImage: {e}"))?;
        if !image.is_file() {
            return Err("the running AppImage path is not a file".into());
        }
        return Ok((image, true));
    }
    std::fs::canonicalize(executable)
        .map(|path| (path, false))
        .map_err(|e| format!("can't locate the installed Consilium executable: {e}"))
}

#[cfg(unix)]
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RestartPayload {
    target: std::path::PathBuf,
    appimage: bool,
    build: crate::build_id::Build,
}

#[cfg(unix)]
pub(crate) fn worker_main(data: &Path, nonce: &str) -> Result<(), String> {
    let context = crate::unix_handoff::enter(data, nonce, "restart")?;
    let payload: RestartPayload = serde_json::from_value(context.payload.clone())
        .map_err(|e| format!("invalid restart target: {e}"))?;
    if !payload.target.is_absolute()
        || std::fs::canonicalize(&payload.target).ok().as_ref() != Some(&payload.target)
    {
        return Err("the restart target is not an existing canonical executable".into());
    }
    let outcome = if payload.appimage {
        #[cfg(target_os = "linux")]
        {
            crate::startup_receipt::launch_appimage(&context.data, &payload.target, &payload.build)
        }
        #[cfg(not(target_os = "linux"))]
        return Err("AppImage restart is supported only on Linux".into());
    } else {
        if payload.target != context.parent.exe {
            return Err("the restart target differs from the original executable".into());
        }
        crate::startup_receipt::launch(&context.data, &payload.target, &payload.build)
    };
    match outcome {
        crate::startup_receipt::LaunchOutcome::Ready => {
            use std::io::Write;
            if let Ok(mut log) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(context.data.join("watchdog/relaunch.log"))
            {
                let _ = writeln!(
                    log,
                    "restart {} confirmed startup for {}",
                    context.nonce,
                    payload.build.label()
                );
            }
            Ok(())
        }
        crate::startup_receipt::LaunchOutcome::Failed(error) => {
            Err(format!("restart did not complete startup: {error}"))
        }
        crate::startup_receipt::LaunchOutcome::Unknown(error) => Err(format!(
            "restart identity remains uncertain; no other process was stopped: {error}"
        )),
    }
}

#[cfg(test)]
mod handoff_tests {
    use super::*;

    struct Scratch(std::path::PathBuf);

    impl Scratch {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("restart-claim-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(path.join("watchdog")).unwrap();
            Self(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// flock locks belong to the open file description, so a `fork()` in another test
    /// thread (restart.rs, update.rs, or any process spawn) briefly holds a copy of every
    /// descriptor and keeps a just-released lock alive. Only acquisition after a release
    /// can race this way; a held lock's `is_err()` checks stay immediate.
    fn eventually<T>(mut acquire: impl FnMut() -> Result<T, String>) -> Result<T, String> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            match acquire() {
                Ok(value) => return Ok(value),
                Err(error) if std::time::Instant::now() >= deadline => return Err(error),
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(20)),
            }
        }
    }

    #[test]
    fn a_restart_and_an_installer_cannot_both_claim_one_exit() {
        let scratch = Scratch::new();
        let first = ExitClaim::take(&scratch.0).unwrap();
        assert!(ExitClaim::take(&scratch.0).is_err());
        drop(first);
        assert!(eventually(|| ExitClaim::take(&scratch.0)).is_ok());
    }

    #[test]
    fn a_duplicate_descriptor_cannot_extend_an_exit_claim_or_release_its_successor() {
        let scratch = Scratch::new();
        let first = ExitClaim::take(&scratch.0).unwrap();
        let duplicate = first._lock.file.try_clone().unwrap();
        assert!(ExitClaim::take(&scratch.0).is_err());
        drop(first);
        let next = eventually(|| ExitClaim::take(&scratch.0))
            .expect("the owner's drop ends its lease even while a duplicate remains open");
        assert!(ExitClaim::take(&scratch.0).is_err());
        drop(duplicate);
        assert!(ExitClaim::take(&scratch.0).is_err());
        drop(next);
        assert!(eventually(|| ExitClaim::take(&scratch.0)).is_ok());
    }

    #[test]
    fn a_duplicate_detached_descriptor_cannot_extend_the_helper_lease() {
        let scratch = Scratch::new();
        let path = scratch.0.join("watchdog/detached-exit.lock");
        let helper = lock_file(&path).unwrap();
        let duplicate = helper.file.try_clone().unwrap();
        assert!(ExitClaim::take(&scratch.0).is_err());
        // A failed detached probe must also relinquish its own exit claim.
        let exit = lock_file(&scratch.0.join("watchdog/exit.lock")).unwrap();
        drop(exit);
        drop(helper);
        let next = eventually(|| ExitClaim::take(&scratch.0)).unwrap();
        drop(duplicate);
        assert!(ExitClaim::take(&scratch.0).is_err());
        drop(next);
        assert!(ExitClaim::take(&scratch.0).is_ok());
        assert!(path.is_file());
    }

    #[test]
    fn a_noncreator_drop_cannot_unlock_an_inherited_restart_lease() {
        let scratch = Scratch::new();
        let path = scratch.0.join("watchdog/exit.lock");
        let mut inherited = lock_file(&path).unwrap();
        let original = inherited.file.try_clone().unwrap();
        inherited.creator_pid = inherited.creator_pid.wrapping_add(1);
        drop(inherited);
        assert!(lock_file(&path).is_err());
        drop(original);
        assert!(eventually(|| lock_file(&path)).is_ok());
    }

    #[cfg(unix)]
    fn assert_forked_restart_lease_lifetime(drop_in_child: bool) {
        use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
        use std::time::{Duration, Instant};

        fn pipe() -> (OwnedFd, OwnedFd) {
            let mut descriptors = [0; 2];
            assert_eq!(unsafe { libc::pipe(descriptors.as_mut_ptr()) }, 0);
            unsafe {
                (
                    OwnedFd::from_raw_fd(descriptors[0]),
                    OwnedFd::from_raw_fd(descriptors[1]),
                )
            }
        }

        struct Child {
            pid: libc::pid_t,
            release: Option<OwnedFd>,
        }
        impl Drop for Child {
            fn drop(&mut self) {
                // EOF releases this exact child even when the parent assertion panics.
                drop(self.release.take());
                let deadline = Instant::now() + Duration::from_secs(2);
                let mut status = 0;
                loop {
                    let state = unsafe { libc::waitpid(self.pid, &mut status, libc::WNOHANG) };
                    if state == -1
                        && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted
                    {
                        continue;
                    }
                    if state != 0 {
                        return; // Never signal a reaped child or a reused PID.
                    }
                    if Instant::now() >= deadline {
                        unsafe {
                            libc::kill(self.pid, libc::SIGKILL);
                            while libc::waitpid(self.pid, &mut status, 0) == -1
                                && std::io::Error::last_os_error().kind()
                                    == std::io::ErrorKind::Interrupted
                            {}
                        }
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }

        let scratch = Scratch::new();
        let path = scratch.0.join("watchdog/exit.lock");
        let lease = lock_file(&path).unwrap();
        let (ready_read, ready_write) = pipe();
        let (release_read, release_write) = pipe();
        let pid = unsafe { libc::fork() };
        assert!(pid >= 0, "fork failed: {}", std::io::Error::last_os_error());
        if pid == 0 {
            // This guard owns only File and a PID. No allocation or other Rust drops run.
            if drop_in_child {
                drop(lease);
            }
            unsafe {
                libc::close(ready_read.as_raw_fd());
                libc::close(release_write.as_raw_fd());
                let mut byte = 1_u8;
                libc::write(ready_write.as_raw_fd(), (&byte as *const u8).cast(), 1);
                libc::read(release_read.as_raw_fd(), (&mut byte as *mut u8).cast(), 1);
                libc::_exit(0);
            }
        }
        let child = Child {
            pid,
            release: Some(release_write),
        };
        drop(ready_write);
        drop(release_read);
        let mut ready = libc::pollfd {
            fd: ready_read.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        assert_eq!(unsafe { libc::poll(&mut ready, 1, 2000) }, 1);
        let mut byte = 0_u8;
        assert_eq!(
            unsafe { libc::read(ready_read.as_raw_fd(), (&mut byte as *mut u8).cast(), 1) },
            1
        );
        assert_eq!(byte, 1);
        assert!(
            lock_file(&path).is_err(),
            "the child's typed drop must not unlock its parent's live lease"
        );
        drop(lease);
        let next = lock_file(&path)
            .expect("the parent's lease ends while its forked descriptor remains open");
        assert!(lock_file(&path).is_err());
        let mut status = 0;
        assert_eq!(unsafe { libc::waitpid(pid, &mut status, libc::WNOHANG) }, 0);
        drop(child);
        assert!(lock_file(&path).is_err());
        drop(next);
        assert!(lock_file(&path).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn a_forked_child_cannot_extend_the_parent_restart_lease() {
        assert_forked_restart_lease_lifetime(false);
    }

    #[cfg(unix)]
    #[test]
    fn dropping_a_forked_restart_guard_cannot_release_the_parent_lease() {
        assert_forked_restart_lease_lifetime(true);
    }

    #[test]
    fn a_detached_helper_blocks_a_new_request_until_its_handle_is_released() {
        let scratch = Scratch::new();
        let path = scratch.0.join("watchdog/detached-exit.lock");
        let helper = lock_file(&path).unwrap();
        assert!(ExitClaim::take(&scratch.0).is_err());
        drop(helper);
        assert!(path.is_file(), "persistent lock files must not be unlinked");
        assert!(eventually(|| ExitClaim::take(&scratch.0)).is_ok());
    }

    #[test]
    fn separate_profiles_can_restart_independently() {
        let first = Scratch::new();
        let second = Scratch::new();
        let _first = ExitClaim::take(&first.0).unwrap();
        let _second = ExitClaim::take(&second.0).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn restart_targets_distinguish_canonical_images_from_native_executables_without_launching() {
        let scratch = Scratch::new();
        let image = scratch.0.join("fixture.AppImage");
        std::fs::write(&image, b"not executed").unwrap();
        let executable = std::env::current_exe().unwrap();
        assert_eq!(
            restart_target(&executable, Some(&image)).unwrap(),
            (std::fs::canonicalize(image).unwrap(), true)
        );
        assert_eq!(
            restart_target(&executable, None).unwrap(),
            (std::fs::canonicalize(executable).unwrap(), false)
        );
        assert!(restart_target(
            &scratch.0.join("not-launched"),
            Some(Path::new("relative.AppImage"))
        )
        .is_err());
        assert_eq!(
            std::fs::read_dir(scratch.0.join("watchdog"))
                .unwrap()
                .count(),
            0
        );
    }

    #[cfg(windows)]
    #[test]
    fn the_shared_windows_handoff_keeps_the_exact_resolved_profile() {
        let scratch = Scratch::new();
        let data = std::fs::canonicalize(&scratch.0).unwrap();
        let script = windows_handoff_script(&data);
        let normal = crate::profile_instance::windows_path(&data);
        let assignment = format!("$env:CONSILIUM_DATA = {}", crate::update::ps_quote(&normal));
        assert!(script.contains(&assignment));
        assert!(!script.contains(r"\\?\"));
        assert!(script.contains(&crate::update::ps_quote(
            &normal.join("watchdog").join("detached-exit.lock")
        )));
        assert!(script.find(&assignment).unwrap() < script.find("$handoff =").unwrap());
    }
}

#[cfg(windows)]
pub(crate) mod windows {
    use crate::update::{ps_quote, start_windows_helper};
    use std::io;
    use std::path::Path;
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    pub(crate) fn app_pid(target: &Path, data: &Path) -> Result<Option<u32>, String> {
        app_pid_with_inventory(target, data, sysinfo::System::new)
    }

    fn app_pid_with_inventory(
        target: &Path,
        data: &Path,
        initialize: impl FnOnce() -> Result<sysinfo::System, sysinfo::Error>,
    ) -> Result<Option<u32>, String> {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, UpdateKind};
        let target = std::fs::canonicalize(target)
            .map_err(|e| format!("can't locate the installed app: {e}"))?;
        let data = std::fs::canonicalize(data)
            .map_err(|e| format!("can't locate Consilium's profile: {e}"))?;
        let mut system = initialize().map_err(|e| {
            format!("couldn't inspect running Consilium processes; restart was not armed: {e}")
        })?;
        let kind = ProcessRefreshKind::nothing()
            .with_exe(UpdateKind::Always)
            .with_cmd(UpdateKind::Always);
        system.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
        let mut candidates = Vec::new();
        for process in system.processes().values() {
            let matches = process.exe().is_some_and(|exe| {
                let matches_name = exe
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.eq_ignore_ascii_case("consilium.exe"));
                matches_name && std::fs::canonicalize(exe).ok().as_ref() == Some(&target)
            });
            if !matches {
                continue;
            }
            let Some((_, args)) = process.cmd().split_first() else {
                return Err("couldn't verify how the running Consilium process was started".into());
            };
            let args: Vec<_> = args
                .iter()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect();
            if !crate::cli::wants_cli(&args) {
                candidates.push(process.pid());
            }
        }
        if candidates.is_empty() {
            return Ok(None);
        }

        let kind = ProcessRefreshKind::nothing().with_environ(UpdateKind::Always);
        system.refresh_processes_specifics(ProcessesToUpdate::Some(&candidates), true, kind);
        let mut matches = Vec::new();
        for pid in candidates {
            let Some(process) = system.process(pid) else {
                continue;
            };
            if process.environ().is_empty() {
                return Err("couldn't verify the running app's profile".into());
            }
            let profile = process
                .environ()
                .iter()
                .filter_map(|value| value.to_str())
                .find_map(|value| {
                    let (key, value) = value.split_once('=')?;
                    (key.eq_ignore_ascii_case("CONSILIUM_DATA") && !value.is_empty())
                        .then_some(value)
                });
            let profile = match profile {
                Some(path) if Path::new(path).is_absolute() => std::fs::canonicalize(path).ok(),
                Some(_) => return Err("couldn't verify a relative running app profile".into()),
                None => dirs::data_dir()
                    .and_then(|path| std::fs::canonicalize(path.join(crate::IDENTIFIER)).ok()),
            };
            if profile.as_ref() == Some(&data) {
                matches.push(pid.as_u32());
            }
        }
        match matches.as_slice() {
            [] => Ok(None),
            [pid] => Ok(Some(*pid)),
            _ => Err("more than one Consilium window is running for this profile".into()),
        }
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn unavailable_process_inventory_cannot_select_or_relaunch_an_app() {
            for error in [
                sysinfo::Error::Unsupported,
                sysinfo::Error::Io(std::io::ErrorKind::PermissionDenied.into()),
            ] {
                let result = super::app_pid_with_inventory(
                    &std::env::current_exe().unwrap(),
                    &std::env::current_dir().unwrap(),
                    || Err(error),
                );
                let error = result.unwrap_err();
                assert!(error.contains("couldn't inspect running Consilium processes"));
                assert!(error.contains("restart was not armed"));
            }
        }
    }

    pub(crate) fn remote(data: &Path, target: &Path) -> Result<(), String> {
        let _claim = super::ExitClaim::take(data)?;
        crate::watchdog::can_relaunch(data).map_err(str::to_owned)?;
        match app_pid(target, data)? {
            Some(pid) => arm(data, target, pid, true, true)?,
            None => {
                let folder = target
                    .parent()
                    .ok_or("can't locate the installed app's folder")?;
                std::process::Command::new(target)
                    .current_dir(folder)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn()
                    .map_err(|e| format!("couldn't open Consilium: {e}"))?;
            }
        }
        Ok(())
    }

    pub(crate) fn started_ticks(pid: u32) -> Result<u64, String> {
        // Read the creation time Windows associates with this PID. The script checks it again
        // while holding its own process handle, before promising to stop or replace the process.
        let mut creation = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut exit = creation;
        let mut kernel = creation;
        let mut user = creation;
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if process.is_null() {
            return Err(format!(
                "can't open the Consilium process: {}",
                io::Error::last_os_error()
            ));
        }
        let result =
            unsafe { GetProcessTimes(process, &mut creation, &mut exit, &mut kernel, &mut user) };
        let error = (result == 0).then(io::Error::last_os_error);
        unsafe { CloseHandle(process) };
        if let Some(error) = error {
            return Err(format!("can't identify the Consilium process: {error}"));
        }
        let filetime =
            (u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime);
        Ok(filetime + 504_911_232_000_000_000) // Windows FILETIME epoch as .NET DateTime ticks.
    }

    pub(crate) fn arm(
        data: &Path,
        target: &Path,
        pid: u32,
        stalled: bool,
        close_window: bool,
    ) -> Result<(), String> {
        let data = std::fs::canonicalize(data)
            .map_err(|e| format!("can't locate Consilium's profile: {e}"))?;
        let data = crate::profile_instance::windows_path(&data);
        let dir = data.join("watchdog");
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("couldn't prepare the restart helper: {e}"))?;

        let attempt = uuid::Uuid::new_v4();
        let helper = dir.join(format!("{attempt}.ps1"));
        let launcher = dir.join(format!("{attempt}-launch.ps1"));
        let ready = dir.join(format!("{attempt}.ready"));
        let arm = dir.join(format!("{attempt}.arm"));
        let log = dir.join("relaunch.log");
        let lock = data.join("update").join("installing.lock");
        let quit = data.join("deliberate_quit.flag");
        let profile = data.as_path();
        let old_started = started_ticks(pid)?;
        let ps_bool = |value| if value { "$true" } else { "$false" };
        let script = format!(
            "\u{feff}{}$oldPid = {pid}\n\
            $oldStartedTicks = [int64]{old_started}\n\
            $target = {}\n\
            $profile = {}\n\
            $readyPath = {}\n\
            $armPath = {}\n\
            $installLockPath = {}\n\
            $quitFlagPath = {}\n\
            $logPath = {}\n\
            $forceStalled = {}\n\
            $closeWindow = {}\n{}",
            super::windows_handoff_script(&data),
            ps_quote(target),
            ps_quote(profile),
            ps_quote(&ready),
            ps_quote(&arm),
            ps_quote(&lock),
            ps_quote(&quit),
            ps_quote(&log),
            ps_bool(stalled),
            ps_bool(close_window),
            include_str!("watchdog_relaunch.ps1")
        );
        std::fs::write(&helper, script)
            .map_err(|e| format!("couldn't write the restart helper: {e}"))?;
        let launched = start_windows_helper(&helper, &launcher);
        let _ = std::fs::remove_file(&launcher);
        let helper_pid = launched?;
        let deadline = Instant::now() + Duration::from_secs(8);
        while Instant::now() < deadline {
            if std::fs::read_to_string(&ready)
                .ok()
                .and_then(|value| value.trim().parse::<u32>().ok())
                == Some(helper_pid)
            {
                // A late helper never restarts the app without this attempt-specific arm file.
                return std::fs::write(&arm, b"armed\n")
                    .map_err(|e| format!("couldn't arm the restart helper: {e}"));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Err(format!(
            "the restart helper didn't confirm readiness; see {}",
            log.display()
        ))
    }
}
