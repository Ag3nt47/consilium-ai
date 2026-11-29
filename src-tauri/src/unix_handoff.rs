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
const HANDSHAKE_LIMIT: Duration = Duration::from_secs(10);
const EXIT_LIMIT: Duration = Duration::from_secs(60);
const RECORD_LIMIT: u64 = 64 * 1024;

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
    let stat = match std::fs::read_to_string(root.join("stat")) {
        Ok(value) => value,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("can't inspect process {pid}: {e}")),
    };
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
    let ticks = fields
        .get(19)
        .ok_or("process start time is missing")?
        .parse::<u64>()
        .map_err(|_| "invalid process start time")?;
    let exe = match std::fs::canonicalize(root.join("exe")) {
        Ok(exe) => exe,
        Err(_) if !root.exists() => return Ok(None),
        Err(e) => return Err(format!("can't identify process {pid}'s executable: {e}")),
    };
    Ok(Some(ProcessIdentity {
        pid,
        generation: format!("linux:{ticks}"),
        exe,
    }))
}

#[cfg(target_os = "macos")]
pub(crate) fn capture(pid: u32) -> Result<Option<ProcessIdentity>, String> {
    use std::os::unix::ffi::OsStringExt;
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
    let mut bytes = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let got =
        unsafe { libc::proc_pidpath(pid_number, bytes.as_mut_ptr().cast(), bytes.len() as u32) };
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

fn cancelled(path: &Path, nonce: &str) -> bool {
    read_json::<String>(path).ok().as_deref() == Some(nonce)
}

fn wait_for_exit(
    parent: &ProcessIdentity,
    limit: Duration,
    cancel: Option<(&Path, &str)>,
) -> Result<(), String> {
    let deadline = Instant::now() + limit;
    loop {
        if cancel.is_some_and(|(path, nonce)| cancelled(path, nonce)) {
            return Err("the parent cancelled this handoff; no action was taken".into());
        }
        if !capture(parent.pid)?
            .as_ref()
            .is_some_and(|actual| same_generation(parent, actual))
        {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(
                "the original Consilium process did not exit; no process was signalled".into(),
            );
        }
        std::thread::sleep(Duration::from_millis(50));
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
    wait_for_exit(&request.parent, exit_limit, Some((&cancel, nonce))).map_err(|e| {
        if request.stalled {
            format!("stalled restart/update: {e}")
        } else {
            e
        }
    })?;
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
        "update" => crate::mac_update::worker_main(data, nonce),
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

    #[test]
    fn attempt_paths_and_dispatch_reject_unknown_modes_and_path_escape() {
        let scratch = Scratch::new();
        for nonce in ["", "../outside", "not-a-nonce", "1234"] {
            assert!(attempt_dir(&scratch.0, nonce).is_err());
        }
        assert_eq!(worker_main(&[]), 2);
        assert_eq!(
            worker_main(&[
                "unknown".into(),
                scratch.0.to_string_lossy().into_owned(),
                "a".repeat(32)
            ]),
            2
        );
        assert_eq!(
            worker_main(&["restart".into(), "relative".into(), "a".repeat(32)]),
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
        assert!(detached_claim(&scratch.0).is_ok());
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
        let claim = InstallingClaim::take(&scratch.0, owner(&"a".repeat(32))).unwrap();
        let path = scratch.0.join("update/installing.lock");
        drop(claim);
        assert!(!path.exists());
        let claim = InstallingClaim::take(&scratch.0, owner(&"a".repeat(32))).unwrap();
        std::fs::write(&path, serde_json::to_vec(&owner(&"b".repeat(32))).unwrap()).unwrap();
        drop(claim);
        assert_eq!(read_json::<Owner>(&path).unwrap().nonce, "b".repeat(32));
    }

    #[test]
    fn cancellation_is_bound_to_one_nonce_and_unknown_markers_stay_blocking() {
        let scratch = Scratch::new();
        assert!(!installation_active(&scratch.0).unwrap());
        std::fs::create_dir(scratch.0.join("update")).unwrap();
        std::fs::write(scratch.0.join("update/installing.lock"), b"legacy marker").unwrap();
        assert!(installation_active(&scratch.0).unwrap());
        let cancel = scratch.0.join("cancel.json");
        write_new(&cancel, &"a".repeat(32)).unwrap();
        assert!(cancelled(&cancel, &"a".repeat(32)));
        assert!(!cancelled(&cancel, &"b".repeat(32)));
    }

    #[test]
    fn moving_the_executable_does_not_turn_a_live_generation_into_an_exited_owner() {
        let original = owner(&"a".repeat(32)).process;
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
        let nonce = "a".repeat(32);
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
        assert!(detached_claim(&scratch.0).is_ok());
        assert_eq!(capture(parent.pid).unwrap(), Some(parent));
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn a_busy_installed_target_claim_fails_before_ready_and_leaves_the_parent_running() {
        let scratch = Scratch::new();
        let nonce = "a".repeat(32);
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
        assert!(detached_claim(&scratch.0).is_ok());
        assert_eq!(capture(parent.pid).unwrap(), Some(parent));
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn exact_current_generation_is_live_and_a_reused_pid_is_not_the_original() {
        let current = capture(std::process::id()).unwrap().unwrap();
        assert!(wait_for_exit(&current, Duration::ZERO, None).is_err());
        let mut replaced = current.clone();
        replaced.generation.push_str("-different-generation");
        assert!(wait_for_exit(&replaced, Duration::ZERO, None).is_ok());
        assert_eq!(capture(current.pid).unwrap(), Some(current));
    }
}
