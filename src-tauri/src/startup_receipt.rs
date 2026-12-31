//! A frontend acknowledgement belongs to one native child, build and resolved profile.
//! The updater owns backup cleanup; an unrelated or late GUI can never confirm its attempt.

use crate::build_id::Build;
#[cfg(any(unix, test))]
use crate::profile_instance::{Acquisition, ProfileInstance};
#[cfg(unix)]
use crate::unix_handoff::{capture, ProcessIdentity};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};
#[cfg(any(unix, test))]
use std::process::{Command, Stdio};
use std::sync::OnceLock;
#[cfg(any(unix, test))]
use std::time::{Duration, Instant};

const NONCE_ENV: &str = "CONSILIUM_HANDOFF_NONCE";
static STARTUP: OnceLock<Option<ExpectedStartup>> = OnceLock::new();

#[cfg(windows)]
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProcessIdentity {
    pub pid: u32,
    pub generation: String,
    pub exe: PathBuf,
}

/// Capture an exact Windows process generation and Win32 executable path. The creation time
/// prevents a recycled PID from confirming or being mistaken for the child this helper started.
#[cfg(windows)]
fn capture(pid: u32) -> Result<Option<ProcessIdentity>, String> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Threading::{QueryFullProcessImageNameW, PROCESS_NAME_WIN32};

    capture_windows_with_image(pid, |process| {
        let mut path = vec![0_u16; 32_768];
        let mut len = path.len() as u32;
        if unsafe {
            QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, path.as_mut_ptr(), &mut len)
        } == 0
        {
            return Err(format!(
                "can't identify process {pid}'s executable: {}",
                std::io::Error::last_os_error()
            ));
        }
        path.truncate(len as usize);
        std::fs::canonicalize(PathBuf::from(std::ffi::OsString::from_wide(&path)))
            .map_err(|e| format!("can't resolve process {pid}'s executable: {e}"))
    })
}

#[cfg(windows)]
fn windows_process_ended(
    process: windows_sys::Win32::Foundation::HANDLE,
    pid: u32,
) -> Result<bool, String> {
    use windows_sys::Win32::Foundation::{WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::WaitForSingleObject;

    // A process object is signaled only after termination. Unlike an exit code or
    // GetProcessTimes' undefined live exit FILETIME, this also handles exit code 259.
    match unsafe { WaitForSingleObject(process, 0) } {
        WAIT_OBJECT_0 => Ok(true),
        WAIT_TIMEOUT => Ok(false),
        WAIT_FAILED => Err(format!(
            "can't determine whether process {pid} exited: {}",
            std::io::Error::last_os_error()
        )),
        state => Err(format!("unexpected process {pid} wait state: {state}")),
    }
}

#[cfg(windows)]
fn capture_windows_with_image(
    pid: u32,
    image: impl FnOnce(windows_sys::Win32::Foundation::HANDLE) -> Result<PathBuf, String>,
) -> Result<Option<ProcessIdentity>, String> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::Foundation::{ERROR_INVALID_PARAMETER, FILETIME};
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    };

    let process = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            pid,
        )
    };
    if process.is_null() {
        let error = std::io::Error::last_os_error();
        return if error.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) {
            Ok(None)
        } else {
            Err(format!("can't inspect process {pid}: {error}"))
        };
    }
    let process = unsafe { OwnedHandle::from_raw_handle(process) };
    let handle = process.as_raw_handle();
    if windows_process_ended(handle, pid)? {
        return Ok(None);
    }
    let result = (|| {
        let mut creation = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut exit = creation;
        let mut kernel = creation;
        let mut user = creation;
        if unsafe { GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user) } == 0
        {
            return Err(format!(
                "can't identify process {pid}: {}",
                std::io::Error::last_os_error()
            ));
        }
        let exe = image(handle)?;
        let ticks = (u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime);
        Ok(Some(ProcessIdentity {
            pid,
            generation: format!("windows:{ticks}"),
            exe,
        }))
    })();
    // Exit may unmap the image after the first check. Resolve the result against
    // the same retained kernel object, without reopening a possibly recycled PID.
    if windows_process_ended(handle, pid)? {
        Ok(None)
    } else {
        result
    }
}

/// Exact OS process generation for a local status publication. A reused PID is not proof
/// that the publishing app still exists.
pub(crate) fn process_generation(pid: u32) -> Option<String> {
    checked_process_generation(pid).ok().flatten()
}

