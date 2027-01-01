//! Nonce-bound native restart/update helpers. The helper, rather than a shell, owns the
//! detached exit lock until its replacement GUI has confirmed startup.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub(crate) const WORKER_ARG: &str = "--unix-handoff-worker";
/// Before it reports ready, the helper hashes the installed and the new executable, which takes over
/// ten seconds on a busy Mac. A helper that fails exits, and that is noticed at once.
const HANDSHAKE_LIMIT: Duration = Duration::from_secs(30);
const EXIT_LIMIT: Duration = Duration::from_secs(60);
const RECORD_LIMIT: u64 = 64 * 1024;

/// Arm only after a stalled restart has committed its acknowledged detached worker.
/// This thread exits its own process if the GUI event loop cannot service app.exit().
pub(crate) fn schedule_stalled_self_exit(stalled: bool) {
    schedule_stalled_self_exit_after(stalled, Duration::from_secs(10));
}

fn schedule_stalled_self_exit_after(stalled: bool, grace: Duration) {
    if stalled {
        std::thread::spawn(move || {
            std::thread::sleep(grace);
            std::process::exit(0);
        });
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProcessIdentity {
    pub pid: u32,
    pub generation: String,
    pub exe: PathBuf,
}

fn same_generation(expected: &ProcessIdentity, actual: &ProcessIdentity) -> bool {
    expected.pid == actual.pid && expected.generation == actual.generation
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    nonce: String,
    kind: String,
    data: PathBuf,
    parent: ProcessIdentity,
    payload: Value,
    stalled: bool,
    created_ms: u64,
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Owner {
    nonce: String,
    process: ProcessIdentity,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn valid_nonce(nonce: &str) -> bool {
    nonce.len() == 32 && nonce.bytes().all(|c| c.is_ascii_hexdigit())
}

fn canonical_profile(data: &Path) -> Result<PathBuf, String> {
    if !data.is_absolute() {
        return Err("the handoff profile must be absolute".into());
    }
    let canonical = std::fs::canonicalize(data)
        .map_err(|e| format!("can't resolve the handoff profile: {e}"))?;
    if !canonical.is_dir() {
        return Err("the handoff profile is not a directory".into());
    }
    Ok(canonical)
}

fn attempt_dir(data: &Path, nonce: &str) -> Result<PathBuf, String> {
    if !valid_nonce(nonce) {
        return Err("invalid detached handoff nonce".into());
    }
    Ok(data.join("watchdog").join(format!("handoff-{nonce}")))
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, String> {
    let metadata = std::fs::symlink_metadata(path)
        .map_err(|e| format!("can't inspect the handoff record: {e}"))?;
    if !metadata.is_file() || metadata.len() > RECORD_LIMIT {
        return Err("the handoff record is not a bounded regular file".into());
    }
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|e| format!("can't open the handoff record: {e}"))?
        .take(RECORD_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("can't read the handoff record: {e}"))?;
    if bytes.len() as u64 > RECORD_LIMIT {
        return Err("the handoff record grew beyond its limit".into());
    }
    serde_json::from_slice(&bytes).map_err(|e| format!("invalid handoff record: {e}"))
}

fn write_new<T: Serialize>(path: &Path, value: &T) -> Result<File, String> {
    let bytes =
        serde_json::to_vec(value).map_err(|e| format!("can't encode the handoff record: {e}"))?;
    if bytes.len() as u64 > RECORD_LIMIT {
        return Err("the handoff record is too large".into());
    }
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|e| format!("can't create the handoff record: {e}"))?;
    file.write_all(&bytes)
        .and_then(|()| file.sync_all())
        .map_err(|e| format!("can't flush the handoff record: {e}"))?;
    Ok(file)
}

fn detached_claim(data: &Path) -> Result<File, String> {
    let path = data.join("watchdog").join("detached-exit.lock");
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(|e| format!("can't open the detached exit lock: {e}"))?;
    file.try_lock()
        .map_err(|e| format!("another update or restart owns the detached exit: {e}"))?;
    Ok(file)
}

struct InstallingClaim {
    path: PathBuf,
    owner: Owner,
    _file: File,
}

impl InstallingClaim {
    fn take(data: &Path, owner: Owner) -> Result<Self, String> {
        let dir = data.join("update");
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("can't prepare the update state: {e}"))?;
        let path = dir.join("installing.lock");
        if path.exists() {
            let old: Owner = read_json(&path)?;
            if capture(old.process.pid)?
                .as_ref()
                .is_some_and(|actual| same_generation(&old.process, actual))
            {
                return Err("another live helper owns the installation marker".into());
            }
            if read_json::<Owner>(&path)? != old {
                return Err("the installation owner changed during recovery".into());
            }
            std::fs::remove_file(&path)
                .map_err(|e| format!("can't retire the exited helper's marker: {e}"))?;
        }
        let file = write_new(&path, &owner)?;
        Ok(Self {
            path,
            owner,
            _file: file,
        })
    }
}

impl Drop for InstallingClaim {
    fn drop(&mut self) {
        if read_json::<Owner>(&self.path).ok().as_ref() == Some(&self.owner) {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Exact process birth identity, including microseconds on macOS and start ticks on Linux.
#[cfg(target_os = "linux")]
pub(crate) fn capture(pid: u32) -> Result<Option<ProcessIdentity>, String> {
    let root = PathBuf::from(format!("/proc/{pid}"));
    capture_linux(
        pid,
        || std::fs::read_to_string(root.join("stat")),
        || std::fs::canonicalize(root.join("exe")),
    )
}

#[cfg(any(target_os = "linux", test))]
fn linux_start_ticks(stat: &str) -> Result<Option<u64>, String> {
    let fields: Vec<_> = stat
        .rsplit_once(") ")
        .ok_or("unreadable process identity")?
        .1
        .split_whitespace()
        .collect();
    if fields
        .first()
        .is_some_and(|state| matches!(*state, "Z" | "X"))
    {
        return Ok(None);
    }
    fields
        .get(19)
        .ok_or("process start time is missing")?
        .parse::<u64>()
        .map(Some)
        .map_err(|_| "invalid process start time".into())
}

#[cfg(any(target_os = "linux", test))]
fn capture_linux(
    pid: u32,
    mut read_stat: impl FnMut() -> std::io::Result<String>,
    read_exe: impl FnOnce() -> std::io::Result<PathBuf>,
) -> Result<Option<ProcessIdentity>, String> {
    let stat = match read_stat() {
        Ok(value) => value,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("can't inspect process {pid}: {e}")),
    };
    let Some(ticks) = linux_start_ticks(&stat)? else {
        return Ok(None);
    };
    let exe = read_exe();
    // An exited process can retain its /proc directory as a zombie without an exe link.
    // Recheck on success too: never combine an old birth time with a reused PID's executable.
    let stat = match read_stat() {
        Ok(value) => value,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("can't recheck process {pid}: {e}")),
    };
    if linux_start_ticks(&stat)? != Some(ticks) {
        return Ok(None);
    }
    let exe = exe.map_err(|e| format!("can't identify process {pid}'s executable: {e}"))?;
    Ok(Some(ProcessIdentity {
        pid,
        generation: format!("linux:{ticks}"),
        exe,
    }))
}

#[cfg(target_os = "macos")]
fn macos_process_info(pid: u32) -> Result<Option<libc::proc_bsdinfo>, String> {
    let pid_number = i32::try_from(pid).map_err(|_| "invalid process id")?;
    if pid_number <= 0 {
        return Err("invalid process id".into());
    }
    let mut info = std::mem::MaybeUninit::<libc::proc_bsdinfo>::uninit();
    let size = std::mem::size_of::<libc::proc_bsdinfo>();
    let got = unsafe {
        libc::proc_pidinfo(
            pid_number,
            libc::PROC_PIDTBSDINFO,
            0,
            info.as_mut_ptr().cast(),
            size as i32,
        )
    };
    if got != size as i32 {
        let error = std::io::Error::last_os_error();
        return if error.raw_os_error() == Some(libc::ESRCH) {
            Ok(None)
        } else {
            Err(format!("can't inspect process {pid}: {error}"))
        };
    }
    let info = unsafe { info.assume_init() };
    if info.pbi_status == libc::SZOMB {
        return Ok(None);
    }
    Ok(Some(info))
}

#[cfg(target_os = "macos")]
pub(crate) fn capture(pid: u32) -> Result<Option<ProcessIdentity>, String> {
    use std::os::unix::ffi::OsStringExt;
    let Some(info) = macos_process_info(pid)? else {
        return Ok(None);
    };
    let mut bytes = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let got =
        unsafe { libc::proc_pidpath(pid as i32, bytes.as_mut_ptr().cast(), bytes.len() as u32) };
    if got <= 0 {
        let error = std::io::Error::last_os_error();
        return if error.raw_os_error() == Some(libc::ESRCH) {
            Ok(None)
        } else {
            Err(format!("can't inspect process {pid}'s executable: {error}"))
        };
    }
    bytes.truncate(bytes.iter().position(|b| *b == 0).unwrap_or(got as usize));
    let exe = std::fs::canonicalize(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
        .map_err(|e| format!("can't resolve process {pid}'s executable: {e}"))?;
    Ok(Some(ProcessIdentity {
        pid,
        generation: format!("macos:{}:{}", info.pbi_start_tvsec, info.pbi_start_tvusec),
        exe,
    }))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(crate) fn capture(_pid: u32) -> Result<Option<ProcessIdentity>, String> {
    Err("native Unix process identity is unavailable on this platform".into())
}

#[cfg(any(target_os = "linux", test))]
fn linux_generation(
    pid: u32,
    read_stat: impl FnOnce() -> std::io::Result<String>,
) -> Result<Option<String>, String> {
    match read_stat() {
        Ok(stat) => {
            linux_start_ticks(&stat).map(|ticks| ticks.map(|ticks| format!("linux:{ticks}")))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("can't inspect process {pid}: {error}")),
    }
}

/// Waiting for an already-bound process to exit needs its birth identity, not an executable.
/// Linux may remove mm/exe before publishing Z; macOS may likewise lose proc_pidpath first.
#[cfg(target_os = "linux")]
fn capture_generation(pid: u32) -> Result<Option<String>, String> {
    linux_generation(pid, || std::fs::read_to_string(format!("/proc/{pid}/stat")))
}

#[cfg(target_os = "macos")]
fn capture_generation(pid: u32) -> Result<Option<String>, String> {
    Ok(macos_process_info(pid)?
        .map(|info| format!("macos:{}:{}", info.pbi_start_tvsec, info.pbi_start_tvusec)))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn capture_generation(_pid: u32) -> Result<Option<String>, String> {
    Err("native Unix process identity is unavailable on this platform".into())
}

fn cancelled(path: &Path, nonce: &str) -> bool {
    read_json::<String>(path).ok().as_deref() == Some(nonce)
}

#[cfg(target_os = "linux")]
struct StalledProcess(std::os::fd::OwnedFd);

#[cfg(target_os = "linux")]
impl StalledProcess {
    fn open(pid: u32) -> Result<Self, String> {
        use std::os::fd::FromRawFd;
        // The returned descriptor remains bound to this process even if its PID is reused.
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0_u32) };
        if fd < 0 {
            return Err(format!(
                "can't bind the stalled process: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(Self(unsafe {
            std::os::fd::OwnedFd::from_raw_fd(fd as i32)
        }))
    }

    fn terminate(&self) -> Result<(), String> {
        use std::os::fd::AsRawFd;
        let result = unsafe {
            libc::syscall(
                libc::SYS_pidfd_send_signal,
                self.0.as_raw_fd(),
                libc::SIGKILL,
                std::ptr::null::<libc::siginfo_t>(),
                0_u32,
            )
        };
        if result == 0 {
            return Ok(());
        }
        let error = std::io::Error::last_os_error();
        if error.raw_os_error() == Some(libc::ESRCH) {
            return Ok(());
        }
        Err(format!(
            "can't terminate the bound stalled process: {error}"
        ))
    }
}

#[cfg(target_os = "macos")]
struct StalledProcess(libc::mach_port_t);

#[cfg(target_os = "macos")]
unsafe extern "C" {
    #[link_name = "mach_task_self_"]
    static MACH_TASK_SELF: libc::mach_port_t;
    fn mach_port_deallocate(
        task: libc::mach_port_t,
        name: libc::mach_port_t,
    ) -> libc::kern_return_t;
}

#[cfg(target_os = "macos")]
impl StalledProcess {
    fn open(pid: u32) -> Result<Self, String> {
        let pid = i32::try_from(pid).map_err(|_| "invalid stalled process id")?;
        let mut port = 0;
        let result = unsafe { libc::task_for_pid(MACH_TASK_SELF, pid, &mut port) };
        if result != libc::KERN_SUCCESS || port == 0 {
            return Err(format!("macOS refused a task handle for the stalled process ({result}); no PID-based signal was sent"));
        }
        Ok(Self(port))
    }

    fn terminate(&self) -> Result<(), String> {
        let result = unsafe { libc::task_terminate(self.0) };
        if result == libc::KERN_SUCCESS {
            Ok(())
        } else {
            Err(format!("can't terminate the bound stalled task ({result})"))
        }
    }
}

#[cfg(target_os = "macos")]
impl Drop for StalledProcess {
    fn drop(&mut self) {
        unsafe {
            mach_port_deallocate(MACH_TASK_SELF, self.0);
        }
    }
}

fn terminate_if_current(
    parent: &ProcessIdentity,
    inspect: impl FnOnce() -> Result<Option<ProcessIdentity>, String>,
    is_cancelled: impl FnOnce() -> bool,
    terminate: impl FnOnce() -> Result<(), String>,
) -> Result<bool, String> {
    let Some(current) = inspect()? else {
        return Ok(false);
    };
    if !same_generation(parent, &current) {
        return Ok(false);
    }
    if &current != parent {
        return Err("the stalled process executable changed; no process was stopped".into());
    }
    if is_cancelled() {
        return Err("the parent cancelled this handoff; no process was stopped".into());
    }
    terminate()?;
    Ok(true)
}

fn retire_stalled_parent(
    parent: &ProcessIdentity,
    cancel: Option<(&Path, &str)>,
) -> Result<(), String> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        let process = match StalledProcess::open(parent.pid) {
            Ok(process) => process,
            Err(error) => {
                if capture_generation(parent.pid)?.as_ref() != Some(&parent.generation) {
                    return Ok(());
                }
                return Err(error);
            }
        };
        // Recapture after binding the kernel handle, immediately before using that handle.
        terminate_if_current(
            parent,
            || capture(parent.pid),
            || cancel.is_some_and(|(path, nonce)| cancelled(path, nonce)),
            || process.terminate(),
        )?;
        wait_for_exit(parent, Duration::from_secs(10), cancel, false)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = (parent, cancel);
        Err("safe stalled-process recovery is unavailable on this platform".into())
    }
}

fn recover_after_timeout(
    stalled: bool,
    recover: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    if stalled {
        recover()
    } else {
        Err("the original Consilium process did not exit; no process was signalled".into())
    }
}

fn wait_for_exit(
    parent: &ProcessIdentity,
    limit: Duration,
    cancel: Option<(&Path, &str)>,
    stalled: bool,
) -> Result<(), String> {
    wait_for_exit_with_generation(parent, limit, cancel, stalled, || {
        capture_generation(parent.pid)
    })
}

fn wait_for_exit_with_generation(
    parent: &ProcessIdentity,
    limit: Duration,
    cancel: Option<(&Path, &str)>,
    stalled: bool,
    mut generation: impl FnMut() -> Result<Option<String>, String>,
) -> Result<(), String> {
    let deadline = Instant::now() + limit;
    loop {
        if cancel.is_some_and(|(path, nonce)| cancelled(path, nonce)) {
            return Err("the parent cancelled this handoff; no action was taken".into());
        }
        if generation()?.as_ref() != Some(&parent.generation) {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return recover_after_timeout(stalled, || retire_stalled_parent(parent, cancel));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

// A stalled desktop can exit while its profile lock is still observable. Only
// wait after confirming the original process has gone. The launch path checks
// ownership again and the new GUI must still acquire its own lifetime lock.
#[cfg(target_os = "linux")]
fn wait_for_stalled_profile(
    limit: Duration,
    mut profile_free: impl FnMut() -> Result<bool, String>,
    is_cancelled: impl Fn() -> bool,
) -> Result<(), String> {
    let deadline = Instant::now() + limit;
    loop {
        if is_cancelled() {
            return Err("the stalled restart was cancelled before launch".into());
        }
        if profile_free()? {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err("the profile is still busy after the stalled desktop exited".into());
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

struct SpawnedWorker {
    child: Option<Child>,
    dir: PathBuf,
    nonce: String,
    committed: bool,
}

impl Drop for SpawnedWorker {
    fn drop(&mut self) {
        if !self.committed {
            let _ = write_new(&self.dir.join("cancel.json"), &self.nonce);
        }
        if let Some(mut child) = self.child.take() {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
    }
}

/// Unknown legacy markers remain blocking; a parsed exited owner may be recovered by enter.
pub(crate) fn installation_active(data: &Path) -> Result<bool, String> {
    let path = data.join("update/installing.lock");
    if !path.exists() {
        return Ok(false);
    }
    let owner: Owner = match read_json(&path) {
        Ok(owner) => owner,
        Err(_) => return Ok(true),
    };
    Ok(capture(owner.process.pid)?
        .as_ref()
        .is_some_and(|actual| same_generation(&owner.process, actual)))
}

/// Launch a private worker, then arm only that worker after it owns the detached claim.
pub(crate) fn spawn(data: &Path, kind: &str, payload: Value, stalled: bool) -> Result<(), String> {
    if !matches!(kind, "restart" | "update") || !payload.is_object() {
        return Err("invalid detached worker request".into());
    }
    let data = canonical_profile(data)?;
    let parent = capture(std::process::id())?.ok_or("the original app identity is unavailable")?;
    let nonce = uuid::Uuid::new_v4().simple().to_string();
    let dir = attempt_dir(&data, &nonce)?;
    std::fs::create_dir_all(data.join("watchdog"))
        .map_err(|e| format!("can't prepare the handoff folder: {e}"))?;
    #[cfg(unix)]
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(not(unix))]
    let builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
        .create(&dir)
        .map_err(|e| format!("can't create the handoff attempt: {e}"))?;
    if std::fs::canonicalize(&dir).ok().as_ref() != Some(&dir) {
        return Err("the handoff attempt is not inside the resolved profile".into());
    }
    write_new(
        &dir.join("request.json"),
        &Request {
            nonce: nonce.clone(),
            kind: kind.into(),
            data: data.clone(),
            parent: parent.clone(),
            payload,
            stalled,
            created_ms: now_ms(),
        },
    )?;
    let mut command = Command::new(&parent.exe);
    command
        .arg(WORKER_ARG)
        .arg(kind)
        .arg(&data)
        .arg(&nonce)
        .env("CONSILIUM_DATA", &data)
        .env_remove("CONSILIUM_HANDOFF_NONCE")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let child = command
        .spawn()
        .map_err(|e| format!("can't launch the detached helper: {e}"))?;
    let mut worker = SpawnedWorker {
        child: Some(child),
        dir: dir.clone(),
        nonce: nonce.clone(),
        committed: false,
    };
    let deadline = Instant::now() + HANDSHAKE_LIMIT;
    let mut armed = None;
    while Instant::now() < deadline {
        let child = worker.child.as_mut().unwrap();
        if child
            .try_wait()
            .map_err(|e| format!("can't inspect the detached helper: {e}"))?
            .is_some()
        {
            return Err(format!(
                "the detached helper exited before arming; see {}",
                dir.join("worker.log").display()
            ));
        }
        if armed.is_none() {
            if let Ok(owner) = read_json::<Owner>(&dir.join("ready.json")) {
                if owner.nonce == nonce
                    && owner.process.pid == child.id()
                    && capture(child.id())?.as_ref() == Some(&owner.process)
                {
                    write_new(&dir.join("arm.json"), &owner)?;
                    armed = Some(owner);
                }
            }
        }
        if let Some(owner) = &armed {
            if read_json::<Owner>(&dir.join("armed.json")).ok().as_ref() == Some(owner)
                && capture(child.id())?.as_ref() == Some(&owner.process)
            {
                worker.committed = true;
                return Ok(());
            }
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    // Dropping our owned child guard cancels even an arm whose acknowledgement arrived late.
    Err(format!(
        "the detached helper did not confirm readiness; see {}",
        dir.join("worker.log").display()
    ))
}

pub(crate) struct WorkerContext {
    pub data: PathBuf,
    pub nonce: String,
    pub payload: Value,
    pub parent: ProcessIdentity,
    _installing: InstallingClaim,
    _detached: File,
}

/// The acknowledgement is written only after both shared transaction guards are held.
pub(crate) fn enter(data: &Path, nonce: &str, kind: &str) -> Result<WorkerContext, String> {
    enter_with_claim(data, nonce, kind, |_| Ok(())).map(|(context, ())| context)
}

pub(crate) fn enter_with_claim<T>(
    data: &Path,
    nonce: &str,
    kind: &str,
    prepare: impl FnOnce(&Value) -> Result<T, String>,
) -> Result<(WorkerContext, T), String> {
    enter_with_limits(data, nonce, kind, HANDSHAKE_LIMIT, EXIT_LIMIT, prepare)
}

fn enter_with_limits<T>(
    data: &Path,
    nonce: &str,
    kind: &str,
    handshake_limit: Duration,
    exit_limit: Duration,
    prepare: impl FnOnce(&Value) -> Result<T, String>,
) -> Result<(WorkerContext, T), String> {
    let canonical = canonical_profile(data)?;
    if canonical != data || !matches!(kind, "restart" | "update") {
        return Err("invalid detached worker profile or mode".into());
    }
    let dir = attempt_dir(&canonical, nonce)?;
    if std::fs::canonicalize(&dir).ok().as_ref() != Some(&dir) {
        return Err("invalid detached handoff directory".into());
    }
    let request: Request = read_json(&dir.join("request.json"))?;
    if request.nonce != nonce
        || request.kind != kind
        || request.data != canonical
        || !request.payload.is_object()
        || request.created_ms > now_ms()
        || now_ms().saturating_sub(request.created_ms) > 30_000
    {
        return Err("the detached request does not match this attempt".into());
    }
    if capture(request.parent.pid)?.as_ref() != Some(&request.parent) {
        return Err("the original process generation changed before the helper was armed".into());
    }
    let detached = detached_claim(&canonical)?;
    let process = capture(std::process::id())?.ok_or("can't identify the detached worker")?;
    let owner = Owner {
        nonce: nonce.into(),
        process,
    };
    let installing = InstallingClaim::take(
        &canonical,
        Owner {
            nonce: owner.nonce.clone(),
            process: owner.process.clone(),
        },
    )?;
    let prepared = prepare(&request.payload)?;
    write_new(&dir.join("ready.json"), &owner)?;
    let cancel = dir.join("cancel.json");
    let deadline = Instant::now() + handshake_limit;
    loop {
        if cancelled(&cancel, nonce) {
            return Err("the detached handoff was cancelled before arming".into());
        }
        if read_json::<Owner>(&dir.join("arm.json")).ok().as_ref() == Some(&owner) {
            break;
        }
        if Instant::now() >= deadline {
            return Err("the detached helper was never armed; no action was taken".into());
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    write_new(&dir.join("armed.json"), &owner)?;
    wait_for_exit(
        &request.parent,
        exit_limit,
        Some((&cancel, nonce)),
        request.stalled,
    )
    .map_err(|e| {
        if request.stalled {
            format!("stalled restart/update: {e}")
        } else {
            e
        }
    })?;
    #[cfg(target_os = "linux")]
    if request.stalled && kind == "restart" {
        wait_for_stalled_profile(
            Duration::from_secs(2),
            || crate::startup_receipt::profile_is_free(&canonical),
            || cancelled(&cancel, nonce),
        )?;
    }
    if cancelled(&cancel, nonce) {
        return Err("the detached handoff was cancelled before execution".into());
    }
    Ok((
        WorkerContext {
            data: canonical,
            nonce: nonce.into(),
            payload: request.payload,
            parent: request.parent,
            _detached: detached,
            _installing: installing,
        },
        prepared,
    ))
}

pub(crate) fn worker_main(args: &[String]) -> i32 {
    let [kind, data, nonce] = args else { return 2 };
    if !valid_nonce(nonce) || !matches!(kind.as_str(), "restart" | "update") {
        return 2;
    }
    let data = Path::new(data);
    match canonical_profile(data) {
        Ok(canonical) if canonical == data => {}
        _ => return 2,
    }
    let result = match kind.as_str() {
        "restart" => crate::restart::worker_main(data, nonce),
        "update" => {
            #[cfg(target_os = "macos")]
            {
                crate::mac_update::worker_main(data, nonce)
            }
            #[cfg(target_os = "linux")]
            {
                crate::linux_update::worker_main(data, nonce)
            }
        }
        _ => unreachable!(),
    };
    if let Err(error) = result {
        if let Ok(dir) = attempt_dir(data, nonce) {
            if let Ok(mut file) = OpenOptions::new()
                .create(true)
                .append(true)
                .open(dir.join("worker.log"))
            {
                let _ = writeln!(file, "{} {error}", now_ms());
            }
        }
        1
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            let path =
                std::env::temp_dir().join(format!("consilium-handoff-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(path.join("watchdog")).unwrap();
            Self(std::fs::canonicalize(path).unwrap())
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Whether the detached-exit lock can be taken again once its holder has let go.
    ///
    /// The lock belongs to the open file, not to this process alone. A test on another thread
    /// that starts a program at that moment hands its child a copy of the open file, and the
    /// lock stays held until the child replaces itself with the program a moment later. So a
    /// lock that was just dropped can read as held for an instant; one still held by its owner
    /// stays held for the whole wait and fails here.
    fn claim_is_released(data: &Path) -> bool {
        let until = std::time::Instant::now() + Duration::from_secs(2);
        loop {
            if detached_claim(data).is_ok() {
                return true;
            }
            if std::time::Instant::now() >= until {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn nonce() -> String {
        uuid::Uuid::new_v4().simple().to_string()
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn stalled_restart_observes_release_without_taking_a_live_profile() {
        use crate::profile_instance::{Acquisition, ProfileInstance};
        let scratch = Scratch::new();
        let Acquisition::Acquired(owner) = ProfileInstance::acquire(&scratch.0).unwrap() else {
            panic!("the disposable profile must be free");
        };
        let probe = || crate::startup_receipt::profile_is_free(&scratch.0);
        assert!(wait_for_stalled_profile(Duration::ZERO, probe, || false).is_err());
        assert!(!probe().unwrap(), "a timeout must leave the owner in place");

        let mut holder = Some(owner);
        let mut probes = 0;
        wait_for_stalled_profile(
            Duration::from_secs(2),
            || {
                probes += 1;
                let free = probe()?;
                if probes == 1 {
                    assert!(!free);
                    drop(holder.take());
                }
                Ok(free)
            },
            || false,
        )
        .unwrap();
        assert_eq!(probes, 2);
        assert!(probe().unwrap());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn stalled_restart_stops_on_cancellation_or_an_unknown_owner() {
        let result = wait_for_stalled_profile(Duration::ZERO, || panic!("cancelled"), || true);
        assert!(result.unwrap_err().contains("cancelled"));
        let result = wait_for_stalled_profile(Duration::ZERO, || Err("unknown".into()), || false);
        assert_eq!(result.unwrap_err(), "unknown");
    }

    #[test]
    fn stalled_self_exit_fixture() {
        let Ok(mode) = std::env::var("CONSILIUM_TEST_STALLED_SELF_EXIT") else {
            return;
        };
        println!("self-exit fixture started");
        std::io::stdout().flush().unwrap();
        schedule_stalled_self_exit_after(mode == "stalled", Duration::from_millis(50));
        std::thread::sleep(if mode == "stalled" {
            Duration::from_secs(5)
        } else {
            Duration::from_millis(200)
        });
        assert_ne!(
            mode, "stalled",
            "the independent thread did not exit its process"
        );
        println!("ordinary fixture completed");
    }

    #[test]
    fn stalled_self_exit_retires_its_owned_test_process_and_leaves_ordinary_requests_running() {
        for mode in ["stalled", "ordinary"] {
            let mut command = Command::new(std::env::current_exe().unwrap());
            command
                .args([
                    "--exact",
                    "unix_handoff::tests::stalled_self_exit_fixture",
                    "--nocapture",
                ])
                .env("CONSILIUM_TEST_STALLED_SELF_EXIT", mode);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                command.creation_flags(0x0800_0000);
            }
            let output = command.output().unwrap();
            assert!(output.status.success(), "{output:?}");
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(stdout.contains("self-exit fixture started"), "{stdout}");
            assert_eq!(
                stdout.contains("ordinary fixture completed"),
                mode == "ordinary",
                "{stdout}"
            );
        }
    }

    fn linux_stat(state: &str, ticks: u64) -> String {
        let mut fields = vec!["0".to_string(); 20];
        fields[0] = state.into();
        fields[19] = ticks.to_string();
        format!("42 (name with ) parentheses) {}", fields.join(" "))
    }

    #[test]
    fn linux_capture_recovers_exit_between_live_stat_and_missing_executable() {
        for state in ["Z", "X"] {
            let mut snapshots = [Ok(linux_stat("S", 100)), Ok(linux_stat(state, 100))].into_iter();
            assert_eq!(
                capture_linux(
                    42,
                    || snapshots.next().unwrap(),
                    || { Err(std::io::ErrorKind::NotFound.into()) }
                )
                .unwrap(),
                None
            );
        }
        let mut snapshots = [
            Ok(linux_stat("S", 100)),
            Err(std::io::ErrorKind::NotFound.into()),
        ]
        .into_iter();
        assert_eq!(
            capture_linux(
                42,
                || snapshots.next().unwrap(),
                || { Err(std::io::ErrorKind::NotFound.into()) }
            )
            .unwrap(),
            None
        );
    }

    #[test]
    fn linux_capture_never_combines_a_reused_pid_with_the_original_birth_time() {
        for executable in [
            Ok(PathBuf::from("/different-program")),
            Err(std::io::ErrorKind::NotFound.into()),
        ] {
            let mut snapshots = [Ok(linux_stat("S", 100)), Ok(linux_stat("S", 101))].into_iter();
            assert_eq!(
                capture_linux(42, || snapshots.next().unwrap(), || executable).unwrap(),
                None
            );
        }
    }

    #[test]
    fn linux_capture_preserves_errors_for_an_unchanged_live_generation() {
        for kind in [
            std::io::ErrorKind::NotFound,
            std::io::ErrorKind::PermissionDenied,
        ] {
            let result = capture_linux(42, || Ok(linux_stat("S", 100)), || Err(kind.into()));
            assert!(result.unwrap_err().contains("executable"));
        }
        let expected = ProcessIdentity {
            pid: 42,
            generation: "linux:100".into(),
            exe: "/program".into(),
        };
        assert_eq!(
            capture_linux(42, || Ok(linux_stat("S", 100)), || Ok(expected.exe.clone())).unwrap(),
            Some(expected)
        );
        let mut snapshots = [
            Ok(linux_stat("S", 100)),
            Err(std::io::ErrorKind::PermissionDenied.into()),
        ]
        .into_iter();
        assert!(
            capture_linux(42, || snapshots.next().unwrap(), || Ok("/program".into()))
                .unwrap_err()
                .contains("recheck")
        );
    }

    #[test]
    fn exit_wait_uses_birth_state_after_the_executable_has_disappeared() {
        let parent = ProcessIdentity {
            pid: 42,
            generation: "linux:100".into(),
            exe: "/program".into(),
        };
        // The strict capture must still refuse to identify a live-looking process without exe.
        assert!(capture_linux(
            parent.pid,
            || Ok(linux_stat("R", 100)),
            || { Err(std::io::ErrorKind::NotFound.into()) }
        )
        .is_err());
        for ended in [
            Ok(linux_stat("Z", 100)),
            Ok(linux_stat("X", 100)),
            Err(std::io::ErrorKind::NotFound.into()),
            Ok(linux_stat("R", 101)),
        ] {
            let mut snapshots = [Ok(linux_stat("R", 100)), ended].into_iter();
            let mut reads = 0;
            wait_for_exit_with_generation(&parent, Duration::from_secs(5), None, false, || {
                reads += 1;
                linux_generation(parent.pid, || {
                    snapshots.next().expect("unexpected stat read")
                })
            })
            .unwrap();
            assert_eq!(
                reads, 2,
                "the live-looking generation must be observed before its exit"
            );
        }
    }

    #[test]
    fn exit_wait_does_not_turn_an_unknown_generation_into_an_exited_process() {
        let parent = owner(&nonce()).process;
        let error = wait_for_exit_with_generation(&parent, Duration::ZERO, None, true, || {
            Err("process birth identity is unavailable".into())
        })
        .unwrap_err();
        assert!(error.contains("birth identity is unavailable"));
    }

    #[test]
    fn only_an_explicit_stalled_timeout_can_request_recovery() {
        assert!(
            recover_after_timeout(false, || panic!("ordinary restarts never terminate")).is_err()
        );
        let called = std::cell::Cell::new(false);
        recover_after_timeout(true, || {
            called.set(true);
            Ok(())
        })
        .unwrap();
        assert!(called.get());
    }

    #[test]
    fn stalled_recovery_requires_the_exact_live_identity_and_no_cancellation() {
        let parent = owner(&nonce()).process;
        assert!(
            terminate_if_current(&parent, || Ok(Some(parent.clone())), || false, || Ok(()))
                .unwrap()
        );
        let mut reused = parent.clone();
        reused.generation.push_str("-reused");
        assert!(!terminate_if_current(
            &parent,
            || Ok(Some(reused)),
            || false,
            || panic!("reused PID")
        )
        .unwrap());
        assert!(
            !terminate_if_current(&parent, || Ok(None), || false, || panic!("exited parent"))
                .unwrap()
        );
        let mut changed = parent.clone();
        changed.exe.push("different");
        assert!(terminate_if_current(
            &parent,
            || Ok(Some(changed)),
            || false,
            || panic!("different executable")
        )
        .is_err());
        assert!(terminate_if_current(
            &parent,
            || Err("unknown identity".into()),
            || false,
            || panic!("unknown process")
        )
        .is_err());
        assert!(terminate_if_current(
            &parent,
            || Ok(Some(parent.clone())),
            || true,
            || panic!("cancelled attempt")
        )
        .is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_capture_recovers_a_real_owned_child_becoming_a_zombie() {
        let mut child = Command::new("/bin/cat")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let root = PathBuf::from(format!("/proc/{}", child.id()));
        let result = capture_linux(
            child.id(),
            || std::fs::read_to_string(root.join("stat")),
            || {
                // EOF lets only this owned child exit naturally; leave it unreaped for the recheck.
                drop(child.stdin.take());
                let deadline = Instant::now() + Duration::from_secs(5);
                loop {
                    let stat = std::fs::read_to_string(root.join("stat"))?;
                    if linux_start_ticks(&stat).unwrap().is_none() {
                        break;
                    }
                    if Instant::now() >= deadline {
                        return Err(std::io::ErrorKind::TimedOut.into());
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
                std::fs::canonicalize(root.join("exe"))
            },
        );
        child.wait().unwrap();
        assert_eq!(result.unwrap(), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_stalled_recovery_terminates_only_the_verified_owned_child() {
        let mut child = Command::new("/bin/cat")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let parent = capture(child.id()).unwrap().unwrap();
        let mut reused = parent.clone();
        reused.generation.push_str("-reused");
        wait_for_exit(&reused, Duration::ZERO, None, true).unwrap();
        assert!(
            child.try_wait().unwrap().is_none(),
            "a mismatched generation must remain alive"
        );
        assert!(wait_for_exit(&parent, Duration::ZERO, None, false).is_err());
        assert!(
            child.try_wait().unwrap().is_none(),
            "an ordinary restart must remain alive"
        );
        let result = wait_for_exit(&parent, Duration::ZERO, None, true);
        drop(child.stdin.take());
        let status = child.wait().unwrap();
        result.unwrap();
        assert!(!status.success(), "the bound stalled child was terminated");
    }

    #[test]
    fn attempt_paths_and_dispatch_reject_unknown_modes_and_path_escape() {
        let scratch = Scratch::new();
        let fresh = nonce();
        let mut nonhex = fresh.clone();
        nonhex.replace_range(0..1, "g");
        let invalid = [
            String::new(),
            format!("../{}", nonce()),
            nonhex,
            fresh[..fresh.len() - 1].to_string(),
        ];
        for nonce in invalid {
            assert!(!valid_nonce(&nonce));
            assert!(attempt_dir(&scratch.0, &nonce).is_err());
        }
        assert_eq!(worker_main(&[]), 2);
        assert_eq!(
            worker_main(&[
                "unknown".into(),
                scratch.0.to_string_lossy().into_owned(),
                nonce()
            ]),
            2
        );
        assert_eq!(
            worker_main(&["restart".into(), "relative".into(), nonce()]),
            2
        );
    }

    #[test]
    fn competing_detached_helpers_cannot_own_the_same_exit() {
        let scratch = Scratch::new();
        let first = detached_claim(&scratch.0).unwrap();
        assert!(detached_claim(&scratch.0).is_err());
        drop(first);
        assert!(scratch.0.join("watchdog/detached-exit.lock").is_file());
        assert!(claim_is_released(&scratch.0));
    }

    #[test]
    fn records_are_bounded_immutable_and_nonce_bound() {
        let scratch = Scratch::new();
        let path = scratch.0.join("record.json");
        write_new(&path, &serde_json::json!({"nonce":"first"})).unwrap();
        assert!(write_new(&path, &serde_json::json!({"nonce":"second"})).is_err());
        assert_eq!(read_json::<Value>(&path).unwrap()["nonce"], "first");
        std::fs::write(&path, vec![b'x'; RECORD_LIMIT as usize + 1]).unwrap();
        assert!(read_json::<Value>(&path).is_err());
    }

    fn owner(nonce: &str) -> Owner {
        Owner {
            nonce: nonce.into(),
            process: ProcessIdentity {
                pid: std::process::id(),
                generation: "test-generation".into(),
                exe: std::env::current_exe().unwrap(),
            },
        }
    }

    #[test]
    fn marker_cleanup_removes_only_the_unchanged_owner() {
        let scratch = Scratch::new();
        let claim = InstallingClaim::take(&scratch.0, owner(&nonce())).unwrap();
        let path = scratch.0.join("update/installing.lock");
        drop(claim);
        assert!(!path.exists());
        let claim = InstallingClaim::take(&scratch.0, owner(&nonce())).unwrap();
        let replacement = nonce();
        std::fs::write(&path, serde_json::to_vec(&owner(&replacement)).unwrap()).unwrap();
        drop(claim);
        assert_eq!(read_json::<Owner>(&path).unwrap().nonce, replacement);
    }

    #[test]
    fn cancellation_is_bound_to_one_nonce_and_unknown_markers_stay_blocking() {
        let scratch = Scratch::new();
        assert!(!installation_active(&scratch.0).unwrap());
        std::fs::create_dir(scratch.0.join("update")).unwrap();
        std::fs::write(scratch.0.join("update/installing.lock"), b"legacy marker").unwrap();
        assert!(installation_active(&scratch.0).unwrap());
        let cancel = scratch.0.join("cancel.json");
        let attempt = nonce();
        write_new(&cancel, &attempt).unwrap();
        assert!(cancelled(&cancel, &attempt));
        assert!(!cancelled(&cancel, &nonce()));
    }

    #[test]
    fn moving_the_executable_does_not_turn_a_live_generation_into_an_exited_owner() {
        let original = owner(&nonce()).process;
        let mut moved = original.clone();
        moved.exe = moved.exe.with_extension("moved");
        assert!(same_generation(&original, &moved));
        moved.generation.push_str("-reused");
        assert!(!same_generation(&original, &moved));
        moved = original.clone();
        moved.pid += 1;
        assert!(!same_generation(&original, &moved));
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn an_unarmed_helper_releases_its_claim_and_never_waits_for_or_stops_the_parent() {
        let scratch = Scratch::new();
        let nonce = nonce();
        let dir = attempt_dir(&scratch.0, &nonce).unwrap();
        std::fs::create_dir(&dir).unwrap();
        let parent = capture(std::process::id()).unwrap().unwrap();
        write_new(
            &dir.join("request.json"),
            &Request {
                nonce: nonce.clone(),
                kind: "restart".into(),
                data: scratch.0.clone(),
                parent: parent.clone(),
                payload: serde_json::json!({}),
                stalled: false,
                created_ms: now_ms(),
            },
        )
        .unwrap();
        let result = enter_with_limits(
            &scratch.0,
            &nonce,
            "restart",
            Duration::ZERO,
            Duration::ZERO,
            |_| Ok(()),
        );
        assert!(result.err().unwrap().contains("never armed"));
        assert!(dir.join("ready.json").is_file());
        assert!(!dir.join("armed.json").exists());
        assert!(!scratch.0.join("update/installing.lock").exists());
        assert!(claim_is_released(&scratch.0));
        assert_eq!(capture(parent.pid).unwrap(), Some(parent));
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn a_busy_installed_target_claim_fails_before_ready_and_leaves_the_parent_running() {
        let scratch = Scratch::new();
        let nonce = nonce();
        let dir = attempt_dir(&scratch.0, &nonce).unwrap();
        std::fs::create_dir(&dir).unwrap();
        let parent = capture(std::process::id()).unwrap().unwrap();
        write_new(
            &dir.join("request.json"),
            &Request {
                nonce: nonce.clone(),
                kind: "update".into(),
                data: scratch.0.clone(),
                parent: parent.clone(),
                payload: serde_json::json!({}),
                stalled: false,
                created_ms: now_ms(),
            },
        )
        .unwrap();
        let result = enter_with_claim::<()>(&scratch.0, &nonce, "update", |_| {
            Err("installed target is busy".into())
        });
        assert!(result.err().unwrap().contains("target is busy"));
        assert!(!dir.join("ready.json").exists());
        assert!(!dir.join("armed.json").exists());
        assert!(!scratch.0.join("update/installing.lock").exists());
        assert!(claim_is_released(&scratch.0));
        assert_eq!(capture(parent.pid).unwrap(), Some(parent));
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn exact_current_generation_is_live_and_a_reused_pid_is_not_the_original() {
        let current = capture(std::process::id()).unwrap().unwrap();
        assert!(wait_for_exit(&current, Duration::ZERO, None, false).is_err());
        let mut replaced = current.clone();
        replaced.generation.push_str("-different-generation");
        assert!(wait_for_exit(&replaced, Duration::ZERO, None, false).is_ok());
        assert_eq!(capture(current.pid).unwrap(), Some(current));
    }
}
