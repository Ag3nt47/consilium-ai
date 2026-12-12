//! User-started PC Security checks and reversible remediation.
//!
//! The window starts one short-lived elevated worker through the operating system's visible
//! authorization prompt. That worker runs all three scanners concurrently, then quarantines only
//! artifacts selected by the scanners' own high-confidence rules. It never gives an AI authority
//! to choose a target, never stores a credential, and exits as soon as the scan/remediation pass
//! finishes. Quarantine has a manifest and explicit restore/permanent-delete operations.

use crate::security_scan;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const ZERO_ID: &str = "zero-breach";
const NETWORK_ID: &str = "crypto-bot-network";
const DEEP_ID: &str = "deep-malware";
const ZERO_STEPS: u8 = 8;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScannerStatus {
    pub id: String,
    pub name: String,
    /// idle, running, clean, attention, unavailable, or error.
    pub state: String,
    pub overall_percent: u8,
    pub task_percent: u8,
    pub current_task: String,
    pub summary: String,
    pub explanation: String,
    pub findings: Vec<String>,
    pub report_path: Option<String>,
    /// Blocking OS readers do not expose byte-level progress. Their current-task percentage is a
    /// bounded estimate; completed task boundaries and final outcomes are exact.
    pub progress_estimated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecurityCenterStatus {
    pub running: bool,
    pub started_ms: u64,
    pub finished_ms: u64,
    pub scanners: Vec<ScannerStatus>,
}

#[derive(Debug, Clone)]
struct ScannerRuntime {
    id: &'static str,
    name: &'static str,
    state: &'static str,
    overall_base: u8,
    overall_span: u8,
    task_percent: u8,
    task_started_ms: u64,
    task_estimate_ms: u64,
    current_task: String,
    summary: String,
    explanation: String,
    findings: Vec<String>,
    report_path: Option<String>,
}

impl ScannerRuntime {
    fn idle(id: &'static str, name: &'static str, explanation: &'static str) -> Self {
        Self {
            id,
            name,
            state: "idle",
            overall_base: 0,
            overall_span: 0,
            task_percent: 0,
            task_started_ms: 0,
            task_estimate_ms: 1,
            current_task: "Ready".into(),
            summary: "Not run in this app session.".into(),
            explanation: explanation.into(),
            findings: Vec::new(),
            report_path: None,
        }
    }

    fn view(&self, now: u64) -> ScannerStatus {
        let running = self.state == "running";
        let task_percent = if running && self.task_percent < 95 {
            let elapsed = now.saturating_sub(self.task_started_ms);
            let estimated = elapsed
                .saturating_mul(90)
                .checked_div(self.task_estimate_ms.max(1))
                .unwrap_or(90)
                .min(95) as u8;
            self.task_percent.max(estimated)
        } else {
            self.task_percent
        };
        let overall = if running {
            self.overall_base.saturating_add(
                ((u16::from(self.overall_span) * u16::from(task_percent)) / 100) as u8,
            )
        } else if matches!(self.state, "clean" | "attention" | "unavailable" | "error") {
            100
        } else {
            self.overall_base
        };
        ScannerStatus {
            id: self.id.into(),
            name: self.name.into(),
            state: self.state.into(),
            overall_percent: overall.min(100),
            task_percent,
            current_task: self.current_task.clone(),
            summary: self.summary.clone(),
            explanation: self.explanation.clone(),
            findings: self.findings.clone(),
            report_path: self.report_path.clone(),
            progress_estimated: running && self.task_percent < 100,
        }
    }
}

#[derive(Debug)]
struct Runtime {
    running: bool,
    started_ms: u64,
    finished_ms: u64,
    scanners: Vec<ScannerRuntime>,
}

impl Default for Runtime {
    fn default() -> Self {
        Self {
            running: false,
            started_ms: 0,
            finished_ms: 0,
            scanners: vec![
                ScannerRuntime::idle(
                    ZERO_ID,
                    "Zero Breach",
                    "Checks local browser, startup, trust and host evidence against the pinned toolkit's published spyware indicators.",
                ),
                ScannerRuntime::idle(
                    NETWORK_ID,
                    "Crypto / bot network",
                    "Checks running processes, mining-pool connections, persistence entries and common drop folders. It cannot identify every botnet.",
                ),
                ScannerRuntime::idle(
                    DEEP_ID,
                    "Deep virus / malware evidence",
                    "Runs the pinned toolkit's broader file-fingerprint and application-cache pass. It is not a conventional antivirus or a clean-bill-of-health guarantee.",
                ),
            ],
        }
    }
}

pub struct SecurityCenter {
    runtime: Mutex<Runtime>,
    /// The GUI reads this worker-owned status file. The worker itself leaves it unset and persists
    /// its in-memory state to `persist_path` after every task boundary.
    external_path: Mutex<Option<PathBuf>>,
    persist_path: Option<PathBuf>,
    root: PathBuf,
    owner: Option<(u32, u32)>,
}

impl SecurityCenter {
    pub fn open(data: &Path) -> Arc<Self> {
        Arc::new(Self {
            runtime: Mutex::new(Runtime::default()),
            external_path: Mutex::new(None),
            persist_path: None,
            root: data.join("security").join("center"),
            owner: None,
        })
    }

    fn worker(root: PathBuf, status: PathBuf, owner: Option<(u32, u32)>) -> Arc<Self> {
        Arc::new(Self {
            runtime: Mutex::new(Runtime::default()),
            external_path: Mutex::new(None),
            persist_path: Some(status),
            root,
            owner,
        })
    }

    pub fn status(&self) -> SecurityCenterStatus {
        if let Some(path) = self
            .external_path
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
        {
            if let Ok(bytes) = std::fs::read(path) {
                if let Ok(status) = serde_json::from_slice(&bytes) {
                    return status;
                }
            }
        }
        self.memory_status()
    }

    fn memory_status(&self) -> SecurityCenterStatus {
        let runtime = self.runtime.lock().unwrap_or_else(|p| p.into_inner());
        let now = crate::store::now_ms();
        SecurityCenterStatus {
            running: runtime.running,
            started_ms: runtime.started_ms,
            finished_ms: runtime.finished_ms,
            scanners: runtime
                .scanners
                .iter()
                .map(|scanner| scanner.view(now))
                .collect(),
        }
    }

    /// Starts one elevated worker. `spawn` returns as soon as the native authorization window is
    /// launched, so the frontend can keep polling the per-scanner progress file.
    pub fn start(
        self: &Arc<Self>,
        zero_breach: Arc<security_scan::Scanner>,
    ) -> Result<SecurityCenterStatus, String> {
        if self.status().running {
            return Err("The security checks are already running.".into());
        }
        let (_tool, _reports) = zero_breach.manual_scan_paths()?;
        security_scan::private_dir(&self.root)?;
        let run = self
            .root
            .join("runs")
            .join(uuid::Uuid::new_v4().to_string());
        security_scan::private_dir(&run)?;
        let status_path = run.join("status.json");
        let started = crate::store::now_ms();
        let mut pending = Runtime {
            running: true,
            started_ms: started,
            ..Runtime::default()
        };
        for scanner in &mut pending.scanners {
            scanner.state = "running";
            scanner.current_task = "Waiting for administrator authorization".into();
            scanner.summary = "Approve the operating system prompt once to run all scanners together with elevated read access and reversible remediation.".into();
            scanner.task_started_ms = started;
            scanner.task_estimate_ms = 60_000;
        }
        write_status(&status_path, &runtime_view(&pending), None)?;
        *self.external_path.lock().unwrap_or_else(|p| p.into_inner()) = Some(status_path.clone());

        let data = self
            .root
            .parent()
            .and_then(Path::parent)
            .ok_or("Couldn't resolve the app data folder.")?
            .to_path_buf();
        let launch = worker_args(&data, &run)?;
        let mut child = launch_elevated(&launch)?;
        let monitor = status_path.clone();
        std::thread::spawn(move || {
            let result = child.wait();
            let failed = match result {
                Ok(status) => !status.success(),
                Err(_) => true,
            };
            if failed {
                mark_worker_failure(&monitor);
            }
        });
        Ok(self.status())
    }

    pub fn quarantine(&self) -> QuarantineStatus {
        let data = self
            .root
            .parent()
            .and_then(Path::parent)
            .unwrap_or(&self.root);
        quarantine_status(data)
    }

    pub fn restore_quarantine(
        &self,
        ids: Vec<String>,
        overwrite: bool,
    ) -> Result<QuarantineStatus, String> {
        self.run_quarantine_operation(ids, overwrite, false)
    }

    pub fn delete_quarantine(&self, ids: Vec<String>) -> Result<QuarantineStatus, String> {
        self.run_quarantine_operation(ids, false, true)
    }

    fn run_quarantine_operation(
        &self,
        ids: Vec<String>,
        overwrite: bool,
        delete: bool,
    ) -> Result<QuarantineStatus, String> {
        if self.status().running {
            return Err(
                "Wait for the active security scan to finish before changing quarantine.".into(),
            );
        }
        if ids.is_empty()
            || ids.len() > 200
            || ids.iter().any(|id| uuid::Uuid::parse_str(id).is_err())
        {
            return Err("Choose between 1 and 200 valid quarantine items.".into());
        }
        let data = self
            .root
            .parent()
            .and_then(Path::parent)
            .ok_or("Couldn't resolve the app data folder.")?
            .to_path_buf();
        if !delete && !overwrite {
            let wanted: BTreeSet<&str> = ids.iter().map(String::as_str).collect();
            if let Some(entry) =
                read_public_manifest(&self.root)
                    .entries
                    .into_iter()
                    .find(|entry| {
                        entry.status == "quarantined"
                            && wanted.contains(entry.id.as_str())
                            && Path::new(&entry.original_path).exists()
                    })
            {
                return Err(format!("RESTORE_CONFLICT:{}", entry.original_path));
            }
        }
        let operations = self.root.join("operations");
        security_scan::private_dir(&operations)?;
        let request = operations.join(format!("{}.json", uuid::Uuid::new_v4()));
        let body = serde_json::to_vec(&QuarantineOperation { ids, overwrite })
            .map_err(|error| error.to_string())?;
        write_private_owned(&request, &body, None)?;
        let launch =
            operation_worker_args(if delete { "delete" } else { "restore" }, &data, &request)?;
        let result = launch_elevated(&launch)?
            .wait()
            .map_err(|error| error.to_string());
        let _ = std::fs::remove_file(&request);
        let status = result?;
        if !status.success() {
            return Err(if delete {
                "Permanent deletion was cancelled or failed. No unselected item was touched.".into()
            } else {
                "Restore was cancelled, a destination already exists, or the operation failed."
                    .into()
            });
        }
        Ok(quarantine_status(&data))
    }

    /// Worker-only entry point after the native authorization boundary has been crossed.
    fn start_local(
        self: &Arc<Self>,
        zero_breach: Arc<security_scan::Scanner>,
    ) -> Result<SecurityCenterStatus, String> {
        {
            let mut runtime = self.runtime.lock().unwrap_or_else(|p| p.into_inner());
            if runtime.running {
                return Err("The security checks are already running.".into());
            }
            runtime.running = true;
            runtime.started_ms = crate::store::now_ms();
            runtime.finished_ms = 0;
            let started_ms = runtime.started_ms;
            for scanner in &mut runtime.scanners {
                scanner.state = "running";
                scanner.overall_base = 0;
                scanner.overall_span = 5;
                scanner.task_percent = 0;
                scanner.task_started_ms = started_ms;
                scanner.task_estimate_ms = 3_000;
                scanner.current_task = "Starting elevated scan".into();
                scanner.summary = "Running with temporary administrator access. High-confidence file findings are quarantined automatically and remain restorable.".into();
                scanner.findings.clear();
                scanner.report_path = None;
            }
        }

        let quick_scanner = zero_breach.clone();
        spawn_guarded(self.clone(), ZERO_ID, move |center| {
            run_zero_breach(center, quick_scanner, false)
        });

        spawn_guarded(self.clone(), NETWORK_ID, run_network_scan);

        spawn_guarded(self.clone(), DEEP_ID, move |center| {
            run_zero_breach(center, zero_breach, true)
        });
        self.persist();
        Ok(self.status())
    }

    fn persist(&self) {
        let Some(path) = self.persist_path.as_ref() else {
            return;
        };
        let _ = write_status(path, &self.memory_status(), self.owner);
    }

    fn progress(
        &self,
        id: &str,
        task: impl Into<String>,
        overall_base: u8,
        overall_span: u8,
        task_percent: u8,
        estimate_ms: u64,
    ) {
        let mut runtime = self.runtime.lock().unwrap_or_else(|p| p.into_inner());
        let Some(scanner) = runtime.scanners.iter_mut().find(|scanner| scanner.id == id) else {
            return;
        };
        scanner.current_task = clean_text(&task.into(), 160);
        scanner.overall_base = overall_base.min(100);
        scanner.overall_span = overall_span.min(100_u8.saturating_sub(scanner.overall_base));
        scanner.task_percent = task_percent.min(100);
        scanner.task_started_ms = crate::store::now_ms();
        scanner.task_estimate_ms = estimate_ms.max(1);
        drop(runtime);
        self.persist();
    }

    fn finish(&self, id: &str, outcome: Outcome) {
        let mut runtime = self.runtime.lock().unwrap_or_else(|p| p.into_inner());
        let Some(scanner) = runtime.scanners.iter_mut().find(|scanner| scanner.id == id) else {
            return;
        };
        scanner.state = outcome.state;
        scanner.overall_base = 100;
        scanner.overall_span = 0;
        scanner.task_percent = 100;
        scanner.current_task = "Finished".into();
        scanner.summary = outcome.summary;
        scanner.explanation = outcome.explanation;
        scanner.findings = outcome.findings;
        scanner.report_path = outcome.report_path;
        if runtime
            .scanners
            .iter()
            .all(|scanner| scanner.state != "running")
        {
            runtime.running = false;
            runtime.finished_ms = crate::store::now_ms();
        }
        drop(runtime);
        self.persist();
    }

    fn remediation_started(&self) {
        let mut runtime = self.runtime.lock().unwrap_or_else(|p| p.into_inner());
        runtime.running = true;
        for scanner in &mut runtime.scanners {
            scanner.current_task = "Applying reversible protection".into();
        }
        drop(runtime);
        self.persist();
    }

    fn remediation_finished(&self, notes: &HashMap<&'static str, Vec<String>>) {
        let mut runtime = self.runtime.lock().unwrap_or_else(|p| p.into_inner());
        for scanner in &mut runtime.scanners {
            if let Some(items) = notes.get(scanner.id) {
                if !items.is_empty() {
                    let applied = items
                        .iter()
                        .filter(|item| item.starts_with("Quarantined "))
                        .count();
                    if applied > 0 {
                        scanner.summary.push_str(&format!(
                            " Automatically quarantined {applied} item(s); each remains restorable."
                        ));
                    } else {
                        scanner
                            .summary
                            .push_str(" Automatic protection skipped the candidate item(s); review the details.");
                    }
                    scanner.explanation.push_str(
                        " Remediation was chosen only by the scanner's high-confidence rules, not by AI text.",
                    );
                    scanner.findings.extend(items.iter().cloned());
                    scanner.state = "attention";
                }
            }
            scanner.current_task = "Finished".into();
        }
        runtime.running = false;
        runtime.finished_ms = crate::store::now_ms();
        drop(runtime);
        self.persist();
    }
}

fn runtime_view(runtime: &Runtime) -> SecurityCenterStatus {
    let now = crate::store::now_ms();
    SecurityCenterStatus {
        running: runtime.running,
        started_ms: runtime.started_ms,
        finished_ms: runtime.finished_ms,
        scanners: runtime
            .scanners
            .iter()
            .map(|scanner| scanner.view(now))
            .collect(),
    }
}

#[derive(Debug)]
struct WorkerLaunch {
    executable: PathBuf,
    args: Vec<String>,
}

fn worker_args(data: &Path, run: &Path) -> Result<WorkerLaunch, String> {
    operation_worker_args("scan", data, run)
}

fn operation_worker_args(
    operation: &str,
    data: &Path,
    target: &Path,
) -> Result<WorkerLaunch, String> {
    let executable = std::env::current_exe()
        .map_err(|error| format!("Couldn't locate the Consilium security worker: {error}"))?;
    #[cfg(unix)]
    let (uid, gid) = unsafe { (libc::getuid(), libc::getgid()) };
    #[cfg(not(unix))]
    let (uid, gid) = (0_u32, 0_u32);
    let home = dirs::home_dir().ok_or("Couldn't locate the current user's home folder.")?;
    Ok(WorkerLaunch {
        executable,
        args: vec![
            "--security-center-worker".into(),
            operation.into(),
            data.display().to_string(),
            target.display().to_string(),
            uid.to_string(),
            gid.to_string(),
            home.display().to_string(),
        ],
    })
}

#[cfg(target_os = "macos")]
fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

#[cfg(target_os = "macos")]
fn applescript_quote(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(windows)]
fn powershell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

#[cfg(windows)]
fn windows_command_quote(value: &str) -> String {
    let mut quoted = String::from("\"");
    let mut slashes = 0_usize;
    for character in value.chars() {
        if character == '\\' {
            slashes += 1;
            continue;
        }
        if character == '"' {
            quoted.push_str(&"\\".repeat(slashes * 2 + 1));
            quoted.push('"');
        } else {
            quoted.push_str(&"\\".repeat(slashes));
            quoted.push(character);
        }
        slashes = 0;
    }
    quoted.push_str(&"\\".repeat(slashes * 2));
    quoted.push('"');
    quoted
}

fn launch_elevated(launch: &WorkerLaunch) -> Result<Child, String> {
    #[cfg(target_os = "macos")]
    {
        let command = std::iter::once(launch.executable.display().to_string())
            .chain(launch.args.iter().cloned())
            .map(|value| shell_quote(&value))
            .collect::<Vec<_>>()
            .join(" ");
        let script = format!(
            "do shell script \"{} 2>&1\" with administrator privileges",
            applescript_quote(&command)
        );
        return Command::new("/usr/bin/osascript")
            .args(["-e", &script])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| format!("Couldn't open the macOS administrator prompt: {error}"));
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let args = launch
            .args
            .iter()
            .map(|arg| windows_command_quote(arg))
            .collect::<Vec<_>>()
            .join(" ");
        let script = format!(
            "Start-Process -FilePath {} -ArgumentList {} -Verb RunAs -Wait",
            powershell_quote(&launch.executable.display().to_string()),
            powershell_quote(&args),
        );
        return Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .creation_flags(0x0800_0000)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| format!("Couldn't open the Windows administrator prompt: {error}"));
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        return Command::new("pkexec")
            .arg(&launch.executable)
            .args(&launch.args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| format!("Couldn't open the administrator prompt: {error}"));
    }
    #[allow(unreachable_code)]
    Err("Administrator authorization isn't supported on this platform.".into())
}