/// Recovery must distinguish a confirmed exit from a denied or unavailable inspection.
pub(crate) fn checked_process_generation(pid: u32) -> Result<Option<String>, String> {
    capture(pid).map(|process| process.map(|identity| identity.generation))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ExpectedStartup {
    nonce: String,
    data: PathBuf,
    executable: PathBuf,
    build: Build,
    indirect_image: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    nonce: String,
    data: PathBuf,
    launched_executable: PathBuf,
    process: ProcessIdentity,
    build: Build,
    indirect_image: bool,
}

#[cfg(any(unix, test))]
#[derive(Debug)]
pub(crate) enum LaunchOutcome {
    Ready,
    /// The owned child has exited and no other GUI holds the profile; rollback is safe.
    Failed(String),
    /// Preserve the installed copy and backup: a live process could not be safely retired.
    Unknown(String),
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let bytes = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    if bytes.len() > 64 * 1024 {
        return Err("startup receipt exceeds its size limit".into());
    }
    crate::store::write_atomic(path, &bytes).map_err(|e| e.to_string())
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, String> {
    let metadata = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !metadata.is_file() || metadata.len() > 64 * 1024 {
        return Err("startup receipt is not a bounded regular file".into());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|e| e.to_string())?
        .take(64 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > 64 * 1024 {
        return Err("startup receipt grew beyond its size limit".into());
    }
    serde_json::from_slice(&bytes).map_err(|e| e.to_string())
}

fn compatible(expected: &Build, actual: &Build) -> bool {
    expected.version == actual.version
        && (expected.number == 0 || expected.number == actual.number)
        && (expected.commit.is_empty() || expected.commit == actual.commit)
}

impl ExpectedStartup {
    pub(crate) fn prepare(data: &Path, executable: &Path, build: &Build) -> Result<Self, String> {
        Self::prepare_mode(data, executable, build, false)
    }

    fn prepare_mode(
        data: &Path,
        executable: &Path,
        build: &Build,
        indirect_image: bool,
    ) -> Result<Self, String> {
        let expected = Self {
            nonce: uuid::Uuid::new_v4().to_string(),
            data: std::fs::canonicalize(data).map_err(|e| e.to_string())?,
            executable: std::fs::canonicalize(executable).map_err(|e| e.to_string())?,
            build: build.clone(),
            indirect_image,
        };
        std::fs::create_dir_all(expected.dir()).map_err(|e| e.to_string())?;
        write_json(&expected.dir().join("request.json"), &expected)?;
        Ok(expected)
    }

    fn dir(&self) -> PathBuf {
        self.data
            .join("watchdog")
            .join(format!("startup-{}", self.nonce))
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn nonce(&self) -> &str {
        &self.nonce
    }

    #[cfg(any(unix, test))]
    pub(crate) fn configure(&self, command: &mut Command) {
        command
            .env("CONSILIUM_DATA", &self.data)
            .env(NONCE_ENV, &self.nonce);
    }

    fn accepts(&self, receipt: &Receipt, process: &ProcessIdentity) -> bool {
        receipt.nonce == self.nonce
            && receipt.data == self.data
            && receipt.launched_executable == self.executable
            && receipt.indirect_image == self.indirect_image
            && &receipt.process == process
            && compatible(&self.build, &receipt.build)
    }

    #[cfg(any(unix, test))]
    pub(crate) fn confirmed(&self, process: &ProcessIdentity) -> bool {
        read_json::<Receipt>(&self.dir().join("ready.json"))
            .is_ok_and(|receipt| self.accepts(&receipt, process))
    }

    fn receipt(&self, process: ProcessIdentity, build: Build) -> Receipt {
        Receipt {
            nonce: self.nonce.clone(),
            data: self.data.clone(),
            launched_executable: self.executable.clone(),
            process,
            build,
            indirect_image: self.indirect_image,
        }
    }
}

fn take_from_environment(data: &Path) -> Result<Option<ExpectedStartup>, String> {
    let nonce = std::env::var_os(NONCE_ENV);
    // This is a one-launch capability, not process configuration. Consume it before doing any
    // fallible work so the watchdog, restart path and every other later child cannot inherit it.
    std::env::remove_var(NONCE_ENV);
    let Some(nonce) = nonce else {
        return Ok(None);
    };
    let nonce = nonce.to_str().ok_or("invalid startup nonce")?;
    if uuid::Uuid::parse_str(nonce)
        .map_err(|_| "invalid startup nonce")?
        .to_string()
        != nonce
    {
        return Err("invalid startup nonce".into());
    }
    let data = std::fs::canonicalize(data).map_err(|e| e.to_string())?;
    let path = data
        .join("watchdog")
        .join(format!("startup-{nonce}"))
        .join("request.json");
    let expected: ExpectedStartup = read_json(&path)?;
    if expected.nonce != nonce || expected.data != data {
        return Err("startup request belongs to a different attempt or profile".into());
    }
    Ok(Some(expected))
}

fn sweep_prior_attempts(data: &Path, keep: Option<&str>) -> usize {
    let watchdog = data.join("watchdog");
    let Ok(entries) = std::fs::read_dir(watchdog) else {
        return 0;
    };
    entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let nonce = name.strip_prefix("startup-")?;
            if keep == Some(nonce)
                || uuid::Uuid::parse_str(nonce).ok()?.to_string() != nonce
                || !entry.file_type().ok()?.is_dir()
            {
                return None;
            }
            Some(entry.path())
        })
        .filter(|path| std::fs::remove_dir_all(path).is_ok())
        .count()
}

fn current_receipt(expected: &ExpectedStartup) -> Result<Receipt, String> {
    let process = capture(std::process::id())?.ok_or("couldn't identify the starting GUI")?;
    #[cfg(target_os = "linux")]
    let executable_matches = if expected.indirect_image {
        std::env::var_os("APPIMAGE")
            .and_then(|p| std::fs::canonicalize(p).ok())
            .as_ref()
            == Some(&expected.executable)
    } else {
        process.exe == expected.executable
    };
    #[cfg(not(target_os = "linux"))]
    let executable_matches = !expected.indirect_image && process.exe == expected.executable;
    if !executable_matches {
        return Err("startup executable does not match the requested launch".into());
    }
    let build = Build::this();
    if !compatible(&expected.build, &build) {
        return Err("startup build does not match the requested launch".into());
    }
    Ok(expected.receipt(process, build))
}

/// Call only after this GUI has acquired its profile guard, before opening its engine.
pub(crate) fn record_starting(data: &Path) -> Result<(), String> {
    let expected = take_from_environment(data)?;
    STARTUP
        .set(expected.clone())
        .map_err(|_| "startup identity was already captured".to_string())?;
    let Some(expected) = expected else {
        sweep_prior_attempts(data, None);
        return Ok(());
    };
    let receipt = current_receipt(&expected)?;
    write_json(&expected.dir().join("starting.json"), &receipt)
}

/// Call from the frontend's `ui_loaded` acknowledgement. Does not delete any bundle.
pub(crate) fn confirm(data: &Path) -> Result<(), String> {
    let Some(expected) = STARTUP.get().and_then(Option::as_ref) else {
        return Ok(());
    };
    if std::fs::canonicalize(data).map_err(|e| e.to_string())? != expected.data {
        return Err("frontend acknowledgement belongs to a different profile".into());
    }
    let current = current_receipt(expected)?;
    let starting: Receipt = read_json(&expected.dir().join("starting.json"))?;
    if !expected.accepts(&starting, &current.process) {
        return Err("frontend acknowledgement does not belong to this starting GUI".into());
    }
    write_json(&expected.dir().join("ready.json"), &current)?;
    // The helper needs this attempt's ready receipt, but successful older attempts and failed
    // handoffs no longer have a reader. Keeping one directory bounds this crash-safe history.
    sweep_prior_attempts(data, Some(&expected.nonce));
    Ok(())
}

#[cfg(any(unix, test))]
pub(crate) fn profile_is_free(data: &Path) -> Result<bool, String> {
    match ProfileInstance::acquire(data).map_err(|e| e.to_string())? {
        Acquisition::Acquired(guard) => {
            drop(guard);
            Ok(true)
        }
        Acquisition::Busy { .. } => Ok(false),
    }
}

/// Launch the exact executable as an owned native child, rather than trusting `open` acceptance.
/// A timed-out child is retired only while its PID generation still matches our captured child.
#[cfg(unix)]
pub(crate) fn launch(data: &Path, executable: &Path, build: &Build) -> LaunchOutcome {
    launch_configured(
        data,
        executable,
        build,
        |_| {},
        Duration::from_secs(60),
        None,
    )
}

#[cfg(any(unix, test))]
fn launch_configured(
    data: &Path,
    executable: &Path,
    build: &Build,
    configure: impl FnOnce(&mut Command),
    startup_limit: Duration,
    after_start_limit: Option<Duration>,
) -> LaunchOutcome {
    launch_with_capture(
        data,
        executable,
        build,
        configure,
        startup_limit,
        after_start_limit,
        capture,
    )
}

#[cfg(any(unix, test))]
fn launch_with_capture(
    data: &Path,
    executable: &Path,
    build: &Build,
    configure: impl FnOnce(&mut Command),
    startup_limit: Duration,
    after_start_limit: Option<Duration>,
    mut capture_start: impl FnMut(u32) -> Result<Option<ProcessIdentity>, String>,
) -> LaunchOutcome {
    match profile_is_free(data) {
        Ok(true) => {}
        Ok(false) => return LaunchOutcome::Unknown("another GUI owns the profile".into()),
        Err(error) => return LaunchOutcome::Unknown(error),
    }
    let expected = match ExpectedStartup::prepare(data, executable, build) {
        Ok(value) => value,
        Err(error) => return LaunchOutcome::Failed(error),
    };
    let mut command = Command::new(executable);
    expected.configure(&mut command);
    configure(&mut command);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => return LaunchOutcome::Failed(format!("launch failed: {error}")),
    };
    let mut deadline = Instant::now() + startup_limit;
    let mut starting_observed = false;
    let mut identity = None;
    let mut capture_error = None;
    let mut failure = "frontend startup confirmation timed out".to_string();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                failure = format!("GUI exited before confirmation: {status}");
                break;
            }
            Ok(None) => {}
            Err(error) => {
                return LaunchOutcome::Unknown(format!("couldn't inspect owned child: {error}"))
            }
        }
        if identity.is_none() {
            match capture_start(child.id()) {
                Ok(value) => identity = value,
                // A child can lose mm/exe before its exit is visible to try_wait. Retain the
                // diagnostic and keep polling our owned Child rather than abandoning rollback.
                Err(error) => capture_error = Some(error),
            }
        }
        if let Some(process) = &identity {
            if expected.confirmed(process) {
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
                return LaunchOutcome::Ready;
            }
            if let Some(limit) = after_start_limit.filter(|_| !starting_observed) {
                if read_json::<Receipt>(&expected.dir().join("starting.json"))
                    .is_ok_and(|receipt| expected.accepts(&receipt, process))
                {
                    starting_observed = true;
                    deadline = Instant::now() + limit;
                }
            }
        }
        if Instant::now() >= deadline {
            let Some(process) = identity.as_ref() else {
                return LaunchOutcome::Unknown(match capture_error {
                    Some(error) => format!("the unready child could not be identified: {error}"),
                    None => "the unready child could not be identified".into(),
                });
            };
            match capture(child.id()) {
                Ok(Some(current)) if &current == process => {
                    if let Err(error) = child.kill() {
                        if !matches!(child.try_wait(), Ok(Some(_))) {
                            return LaunchOutcome::Unknown(format!(
                                "couldn't stop owned unready child: {error}"
                            ));
                        }
                    }
                    let stopped_by = Instant::now() + Duration::from_secs(10);
                    loop {
                        match child.try_wait() {
                            Ok(Some(_)) => break,
                            Ok(None) if Instant::now() < stopped_by => {
                                std::thread::sleep(Duration::from_millis(50))
                            }
                            _ => {
                                return LaunchOutcome::Unknown(
                                    "owned unready child did not exit".into(),
                                )
                            }
                        }
                    }
                }
                Ok(None) if matches!(child.try_wait(), Ok(Some(_))) => {}
                _ => {
                    return LaunchOutcome::Unknown(
                        "unready child identity changed; preserving the installed copy".into(),
                    )
                }
            }
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    match profile_is_free(data) {
        Ok(true) => LaunchOutcome::Failed(failure),
        Ok(false) => LaunchOutcome::Unknown(
            "an unidentified GUI still owns the profile; preserving both bundles".into(),
        ),
        Err(error) => LaunchOutcome::Unknown(error),
    }
}