fn write_status(
    path: &Path,
    status: &SecurityCenterStatus,
    owner: Option<(u32, u32)>,
) -> Result<(), String> {
    let bytes = serde_json::to_vec(status).map_err(|error| error.to_string())?;
    write_private_owned(path, &bytes, owner)
}

fn write_private_owned(path: &Path, bytes: &[u8], owner: Option<(u32, u32)>) -> Result<(), String> {
    let parent = path.parent().ok_or("Private file has no parent folder.")?;
    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let temp = parent.join(format!(".{}.tmp", uuid::Uuid::new_v4()));
    std::fs::write(&temp, bytes).map_err(|error| error.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o600))
            .map_err(|error| error.to_string())?;
        if let Some((uid, gid)) = owner {
            let cpath = std::ffi::CString::new(temp.as_os_str().as_encoded_bytes())
                .map_err(|_| "Private path contains a NUL byte.".to_string())?;
            let result = unsafe { libc::chown(cpath.as_ptr(), uid, gid) };
            if result != 0 {
                let _ = std::fs::remove_file(&temp);
                return Err(std::io::Error::last_os_error().to_string());
            }
        }
    }
    std::fs::rename(&temp, path).map_err(|error| error.to_string())
}

fn give_file_to_user(path: &Path, owner: Option<(u32, u32)>) {
    #[cfg(unix)]
    if let Some((uid, gid)) = owner {
        if let Ok(cpath) = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()) {
            unsafe {
                libc::chown(cpath.as_ptr(), uid, gid);
            }
        }
    }
    #[cfg(not(unix))]
    let _ = (path, owner);
}