/// An AppImage runtime may fork its GUI and exit. This restart-only path confirms the actual
/// descendant's nonce-bound receipt and recaptures its birth identity, without signalling it.
#[cfg(target_os = "linux")]
pub(crate) fn launch_appimage(data: &Path, image: &Path, build: &Build) -> LaunchOutcome {
    launch_appimage_configured(data, image, build, |_| {}, Duration::from_secs(60))
}

#[cfg(target_os = "linux")]
fn process_group_has_members(group: u32) -> Result<bool, String> {
    // AppImage runtimes normally keep descendants in this group. A descendant that deliberately
    // calls setsid escapes our ownership proof; never signal a GUI accepted by a startup receipt.
    let group = i32::try_from(group).map_err(|_| "the AppImage process group is invalid")?;
    if unsafe { libc::kill(-group, 0) } == 0 {
        return Ok(true);
    }
    let error = std::io::Error::last_os_error();
    match error.raw_os_error() {
        Some(libc::ESRCH) => Ok(false),
        Some(libc::EPERM) => Ok(true),
        _ => Err(format!("couldn't inspect the AppImage process group: {error}")),
    }
}

#[cfg(target_os = "linux")]
fn launch_appimage_configured(
    data: &Path,
    image: &Path,
    build: &Build,
    configure: impl FnOnce(&mut Command),
    limit: Duration,
) -> LaunchOutcome {
    match profile_is_free(data) {
        Ok(true) => {}
        Ok(false) => return LaunchOutcome::Unknown("another GUI owns the AppImage profile".into()),
        Err(error) => return LaunchOutcome::Unknown(error),
    }
    let expected = match ExpectedStartup::prepare_mode(data, image, build, true) {
        Ok(value) => value,
        Err(error) => return LaunchOutcome::Failed(error),
    };
    let mut command = Command::new(&expected.executable);
    expected.configure(&mut command);
    command
        .env("APPIMAGE", &expected.executable)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    configure(&mut command);
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut wrapper = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            return LaunchOutcome::Failed(format!("AppImage runtime failed to launch: {error}"))
        }
    };
    let group = wrapper.id();
    let deadline = Instant::now() + limit;
    loop {
        // Reap the runtime if it exits; its status does not establish whether a GUI descendant
        // exists. No descendant is treated as an owned Child or sent a signal on this path.
        let wrapper_exited = match wrapper.try_wait() {
            Ok(Some(_)) => true,
            Ok(None) => false,
            Err(error) => {
                return LaunchOutcome::Unknown(format!(
                    "couldn't inspect the AppImage runtime: {error}"
                ))
            }
        };
        if let Ok(receipt) = read_json::<Receipt>(&expected.dir().join("ready.json")) {
            if expected.accepts(&receipt, &receipt.process) {
                match capture(receipt.process.pid) {
                    Ok(Some(current)) if current == receipt.process => return LaunchOutcome::Ready,
                    Ok(_) => {}
                    Err(error) => return LaunchOutcome::Unknown(error),
                }
            }
        }
        if Instant::now() >= deadline {
            let group_live = match process_group_has_members(group) {
                Ok(live) => live,
                Err(error) => return LaunchOutcome::Unknown(error),
            };
            if !wrapper_exited || group_live {
                return LaunchOutcome::Unknown(
                    "AppImage frontend confirmation timed out while its owned launch was still running; installed copy and backup retained"
                        .into(),
                );
            }
            return match profile_is_free(data) {
                Ok(true) => LaunchOutcome::Failed(
                    "AppImage frontend confirmation timed out after its owned launch ended without a profile owner".into(),
                ),
                Ok(false) => LaunchOutcome::Unknown(
                    "AppImage frontend confirmation timed out while an unidentified GUI owned the profile; no process was signalled".into(),
                ),
                Err(error) => LaunchOutcome::Unknown(error),
            };
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (PathBuf, ExpectedStartup, ProcessIdentity) {
        let data = std::env::temp_dir().join(format!(
            "consilium-startup-receipt-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir(&data).unwrap();
        let exe = std::env::current_exe().unwrap();
        let expected = ExpectedStartup::prepare(
            &data,
            &exe,
            &Build {
                version: "1.2.3".into(),
                number: 7,
                commit: "abc".into(),
            },
        )
        .unwrap();
        let process = ProcessIdentity {
            pid: 42,
            generation: "generation-one".into(),
            exe: std::fs::canonicalize(exe).unwrap(),
        };
        (data, expected, process)
    }

    #[test]
    fn only_the_exact_attempt_build_profile_and_process_can_confirm() {
        let (data, expected, process) = fixture();
        let receipt = expected.receipt(process.clone(), expected.build.clone());
        write_json(&expected.dir().join("ready.json"), &receipt).unwrap();
        assert!(expected.confirmed(&process));
        for field in [
            "nonce",
            "profile",
            "executable",
            "actual-executable",
            "generation",
            "pid",
            "build",
            "commit",
            "mode",
        ] {
            let mut wrong = receipt.clone();
            match field {
                "nonce" => wrong.nonce = uuid::Uuid::new_v4().to_string(),
                "profile" => wrong.data = data.join("other-profile"),
                "executable" => wrong.launched_executable = data.join("other-executable"),
                "actual-executable" => wrong.process.exe = data.join("another-running-executable"),
                "generation" => wrong.process.generation = "another-generation".into(),
                "pid" => wrong.process.pid += 1,
                "build" => wrong.build.number += 1,
                "commit" => wrong.build.commit = "def".into(),
                "mode" => wrong.indirect_image = !wrong.indirect_image,
                _ => unreachable!(),
            }
            write_json(&expected.dir().join("ready.json"), &wrong).unwrap();
            assert!(!expected.confirmed(&process), "accepted wrong {field}");
        }
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_starting_receipt_does_not_count_as_frontend_readiness() {
        let (data, expected, process) = fixture();
        write_json(
            &expected.dir().join("starting.json"),
            &expected.receipt(process.clone(), expected.build.clone()),
        )
        .unwrap();
        assert!(!expected.confirmed(&process));
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn release_version_only_expectations_accept_build_metadata_but_not_another_version() {
        let expected = Build {
            version: "1.2.3".into(),
            ..Build::default()
        };
        let mut actual = Build {
            version: "1.2.3".into(),
            number: 9,
            commit: "def".into(),
        };
        assert!(compatible(&expected, &actual));
        actual.version = "1.2.4".into();
        assert!(!compatible(&expected, &actual));
    }

    #[test]
    fn completed_startup_attempts_are_bounded_without_following_lookalikes() {
        let data =
            std::env::temp_dir().join(format!("consilium-startup-sweep-{}", uuid::Uuid::new_v4()));
        let watchdog = data.join("watchdog");
        let keep = uuid::Uuid::new_v4().to_string();
        let remove = uuid::Uuid::new_v4().to_string();
        for name in [
            format!("startup-{keep}"),
            format!("startup-{remove}"),
            "startup-not-a-uuid".into(),
            "handoff-unrelated".into(),
        ] {
            std::fs::create_dir_all(watchdog.join(name)).unwrap();
        }

        assert_eq!(sweep_prior_attempts(&data, Some(&keep)), 1);
        assert!(watchdog.join(format!("startup-{keep}")).is_dir());
        assert!(!watchdog.join(format!("startup-{remove}")).exists());
        assert!(watchdog.join("startup-not-a-uuid").is_dir());
        assert!(watchdog.join("handoff-unrelated").is_dir());
        std::fs::remove_dir_all(data).unwrap();
    }

    #[cfg(windows)]
    struct WindowsCaptureChild {
        child: std::process::Child,
        data: PathBuf,
    }

    #[cfg(windows)]
    impl WindowsCaptureChild {
        fn spawn() -> Self {
            let data = std::env::temp_dir().join(format!(
                "consilium-windows-capture-{}",
                uuid::Uuid::new_v4()
            ));
            std::fs::create_dir(&data).unwrap();
            let module = module_path!().split_once("::").unwrap().1;
            let selected = format!("{module}::windows_capture_exit_probe");
            let child = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", &selected, "--ignored", "--nocapture"])
                .env("CONSILIUM_WINDOWS_CAPTURE_EXIT", data.join("exit"))
                .env_remove(NONCE_ENV)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            Self { child, data }
        }

        fn finish(&mut self) {
            std::fs::write(self.data.join("exit"), b"exit").unwrap();
            // 259 is also STILL_ACTIVE: only kernel-object signaling proves exit.
            assert_eq!(self.child.wait().unwrap().code(), Some(259));
        }
    }

    #[cfg(windows)]
    impl Drop for WindowsCaptureChild {
        fn drop(&mut self) {
            // This handle belongs only to the test child, including after PID reuse.
            let _ = self.child.kill();
            let _ = self.child.wait();
            let _ = std::fs::remove_dir_all(&self.data);
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_capture_preserves_live_identity_and_image_query_errors() {
        let pid = std::process::id();
        let identity = capture(pid).unwrap().unwrap();
        assert_eq!(identity.pid, pid);
        assert!(identity.generation.starts_with("windows:"));
        assert_eq!(
            identity.exe,
            std::fs::canonicalize(std::env::current_exe().unwrap()).unwrap()
        );
        let error = capture_windows_with_image(pid, |_| Err("injected image query failure".into()))
            .unwrap_err();
        assert_eq!(error, "injected image query failure");
    }

    #[cfg(windows)]
    #[test]
    fn windows_capture_retained_terminated_process_is_absent_before_image_query() {
        use std::os::windows::io::AsRawHandle;

        let mut probe = WindowsCaptureChild::spawn();
        let pid = probe.child.id();
        probe.finish();
        assert!(windows_process_ended(probe.child.as_raw_handle(), pid).unwrap());
        assert!(capture(pid).unwrap().is_none());
        assert!(capture_windows_with_image(pid, |_| {
            panic!("a terminated process must not require a readable image")
        })
        .unwrap()
        .is_none());
    }

    #[cfg(windows)]
    #[test]
    fn windows_capture_rechecks_the_same_handle_when_exit_races_image_query() {
        let mut probe = WindowsCaptureChild::spawn();
        let pid = probe.child.id();
        let mut queried_image = false;
        let captured = capture_windows_with_image(pid, |_| {
            queried_image = true;
            probe.finish();
            Err("injected image query failure after owned child exit".into())
        })
        .unwrap();
        assert!(queried_image, "the child must be live at the initial check");
        assert!(captured.is_none());
    }

    #[cfg(windows)]
    #[test]
    fn windows_capture_failed_liveness_query_is_not_proof_of_exit() {
        assert!(windows_process_ended(std::ptr::null_mut(), std::process::id()).is_err());
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "selected owned-child fixture; requires its explicit exit marker"]
    fn windows_capture_exit_probe() {
        let marker = PathBuf::from(
            std::env::var_os("CONSILIUM_WINDOWS_CAPTURE_EXIT")
                .expect("explicit fixture exit marker required"),
        );
        let deadline = Instant::now() + Duration::from_secs(30);
        while !marker.is_file() {
            assert!(
                Instant::now() < deadline,
                "fixture exit was never requested"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        std::process::exit(259);
    }

    #[test]
    fn initial_capture_error_does_not_abandon_a_naturally_exiting_owned_child() {
        let data =
            std::env::temp_dir().join(format!("consilium-capture-exit-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&data).unwrap();
        let module = module_path!().split_once("::").unwrap().1;
        let selected = format!("{module}::capture_exit_probe");
        let marker = data.join("capture-error-observed");
        let mut capture_attempts = 0;
        let outcome = launch_with_capture(
            &data,
            &std::env::current_exe().unwrap(),
            &Build::this(),
            |command| {
                command
                    .args(["--exact", &selected, "--ignored", "--nocapture"])
                    .env("CONSILIUM_CAPTURE_EXIT_PROBE", "1");
            },
            Duration::from_secs(15),
            None,
            |pid| {
                capture_attempts += 1;
                // The selected child cannot exit until this failed capture has occurred.
                std::fs::write(&marker, pid.to_string()).unwrap();
                Err(
                    "injected executable ENOENT before the owned child's exit became reapable"
                        .into(),
                )
            },
        );
        assert!(capture_attempts > 0);
        assert!(
            matches!(outcome, LaunchOutcome::Failed(ref reason) if reason.contains("GUI exited before confirmation")),
            "{outcome:?}"
        );
        assert!(marker.is_file());
        assert!(
            profile_is_free(&data).unwrap(),
            "the exited child's profile guard was not released"
        );
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    #[ignore = "selected owned-child exit fixture; requires explicit profile, nonce and marker"]
    fn capture_exit_probe() {
        assert_eq!(
            std::env::var("CONSILIUM_CAPTURE_EXIT_PROBE").as_deref(),
            Ok("1")
        );
        assert!(std::env::var_os(NONCE_ENV).is_some());
        let data = PathBuf::from(
            std::env::var_os("CONSILIUM_DATA").expect("explicit fixture profile required"),
        );
        let _guard = match ProfileInstance::acquire(&data).unwrap() {
            Acquisition::Acquired(guard) => guard,
            Acquisition::Busy { .. } => panic!("selected fixture profile unexpectedly busy"),
        };
        let marker = data.join("capture-error-observed");
        let deadline = Instant::now() + Duration::from_secs(30);
        while !marker.is_file() {
            assert!(
                Instant::now() < deadline,
                "the injected capture error was never signalled"
            );
            std::thread::yield_now();
        }
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    fn probe_launch(mode: &str) -> (PathBuf, LaunchOutcome) {
        let data =
            std::env::temp_dir().join(format!("consilium-startup-probe-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&data).unwrap();
        let module = module_path!().split_once("::").unwrap().1;
        let selected = format!("{module}::startup_probe");
        let outcome = launch_configured(
            &data,
            &std::env::current_exe().unwrap(),
            &Build::this(),
            |command| {
                command
                    .args(["--exact", &selected, "--ignored", "--nocapture"])
                    .env("CONSILIUM_STARTUP_PROBE_MODE", mode);
            },
            Duration::from_secs(15),
            (mode == "unready").then_some(Duration::from_millis(250)),
        );
        (data, outcome)
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn native_child_frontend_acknowledgement_is_observed() {
        let (data, outcome) = probe_launch("ready");
        assert!(matches!(outcome, LaunchOutcome::Ready), "{outcome:?}");
        std::fs::write(data.join("probe-finish"), b"finish").unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !profile_is_free(&data).unwrap() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(profile_is_free(&data).unwrap());
        std::fs::remove_dir_all(data).unwrap();
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn native_unready_child_is_stopped_before_failure_allows_rollback() {
        let (data, outcome) = probe_launch("unready");
        assert!(matches!(outcome, LaunchOutcome::Failed(_)), "{outcome:?}");
        assert!(profile_is_free(&data).unwrap());
        let directory = std::fs::read_dir(data.join("watchdog"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let starting: Receipt = read_json(&directory.join("starting.json")).unwrap();
        assert!(capture(starting.process.pid).unwrap().is_none());
        std::fs::remove_dir_all(data).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn appimage_runtime_can_exit_before_its_forked_gui_confirms() {
        use std::os::unix::fs::PermissionsExt;
        let data =
            std::env::temp_dir().join(format!("consilium-image-probe-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&data).unwrap();
        let image = data.join("test-runtime.AppImage");
        let quote = |value: &Path| format!("'{}'", value.to_string_lossy().replace('\'', "'\\''"));
        let module = module_path!().split_once("::").unwrap().1;
        let selected = format!("{module}::startup_probe");
        let script = format!(
            "#!/bin/sh\nprintf '%s\\n' $$ > {}\n{} --exact '{}' --ignored --nocapture &\nexit 0\n",
            quote(&data.join("wrapper-pid")),
            quote(&std::env::current_exe().unwrap()),
            selected
        );
        std::fs::write(&image, script).unwrap();
        std::fs::set_permissions(&image, std::fs::Permissions::from_mode(0o755)).unwrap();
        let outcome = launch_appimage_configured(
            &data,
            &image,
            &Build::this(),
            |command| {
                command.env("CONSILIUM_STARTUP_PROBE_MODE", "image-ready");
            },
            Duration::from_secs(15),
        );
        assert!(matches!(outcome, LaunchOutcome::Ready), "{outcome:?}");
        let wrapper_pid: u32 = std::fs::read_to_string(data.join("wrapper-pid"))
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        assert!(capture(wrapper_pid).unwrap().is_none());
        let directory = std::fs::read_dir(data.join("watchdog"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let ready: Receipt = read_json(&directory.join("ready.json")).unwrap();
        assert_ne!(ready.process.pid, wrapper_pid);
        assert!(ready.indirect_image);
        std::fs::write(data.join("probe-finish"), b"finish").unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !profile_is_free(&data).unwrap() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(profile_is_free(&data).unwrap());
        std::fs::remove_dir_all(data).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn an_appimage_timeout_without_a_profile_owner_allows_rollback() {
        use std::os::unix::fs::PermissionsExt;
        let data =
            std::env::temp_dir().join(format!("consilium-image-timeout-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&data).unwrap();
        let image = data.join("silent.AppImage");
        std::fs::write(&image, b"#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&image, std::fs::Permissions::from_mode(0o755)).unwrap();

        let outcome = launch_appimage_configured(
            &data,
            &image,
            &Build::this(),
            |_| {},
            Duration::from_millis(100),
        );
        assert!(matches!(outcome, LaunchOutcome::Failed(_)), "{outcome:?}");
        assert!(profile_is_free(&data).unwrap());
        std::fs::remove_dir_all(data).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn an_appimage_timeout_with_a_slow_pre_profile_child_keeps_ownership_unknown() {
        use std::os::unix::fs::PermissionsExt;
        let data = std::env::temp_dir().join(format!(
            "consilium-image-slow-child-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir(&data).unwrap();
        let image = data.join("slow-child.AppImage");
        let wrapper_marker = data.join("wrapper-pid");
        let child_marker = data.join("child-pid");
        let quote = |value: &Path| format!("'{}'", value.to_string_lossy().replace('\'', "'\\''"));
        let script = format!(
            "#!/bin/sh\nprintf '%s\\n' $$ > {}\nsleep 3 &\nchild=$!\nprintf '%s\\n' \"$child\" > {}\nexit 0\n",
            quote(&wrapper_marker), quote(&child_marker)
        );
        std::fs::write(&image, script).unwrap();
        std::fs::set_permissions(&image, std::fs::Permissions::from_mode(0o755)).unwrap();

        let outcome = launch_appimage_configured(
            &data,
            &image,
            &Build::this(),
            |_| {},
            Duration::from_millis(100),
        );
        assert!(
            matches!(outcome, LaunchOutcome::Unknown(ref reason) if reason.contains("owned launch was still running")),
            "{outcome:?}"
        );
        let wrapper_pid: u32 = std::fs::read_to_string(wrapper_marker)
            .unwrap().trim().parse().unwrap();
        let child_pid: u32 = std::fs::read_to_string(child_marker)
            .unwrap().trim().parse().unwrap();
        assert!(capture(wrapper_pid).unwrap().is_none(), "the wrapper must be reaped");
        assert!(capture(child_pid).unwrap().is_some(), "the child must still be alive");
        assert!(profile_is_free(&data).unwrap(), "the child has not claimed the profile");
        unsafe { libc::kill(-(wrapper_pid as i32), libc::SIGTERM) };
        let deadline = Instant::now() + Duration::from_secs(2);
        while process_group_has_members(wrapper_pid).unwrap() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!process_group_has_members(wrapper_pid).unwrap());
        std::fs::remove_dir_all(data).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn an_appimage_timeout_with_a_live_wrapper_keeps_ownership_unknown() {
        use std::os::unix::fs::PermissionsExt;
        let data = std::env::temp_dir().join(format!(
            "consilium-image-live-wrapper-{}", uuid::Uuid::new_v4()
        ));
        std::fs::create_dir(&data).unwrap();
        let image = data.join("live-wrapper.AppImage");
        let wrapper_marker = data.join("wrapper-pid");
        let quoted = format!("'{}'", wrapper_marker.to_string_lossy().replace('\'', "'\\''"));
        std::fs::write(
            &image,
            format!("#!/bin/sh\nprintf '%s\\n' $$ > {quoted}\nexec sleep 3\n"),
        ).unwrap();
        std::fs::set_permissions(&image, std::fs::Permissions::from_mode(0o755)).unwrap();

        let outcome = launch_appimage_configured(
            &data, &image, &Build::this(), |_| {}, Duration::from_millis(100),
        );
        assert!(
            matches!(outcome, LaunchOutcome::Unknown(ref reason) if reason.contains("owned launch was still running")),
            "{outcome:?}"
        );
        let wrapper_pid: u32 = std::fs::read_to_string(wrapper_marker)
            .unwrap().trim().parse().unwrap();
        assert!(capture(wrapper_pid).unwrap().is_some(), "the wrapper must still be alive");
        assert!(profile_is_free(&data).unwrap(), "the wrapper has not claimed the profile");
        unsafe { libc::kill(-(wrapper_pid as i32), libc::SIGTERM) };
        let mut status = 0;
        unsafe { libc::waitpid(wrapper_pid as i32, &mut status, 0) };
        assert!(!process_group_has_members(wrapper_pid).unwrap());
        std::fs::remove_dir_all(data).unwrap();
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    #[ignore = "selected native-child fixture; needs explicit profile, startup nonce and mode"]
    fn startup_probe() {
        let mode = std::env::var("CONSILIUM_STARTUP_PROBE_MODE")
            .expect("explicit selected-probe mode required");
        let data = PathBuf::from(
            std::env::var_os("CONSILIUM_DATA").expect("explicit fixture profile required"),
        );
        assert!(std::env::var_os(NONCE_ENV).is_some());
        let _guard = match ProfileInstance::acquire(&data).unwrap() {
            Acquisition::Acquired(guard) => guard,
            Acquisition::Busy { .. } => panic!("fixture profile unexpectedly busy"),
        };
        record_starting(&data).unwrap();
        assert!(
            std::env::var_os(NONCE_ENV).is_none(),
            "the admitted GUI must consume its one-launch nonce"
        );
        let module = module_path!().split_once("::").unwrap().1;
        let selected = format!("{module}::nonce_inheritance_probe");
        let inherited = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &selected, "--ignored", "--nocapture"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert!(
            inherited.success(),
            "a later child inherited the startup nonce"
        );
        match mode.as_str() {
            "ready" | "image-ready" => {
                if mode == "image-ready" {
                    let wrapper: u32 = std::fs::read_to_string(data.join("wrapper-pid"))
                        .unwrap()
                        .trim()
                        .parse()
                        .unwrap();
                    let deadline = Instant::now() + Duration::from_secs(10);
                    while capture(wrapper).unwrap().is_some() && Instant::now() < deadline {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    assert!(capture(wrapper).unwrap().is_none());
                }
                confirm(&data).unwrap();
                let deadline = Instant::now() + Duration::from_secs(30);
                while !data.join("probe-finish").exists() && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
            "unready" => std::thread::sleep(Duration::from_secs(30)),
            _ => panic!("unknown selected-probe mode"),
        }
    }

    #[test]
    #[ignore = "selected child fixture; verifies the parent consumed its startup nonce"]
    fn nonce_inheritance_probe() {
        assert!(std::env::var_os(NONCE_ENV).is_none());
    }
}