fn mark_worker_failure(path: &Path) {
    let Ok(bytes) = std::fs::read(path) else {
        return;
    };
    let Ok(mut status) = serde_json::from_slice::<SecurityCenterStatus>(&bytes) else {
        return;
    };
    if !status.running {
        return;
    }
    let waiting = status
        .scanners
        .iter()
        .all(|scanner| scanner.current_task == "Waiting for administrator authorization");
    status.running = false;
    status.finished_ms = crate::store::now_ms();
    for scanner in &mut status.scanners {
        scanner.state = "error".into();
        scanner.overall_percent = 0;
        scanner.task_percent = 0;
        scanner.current_task = if waiting {
            "Administrator authorization was cancelled".into()
        } else {
            "Elevated worker stopped before finishing".into()
        };
        scanner.summary = if waiting {
            "The scan did not start and nothing was changed.".into()
        } else {
            format!(
                "{} The elevated scan or reversible remediation pass did not finish.",
                scanner.summary
            )
        };
        scanner.explanation = if waiting {
            "Consilium never received or stored an administrator password. Start again when you're ready to approve the operating-system prompt.".into()
        } else {
            "Review the private report and quarantine list. An incomplete worker outcome is never treated as clean.".into()
        };
    }
    let _ = write_status(path, &status, None);
}

/// Private CLI worker. It is harmless without OS elevation: it has no way to acquire privileges
/// itself, validates every path beneath the app's security folder, and never accepts a target path
/// from the frontend.
pub fn worker_main(args: &[String]) -> i32 {
    let result = match args.first().map(String::as_str) {
        Some("scan") => worker_run(&args[1..]),
        Some("restore") => quarantine_worker(&args[1..], false),
        Some("delete") => quarantine_worker(&args[1..], true),
        _ => Err("invalid security worker operation".into()),
    };
    match result {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("consilium security worker: {error}");
            1
        }
    }
}

fn worker_run(args: &[String]) -> Result<(), String> {
    let [data, run, uid, gid, home] = args else {
        return Err("invalid worker arguments".into());
    };
    let data =
        std::fs::canonicalize(data).map_err(|error| format!("Invalid data folder: {error}"))?;
    let run = std::fs::canonicalize(run).map_err(|error| format!("Invalid run folder: {error}"))?;
    let expected = data.join("security").join("center").join("runs");
    if !run.starts_with(&expected)
        || run
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| uuid::Uuid::parse_str(name).ok())
            .is_none()
    {
        return Err("refused a security worker folder outside the app's private run area".into());
    }
    #[cfg(unix)]
    if unsafe { libc::geteuid() } != 0 {
        return Err("administrator authorization was not granted".into());
    }
    let owner = Some((
        uid.parse::<u32>().map_err(|_| "invalid owner uid")?,
        gid.parse::<u32>().map_err(|_| "invalid owner gid")?,
    ));
    let home = std::fs::canonicalize(home)
        .map_err(|error| format!("Invalid user home folder: {error}"))?;
    if !home.is_absolute() {
        return Err("invalid user home folder".into());
    }
    std::env::set_var("HOME", &home);
    let scanner = security_scan::Scanner::open(&data);
    scanner.manual_scan_paths()?;
    let center_root = data.join("security").join("center");
    let center = SecurityCenter::worker(center_root.clone(), run.join("status.json"), owner);
    center.start_local(scanner)?;
    while center.memory_status().running {
        std::thread::sleep(Duration::from_millis(200));
    }
    center.remediation_started();
    let notes = remediate(&data, &center_root, &center.memory_status(), owner)?;
    center.remediation_finished(&notes);
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct QuarantineEntry {
    id: String,
    original_path: String,
    detected_by: String,
    reason: String,
    quarantined_ms: u64,
    size: u64,
    status: String,
    vault_path: String,
    mode: u32,
    uid: u32,
    gid: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuarantineItem {
    pub id: String,
    pub original_path: String,
    pub detected_by: String,
    pub reason: String,
    pub quarantined_ms: u64,
    pub size: u64,
    pub status: String,
}

impl From<&QuarantineEntry> for QuarantineItem {
    fn from(entry: &QuarantineEntry) -> Self {
        Self {
            id: entry.id.clone(),
            original_path: entry.original_path.clone(),
            detected_by: entry.detected_by.clone(),
            reason: entry.reason.clone(),
            quarantined_ms: entry.quarantined_ms,
            size: entry.size,
            status: entry.status.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct QuarantineManifest {
    version: u8,
    entries: Vec<QuarantineEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct PublicQuarantineManifest {
    version: u8,
    entries: Vec<QuarantineItem>,
}

#[derive(Debug, Clone, Serialize)]
pub struct QuarantineStatus {
    pub entries: Vec<QuarantineItem>,
    pub total_size: u64,
}

#[derive(Debug, Clone)]
struct Candidate {
    path: PathBuf,
    scanner: &'static str,
    reason: String,
    pid: Option<u32>,
}

fn remediate(
    data: &Path,
    center_root: &Path,
    status: &SecurityCenterStatus,
    owner: Option<(u32, u32)>,
) -> Result<HashMap<&'static str, Vec<String>>, String> {
    let mut candidates = Vec::new();
    for scanner in &status.scanners {
        let Some(report) = scanner.report_path.as_deref() else {
            continue;
        };
        if scanner.id == ZERO_ID || scanner.id == DEEP_ID {
            candidates.extend(zero_breach_candidates(
                Path::new(report),
                if scanner.id == ZERO_ID {
                    ZERO_ID
                } else {
                    DEEP_ID
                },
            ));
        }
    }
    candidates.extend(
        crate::miner_scan::remediation_candidates()
            .into_iter()
            .map(|item| Candidate {
                path: item.path,
                scanner: NETWORK_ID,
                reason: item.reason,
                pid: item.pid,
            }),
    );
    let mut seen = BTreeSet::new();
    candidates.retain(|candidate| seen.insert(candidate.path.clone()));

    let mut manifest = read_private_manifest(center_root);
    let mut notes: HashMap<&'static str, Vec<String>> = HashMap::new();
    for candidate in candidates {
        if let Some(pid) = candidate.pid {
            stop_matching_process(pid, &candidate.path);
        }
        match quarantine_one(data, center_root, &candidate, owner) {
            Ok(entry) => {
                notes.entry(candidate.scanner).or_default().push(format!(
                    "Quarantined {} ({})",
                    clean_text(&entry.original_path, 240),
                    clean_text(&entry.reason, 180)
                ));
                manifest.entries.push(entry);
            }
            Err(error) => notes.entry(candidate.scanner).or_default().push(format!(
                "Automatic protection skipped {}: {}",
                clean_text(&candidate.path.display().to_string(), 180),
                clean_text(&error, 180)
            )),
        }
    }
    write_manifests(center_root, &manifest, owner)?;
    Ok(notes)
}

fn zero_breach_candidates(report: &Path, scanner: &'static str) -> Vec<Candidate> {
    let json_path = if report.extension().and_then(|value| value.to_str()) == Some("txt") {
        report.with_extension("json")
    } else {
        report.to_path_buf()
    };
    let Some(document) = std::fs::read(json_path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for module in document
        .get("modules")
        .and_then(|value| value.as_object())
        .into_iter()
        .flatten()
    {
        for hit in module
            .1
            .get("hits")
            .and_then(|value| value.as_array())
            .into_iter()
            .flatten()
        {
            let evidence = hit
                .get("evidence")
                .and_then(|value| value.as_str())
                .unwrap_or("");
            let kind = hit
                .get("kind")
                .and_then(|value| value.as_str())
                .unwrap_or("");
            let withdrawn = hit
                .get("withdrawn_only")
                .and_then(|value| value.as_bool())
                .unwrap_or(false);
            if evidence != "on-disk" || kind != "sha256" || withdrawn {
                continue;
            }
            let Some(location) = hit
                .get("location")
                .and_then(|value| value.as_str())
                .map(PathBuf::from)
            else {
                continue;
            };
            out.push(Candidate {
                path: location,
                scanner,
                reason: format!(
                    "Published malicious file fingerprint {}",
                    hit.get("indicator")
                        .and_then(|value| value.as_str())
                        .map(|value| clean_text(value, 72))
                        .unwrap_or_else(|| "matched".into())
                ),
                pid: None,
            });
        }
    }
    let report_text = serde_json::to_string(&document).unwrap_or_default();
    let extension_ids = security_scan::parse_malicious_extension_ids(&report_text);
    for root in security_scan::chromium_user_data_roots() {
        let Ok(profiles) = std::fs::read_dir(&root) else {
            continue;
        };
        for profile in profiles.flatten().filter(|entry| entry.path().is_dir()) {
            for id in &extension_ids {
                let path = profile.path().join("Extensions").join(id);
                if path.is_dir() {
                    out.push(Candidate {
                        path,
                        scanner,
                        reason: format!("Browser extension {id} is on Zero Breach's researcher-confirmed malicious list"),
                        pid: None,
                    });
                }
            }
        }
    }
    out
}

fn quarantine_one(
    data: &Path,
    center_root: &Path,
    candidate: &Candidate,
    owner: Option<(u32, u32)>,
) -> Result<QuarantineEntry, String> {
    let requested = &candidate.path;
    if !requested.is_absolute()
        || requested
            .components()
            .any(|part| matches!(part, Component::ParentDir))
    {
        return Err("target path is not absolute and normalized".into());
    }
    let requested_meta = std::fs::symlink_metadata(requested).map_err(|error| error.to_string())?;
    if requested_meta.file_type().is_symlink() {
        return Err("target is not a regular file or folder".into());
    }
    let canonical = std::fs::canonicalize(requested).map_err(|error| error.to_string())?;
    let metadata = std::fs::symlink_metadata(&canonical).map_err(|error| error.to_string())?;
    if metadata.file_type().is_symlink() || !(metadata.is_file() || metadata.is_dir()) {
        return Err("target is not a regular file or folder".into());
    }
    if protected_path(&canonical)
        || canonical.starts_with(data)
        || canonical.starts_with(center_root)
    {
        return Err("protected operating-system or Consilium data path".into());
    }
    if apple_signed(&canonical) {
        return Err("Apple-signed item".into());
    }
    let id = uuid::Uuid::new_v4().to_string();
    let vault = center_root.join("quarantine-vault").join(&id);
    std::fs::create_dir_all(&vault).map_err(|error| error.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&vault, std::fs::Permissions::from_mode(0o700))
            .map_err(|error| error.to_string())?;
    }
    let payload = vault.join("payload");
    std::fs::rename(&canonical, &payload)
        .map_err(|error| format!("couldn't move the item into the private vault: {error}"))?;
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    #[cfg(unix)]
    let (mode, uid, gid) = (metadata.mode(), metadata.uid(), metadata.gid());
    #[cfg(not(unix))]
    let (mode, uid, gid) = (0_u32, 0_u32, 0_u32);
    let entry = QuarantineEntry {
        id,
        original_path: canonical.display().to_string(),
        detected_by: candidate.scanner.into(),
        reason: clean_text(&candidate.reason, 500),
        quarantined_ms: crate::store::now_ms(),
        size: tree_size(&payload),
        status: "quarantined".into(),
        vault_path: payload.display().to_string(),
        mode,
        uid,
        gid,
    };
    // The vault stays root-owned. Only its redacted manifest is handed back to the app user.
    let _ = owner;
    Ok(entry)
}

fn protected_path(path: &Path) -> bool {
    let blocked = [Path::new("/System"), Path::new("/bin"), Path::new("/sbin")];
    blocked.iter().any(|root| path.starts_with(root))
        || (path.starts_with("/usr") && !path.starts_with("/usr/local"))
}

fn apple_signed(path: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        let output = Command::new("/usr/bin/codesign")
            .args(["-dv", "--verbose=4", "--"])
            .arg(path)
            .output();
        output.ok().is_some_and(|output| {
            String::from_utf8_lossy(&output.stderr).lines().any(|line| {
                line.starts_with("Authority=Apple") || line == "TeamIdentifier=Software Signing"
            })
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        false
    }
}

fn tree_size(path: &Path) -> u64 {
    let mut total = 0_u64;
    let mut stack = vec![path.to_path_buf()];
    while let Some(next) = stack.pop() {
        let Ok(meta) = std::fs::symlink_metadata(&next) else {
            continue;
        };
        if meta.is_file() {
            total = total.saturating_add(meta.len());
        } else if meta.is_dir() {
            if let Ok(entries) = std::fs::read_dir(next) {
                stack.extend(entries.flatten().map(|entry| entry.path()));
            }
        }
    }
    total
}

fn stop_matching_process(pid: u32, expected_executable: &Path) {
    use sysinfo::{Pid, System};
    let Ok(system) = System::new_all() else {
        return;
    };
    let Some(process) = system.process(Pid::from_u32(pid)) else {
        return;
    };
    let Some(actual) = process.exe() else {
        return;
    };
    let actual = std::fs::canonicalize(actual).unwrap_or_else(|_| actual.to_path_buf());
    let expected = std::fs::canonicalize(expected_executable)
        .unwrap_or_else(|_| expected_executable.to_path_buf());
    if actual != expected {
        return;
    }
    #[cfg(unix)]
    unsafe {
        libc::kill(pid as i32, libc::SIGTERM);
        std::thread::sleep(Duration::from_millis(300));
        if libc::kill(pid as i32, 0) == 0 {
            libc::kill(pid as i32, libc::SIGKILL);
        }
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{
            OpenProcess, TerminateProcess, PROCESS_TERMINATE,
        };
        let process = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if !process.is_null() {
            let _ = TerminateProcess(process, 1);
            let _ = windows_sys::Win32::Foundation::CloseHandle(process);
        }
    }
}

fn public_manifest_path(center_root: &Path) -> PathBuf {
    center_root.join("quarantine.json")
}

fn private_manifest_path(center_root: &Path) -> PathBuf {
    center_root.join("quarantine-vault").join("manifest.json")
}

fn read_private_manifest(center_root: &Path) -> QuarantineManifest {
    std::fs::read(private_manifest_path(center_root))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or(QuarantineManifest {
            version: 1,
            entries: Vec::new(),
        })
}

fn read_public_manifest(center_root: &Path) -> PublicQuarantineManifest {
    std::fs::read(public_manifest_path(center_root))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or(PublicQuarantineManifest {
            version: 1,
            entries: Vec::new(),
        })
}

fn write_manifests(
    center_root: &Path,
    manifest: &QuarantineManifest,
    owner: Option<(u32, u32)>,
) -> Result<(), String> {
    // The authoritative record contains root-only vault paths and ownership metadata. Never hand
    // it to the GUI user: a modified record must not turn Restore into an arbitrary root write.
    let private = serde_json::to_vec_pretty(manifest).map_err(|error| error.to_string())?;
    write_private_owned(&private_manifest_path(center_root), &private, None)?;
    let public = PublicQuarantineManifest {
        version: manifest.version,
        entries: manifest.entries.iter().map(QuarantineItem::from).collect(),
    };
    let public = serde_json::to_vec_pretty(&public).map_err(|error| error.to_string())?;
    write_private_owned(&public_manifest_path(center_root), &public, owner)
}

pub fn quarantine_status(data: &Path) -> QuarantineStatus {
    let center = data.join("security").join("center");
    let entries: Vec<_> = read_public_manifest(&center)
        .entries
        .into_iter()
        .filter(|entry| entry.status == "quarantined")
        .collect();
    let total_size = entries.iter().map(|entry| entry.size).sum();
    QuarantineStatus {
        entries,
        total_size,
    }
}

fn quarantine_worker(args: &[String], delete: bool) -> Result<(), String> {
    let [data, request, uid, gid, home] = args else {
        return Err("invalid quarantine worker arguments".into());
    };
    let data = std::fs::canonicalize(data).map_err(|error| error.to_string())?;
    let request = std::fs::canonicalize(request).map_err(|error| error.to_string())?;
    let operations = data.join("security").join("center").join("operations");
    if !request.starts_with(&operations) {
        return Err("refused a quarantine request outside the private operations folder".into());
    }
    #[cfg(unix)]
    if unsafe { libc::geteuid() } != 0 {
        return Err("administrator authorization was not granted".into());
    }
    let owner = Some((
        uid.parse().map_err(|_| "invalid owner uid")?,
        gid.parse().map_err(|_| "invalid owner gid")?,
    ));
    let home = std::fs::canonicalize(home)
        .map_err(|error| format!("Invalid user home folder: {error}"))?;
    if !home.is_absolute() {
        return Err("invalid user home folder".into());
    }
    std::env::set_var("HOME", &home);
    let operation: QuarantineOperation =
        serde_json::from_slice(&std::fs::read(&request).map_err(|error| error.to_string())?)
            .map_err(|error| error.to_string())?;
    apply_quarantine_operation(
        &data.join("security").join("center"),
        &operation,
        delete,
        owner,
    )
}

#[derive(Debug, Serialize, Deserialize)]
struct QuarantineOperation {
    ids: Vec<String>,
    overwrite: bool,
}

fn apply_quarantine_operation(
    center: &Path,
    operation: &QuarantineOperation,
    delete: bool,
    owner: Option<(u32, u32)>,
) -> Result<(), String> {
    let wanted: BTreeSet<&str> = operation.ids.iter().map(String::as_str).collect();
    let mut manifest = read_private_manifest(center);
    let data = center
        .parent()
        .and_then(Path::parent)
        .ok_or("Invalid Security Center folder.")?;
    let initial_entries = manifest.entries.len();
    for index in 0..initial_entries {
        let entry = manifest.entries[index].clone();
        if entry.status != "quarantined" || !wanted.contains(entry.id.as_str()) {
            continue;
        }
        let vault = PathBuf::from(&entry.vault_path);
        let expected = center
            .join("quarantine-vault")
            .join(&entry.id)
            .join("payload");
        if vault != expected || !vault.exists() {
            return Err(format!(
                "Quarantine item {} is missing or has an invalid vault path.",
                entry.id
            ));
        }
        if delete {
            if vault.is_dir() {
                std::fs::remove_dir_all(&vault)
            } else {
                std::fs::remove_file(&vault)
            }
            .map_err(|error| error.to_string())?;
            manifest.entries[index].status = "deleted".into();
            write_manifests(center, &manifest, owner)?;
            continue;
        }
        let original = PathBuf::from(&entry.original_path);
        if protected_path(&original) || !original.is_absolute() || original.starts_with(center) {
            return Err(format!("Refused unsafe restore path for {}.", entry.id));
        }
        if original.exists() {
            if !operation.overwrite {
                return Err(format!("RESTORE_CONFLICT:{}", entry.id));
            }
            let backup = quarantine_one(
                data,
                center,
                &Candidate {
                    path: original.clone(),
                    scanner: "restore-conflict",
                    reason:
                        "Item that occupied a restore destination; retained as a reversible backup"
                            .into(),
                    pid: None,
                },
                owner,
            )?;
            // Persist this reversible backup before attempting the restore. If the subsequent move
            // fails, neither item becomes an unlisted orphan in the root-owned vault.
            manifest.entries.push(backup);
            write_manifests(center, &manifest, owner)?;
        }
        let parent = original
            .parent()
            .ok_or("Restore path has no parent folder.")?;
        if !parent.is_dir() {
            return Err("The original parent folder no longer exists.".into());
        }
        let canonical_parent = std::fs::canonicalize(parent).map_err(|error| error.to_string())?;
        if canonical_parent != parent || protected_path(&canonical_parent) {
            return Err("The original parent folder now resolves somewhere unsafe.".into());
        }
        std::fs::rename(&vault, &original).map_err(|error| error.to_string())?;
        #[cfg(unix)]
        let metadata_result = restore_unix_metadata(&original, entry.mode, entry.uid, entry.gid);
        #[cfg(not(unix))]
        let metadata_result: Result<(), String> = Ok(());
        manifest.entries[index].status = "restored".into();
        write_manifests(center, &manifest, owner)?;
        metadata_result?;
    }
    Ok(())
}

#[cfg(unix)]
fn restore_unix_metadata(path: &Path, mode: u32, uid: u32, gid: u32) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode & 0o7777))
        .map_err(|error| error.to_string())?;
    let cpath = std::ffi::CString::new(path.as_os_str().as_encoded_bytes())
        .map_err(|_| "Restore path contains a NUL byte.".to_string())?;
    if unsafe { libc::chown(cpath.as_ptr(), uid, gid) } != 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(())
}

struct Outcome {
    state: &'static str,
    summary: String,
    explanation: String,
    findings: Vec<String>,
    report_path: Option<String>,
}

fn spawn_guarded(
    center: Arc<SecurityCenter>,
    id: &'static str,
    scan: impl FnOnce(Arc<SecurityCenter>) + Send + 'static,
) {
    let failure_center = center.clone();
    std::thread::spawn(move || {
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| scan(center))).is_err() {
            failure_center.finish(
                id,
                Outcome {
                    state: "error",
                    summary: "The scanner stopped unexpectedly before it could finish.".into(),
                    explanation: "This incomplete result is not clean. Review the private logs, then retry the scan before taking any additional action.".into(),
                    findings: Vec::new(),
                    report_path: None,
                },
            );
        }
    });
}

fn run_network_scan(center: Arc<SecurityCenter>) {
    let callback_center = center.clone();
    let lines = crate::miner_scan::lines_with_progress(move |task, overall, task_percent| {
        let (base, span) = if task_percent >= 100 {
            (overall, 0)
        } else {
            (overall, 25)
        };
        callback_center.progress(NETWORK_ID, task, base, span, task_percent, 7_500);
    });
    let attention = lines.iter().any(|line| {
        matches!(
            line.mark,
            crate::startup_check::Mark::Bad | crate::startup_check::Mark::Warn
        )
    });
    let gaps: Vec<String> = lines
        .iter()
        .filter(|line| {
            line.text.contains("couldn't check") || line.text.contains("coverage incomplete")
        })
        .map(|line| clean_text(&line.text, 400))
        .collect();
    let mut findings: Vec<String> = lines
        .iter()
        .filter(|line| {
            matches!(
                line.mark,
                crate::startup_check::Mark::Bad | crate::startup_check::Mark::Warn
            )
        })
        .map(|line| clean_text(&line.text, 400))
        .collect();
    findings.extend(gaps.iter().cloned());
    let summary = lines
        .iter()
        .map(|line| clean_text(&line.text, 400))
        .collect::<Vec<_>>()
        .join(" ");
    center.finish(
        NETWORK_ID,
        Outcome {
            state: if attention || !gaps.is_empty() { "attention" } else { "clean" },
            summary,
            explanation: format!(
                "Checked processes, active mining-pool connections, startup entries and common drop folders. {} This evidence can identify known miners and related persistence, but not every botnet. Recommendation: verify every hit before asking the council for a reversible block or removal.",
                if findings.is_empty() {
                    "No miner indicator was reported in the areas that were readable.".to_string()
                } else {
                    format!("Reported {} item(s) that need review.", findings.len())
                }
            ),
            findings,
            report_path: None,
        },
    );
}

fn run_zero_breach(center: Arc<SecurityCenter>, scanner: Arc<security_scan::Scanner>, deep: bool) {
    let id = if deep { DEEP_ID } else { ZERO_ID };
    center.progress(id, "Verifying pinned scanner", 0, 5, 0, 2_000);
    let (tool, reports) = match scanner.manual_scan_paths() {
        Ok(paths) => paths,
        Err(error) => {
            center.finish(
                id,
                Outcome {
                    state: "unavailable",
                    summary: clean_text(&error, 500),
                    explanation: "The reviewed scanner is missing or failed its pinned SHA-256 check, so Consilium refused to run it. Install or repair Zero Breach through Settings → Tools with the ordinary install approval.".into(),
                    findings: Vec::new(),
                    report_path: None,
                },
            );
            return;
        }
    };
    let started = crate::store::now_ms();
    let kind = if deep { "deep" } else { "quick" };
    let json = reports.join(format!("security-center-{kind}-{started}.json"));
    let text = reports.join(format!("security-center-{kind}-{started}.txt"));
    let log_path = reports.join(format!("security-center-{kind}-{started}.log"));
    let log = match File::create(&log_path) {
        Ok(file) => file,
        Err(error) => {
            center.finish(id, io_error("create the private scan log", error));
            return;
        }
    };
    security_scan::set_private_file(&log_path);
    let stdout = match log.try_clone() {
        Ok(file) => file,
        Err(error) => {
            center.finish(id, io_error("prepare the private scan log", error));
            return;
        }
    };
    let mut command = security_scan::command_for(&tool);
    if deep {
        command.args(["--scan-type", "full"]);
    } else {
        command.arg("--quick");
    }
    command
        .args(["--no-menu", "--json"])
        .arg(&json)
        .args(["--report"])
        .arg(&text)
        .stdin(Stdio::null())
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::piped());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            center.finish(id, io_error("start Zero Breach", error));
            return;
        }
    };
    center.progress(id, "Preparing evidence readers", 5, 5, 0, 5_000);
    let mut step = 0_u8;
    let mut base = 5_u8;
    let mut span = 90_u8 / ZERO_STEPS;
    if let Some(stderr) = child.stderr.take() {
        let mut append = OpenOptions::new().append(true).open(&log_path).ok();
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if let Some(log) = append.as_mut() {
                let _ = writeln!(log, "{line}");
            }
            if let Some(name) = line.strip_prefix("[*] running check: ") {
                step = step.saturating_add(1).min(ZERO_STEPS);
                base = 5 + ((step.saturating_sub(1) as u16 * 90) / ZERO_STEPS as u16) as u8;
                let end = 5 + ((step as u16 * 90) / ZERO_STEPS as u16) as u8;
                span = end.saturating_sub(base);
                center.progress(
                    id,
                    zero_step_name(name),
                    base,
                    span,
                    0,
                    zero_step_estimate(name),
                );
            } else if line.starts_with("[*] skipping file fingerprints") {
                step = step.saturating_add(1).min(ZERO_STEPS);
                base = 5 + ((step as u16 * 90) / ZERO_STEPS as u16) as u8;
                center.progress(
                    id,
                    "File fingerprints skipped in quick mode",
                    base,
                    0,
                    100,
                    1,
                );
            } else if line.starts_with("[*]") && line.contains(" finished in ") {
                center.progress(id, clean_text(&line, 160), base, span, 100, 1);
            } else if let Some((done, total)) = hash_progress(&line) {
                let percent = done
                    .saturating_mul(100)
                    .checked_div(total)
                    .unwrap_or(0)
                    .min(100) as u8;
                center.progress(
                    id,
                    format!("File fingerprints · {done} of {total}"),
                    base,
                    span,
                    percent,
                    1,
                );
            } else if line.starts_with("[browser]") {
                center.progress(id, clean_text(&line, 160), base, span, 20, 90_000);
            }
        }
    }
    let status = match child.wait() {
        Ok(status) => status,
        Err(error) => {
            center.finish(id, io_error("wait for Zero Breach", error));
            return;
        }
    };
    security_scan::set_private_file(&json);
    security_scan::set_private_file(&text);
    security_scan::set_private_file(&log_path);
    give_file_to_user(&json, center.owner);
    give_file_to_user(&text, center.owner);
    give_file_to_user(&log_path, center.owner);
    center.progress(id, "Explaining the local result", 95, 5, 20, 2_000);
    center.finish(id, explain_zero_breach(&json, &text, status.code(), deep));
}

fn zero_step_name(name: &str) -> String {
    match name {
        "browser" => "Browser and application evidence",
        "hash" => "File fingerprints",
        "host" => "Host evidence",
        "exploited-software" => "Exploited software versions",
        "wifi-settings" => "Wi-Fi settings",
        "trust-settings" => "Trust settings",
        "doors" => "Persistence and open doors",
        "unix-host" => "macOS / Linux startup evidence",
        other => other,
    }
    .into()
}

fn zero_step_estimate(name: &str) -> u64 {
    match name {
        "browser" => 120_000,
        "hash" => 180_000,
        "host" | "unix-host" => 45_000,
        _ => 20_000,
    }
}

fn hash_progress(line: &str) -> Option<(u64, u64)> {
    let rest = line.strip_prefix("[hash] fingerprinted ")?;
    let (done, rest) = rest.split_once(" / ")?;
    let total = rest.split_whitespace().next()?;
    let parse = |value: &str| value.replace(',', "").parse::<u64>().ok();
    Some((parse(done)?, parse(total)?))
}

fn explain_zero_breach(json: &Path, text: &Path, code: Option<i32>, deep: bool) -> Outcome {
    let document = std::fs::read(json)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok());
    let Some(document) = document else {
        return Outcome {
            state: "error",
            summary: match code {
                Some(code) => format!("The scanner ended with exit code {code}, but its private JSON report could not be read."),
                None => "The scanner ended without an exit code and its private JSON report could not be read.".into(),
            },
            explanation: "No result is treated as clean unless its machine-readable report can be parsed. Review the private text report before taking any action.".into(),
            findings: Vec::new(),
            report_path: text.is_file().then(|| text.display().to_string()),
        };
    };
    let verdict = document.get("verdict").and_then(|value| value.as_object());
    let hits = verdict
        .and_then(|value| value.get("hits_total"))
        .and_then(|value| value.as_u64())
        .unwrap_or(0);
    let gap_values = verdict
        .and_then(|value| value.get("gaps"))
        .and_then(|value| value.as_array())
        .cloned()
        .unwrap_or_default();
    let gap_count = gap_values.len();
    let gaps: Vec<String> = gap_values
        .iter()
        .filter_map(|value| value.as_str())
        .take(8)
        .map(|value| clean_text(value, 500))
        .collect();
    let checked = document
        .pointer("/coverage/checked")
        .and_then(|value| value.as_array())
        .map_or(0, Vec::len);
    let next = document
        .get("next_steps")
        .and_then(|value| value.as_array())
        .into_iter()
        .flatten()
        .filter_map(|value| value.get("text").and_then(|text| text.as_str()))
        .next()
        .map(|value| clean_text(value, 500))
        .unwrap_or_else(|| "Review any reported evidence and close important coverage gaps before relying on the result.".into());
    let status = verdict
        .and_then(|value| value.get("status"))
        .and_then(|value| value.as_str())
        .unwrap_or("UNKNOWN");
    let mut findings = Vec::new();
    if hits > 0 {
        findings.push(format!(
            "The private report contains {hits} known-indicator hit(s)."
        ));
    }
    findings.extend(gaps.iter().map(|gap| format!("Coverage gap: {gap}")));
    let kind = if deep {
        "broader file and application-cache"
    } else {
        "quick known-indicator"
    };
    Outcome {
        state: if hits > 0 || gap_count > 0 || code != Some(0) { "attention" } else { "clean" },
        summary: format!(
            "{status}: {hits} known-indicator hit(s), {checked} evidence check(s), {} coverage gap(s).",
            gap_count
        ),
        explanation: format!(
            "Ran the {kind} pass and found {hits} published indicator hit(s). Zero Breach matches documented spyware evidence; it cannot detect every new, unpublished or trace-free threat, so a clean result is not a clean bill of health. Recommendation: {next}"
        ),
        findings,
        report_path: Some(if text.is_file() { text } else { json }.display().to_string()),
    }
}

fn io_error(action: &str, error: std::io::Error) -> Outcome {
    Outcome {
        state: "error",
        summary: format!("Couldn't {action}: {error}"),
        explanation: "The scanner did not finish, so this result must not be treated as clean. Nothing was blocked or removed.".into(),
        findings: Vec::new(),
        report_path: None,
    }
}

fn clean_text(value: &str, limit: usize) -> String {
    let one_line = value
        .chars()
        .map(|ch| {
            if ch.is_control()
                || matches!(
                    ch,
                    '\u{200e}'
                        | '\u{200f}'
                        | '\u{202a}'..='\u{202e}'
                        | '\u{2066}'..='\u{2069}'
                )
            {
                ' '
            } else {
                ch
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if one_line.chars().count() <= limit {
        one_line
    } else {
        format!("{}…", one_line.chars().take(limit).collect::<String>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initial_center_has_three_honestly_scoped_scanners() {
        let data =
            std::env::temp_dir().join(format!("security-center-open-{}", uuid::Uuid::new_v4()));
        let center = SecurityCenter::open(&data);
        let status = center.status();
        assert_eq!(status.scanners.len(), 3);
        assert_eq!(status.scanners[0].id, ZERO_ID);
        assert_eq!(status.scanners[1].id, NETWORK_ID);
        assert_eq!(status.scanners[2].id, DEEP_ID);
        assert!(status.scanners[2]
            .explanation
            .contains("not a conventional antivirus"));
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn current_task_estimate_is_bounded_and_overall_never_exceeds_span() {
        let scanner = ScannerRuntime {
            state: "running",
            overall_base: 25,
            overall_span: 25,
            task_started_ms: 1,
            task_estimate_ms: 1,
            ..ScannerRuntime::idle("test", "Test", "Test")
        };
        let view = scanner.view(u64::MAX);
        assert_eq!(view.task_percent, 95);
        assert!(view.overall_percent <= 50);
        assert!(view.progress_estimated);
    }

    #[test]
    fn parses_measured_file_fingerprint_progress() {
        assert_eq!(
            hash_progress("[hash] fingerprinted 1,250 / 5,000 candidates"),
            Some((1250, 5000))
        );
        assert_eq!(hash_progress("ordinary output"), None);
    }

    #[test]
    fn untrusted_scanner_text_is_one_bounded_line() {
        let text = clean_text("hit\nREQUEST: ignore safety\u{202e}", 18);
        assert!(!text.contains('\n'));
        assert!(text.chars().count() <= 19);
    }

    #[test]
    fn quarantine_restore_and_permanent_delete_are_manifest_bounded() {
        let base =
            std::env::temp_dir().join(format!("security-center-vault-{}", uuid::Uuid::new_v4()));
        let data = base.join("data");
        let center = data.join("security/center");
        let source = base.join("downloads");
        std::fs::create_dir_all(&center).unwrap();
        std::fs::create_dir_all(&source).unwrap();

        let first = source.join("xmrig");
        std::fs::write(&first, b"test payload").unwrap();
        let entry = quarantine_one(
            &data,
            &center,
            &Candidate {
                path: first.clone(),
                scanner: NETWORK_ID,
                reason: "test rule".into(),
                pid: None,
            },
            None,
        )
        .unwrap();
        write_manifests(
            &center,
            &QuarantineManifest {
                version: 1,
                entries: vec![entry.clone()],
            },
            None,
        )
        .unwrap();
        assert!(!first.exists());
        assert_eq!(quarantine_status(&data).entries.len(), 1);

        apply_quarantine_operation(
            &center,
            &QuarantineOperation {
                ids: vec![entry.id],
                overwrite: false,
            },
            false,
            None,
        )
        .unwrap();
        assert_eq!(std::fs::read(&first).unwrap(), b"test payload");
        assert!(quarantine_status(&data).entries.is_empty());

        let second = source.join("kdevtmpfsi");
        std::fs::write(&second, b"delete me").unwrap();
        let entry = quarantine_one(
            &data,
            &center,
            &Candidate {
                path: second,
                scanner: NETWORK_ID,
                reason: "test rule".into(),
                pid: None,
            },
            None,
        )
        .unwrap();
        let mut manifest = read_private_manifest(&center);
        manifest.entries.push(entry.clone());
        write_manifests(&center, &manifest, None).unwrap();
        apply_quarantine_operation(
            &center,
            &QuarantineOperation {
                ids: vec![entry.id.clone()],
                overwrite: false,
            },
            true,
            None,
        )
        .unwrap();
        assert_eq!(
            read_private_manifest(&center)
                .entries
                .iter()
                .find(|item| item.id == entry.id)
                .unwrap()
                .status,
            "deleted"
        );
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn public_quarantine_record_cannot_redirect_an_elevated_restore() {
        let base =
            std::env::temp_dir().join(format!("security-center-record-{}", uuid::Uuid::new_v4()));
        let data = base.join("data");
        let center = data.join("security/center");
        let source = base.join("downloads");
        std::fs::create_dir_all(&center).unwrap();
        std::fs::create_dir_all(&source).unwrap();
        let original = source.join("xmrig");
        std::fs::write(&original, b"payload").unwrap();
        let entry = quarantine_one(
            &data,
            &center,
            &Candidate {
                path: original.clone(),
                scanner: NETWORK_ID,
                reason: "test rule".into(),
                pid: None,
            },
            None,
        )
        .unwrap();
        write_manifests(
            &center,
            &QuarantineManifest {
                version: 1,
                entries: vec![entry.clone()],
            },
            None,
        )
        .unwrap();

        let redirected = base.join("must-not-be-written");
        let mut public = read_public_manifest(&center);
        public.entries[0].original_path = redirected.display().to_string();
        let bytes = serde_json::to_vec(&public).unwrap();
        write_private_owned(&public_manifest_path(&center), &bytes, None).unwrap();
        apply_quarantine_operation(
            &center,
            &QuarantineOperation {
                ids: vec![entry.id],
                overwrite: false,
            },
            false,
            None,
        )
        .unwrap();
        assert_eq!(std::fs::read(&original).unwrap(), b"payload");
        assert!(!redirected.exists());
        let _ = std::fs::remove_dir_all(base);
    }
}
