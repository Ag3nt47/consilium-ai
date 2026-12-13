//! User-started PC Security checks and reversible remediation.
//!
//! The window starts one short-lived elevated worker through the operating system's visible
//! authorization prompt. That worker runs all three scanners concurrently, then quarantines only
//! artifacts selected by the scanners' own high-confidence rules. It never gives an AI authority
//! to choose a target, never stores a credential, and exits as soon as the scan/remediation pass
//! finishes. Quarantine has a manifest and explicit restore/permanent-delete operations.

use crate::security_scan;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap};
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const ZERO_ID: &str = "zero-breach";
const NETWORK_ID: &str = "crypto-bot-network";
const DEEP_ID: &str = "deep-malware";
const ZERO_STEPS: u8 = 8;
#[cfg(not(windows))]
const APP_ID: &str = "io.github.ag3nt47.consilium";

#[cfg(windows)]
fn windows_known_folder_path(id: &windows_sys::core::GUID) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::SHGetKnownFolderPath;

    let mut raw = std::ptr::null_mut();
    let result = unsafe { SHGetKnownFolderPath(id, 0, std::ptr::null_mut(), &mut raw) };
    if result < 0 || raw.is_null() {
        return None;
    }
    let mut len = 0;
    while unsafe { *raw.add(len) } != 0 {
        len += 1;
    }
    let path = PathBuf::from(std::ffi::OsString::from_wide(unsafe {
        std::slice::from_raw_parts(raw, len)
    }));
    unsafe { CoTaskMemFree(raw.cast()) };
    Some(path)
}

#[cfg(windows)]
fn windows_system_directory() -> PathBuf {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

    let mut buffer = vec![0_u16; 32_768];
    let len = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if len == 0 || len >= buffer.len() {
        PathBuf::from(r"C:\Windows\System32")
    } else {
        PathBuf::from(std::ffi::OsString::from_wide(&buffer[..len]))
    }
}

fn system_center_root() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        return PathBuf::from("/Library/Application Support")
            .join(APP_ID)
            .join("SecurityCenter");
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Shell::FOLDERID_ProgramData;
        return windows_known_folder_path(&FOLDERID_ProgramData)
            .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"))
            .join("Consilium")
            .join("SecurityCenter");
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        return PathBuf::from("/var/lib")
            .join(APP_ID)
            .join("security-center");
    }
    #[allow(unreachable_code)]
    PathBuf::from("Consilium-SecurityCenter")
}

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
    data: PathBuf,
    /// Administrator-owned state.  The GUI may read the public status and manifest files, but it
    /// never creates this directory and the privileged worker never follows a path beneath the
    /// user-owned app-data directory for authoritative state.
    root: PathBuf,
    candidates: Mutex<Vec<Candidate>>,
    network_candidates: Mutex<Vec<crate::miner_scan::NetworkBlockCandidate>>,
}

impl SecurityCenter {
    pub fn open(data: &Path) -> Arc<Self> {
        Arc::new(Self {
            runtime: Mutex::new(Runtime::default()),
            external_path: Mutex::new(None),
            persist_path: None,
            data: data.to_path_buf(),
            root: system_center_root(),
            candidates: Mutex::new(Vec::new()),
            network_candidates: Mutex::new(Vec::new()),
        })
    }

    fn worker(data: PathBuf, root: PathBuf, status: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            runtime: Mutex::new(Runtime::default()),
            external_path: Mutex::new(None),
            persist_path: Some(status),
            data,
            root,
            candidates: Mutex::new(Vec::new()),
            network_candidates: Mutex::new(Vec::new()),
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
        // Availability is checked before asking for authorization.  The privileged worker opens,
        // verifies and stages these bytes again; it never executes this user-writable path.
        let (_tool, _reports) = zero_breach.manual_scan_paths()?;
        let run_id = uuid::Uuid::new_v4().to_string();
        let status_path = self.root.join("runs").join(&run_id).join("status.json");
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
        *self.runtime.lock().unwrap_or_else(|p| p.into_inner()) = pending;
        *self.external_path.lock().unwrap_or_else(|p| p.into_inner()) = Some(status_path.clone());

        let launch = worker_args(&self.data, &run_id)?;
        let mut child = match launch_elevated(&launch) {
            Ok(child) => child,
            Err(error) => {
                self.mark_worker_failure();
                return Err(error);
            }
        };
        let monitor = self.clone();
        std::thread::spawn(move || {
            let result = child.wait();
            let failed = match result {
                Ok(status) => !status.success(),
                Err(_) => true,
            };
            if failed {
                monitor.mark_worker_failure();
            }
        });
        Ok(self.status())
    }

    pub fn quarantine(&self) -> QuarantineStatus {
        quarantine_status(&self.root)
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

    pub fn unblock_network(&self, ids: Vec<String>) -> Result<QuarantineStatus, String> {
        if self.status().running {
            return Err(
                "Wait for the active security scan to finish before changing protection.".into(),
            );
        }
        if ids.is_empty()
            || ids.len() > 200
            || ids.iter().any(|id| uuid::Uuid::parse_str(id).is_err())
        {
            return Err("Choose between 1 and 200 valid network blocks.".into());
        }
        let launch = operation_worker_args("unblock", &self.data, &ids, false)?;
        let status = launch_elevated(&launch)?
            .wait()
            .map_err(|error| error.to_string())?;
        if !status.success() {
            return Err("Undoing the selected network blocks was cancelled or failed.".into());
        }
        Ok(quarantine_status(&self.root))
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
        if !delete && !overwrite {
            let wanted: BTreeSet<&str> = ids.iter().map(String::as_str).collect();
            let conflicts: Vec<_> = read_public_manifest(&self.root)
                .entries
                .into_iter()
                .filter(|entry| {
                    entry.status == "quarantined"
                        && wanted.contains(entry.id.as_str())
                        && Path::new(&entry.original_path).exists()
                })
                .map(|entry| entry.original_path)
                .collect();
            if !conflicts.is_empty() {
                return Err(format!("RESTORE_CONFLICTS:{}", conflicts.join("\n")));
            }
        }
        // Only UUIDs and a boolean cross the privilege boundary.  The root-owned manifest is the
        // sole authority for payload and destination paths.
        let launch = operation_worker_args(
            if delete { "delete" } else { "restore" },
            &self.data,
            &ids,
            overwrite,
        )?;
        let result = launch_elevated(&launch)?
            .wait()
            .map_err(|error| error.to_string());
        let status = result?;
        if !status.success() {
            return Err(if delete {
                "Permanent deletion was cancelled or failed. No unselected item was touched.".into()
            } else {
                "Restore was cancelled, a destination already exists, or the operation failed."
                    .into()
            });
        }
        Ok(quarantine_status(&self.root))
    }

    /// Worker-only entry point after the native authorization boundary has been crossed.
    fn start_local(
        self: &Arc<Self>,
        zero_breach: PathBuf,
        reports: PathBuf,
        home: PathBuf,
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

        let quick_tool = zero_breach.clone();
        let quick_reports = reports.clone();
        let quick_home = home.clone();
        spawn_guarded(self.clone(), ZERO_ID, move |center| {
            run_zero_breach(center, quick_tool, quick_reports, quick_home, false)
        });

        spawn_guarded(self.clone(), NETWORK_ID, run_network_scan);

        spawn_guarded(self.clone(), DEEP_ID, move |center| {
            run_zero_breach(center, zero_breach, reports, home, true)
        });
        self.persist();
        Ok(self.status())
    }

    fn persist(&self) {
        let Some(path) = self.persist_path.as_ref() else {
            return;
        };
        let _ = write_status(path, &self.memory_status());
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
        if !outcome.candidates.is_empty() {
            self.candidates
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .extend(outcome.candidates.iter().cloned());
        }
        if !outcome.network_candidates.is_empty() {
            self.network_candidates
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .extend(outcome.network_candidates.iter().cloned());
        }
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

    fn take_candidates(
        &self,
    ) -> (
        Vec<Candidate>,
        Vec<crate::miner_scan::NetworkBlockCandidate>,
    ) {
        let files = std::mem::take(
            &mut *self
                .candidates
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
        );
        let network = std::mem::take(
            &mut *self
                .network_candidates
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
        );
        (files, network)
    }

    fn remediation_finished(&self, notes: &HashMap<&'static str, Vec<String>>) {
        let mut runtime = self.runtime.lock().unwrap_or_else(|p| p.into_inner());
        for scanner in &mut runtime.scanners {
            if let Some(items) = notes.get(scanner.id) {
                if !items.is_empty() {
                    let applied = items
                        .iter()
                        .filter(|item| {
                            item.starts_with("Quarantined ")
                                || item.starts_with("Disabled startup item ")
                        })
                        .count();
                    if applied > 0 {
                        scanner.summary.push_str(&format!(
                            " Applied {applied} reversible protection action(s); quarantined files and disabled startup items remain restorable."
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

    fn mark_worker_failure(&self) {
        // A cancelled authorization prompt may mean the root-owned status file was never created.
        // Fall back to the in-memory pending state and stop preferring any partial external file.
        *self.external_path.lock().unwrap_or_else(|p| p.into_inner()) = None;
        let mut runtime = self.runtime.lock().unwrap_or_else(|p| p.into_inner());
        if !runtime.running {
            return;
        }
        let waiting = runtime
            .scanners
            .iter()
            .all(|scanner| scanner.current_task == "Waiting for administrator authorization");
        runtime.running = false;
        runtime.finished_ms = crate::store::now_ms();
        for scanner in &mut runtime.scanners {
            scanner.state = "error";
            scanner.overall_base = 0;
            scanner.overall_span = 0;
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
                "Review the scanner result and protection list. An incomplete worker outcome is never treated as clean.".into()
            };
        }
    }
}

#[derive(Debug)]
struct WorkerLaunch {
    #[cfg(not(windows))]
    executable: PathBuf,
    args: Vec<String>,
    identity: String,
}

fn worker_args(data: &Path, run_id: &str) -> Result<WorkerLaunch, String> {
    user_launch("scan", data, std::iter::once(run_id.to_string()).collect())
}

fn operation_worker_args(
    operation: &str,
    data: &Path,
    ids: &[String],
    overwrite: bool,
) -> Result<WorkerLaunch, String> {
    let mut extra = Vec::with_capacity(ids.len() + 1);
    extra.push(
        if overwrite {
            "overwrite"
        } else {
            "no-overwrite"
        }
        .into(),
    );
    extra.extend(ids.iter().cloned());
    user_launch(operation, data, extra)
}

fn user_launch(operation: &str, data: &Path, extra: Vec<String>) -> Result<WorkerLaunch, String> {
    #[cfg(not(windows))]
    let executable = std::env::current_exe()
        .map_err(|error| format!("Couldn't locate the Consilium security worker: {error}"))?;
    #[cfg(unix)]
    let (uid, gid) = unsafe { (libc::getuid(), libc::getgid()) };
    #[cfg(not(unix))]
    let (uid, gid) = (0_u32, 0_u32);
    let home = dirs::home_dir().ok_or("Couldn't locate the current user's home folder.")?;
    // Bind the later privileged process to this already-running Consilium process. On macOS the
    // kernel-provided code-directory hash survives path replacement, so swapping the app binary
    // while the native authorization dialog is open cannot turn this prompt into arbitrary root
    // execution. Other platforms at least pin the executable bytes present when the prompt opens.
    let identity = running_worker_identity()?;
    let mut args = vec![
        "--security-center-worker".into(),
        operation.into(),
        data.display().to_string(),
        uid.to_string(),
        gid.to_string(),
        home.display().to_string(),
        identity.clone(),
    ];
    args.extend(extra);
    Ok(WorkerLaunch {
        #[cfg(not(windows))]
        executable,
        args,
        identity,
    })
}

#[cfg(unix)]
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

fn launch_elevated(launch: &WorkerLaunch) -> Result<Child, String> {
    #[cfg(target_os = "macos")]
    {
        // The per-user app path can be replaced while the password dialog is open. A protected
        // system shell copies the exact bytes it opens into a root-only directory, verifies them
        // against the kernel identity of this already-running process, and only then executes
        // them. A replacement binary never receives administrator privileges and cannot skip the
        // second identity check inside `worker_main`.
        let workers = system_center_root().join("workers");
        let stage = workers.join(uuid::Uuid::new_v4().to_string());
        let staged = stage.join("consilium");
        let args = launch
            .args
            .iter()
            .map(|value| shell_quote(value))
            .collect::<Vec<_>>()
            .join(" ");
        let command = format!(
            "/bin/mkdir -p {workers} || exit 1; /usr/sbin/chown root:wheel {workers} || exit 1; \
             /bin/chmod 700 {workers} || exit 1; /bin/mkdir {stage} || exit 1; \
             cleanup() {{ /bin/rm -rf {stage}; }}; trap cleanup EXIT; \
             /bin/chmod 700 {stage} || exit 1; exec 3< {source} || exit 1; \
             /bin/cat <&3 > {staged} || exit 1; /bin/chmod 700 {staged} || exit 1; \
             case {expected} in mac-cdhash:*) \
               actual=mac-cdhash:$('/usr/bin/codesign' -dvvv -- {staged} 2>&1 | \
                 /usr/bin/awk -F= '/^CDHash=/{{print $2; exit}}');; \
               *) actual=sha256:$('/usr/bin/shasum' -a 256 -- {staged} | \
                 /usr/bin/awk '{{print $1}}');; esac; \
             if [ \"$actual\" != {expected} ]; then /bin/rm -rf {stage}; exit 1; fi; \
             status=0; {staged} {args} || status=$?; /bin/rm -rf {stage}; exit $status",
            workers = shell_quote(&workers.display().to_string()),
            stage = shell_quote(&stage.display().to_string()),
            source = shell_quote(&launch.executable.display().to_string()),
            staged = shell_quote(&staged.display().to_string()),
            expected = shell_quote(&launch.identity),
        );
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
        use base64::engine::general_purpose::STANDARD;
        use base64::Engine as _;
        use std::os::windows::process::CommandExt;

        // Keep the executable open from process startup, copy those pinned bytes to a one-use
        // untrusted source, then let fixed system PowerShell copy and verify them inside SYSTEM's
        // protected profile. The verified destination cannot be swapped before it runs.
        let source = copy_pinned_windows_worker()?;
        let system = windows_system_directory();
        let powershell = system.join("WindowsPowerShell/v1.0/powershell.exe");
        let windows = system.parent().unwrap_or_else(|| Path::new(r"C:\Windows"));
        let root = windows.join(
            "System32/config/systemprofile/AppData/Local/Consilium/SecurityWorkers",
        );
        let stage = root.join(uuid::Uuid::new_v4().to_string());
        let staged = stage.join("consilium-security-worker.exe");
        let worker_args = launch
            .args
            .iter()
            .map(|arg| powershell_quote(arg))
            .collect::<Vec<_>>()
            .join(",");
        let expected = launch
            .identity
            .strip_prefix("sha256:")
            .ok_or("invalid Windows worker identity")?;
        let elevated = format!(
            "$ErrorActionPreference='Stop';$source={source};$root={root};$stage={stage};\
             $worker={worker};$expected={expected};$code=1;\
             New-Item -ItemType Directory -Path $root -Force|Out-Null;\
             New-Item -ItemType Directory -Path $stage|Out-Null;try{{\
             $sourceStream=[IO.File]::Open($source,[IO.FileMode]::Open,[IO.FileAccess]::Read,[IO.FileShare]::Read);\
             try{{$output=[IO.File]::Open($worker,[IO.FileMode]::CreateNew,[IO.FileAccess]::Write,[IO.FileShare]::None);\
             try{{$sourceStream.CopyTo($output);$output.Flush($true)}}finally{{$output.Dispose()}}}}finally{{$sourceStream.Dispose()}};\
             if((Get-FileHash -LiteralPath $worker -Algorithm SHA256).Hash.ToLowerInvariant()-ne $expected)\
             {{throw 'Consilium changed before protected staging'}};$workerArgs=@({worker_args});\
             & $worker @workerArgs;$code=$LASTEXITCODE}}finally{{\
             Remove-Item -LiteralPath $stage -Recurse -Force -ErrorAction SilentlyContinue;\
             [IO.File]::Delete($source)}};exit $code",
            source = powershell_quote(&source.display().to_string()),
            root = powershell_quote(&root.display().to_string()),
            stage = powershell_quote(&stage.display().to_string()),
            worker = powershell_quote(&staged.display().to_string()),
            expected = powershell_quote(expected),
        );
        let encoded = STANDARD.encode(
            elevated
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>(),
        );
        let inner_args = format!("-NoProfile -NonInteractive -EncodedCommand {encoded}");
        let script = format!(
            "try {{$p=Start-Process -FilePath {} -ArgumentList {} -Verb RunAs -Wait -PassThru;exit $p.ExitCode}}finally{{[IO.File]::Delete({})}}",
            powershell_quote(&powershell.display().to_string()),
            powershell_quote(&inner_args),
            powershell_quote(&source.display().to_string()),
        );
        let child = Command::new(powershell)
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .creation_flags(0x0800_0000)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        if child.is_err() {
            let _ = std::fs::remove_file(&source);
        }
        return child
            .map_err(|error| format!("Couldn't open the Windows administrator prompt: {error}"));
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let workers = system_center_root().join("workers");
        let stage = workers.join(uuid::Uuid::new_v4().to_string());
        let staged = stage.join("consilium");
        let args = launch
            .args
            .iter()
            .map(|value| shell_quote(value))
            .collect::<Vec<_>>()
            .join(" ");
        let command = format!(
            "/bin/mkdir -p {workers} || exit 1; /bin/chown root:root {workers} || exit 1; \
             /bin/chmod 700 {workers} || exit 1; /bin/mkdir {stage} || exit 1; \
             cleanup() {{ /bin/rm -rf {stage}; }}; trap cleanup EXIT; \
             /bin/chmod 700 {stage} || exit 1; exec 3< {source} || exit 1; \
             /bin/cat <&3 > {staged} || exit 1; /bin/chmod 700 {staged} || exit 1; \
             actual=sha256:$('/usr/bin/sha256sum' {staged} | /usr/bin/awk '{{print $1}}'); \
             if [ \"$actual\" != {expected} ]; then /bin/rm -rf {stage}; exit 1; fi; \
             status=0; {staged} {args} || status=$?; /bin/rm -rf {stage}; exit $status",
            workers = shell_quote(&workers.display().to_string()),
            stage = shell_quote(&stage.display().to_string()),
            source = shell_quote(&launch.executable.display().to_string()),
            staged = shell_quote(&staged.display().to_string()),
            expected = shell_quote(&launch.identity),
        );
        return Command::new("pkexec")
            .args(["/bin/sh", "-c", &command])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| format!("Couldn't open the administrator prompt: {error}"));
    }
    #[allow(unreachable_code)]
    Err("Administrator authorization isn't supported on this platform.".into())
}

fn ensure_elevated() -> Result<(), String> {
    #[cfg(unix)]
    {
        if unsafe { libc::geteuid() } != 0 {
            return Err("administrator authorization was not granted".into());
        }
        return Ok(());
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::Security::{
            GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
        };
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
        let mut token = std::ptr::null_mut();
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
            return Err("couldn't verify administrator authorization".into());
        }
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut returned = 0_u32;
        let ok = unsafe {
            GetTokenInformation(
                token,
                TokenElevation,
                &mut elevation as *mut _ as *mut std::ffi::c_void,
                std::mem::size_of::<TOKEN_ELEVATION>() as u32,
                &mut returned,
            )
        };
        unsafe { CloseHandle(token) };
        if ok == 0 || elevation.TokenIsElevated == 0 {
            return Err("administrator authorization was not granted".into());
        }
        return Ok(());
    }
    #[allow(unreachable_code)]
    Err("administrator authorization isn't supported on this platform".into())
}

fn hex_bytes(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

#[cfg(target_os = "macos")]
fn running_worker_identity() -> Result<String, String> {
    // CS_OPS_CDHASH asks the kernel for the code-directory hash of the image which is actually
    // executing, rather than re-reading the replaceable path returned by current_exe().
    const CS_OPS_CDHASH: libc::c_uint = 5;
    const CDHASH_LEN: usize = 20;
    extern "C" {
        fn csops(
            pid: libc::pid_t,
            ops: libc::c_uint,
            useraddr: *mut libc::c_void,
            usersize: libc::size_t,
        ) -> libc::c_int;
    }
    let mut cdhash = [0_u8; CDHASH_LEN];
    let result = unsafe {
        csops(
            libc::getpid(),
            CS_OPS_CDHASH,
            cdhash.as_mut_ptr().cast(),
            cdhash.len(),
        )
    };
    if result == 0 && cdhash.iter().any(|byte| *byte != 0) {
        return Ok(format!("mac-cdhash:{}", hex_bytes(&cdhash)));
    }
    // Cargo's unsigned test/dev executables can return ENOEXEC here. Release builds are signed and
    // use the kernel identity above; retain a path-swap check for unsigned local development.
    file_worker_identity()
}

fn digest_reader(reader: &mut (impl Read + Seek)) -> Result<String, String> {
    reader
        .seek(SeekFrom::Start(0))
        .map_err(|error| format!("Couldn't rewind the Consilium security worker: {error}"))?;
    let mut digest = Sha256::new();
    let mut buffer = [0_u8; 1024 * 1024];
    loop {
        let read = reader.read(&mut buffer).map_err(|error| {
            format!("Couldn't fingerprint the Consilium security worker: {error}")
        })?;
        if read == 0 {
            break;
        }
        digest.update(&buffer[..read]);
    }
    reader
        .seek(SeekFrom::Start(0))
        .map_err(|error| format!("Couldn't rewind the Consilium security worker: {error}"))?;
    Ok(hex_bytes(&digest.finalize()))
}

#[cfg(windows)]
static PINNED_WINDOWS_WORKER: std::sync::OnceLock<Mutex<File>> = std::sync::OnceLock::new();

/// Pins the executable before webview or asynchronous app code starts. Windows otherwise lets a
/// same-user process replace a per-user installation path while this process keeps running.
#[cfg(windows)]
pub(crate) fn pin_worker_executable() -> Result<(), String> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;

    if PINNED_WINDOWS_WORKER.get().is_some() {
        return Ok(());
    }
    let executable = std::env::current_exe()
        .map_err(|error| format!("Couldn't locate the Consilium security worker: {error}"))?;
    let file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(executable)
        .map_err(|error| format!("Couldn't pin the Consilium security worker: {error}"))?;
    PINNED_WINDOWS_WORKER
        .set(Mutex::new(file))
        .map_err(|_| "Consilium's security worker was already pinned".to_string())
}

#[cfg(windows)]
fn copy_pinned_windows_worker() -> Result<PathBuf, String> {
    pin_worker_executable()?;
    let path = std::env::temp_dir().join(format!(
        "consilium-security-source-{}.exe",
        uuid::Uuid::new_v4()
    ));
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|error| format!("Couldn't stage the pinned security worker: {error}"))?;
    let mut pinned = PINNED_WINDOWS_WORKER
        .get()
        .ok_or("Consilium's security worker is not pinned")?
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    pinned
        .seek(SeekFrom::Start(0))
        .map_err(|error| format!("Couldn't rewind the pinned security worker: {error}"))?;
    std::io::copy(&mut *pinned, &mut output)
        .map_err(|error| format!("Couldn't copy the pinned security worker: {error}"))?;
    pinned
        .seek(SeekFrom::Start(0))
        .map_err(|error| format!("Couldn't rewind the pinned security worker: {error}"))?;
    output
        .sync_all()
        .map_err(|error| format!("Couldn't flush the pinned security worker: {error}"))?;
    Ok(path)
}

fn file_worker_identity() -> Result<String, String> {
    #[cfg(windows)]
    {
        pin_worker_executable()?;
        let mut pinned = PINNED_WINDOWS_WORKER
            .get()
            .ok_or("Consilium's security worker is not pinned")?
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        return Ok(format!("sha256:{}", digest_reader(&mut *pinned)?));
    }
    #[cfg(not(windows))]
    {
        #[cfg(all(unix, not(target_os = "macos")))]
        let executable = Path::new("/proc/self/exe").to_path_buf();
        #[cfg(target_os = "macos")]
        let executable = std::env::current_exe()
            .map_err(|error| format!("Couldn't locate the Consilium security worker: {error}"))?;
        let mut file = File::open(executable).map_err(|error| {
            format!("Couldn't fingerprint the Consilium security worker: {error}")
        })?;
        Ok(format!("sha256:{}", digest_reader(&mut file)?))
    }
}

#[cfg(not(target_os = "macos"))]
fn running_worker_identity() -> Result<String, String> {
    file_worker_identity()
}

fn verify_worker_identity(expected: &str) -> Result<(), String> {
    let actual = running_worker_identity()?;
    let difference = expected
        .as_bytes()
        .iter()
        .zip(actual.as_bytes())
        .fold(0_u8, |difference, (left, right)| {
            difference | (left ^ right)
        });
    if expected.len() != actual.len() || difference != 0 {
        return Err("Consilium changed while the administrator prompt was open; refused privileged execution".into());
    }
    Ok(())
}

#[cfg(unix)]
fn validate_user_context(uid: &str, gid: &str, home: &str) -> Result<(u32, u32, PathBuf), String> {
    use std::ffi::CStr;
    let uid = uid.parse::<u32>().map_err(|_| "invalid user uid")?;
    let gid = gid.parse::<u32>().map_err(|_| "invalid user gid")?;
    if uid == 0 {
        return Err("refused to scan as the root account".into());
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    if let Some(pkexec_uid) = std::env::var_os("PKEXEC_UID") {
        if pkexec_uid.to_string_lossy() != uid.to_string() {
            return Err("the authorized desktop user does not match the scan request".into());
        }
    }
    let passwd = unsafe { libc::getpwuid(uid) };
    if passwd.is_null() {
        return Err("couldn't resolve the requesting user".into());
    }
    let record = unsafe { &*passwd };
    if record.pw_gid != gid || record.pw_dir.is_null() {
        return Err("the requesting user identity did not match the operating system".into());
    }
    let expected = PathBuf::from(
        unsafe { CStr::from_ptr(record.pw_dir) }
            .to_str()
            .map_err(|_| "the requesting user's home path is invalid")?,
    );
    let expected = std::fs::canonicalize(expected)
        .map_err(|error| format!("Invalid system user home folder: {error}"))?;
    let supplied = std::fs::canonicalize(home)
        .map_err(|error| format!("Invalid user home folder: {error}"))?;
    if supplied != expected {
        return Err("the supplied home folder does not belong to the requesting user".into());
    }
    Ok((uid, gid, expected))
}

#[cfg(windows)]
fn validate_user_context(
    _uid: &str,
    _gid: &str,
    home: &str,
) -> Result<(u32, u32, PathBuf), String> {
    let home = std::fs::canonicalize(home)
        .map_err(|error| format!("Invalid user home folder: {error}"))?;
    if !home.is_absolute() {
        return Err("invalid user home folder".into());
    }
    Ok((0, 0, home))
}

fn validate_user_data(data: &str, uid: u32, home: &Path) -> Result<PathBuf, String> {
    let data =
        std::fs::canonicalize(data).map_err(|error| format!("Invalid data folder: {error}"))?;
    if !data.starts_with(home) {
        return Err("the app-data folder is outside the requesting user's home".into());
    }
    let metadata = std::fs::symlink_metadata(&data).map_err(|error| error.to_string())?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err("the app-data folder is not a real directory".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if metadata.uid() != uid {
            return Err("the app-data folder is not owned by the requesting user".into());
        }
    }
    #[cfg(not(unix))]
    let _ = uid;
    Ok(data)
}

fn prepare_system_root(root: &Path) -> Result<(), String> {
    let parent = root.parent().ok_or("invalid system security folder")?;
    #[cfg(windows)]
    secure_create_dir(parent, 0o711, false)?;
    #[cfg(not(windows))]
    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    secure_create_dir(root, 0o711, false)
}

/// Applies a protected Windows DACL while holding an unshared handle to the exact object.  The
/// handle blocks rename/substitution during the ACL change, and `OPEN_REPARSE_POINT` plus the
/// handle metadata check refuses junctions and symlinks.  Only SYSTEM and Administrators can
/// write; public status files get read access and traversal directories get execute access.
#[cfg(windows)]
fn windows_harden_path(path: &Path, mode: u32, directory: bool) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, LocalFree, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SetSecurityInfo, SDDL_REVISION_1,
        SE_FILE_OBJECT,
    };
    use windows_sys::Win32::Security::{
        GetSecurityDescriptorDacl, GetSecurityDescriptorGroup, GetSecurityDescriptorOwner,
        DACL_SECURITY_INFORMATION, GROUP_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION,
        PROTECTED_DACL_SECURITY_INFORMATION,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        OPEN_EXISTING, READ_CONTROL, WRITE_DAC, WRITE_OWNER,
    };

    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide.push(0);
    let flags = FILE_FLAG_OPEN_REPARSE_POINT
        | if directory {
            FILE_FLAG_BACKUP_SEMANTICS
        } else {
            0
        };
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            READ_CONTROL | WRITE_DAC | WRITE_OWNER,
            0,
            std::ptr::null(),
            OPEN_EXISTING,
            flags,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(format!(
            "couldn't lock the Windows security path (error {})",
            unsafe { GetLastError() }
        ));
    }
    let result = (|| {
        let mut information: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        if unsafe { GetFileInformationByHandle(handle, &mut information) } == 0 {
            return Err(format!(
                "couldn't inspect the locked Windows security path (error {})",
                unsafe { GetLastError() }
            ));
        }
        if information.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err("refused a Windows reparse point in the security store".into());
        }

        let admin_aces = if directory {
            "(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)"
        } else {
            "(A;;FA;;;SY)(A;;FA;;;BA)"
        };
        let public_ace = if mode & 0o004 != 0 {
            if directory {
                "(A;;GRGX;;;AU)"
            } else {
                "(A;;GR;;;AU)"
            }
        } else if directory && mode & 0o001 != 0 {
            "(A;;GX;;;AU)"
        } else {
            ""
        };
        let sddl = format!("O:BAG:BAD:P{admin_aces}{public_ace}");
        let mut sddl_wide: Vec<u16> = sddl.encode_utf16().collect();
        sddl_wide.push(0);
        let mut descriptor = std::ptr::null_mut();
        if unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl_wide.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                std::ptr::null_mut(),
            )
        } == 0
        {
            return Err(format!(
                "couldn't build the protected Windows ACL (error {})",
                unsafe { GetLastError() }
            ));
        }
        let applied = (|| {
            let mut owner = std::ptr::null_mut();
            let mut group = std::ptr::null_mut();
            let mut dacl = std::ptr::null_mut();
            let mut defaulted = 0;
            let mut present = 0;
            if unsafe { GetSecurityDescriptorOwner(descriptor, &mut owner, &mut defaulted) } == 0
                || unsafe { GetSecurityDescriptorGroup(descriptor, &mut group, &mut defaulted) }
                    == 0
                || unsafe {
                    GetSecurityDescriptorDacl(descriptor, &mut present, &mut dacl, &mut defaulted)
                } == 0
                || present == 0
                || dacl.is_null()
            {
                return Err("couldn't read the protected Windows ACL template".into());
            }
            let result = unsafe {
                SetSecurityInfo(
                    handle,
                    SE_FILE_OBJECT,
                    OWNER_SECURITY_INFORMATION
                        | GROUP_SECURITY_INFORMATION
                        | DACL_SECURITY_INFORMATION
                        | PROTECTED_DACL_SECURITY_INFORMATION,
                    owner,
                    group,
                    dacl,
                    std::ptr::null(),
                )
            };
            if result != 0 {
                return Err(format!(
                    "couldn't protect the Windows security path (error {result})"
                ));
            }
            Ok(())
        })();
        unsafe { LocalFree(descriptor) };
        applied
    })();
    unsafe { CloseHandle(handle) };
    result
}

fn secure_create_dir(path: &Path, mode: u32, exclusive: bool) -> Result<(), String> {
    let parent = path.parent().ok_or("security folder has no parent")?;
    let canonical_parent = std::fs::canonicalize(parent).map_err(|error| error.to_string())?;
    #[cfg(unix)]
    if canonical_parent != parent {
        return Err("refused a security folder beneath a linked parent".into());
    }
    #[cfg(not(unix))]
    let _ = canonical_parent;
    let created = if exclusive {
        std::fs::create_dir(path).map_err(|error| error.to_string())?;
        true
    } else {
        match std::fs::create_dir(path) {
            Ok(()) => true,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => false,
            Err(error) => return Err(error.to_string()),
        }
    };
    #[cfg(unix)]
    let _ = created;
    let metadata = std::fs::symlink_metadata(path).map_err(|error| error.to_string())?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err("refused a linked or non-directory security folder".into());
    }
    // Never turn an attacker-precreated ProgramData tree into trusted state merely by replacing
    // the directory ACL. Existing child files retain their own ACLs and an attacker may still hold
    // writable handles to them. A directory created by this elevated worker is safe to harden;
    // every pre-existing Windows directory must already be administrator-controlled.
    #[cfg(windows)]
    if !created && !security_scan::windows_admin_controlled(path, true) {
        return Err(
            "refused a pre-existing Windows security folder not controlled by administrators"
                .into(),
        );
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        #[cfg(not(test))]
        let expected_uid = 0;
        #[cfg(test)]
        let expected_uid = unsafe { libc::geteuid() };
        if metadata.uid() != expected_uid {
            return Err("the security folder is not administrator-owned".into());
        }
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
            .map_err(|error| error.to_string())?;
        let checked = std::fs::symlink_metadata(path).map_err(|error| error.to_string())?;
        if checked.uid() != expected_uid || checked.mode() & 0o022 != 0 {
            return Err("the security folder is writable by a non-administrator".into());
        }
    }
    #[cfg(not(unix))]
    let _ = (mode, created);
    #[cfg(windows)]
    windows_harden_path(path, mode, true)?;
    let canonical = std::fs::canonicalize(path).map_err(|error| error.to_string())?;
    #[cfg(unix)]
    if canonical != path {
        return Err("refused a security folder that resolves elsewhere".into());
    }
    #[cfg(not(unix))]
    let _ = canonical;
    Ok(())
}

fn write_status(path: &Path, status: &SecurityCenterStatus) -> Result<(), String> {
    let bytes = serde_json::to_vec(status).map_err(|error| error.to_string())?;
    write_root_file(path, &bytes, 0o644)
}

fn write_root_file(path: &Path, bytes: &[u8], mode: u32) -> Result<(), String> {
    let parent = path.parent().ok_or("Security file has no parent folder.")?;
    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let temp = parent.join(format!(".{}.tmp", uuid::Uuid::new_v4()));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options
            .mode(mode)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC);
    }
    let mut file = options.open(&temp).map_err(|error| error.to_string())?;
    file.write_all(bytes).map_err(|error| error.to_string())?;
    file.sync_all().map_err(|error| error.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(mode))
            .map_err(|error| error.to_string())?;
    }
    #[cfg(not(unix))]
    let _ = mode;
    drop(file);
    #[cfg(not(windows))]
    std::fs::rename(&temp, path).map_err(|error| error.to_string())?;
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Foundation::GetLastError;
        use windows_sys::Win32::Storage::FileSystem::{
            MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
        };
        let wide = |value: &Path| {
            value
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect::<Vec<_>>()
        };
        let from = wide(&temp);
        let to = wide(path);
        if unsafe {
            MoveFileExW(
                from.as_ptr(),
                to.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        } == 0
        {
            let _ = std::fs::remove_file(&temp);
            return Err(format!(
                "couldn't replace the protected Windows state file (error {})",
                unsafe { GetLastError() }
            ));
        }
    }
    #[cfg(windows)]
    windows_harden_path(path, mode, false)?;
    Ok(())
}

/// Private CLI worker. It is harmless without OS elevation: it has no way to acquire privileges
/// itself, validates every path beneath the app's security folder, and never accepts a target path
/// from the frontend.
pub fn worker_main(args: &[String]) -> i32 {
    let result = match args.first().map(String::as_str) {
        Some("scan") => worker_run(&args[1..]),
        Some("restore") => quarantine_worker(&args[1..], false),
        Some("delete") => quarantine_worker(&args[1..], true),
        Some("unblock") => network_unblock_worker(&args[1..]),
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
    let [data, uid, gid, home, identity, run_id] = args else {
        return Err("invalid worker arguments".into());
    };
    ensure_elevated()?;
    verify_worker_identity(identity)?;
    let (uid, _gid, home) = validate_user_context(uid, gid, home)?;
    let data = validate_user_data(data, uid, &home)?;
    uuid::Uuid::parse_str(run_id).map_err(|_| "invalid security run identifier")?;

    let center_root = system_center_root();
    prepare_system_root(&center_root)?;
    let runs = center_root.join("runs");
    secure_create_dir(&runs, 0o711, false)?;
    let run = runs.join(run_id);
    secure_create_dir(&run, 0o711, true)?;
    let worker_dir = run.join("worker");
    secure_create_dir(&worker_dir, 0o700, true)?;
    let reports = run.join("reports");
    secure_create_dir(&reports, 0o711, true)?;

    // Read the untrusted install once, verify those exact bytes, and execute only a root-owned
    // staged copy in Python isolated mode.  Neither imports nor a path swap beside the installed
    // script can influence the privileged interpreter.
    let source = data
        .join("security")
        .join("zero-breach")
        .join("zero-breach-toolkit.py");
    let tool_bytes = security_scan::verified_tool_bytes(&source)?;
    let staged_tool = worker_dir.join("zero-breach-toolkit.py");
    write_root_file(&staged_tool, &tool_bytes, 0o700)?;

    std::env::set_var("HOME", &home);
    #[cfg(windows)]
    std::env::set_var("USERPROFILE", &home);
    let center = SecurityCenter::worker(data.clone(), center_root.clone(), run.join("status.json"));
    center.start_local(staged_tool, reports, home.clone())?;
    while center.memory_status().running {
        std::thread::sleep(Duration::from_millis(200));
    }
    center.remediation_started();
    let (file_candidates, network_candidates) = center.take_candidates();
    let notes = remediate(&data, &center_root, file_candidates, network_candidates)?;
    center.remediation_finished(&notes);
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct QuarantineEntry {
    id: String,
    original_path: String,
    detected_by: String,
    reason: String,
    #[serde(default = "default_quarantine_action")]
    action: String,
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
    pub action: String,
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
            action: entry.action.clone(),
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
    pub network_blocks: Vec<NetworkBlockItem>,
}

#[cfg(target_os = "macos")]
#[derive(Debug, Clone, Serialize, Deserialize)]
struct NetworkBlockEntry {
    id: String,
    address: String,
    port: u16,
    reason: String,
    created_ms: u64,
    active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkBlockItem {
    pub id: String,
    pub address: String,
    pub port: u16,
    pub reason: String,
    pub created_ms: u64,
}

#[cfg(target_os = "macos")]
impl From<&NetworkBlockEntry> for NetworkBlockItem {
    fn from(entry: &NetworkBlockEntry) -> Self {
        Self {
            id: entry.id.clone(),
            address: entry.address.clone(),
            port: entry.port,
            reason: entry.reason.clone(),
            created_ms: entry.created_ms,
        }
    }
}

#[cfg(target_os = "macos")]
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct NetworkProtectionManifest {
    version: u8,
    /// macOS PF enable reference.  It is released only after the final Consilium block is undone.
    pf_token: Option<String>,
    blocks: Vec<NetworkBlockEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct PublicNetworkProtectionManifest {
    version: u8,
    blocks: Vec<NetworkBlockItem>,
}

#[derive(Debug, Clone)]
struct Candidate {
    path: PathBuf,
    scanner: &'static str,
    reason: String,
    pid: Option<u32>,
    action: CandidateAction,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CandidateAction {
    Quarantine,
    DisableStartup,
}

fn default_quarantine_action() -> String {
    "quarantine".into()
}

fn remediate(
    data: &Path,
    center_root: &Path,
    mut candidates: Vec<Candidate>,
    network_candidates: Vec<crate::miner_scan::NetworkBlockCandidate>,
) -> Result<HashMap<&'static str, Vec<String>>, String> {
    let mut seen = BTreeSet::new();
    candidates.retain(|candidate| seen.insert(candidate.path.clone()));

    let mut manifest = read_private_manifest(center_root)?;
    let mut notes: HashMap<&'static str, Vec<String>> = HashMap::new();
    for candidate in candidates {
        if let Some(pid) = candidate.pid {
            stop_matching_process(pid, &candidate.path);
        }
        match quarantine_one(data, center_root, &candidate) {
            Ok(entry) => {
                let verb = if candidate.action == CandidateAction::DisableStartup {
                    "Disabled startup item"
                } else {
                    "Quarantined"
                };
                notes.entry(candidate.scanner).or_default().push(format!(
                    "{verb} {} ({})",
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
    write_manifests(center_root, &manifest)?;
    let blocked = apply_network_blocks(center_root, network_candidates)?;
    notes.entry(NETWORK_ID).or_default().extend(blocked);
    Ok(notes)
}

#[cfg(target_os = "macos")]
fn apply_network_blocks(
    center_root: &Path,
    candidates: Vec<crate::miner_scan::NetworkBlockCandidate>,
) -> Result<Vec<String>, String> {
    if candidates.is_empty() {
        return Ok(Vec::new());
    }
    let mut manifest = read_network_manifest(center_root);
    let pf_is_enabled = pf_enabled();
    let anchor_is_loaded = pf_is_enabled && pf_anchor_loaded();
    if manifest
        .pf_token
        .as_deref()
        .is_some_and(|token| !pf_token_live(token))
    {
        manifest.pf_token = None;
    }
    if !anchor_is_loaded {
        // PF rules and enable references do not survive a restart.  Stale public entries must not
        // claim protection is active, and a newly observed endpoint must be eligible for a fresh
        // reversible block in this pass.
        for entry in &mut manifest.blocks {
            entry.active = false;
        }
    }
    let mut added = Vec::new();
    for candidate in candidates {
        let address = candidate.address.to_string();
        if manifest
            .blocks
            .iter()
            .any(|entry| entry.active && entry.address == address && entry.port == candidate.port)
        {
            continue;
        }
        let entry = NetworkBlockEntry {
            id: uuid::Uuid::new_v4().to_string(),
            address: address.clone(),
            port: candidate.port,
            reason: clean_text(&candidate.reason, 500),
            created_ms: crate::store::now_ms(),
            active: true,
        };
        added.push(format!(
            "Blocked outbound mining-pool endpoint {}:{} ({})",
            address,
            candidate.port,
            clean_text(&candidate.reason, 160)
        ));
        manifest.blocks.push(entry);
    }
    if added.is_empty() {
        return Ok(Vec::new());
    }
    if manifest.pf_token.is_none() && !pf_is_enabled {
        manifest.pf_token = Some(pf_enable()?);
        // Persist the reference token immediately.  If the worker is interrupted before loading
        // the anchor, the next administrator operation can still release the PF reference.
        write_network_manifests(center_root, &manifest)?;
    }
    if let Err(error) = load_pf_rules(&manifest) {
        for entry in manifest.blocks.iter_mut().rev().take(added.len()) {
            entry.active = false;
        }
        if !manifest.blocks.iter().any(|entry| entry.active) {
            if let Some(token) = manifest.pf_token.take() {
                let _ = pf_disable(&token);
            }
        }
        write_network_manifests(center_root, &manifest)?;
        return Ok(vec![format!(
            "Network block skipped because the macOS PF rule could not be installed: {}",
            clean_text(&error, 220)
        )]);
    }
    write_network_manifests(center_root, &manifest)?;
    Ok(added)
}

#[cfg(not(target_os = "macos"))]
fn apply_network_blocks(
    _center_root: &Path,
    candidates: Vec<crate::miner_scan::NetworkBlockCandidate>,
) -> Result<Vec<String>, String> {
    Ok(if candidates.is_empty() {
        Vec::new()
    } else {
        vec!["Network blocking is not yet available on this operating system; the endpoint remains evidence for review.".into()]
    })
}

#[cfg(target_os = "macos")]
fn pf_command(args: &[&str], input: Option<&str>) -> Result<String, String> {
    let mut command = Command::new("/sbin/pfctl");
    command
        .args(args)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    if let (Some(body), Some(mut stdin)) = (input, child.stdin.take()) {
        stdin
            .write_all(body.as_bytes())
            .map_err(|error| error.to_string())?;
    }
    let output = child
        .wait_with_output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(clean_text(&String::from_utf8_lossy(&output.stderr), 500));
    }
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    Ok(text)
}

#[cfg(target_os = "macos")]
fn pf_enabled() -> bool {
    pf_command(&["-s", "info"], None)
        .map(|text| {
            text.lines()
                .any(|line| line.trim().starts_with("Status: Enabled"))
        })
        .unwrap_or(false)
}

#[cfg(target_os = "macos")]
fn pf_anchor_loaded() -> bool {
    pf_command(&["-a", "com.apple/consilium-security", "-s", "rules"], None)
        .map(|rules| !rules.trim().is_empty())
        .unwrap_or(false)
}

#[cfg(target_os = "macos")]
fn pf_token_live(token: &str) -> bool {
    !token.is_empty()
        && token.chars().all(|character| character.is_ascii_hexdigit())
        && pf_command(&["-s", "References"], None)
            .map(|references| references.split_whitespace().any(|field| field == token))
            .unwrap_or(false)
}

#[cfg(target_os = "macos")]
fn pf_enable() -> Result<String, String> {
    let output = pf_command(&["-E"], None)?;
    output
        .lines()
        .find_map(|line| {
            line.split_once("Token :")
                .map(|(_, token)| token.trim().to_string())
        })
        .filter(|token| !token.is_empty() && token.chars().all(|ch| ch.is_ascii_hexdigit()))
        .ok_or_else(|| "macOS enabled PF without returning a reversible reference token".into())
}

#[cfg(target_os = "macos")]
fn pf_disable(token: &str) -> Result<(), String> {
    if token.is_empty() || !token.chars().all(|ch| ch.is_ascii_hexdigit()) {
        return Err("invalid PF reference token".into());
    }
    pf_command(&["-X", token], None).map(|_| ())
}

#[cfg(target_os = "macos")]
fn load_pf_rules(manifest: &NetworkProtectionManifest) -> Result<(), String> {
    let rules = manifest
        .blocks
        .iter()
        .filter(|entry| entry.active)
        .map(|entry| {
            let address: std::net::IpAddr = entry
                .address
                .parse()
                .map_err(|_| "invalid address in root-owned network manifest")?;
            Ok(format!(
                "block drop out quick proto tcp from any to {} port = {}\n",
                address, entry.port
            ))
        })
        .collect::<Result<String, String>>()?;
    pf_command(
        &["-a", "com.apple/consilium-security", "-f", "-"],
        Some(&rules),
    )
    .map(|_| ())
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
                action: CandidateAction::Quarantine,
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
                        action: CandidateAction::Quarantine,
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
) -> Result<QuarantineEntry, String> {
    let requested = &candidate.path;
    if !requested.is_absolute()
        || requested
            .components()
            .any(|part| matches!(part, Component::ParentDir))
    {
        return Err("target path is not absolute and normalized".into());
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
    secure_create_dir(&center_root.join("quarantine-vault"), 0o700, false)?;
    secure_create_dir(&vault, 0o700, true)?;
    let payload = vault.join("payload");
    let (mode, uid, gid) = verified_rename(&canonical, &payload)
        .map_err(|error| format!("couldn't move the item into the private vault: {error}"))?;
    let entry = QuarantineEntry {
        id,
        original_path: canonical.display().to_string(),
        detected_by: candidate.scanner.into(),
        reason: clean_text(&candidate.reason, 500),
        action: if candidate.action == CandidateAction::DisableStartup {
            "startup-disabled"
        } else {
            "quarantine"
        }
        .into(),
        quarantined_ms: crate::store::now_ms(),
        size: tree_size(&payload),
        status: "quarantined".into(),
        vault_path: payload.display().to_string(),
        mode,
        uid,
        gid,
    };
    Ok(entry)
}

/// Renames one already-resolved item between two real parent directories.  On Unix the source is
/// opened with `O_NOFOLLOW`, both parents are held by descriptor, the destination must not exist,
/// and the inode moved is compared with the inode which was opened before `renameat`.  This avoids
/// following a swapped link and makes a check/rename race fail closed.
#[cfg(unix)]
fn verified_rename(source: &Path, destination: &Path) -> Result<(u32, u32, u32), String> {
    use std::ffi::CString;
    use std::os::fd::{FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;

    let source_parent = source.parent().ok_or("source has no parent")?;
    let destination_parent = destination.parent().ok_or("destination has no parent")?;
    if std::fs::canonicalize(source_parent).map_err(|error| error.to_string())? != source_parent
        || std::fs::canonicalize(destination_parent).map_err(|error| error.to_string())?
            != destination_parent
    {
        return Err("a move parent resolves through a link".into());
    }
    let source_name = CString::new(
        source
            .file_name()
            .ok_or("source has no file name")?
            .as_bytes(),
    )
    .map_err(|_| "source name contains a NUL byte")?;
    let destination_name = CString::new(
        destination
            .file_name()
            .ok_or("destination has no file name")?
            .as_bytes(),
    )
    .map_err(|_| "destination name contains a NUL byte")?;
    let open_dir = |path: &Path| -> Result<OwnedFd, String> {
        let path = CString::new(path.as_os_str().as_bytes())
            .map_err(|_| "directory path contains a NUL byte")?;
        let fd = unsafe {
            libc::open(
                path.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            Err(std::io::Error::last_os_error().to_string())
        } else {
            Ok(unsafe { OwnedFd::from_raw_fd(fd) })
        }
    };
    use std::os::fd::AsRawFd;
    let source_parent_fd = open_dir(source_parent)?;
    let destination_parent_fd = open_dir(destination_parent)?;
    let opened_dir_path = |fd: i32| -> Result<PathBuf, String> {
        #[cfg(target_os = "macos")]
        {
            use std::os::unix::ffi::OsStringExt;
            let mut buffer = vec![0_u8; libc::PATH_MAX as usize];
            if unsafe { libc::fcntl(fd, libc::F_GETPATH, buffer.as_mut_ptr()) } < 0 {
                return Err(std::io::Error::last_os_error().to_string());
            }
            let len = buffer
                .iter()
                .position(|byte| *byte == 0)
                .unwrap_or(buffer.len());
            Ok(PathBuf::from(std::ffi::OsString::from_vec(
                buffer[..len].to_vec(),
            )))
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            std::fs::read_link(format!("/proc/self/fd/{fd}")).map_err(|error| error.to_string())
        }
    };
    let checked_source_parent =
        std::fs::canonicalize(opened_dir_path(source_parent_fd.as_raw_fd())?)
            .map_err(|error| error.to_string())?;
    let checked_destination_parent =
        std::fs::canonicalize(opened_dir_path(destination_parent_fd.as_raw_fd())?)
            .map_err(|error| error.to_string())?;
    if checked_source_parent != source_parent
        || checked_destination_parent != destination_parent
        || (protected_path(&checked_source_parent)
            && !checked_source_parent.starts_with(system_center_root()))
        || (protected_path(&checked_destination_parent)
            && !checked_destination_parent.starts_with(system_center_root()))
    {
        return Err("a move parent changed or resolved into a protected path".into());
    }
    let source_fd = unsafe {
        libc::openat(
            source_parent_fd.as_raw_fd(),
            source_name.as_ptr(),
            libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if source_fd < 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    let source_fd = unsafe { OwnedFd::from_raw_fd(source_fd) };
    let mut before: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstat(source_fd.as_raw_fd(), &mut before) } != 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    let mut existing: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe {
        libc::fstatat(
            destination_parent_fd.as_raw_fd(),
            destination_name.as_ptr(),
            &mut existing,
            libc::AT_SYMLINK_NOFOLLOW,
        )
    } == 0
    {
        return Err("the destination already exists".into());
    }
    if std::io::Error::last_os_error().raw_os_error() != Some(libc::ENOENT) {
        return Err(std::io::Error::last_os_error().to_string());
    }
    if unsafe {
        libc::renameat(
            source_parent_fd.as_raw_fd(),
            source_name.as_ptr(),
            destination_parent_fd.as_raw_fd(),
            destination_name.as_ptr(),
        )
    } != 0
    {
        return Err(std::io::Error::last_os_error().to_string());
    }
    let mut after: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe {
        libc::fstatat(
            destination_parent_fd.as_raw_fd(),
            destination_name.as_ptr(),
            &mut after,
            libc::AT_SYMLINK_NOFOLLOW,
        )
    } != 0
        || before.st_dev != after.st_dev
        || before.st_ino != after.st_ino
        || (before.st_mode & libc::S_IFMT) != (after.st_mode & libc::S_IFMT)
    {
        return Err(
            "the source changed while it was being moved; the payload remains isolated".into(),
        );
    }
    // `mode_t` is `u16` on macOS and `u32` on Linux. Keep one portable conversion without
    // making Linux's warnings-denied Clippy job treat the same-type conversion as an error.
    #[allow(clippy::useless_conversion)]
    Ok((u32::from(before.st_mode), before.st_uid, before.st_gid))
}

#[cfg(windows)]
fn windows_opened_path(
    handle: windows_sys::Win32::Foundation::HANDLE,
) -> Result<PathBuf, String> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::Storage::FileSystem::GetFinalPathNameByHandleW;

    let mut buffer = vec![0_u16; 32_768];
    loop {
        let len = unsafe {
            GetFinalPathNameByHandleW(handle, buffer.as_mut_ptr(), buffer.len() as u32, 0)
        } as usize;
        if len == 0 {
            return Err(format!(
                "couldn't resolve an opened Windows path (error {})",
                unsafe { GetLastError() }
            ));
        }
        if len < buffer.len() {
            return Ok(PathBuf::from(std::ffi::OsString::from_wide(
                &buffer[..len],
            )));
        }
        buffer.resize(len.saturating_add(1), 0);
    }
}

#[cfg(windows)]
fn windows_paths_equal(left: &Path, right: &Path) -> bool {
    fn folded(path: &Path) -> String {
        let path = path.to_string_lossy().replace('/', "\\");
        let path = path
            .strip_prefix(r"\\?\UNC\")
            .map(|tail| format!(r"\\{tail}"))
            .unwrap_or_else(|| path.strip_prefix(r"\\?\").unwrap_or(&path).to_string());
        path.trim_end_matches('\\').to_ascii_lowercase()
    }
    folded(left) == folded(right)
}

#[cfg(windows)]
fn verified_rename(source: &Path, destination: &Path) -> Result<(u32, u32, u32), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Wdk::Storage::FileSystem::{
        FileRenameInformation, NtSetInformationFile, FILE_RENAME_INFORMATION,
    };
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, DELETE,
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_SHARE_READ,
        FILE_SHARE_WRITE, FILE_TRAVERSE, OPEN_EXISTING, READ_CONTROL, SYNCHRONIZE,
    };
    use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;

    if destination.exists() {
        return Err("refused an existing destination".into());
    }
    let checked_source = std::fs::canonicalize(source).map_err(|error| error.to_string())?;
    let source_parent = checked_source
        .parent()
        .ok_or("source has no parent")?
        .to_path_buf();
    let destination_parent =
        std::fs::canonicalize(destination.parent().ok_or("destination has no parent")?)
            .map_err(|error| error.to_string())?;
    let configured_center = system_center_root();
    #[cfg(not(test))]
    let center = std::fs::canonicalize(configured_center).map_err(|error| error.to_string())?;
    // Native Windows unit tests exercise the handle-bound move in an ordinary temp folder and do
    // not create the administrator-owned ProgramData store.
    #[cfg(test)]
    let center = std::fs::canonicalize(&configured_center).unwrap_or(configured_center);
    let unsafe_parent = |path: &Path| protected_path(path) && !path.starts_with(&center);
    if unsafe_parent(&source_parent) || unsafe_parent(&destination_parent) {
        return Err("refused a protected move parent".into());
    }
    if source_parent.starts_with(&center)
        && !security_scan::windows_admin_controlled(&source_parent, true)
    {
        return Err("refused an untrusted Windows quarantine parent".into());
    }
    if destination_parent.starts_with(&center)
        && !security_scan::windows_admin_controlled(&destination_parent, true)
    {
        return Err("refused an untrusted Windows quarantine destination".into());
    }

    let mut source_wide: Vec<u16> = source.as_os_str().encode_wide().collect();
    source_wide.push(0);
    let source_metadata = std::fs::symlink_metadata(source).map_err(|error| error.to_string())?;
    let source_flags = FILE_FLAG_OPEN_REPARSE_POINT
        | if source_metadata.is_dir() {
            FILE_FLAG_BACKUP_SEMANTICS
        } else {
            0
        };
    // Omitting FILE_SHARE_DELETE keeps another process from swapping the exact object after it is
    // opened. The rename is then issued against this handle, not against the user-controlled path.
    let handle = unsafe {
        CreateFileW(
            source_wide.as_ptr(),
            DELETE | READ_CONTROL,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            source_flags,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(format!(
            "couldn't lock the Windows quarantine source (error {})",
            unsafe { GetLastError() }
        ));
    }
    let destination_name = destination
        .file_name()
        .ok_or("the Windows quarantine destination has no file name")?;
    let mut destination_parent_wide: Vec<u16> = destination
        .parent()
        .ok_or("destination has no parent")?
        .as_os_str()
        .encode_wide()
        .collect();
    destination_parent_wide.push(0);
    let destination_handle = unsafe {
        CreateFileW(
            destination_parent_wide.as_ptr(),
            FILE_LIST_DIRECTORY
                | FILE_TRAVERSE
                | FILE_READ_ATTRIBUTES
                | SYNCHRONIZE
                | READ_CONTROL,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            std::ptr::null_mut(),
        )
    };
    if destination_handle == INVALID_HANDLE_VALUE {
        unsafe { CloseHandle(handle) };
        return Err(format!(
            "couldn't lock the Windows quarantine destination (error {})",
            unsafe { GetLastError() }
        ));
    }
    let result = (|| {
        let mut information: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        if unsafe { GetFileInformationByHandle(handle, &mut information) } == 0 {
            return Err(format!(
                "couldn't inspect the Windows quarantine source (error {})",
                unsafe { GetLastError() }
            ));
        }
        if information.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err("refused a Windows reparse point as a quarantine payload".into());
        }
        let is_directory = information.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0;
        if is_directory != source_metadata.is_dir() {
            return Err("the Windows quarantine source changed while it was opened".into());
        }

        let mut destination_information: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        if unsafe { GetFileInformationByHandle(destination_handle, &mut destination_information) }
            == 0
            || destination_information.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
            || destination_information.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY == 0
        {
            return Err("refused a linked or invalid Windows quarantine destination".into());
        }

        // OPEN_REPARSE_POINT protects only the final component. An unprivileged process can still
        // replace an ancestor with a junction between the path checks above and CreateFileW. Ask
        // the kernel which objects these two handles actually name and require those paths to be
        // the exact canonical paths that passed the protection and ACL checks.
        let opened_source = windows_opened_path(handle)?;
        let opened_destination_parent = windows_opened_path(destination_handle)?;
        if !windows_paths_equal(&opened_source, &checked_source)
            || !windows_paths_equal(&opened_destination_parent, &destination_parent)
        {
            return Err("a Windows move path changed while it was being opened".into());
        }
        let opened_source_parent = opened_source
            .parent()
            .ok_or("the opened Windows source has no parent")?;
        if unsafe_parent(opened_source_parent)
            || unsafe_parent(&opened_destination_parent)
            || (opened_source_parent.starts_with(&center)
                && !security_scan::windows_admin_controlled(opened_source_parent, true))
            || (opened_destination_parent.starts_with(&center)
                && !security_scan::windows_admin_controlled(&opened_destination_parent, true))
        {
            return Err("an opened Windows move path is no longer trusted".into());
        }

        let destination_wide: Vec<u16> = destination_name.encode_wide().collect();
        let name_bytes = destination_wide
            .len()
            .checked_mul(std::mem::size_of::<u16>())
            .ok_or("the Windows quarantine destination is too long")?;
        let total_bytes = std::mem::offset_of!(FILE_RENAME_INFORMATION, FileName)
            .checked_add(name_bytes)
            .ok_or("the Windows quarantine rename request is too large")?;
        if name_bytes > u32::MAX as usize || total_bytes > u32::MAX as usize {
            return Err("the Windows quarantine destination is too long".into());
        }
        // `Vec<usize>` supplies the alignment required by FILE_RENAME_INFORMATION while still
        // giving us room for its variable-length UTF-16 file name.
        let words = total_bytes.div_ceil(std::mem::size_of::<usize>());
        let mut buffer = vec![0_usize; words];
        let info = buffer.as_mut_ptr().cast::<FILE_RENAME_INFORMATION>();
        unsafe {
            (*info).Anonymous.ReplaceIfExists = false;
            (*info).RootDirectory = destination_handle;
            (*info).FileNameLength = name_bytes as u32;
            std::ptr::copy_nonoverlapping(
                destination_wide.as_ptr(),
                std::ptr::addr_of_mut!((*info).FileName).cast::<u16>(),
                destination_wide.len(),
            );
        }
        let mut io_status = IO_STATUS_BLOCK::default();
        // NtSetInformationFile is Windows' documented handle-relative rename path. Keeping both
        // handles open makes the destination immune to ancestor junction swaps and avoids the
        // invalid-parameter failure produced by FileRenameInfoEx on supported Windows runners.
        let status = unsafe {
            NtSetInformationFile(
                handle,
                &mut io_status,
                info.cast(),
                total_bytes as u32,
                FileRenameInformation,
            )
        };
        if status < 0 {
            return Err(format!(
                "couldn't atomically move the Windows quarantine item (NTSTATUS 0x{:08X})",
                status as u32
            ));
        }
        Ok((0, 0, 0))
    })();
    unsafe { CloseHandle(destination_handle) };
    unsafe { CloseHandle(handle) };
    result
}

fn protected_path(path: &Path) -> bool {
    #[cfg(unix)]
    {
        let blocked = [
            Path::new("/System"),
            Path::new("/bin"),
            Path::new("/sbin"),
            Path::new("/private/etc"),
            Path::new("/private/var"),
            Path::new("/etc"),
            Path::new("/var"),
            Path::new("/Library"),
            Path::new("/Applications"),
        ];
        return blocked.iter().any(|root| path.starts_with(root))
            || (path.starts_with("/usr") && !path.starts_with("/usr/local"));
    }
    #[cfg(windows)]
    {
        let folded = path
            .to_string_lossy()
            .replace('/', "\\")
            .to_ascii_lowercase();
        let folded = folded.strip_prefix(r"\\?\").unwrap_or(&folded).to_string();
        use windows_sys::Win32::UI::Shell::{
            FOLDERID_ProgramData, FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX86,
        };
        let mut roots = vec![windows_system_directory()
            .parent()
            .unwrap_or_else(|| Path::new(r"C:\Windows"))
            .to_path_buf()];
        roots.extend(
            [
                windows_known_folder_path(&FOLDERID_ProgramFiles),
                windows_known_folder_path(&FOLDERID_ProgramFilesX86),
                windows_known_folder_path(&FOLDERID_ProgramData),
            ]
            .into_iter()
            .flatten(),
        );
        return roots.iter().any(|root| {
            let root = root
                .to_string_lossy()
                .replace('/', "\\")
                .to_ascii_lowercase();
            let root = root.strip_prefix(r"\\?\").unwrap_or(&root);
            folded == root || folded.starts_with(&format!("{root}\\"))
        });
    }
    #[allow(unreachable_code)]
    true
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

fn public_network_manifest_path(center_root: &Path) -> PathBuf {
    center_root.join("network-blocks.json")
}

fn private_manifest_path(center_root: &Path) -> PathBuf {
    center_root.join("quarantine-vault").join("manifest.json")
}

#[cfg(target_os = "macos")]
fn private_network_manifest_path(center_root: &Path) -> PathBuf {
    center_root
        .join("quarantine-vault")
        .join("network-blocks.json")
}

fn read_private_manifest(center_root: &Path) -> Result<QuarantineManifest, String> {
    let path = private_manifest_path(center_root);
    if !path.exists() {
        return Ok(QuarantineManifest {
            version: 1,
            entries: Vec::new(),
        });
    }
    #[cfg(windows)]
    if !security_scan::windows_admin_controlled(&path, false) {
        return Err(
            "refused a Windows quarantine manifest not controlled by administrators".into(),
        );
    }
    let bytes = std::fs::read(&path)
        .map_err(|error| format!("couldn't read the private quarantine manifest: {error}"))?;
    let manifest: QuarantineManifest = serde_json::from_slice(&bytes)
        .map_err(|error| format!("the private quarantine manifest is invalid: {error}"))?;
    validate_private_manifest(center_root, &manifest)?;
    Ok(manifest)
}

fn validate_private_manifest(
    center_root: &Path,
    manifest: &QuarantineManifest,
) -> Result<(), String> {
    if manifest.version != 1 || manifest.entries.len() > 10_000 {
        return Err("the private quarantine manifest has unsupported bounds".into());
    }
    let mut seen = BTreeSet::new();
    for entry in &manifest.entries {
        if uuid::Uuid::parse_str(&entry.id).is_err() || !seen.insert(entry.id.as_str()) {
            return Err(
                "the private quarantine manifest has an invalid or duplicate item id".into(),
            );
        }
        if !matches!(entry.action.as_str(), "quarantine" | "startup-disabled")
            || !matches!(
                entry.status.as_str(),
                "quarantined" | "restored" | "deleted"
            )
            || entry.detected_by.len() > 100
            || entry.reason.len() > 500
        {
            return Err("the private quarantine manifest has invalid item metadata".into());
        }
        let original = Path::new(&entry.original_path);
        if !original.is_absolute()
            || original
                .components()
                .any(|part| matches!(part, Component::ParentDir))
            || protected_path(original)
            || original.starts_with(center_root)
        {
            return Err("the private quarantine manifest has an unsafe original path".into());
        }
        let expected_vault = center_root
            .join("quarantine-vault")
            .join(&entry.id)
            .join("payload");
        if Path::new(&entry.vault_path) != expected_vault {
            return Err("the private quarantine manifest has an invalid vault path".into());
        }
    }
    Ok(())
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

#[cfg(target_os = "macos")]
fn read_network_manifest(center_root: &Path) -> NetworkProtectionManifest {
    std::fs::read(private_network_manifest_path(center_root))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or(NetworkProtectionManifest {
            version: 1,
            pf_token: None,
            blocks: Vec::new(),
        })
}

fn read_public_network_manifest(center_root: &Path) -> PublicNetworkProtectionManifest {
    std::fs::read(public_network_manifest_path(center_root))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or(PublicNetworkProtectionManifest {
            version: 1,
            blocks: Vec::new(),
        })
}

fn write_manifests(center_root: &Path, manifest: &QuarantineManifest) -> Result<(), String> {
    // The authoritative record contains root-only vault paths and ownership metadata. Never hand
    // it to the GUI user: a modified record must not turn Restore into an arbitrary root write.
    let private = serde_json::to_vec_pretty(manifest).map_err(|error| error.to_string())?;
    write_root_file(&private_manifest_path(center_root), &private, 0o600)?;
    let public = PublicQuarantineManifest {
        version: manifest.version,
        entries: manifest.entries.iter().map(QuarantineItem::from).collect(),
    };
    let public = serde_json::to_vec_pretty(&public).map_err(|error| error.to_string())?;
    write_root_file(&public_manifest_path(center_root), &public, 0o644)
}

#[cfg(target_os = "macos")]
fn write_network_manifests(
    center_root: &Path,
    manifest: &NetworkProtectionManifest,
) -> Result<(), String> {
    secure_create_dir(&center_root.join("quarantine-vault"), 0o700, false)?;
    let private = serde_json::to_vec_pretty(manifest).map_err(|error| error.to_string())?;
    write_root_file(&private_network_manifest_path(center_root), &private, 0o600)?;
    let public = PublicNetworkProtectionManifest {
        version: manifest.version,
        blocks: manifest
            .blocks
            .iter()
            .filter(|entry| entry.active)
            .map(NetworkBlockItem::from)
            .collect(),
    };
    let public = serde_json::to_vec_pretty(&public).map_err(|error| error.to_string())?;
    write_root_file(&public_network_manifest_path(center_root), &public, 0o644)
}

pub fn quarantine_status(center: &Path) -> QuarantineStatus {
    let entries: Vec<_> = read_public_manifest(center)
        .entries
        .into_iter()
        .filter(|entry| entry.status == "quarantined")
        .collect();
    let total_size = entries.iter().map(|entry| entry.size).sum();
    QuarantineStatus {
        entries,
        total_size,
        network_blocks: read_public_network_manifest(center).blocks,
    }
}

fn quarantine_worker(args: &[String], delete: bool) -> Result<(), String> {
    if args.len() < 7 {
        return Err("invalid quarantine worker arguments".into());
    }
    let data_arg = &args[0];
    let uid_arg = &args[1];
    let gid_arg = &args[2];
    let home_arg = &args[3];
    let identity = &args[4];
    let overwrite = match args[5].as_str() {
        "overwrite" => true,
        "no-overwrite" => false,
        _ => return Err("invalid quarantine overwrite option".into()),
    };
    let ids = args[6..].to_vec();
    if ids.is_empty() || ids.len() > 200 || ids.iter().any(|id| uuid::Uuid::parse_str(id).is_err())
    {
        return Err("invalid quarantine item selection".into());
    }
    ensure_elevated()?;
    verify_worker_identity(identity)?;
    let (uid, _gid, home) = validate_user_context(uid_arg, gid_arg, home_arg)?;
    let data = validate_user_data(data_arg, uid, &home)?;
    std::env::set_var("HOME", &home);
    let center = system_center_root();
    prepare_system_root(&center)?;
    apply_quarantine_operation(
        &data,
        &center,
        &QuarantineOperation { ids, overwrite },
        delete,
    )
}

fn network_unblock_worker(args: &[String]) -> Result<(), String> {
    if args.len() < 7 {
        return Err("invalid network-unblock worker arguments".into());
    }
    let ids = args[6..].to_vec();
    if ids.is_empty() || ids.len() > 200 || ids.iter().any(|id| uuid::Uuid::parse_str(id).is_err())
    {
        return Err("invalid network block selection".into());
    }
    ensure_elevated()?;
    verify_worker_identity(&args[4])?;
    let (uid, _gid, home) = validate_user_context(&args[1], &args[2], &args[3])?;
    let _data = validate_user_data(&args[0], uid, &home)?;
    let center = system_center_root();
    prepare_system_root(&center)?;
    undo_network_blocks(&center, &ids)
}

#[cfg(target_os = "macos")]
fn undo_network_blocks(center: &Path, ids: &[String]) -> Result<(), String> {
    let wanted: BTreeSet<&str> = ids.iter().map(String::as_str).collect();
    let mut manifest = read_network_manifest(center);
    let before = manifest.blocks.iter().filter(|entry| entry.active).count();
    for entry in &mut manifest.blocks {
        if entry.active && wanted.contains(entry.id.as_str()) {
            entry.active = false;
        }
    }
    let after = manifest.blocks.iter().filter(|entry| entry.active).count();
    if after == before {
        return Err("none of the selected network blocks is active".into());
    }
    if after == 0 {
        if pf_enabled() && pf_anchor_loaded() {
            pf_command(&["-a", "com.apple/consilium-security", "-F", "rules"], None)?;
        }
        if let Some(token) = manifest.pf_token.take() {
            // A reference is process/boot scoped. A stale token after restart is already released
            // and must not prevent removing the obsolete manifest entry.
            if pf_token_live(&token) {
                let _ = pf_disable(&token);
            }
        }
    } else {
        load_pf_rules(&manifest)?;
    }
    write_network_manifests(center, &manifest)
}

#[cfg(not(target_os = "macos"))]
fn undo_network_blocks(_center: &Path, _ids: &[String]) -> Result<(), String> {
    Err("Network-block undo is not available on this operating system.".into())
}

#[derive(Debug, Serialize, Deserialize)]
struct QuarantineOperation {
    ids: Vec<String>,
    overwrite: bool,
}

fn apply_quarantine_operation(
    data: &Path,
    center: &Path,
    operation: &QuarantineOperation,
    delete: bool,
) -> Result<(), String> {
    let wanted: BTreeSet<&str> = operation.ids.iter().map(String::as_str).collect();
    let mut manifest = read_private_manifest(center)?;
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
            write_manifests(center, &manifest)?;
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
                    action: CandidateAction::Quarantine,
                },
            )?;
            // Persist this reversible backup before attempting the restore. If the subsequent move
            // fails, neither item becomes an unlisted orphan in the root-owned vault.
            manifest.entries.push(backup);
            write_manifests(center, &manifest)?;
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
        #[cfg(unix)]
        restore_unix_metadata(&vault, entry.mode, entry.uid, entry.gid)?;
        #[cfg(not(unix))]
        let _ = (entry.mode, entry.uid, entry.gid);
        verified_rename(&vault, &original).map_err(|error| error.to_string())?;
        manifest.entries[index].status = "restored".into();
        write_manifests(center, &manifest)?;
    }
    Ok(())
}

#[cfg(unix)]
fn restore_unix_metadata(path: &Path, mode: u32, uid: u32, gid: u32) -> Result<(), String> {
    use std::os::fd::{FromRawFd, OwnedFd};
    let cpath = std::ffi::CString::new(path.as_os_str().as_encoded_bytes())
        .map_err(|_| "Restore path contains a NUL byte.".to_string())?;
    let fd = unsafe {
        libc::open(
            cpath.as_ptr(),
            libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    use std::os::fd::AsRawFd;
    if unsafe { libc::fchmod(fd.as_raw_fd(), (mode & 0o7777) as libc::mode_t) } != 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    if unsafe { libc::fchown(fd.as_raw_fd(), uid, gid) } != 0 {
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
    /// Root-owned, scanner-selected targets captured before any public result is written.  The
    /// remediation pass consumes this in-memory list and never reconstructs targets from UI text.
    candidates: Vec<Candidate>,
    network_candidates: Vec<crate::miner_scan::NetworkBlockCandidate>,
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
                    candidates: Vec::new(),
                    network_candidates: Vec::new(),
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
    let mut candidates: Vec<_> = crate::miner_scan::remediation_candidates()
        .into_iter()
        .map(|item| Candidate {
            path: item.path,
            scanner: NETWORK_ID,
            reason: item.reason,
            pid: item.pid,
            action: CandidateAction::Quarantine,
        })
        .collect();
    candidates.extend(
        crate::miner_scan::startup_remediation_candidates()
            .into_iter()
            .map(|item| Candidate {
                path: item.path,
                scanner: NETWORK_ID,
                reason: item.reason,
                pid: None,
                action: CandidateAction::DisableStartup,
            }),
    );
    let network_candidates = crate::miner_scan::network_remediation_candidates();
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
            candidates,
            network_candidates,
        },
    );
}

fn run_zero_breach(
    center: Arc<SecurityCenter>,
    tool: PathBuf,
    reports: PathBuf,
    home: PathBuf,
    deep: bool,
) {
    let id = if deep { DEEP_ID } else { ZERO_ID };
    center.progress(id, "Verifying pinned scanner", 0, 5, 0, 2_000);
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
    let mut command = match security_scan::privileged_command_for(&tool, &home) {
        Ok(command) => command,
        Err(error) => {
            center.finish(
                id,
                Outcome {
                    state: "unavailable",
                    summary: clean_text(&error, 500),
                    explanation: "The elevated worker refused an interpreter that was not fixed and operating-system controlled. The other scanners continue independently."
                        .into(),
                    findings: Vec::new(),
                    report_path: None,
                    candidates: Vec::new(),
                    network_candidates: Vec::new(),
                },
            );
            return;
        }
    };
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
    center.progress(id, "Explaining the local result", 95, 5, 20, 2_000);
    // Parse remediation targets while the report is still inside the administrator-owned run
    // directory.  Only this in-memory list is consumed after all scanners finish.
    let candidates = zero_breach_candidates(&json, id);
    let mut outcome = explain_zero_breach(&json, &text, status.code(), deep);
    outcome.candidates = candidates;
    center.finish(id, outcome);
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
            candidates: Vec::new(),
            network_candidates: Vec::new(),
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
        candidates: Vec::new(),
        network_candidates: Vec::new(),
    }
}

fn io_error(action: &str, error: std::io::Error) -> Outcome {
    Outcome {
        state: "error",
        summary: format!("Couldn't {action}: {error}"),
        explanation: "The scanner did not finish, so this result must not be treated as clean. Nothing was blocked or removed.".into(),
        findings: Vec::new(),
        report_path: None,
        candidates: Vec::new(),
        network_candidates: Vec::new(),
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
    fn privileged_worker_identity_is_bound_to_this_process() {
        let identity = running_worker_identity().unwrap();
        verify_worker_identity(&identity).unwrap();
        assert!(verify_worker_identity("substituted-worker").is_err());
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
    fn system_and_application_roots_are_never_automatic_targets() {
        #[cfg(unix)]
        for path in [
            "/System/Library/x",
            "/Library/LaunchDaemons/x.plist",
            "/Applications/App.app",
            "/private/etc/hosts",
            "/private/var/db/x",
            "/usr/bin/python3",
        ] {
            assert!(protected_path(Path::new(path)), "{path}");
        }
        #[cfg(unix)]
        assert!(!protected_path(Path::new("/usr/local/bin/example")));
    }

    #[cfg(unix)]
    #[test]
    fn verified_rename_refuses_a_link_source() {
        use std::os::unix::fs::symlink;
        let base = std::env::current_dir()
            .unwrap()
            .join("target")
            .join(format!("security-center-link-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(base.join("to")).unwrap();
        std::fs::write(base.join("real"), b"kept").unwrap();
        symlink(base.join("real"), base.join("linked")).unwrap();
        assert!(verified_rename(&base.join("linked"), &base.join("to/payload")).is_err());
        assert_eq!(std::fs::read(base.join("real")).unwrap(), b"kept");
        assert!(!base.join("to/payload").exists());
        let _ = std::fs::remove_dir_all(base);
    }

    #[cfg(unix)]
    #[test]
    fn quarantine_restore_and_permanent_delete_are_manifest_bounded() {
        let base = std::env::current_dir()
            .unwrap()
            .join("target")
            .join(format!("security-center-vault-{}", uuid::Uuid::new_v4()));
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
                action: CandidateAction::Quarantine,
            },
        )
        .unwrap();
        write_manifests(
            &center,
            &QuarantineManifest {
                version: 1,
                entries: vec![entry.clone()],
            },
        )
        .unwrap();
        assert!(!first.exists());
        assert_eq!(quarantine_status(&center).entries.len(), 1);

        apply_quarantine_operation(
            &data,
            &center,
            &QuarantineOperation {
                ids: vec![entry.id],
                overwrite: false,
            },
            false,
        )
        .unwrap();
        assert_eq!(std::fs::read(&first).unwrap(), b"test payload");
        assert!(quarantine_status(&center).entries.is_empty());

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
                action: CandidateAction::Quarantine,
            },
        )
        .unwrap();
        let mut manifest = read_private_manifest(&center).unwrap();
        manifest.entries.push(entry.clone());
        write_manifests(&center, &manifest).unwrap();
        apply_quarantine_operation(
            &data,
            &center,
            &QuarantineOperation {
                ids: vec![entry.id.clone()],
                overwrite: false,
            },
            true,
        )
        .unwrap();
        assert_eq!(
            read_private_manifest(&center)
                .unwrap()
                .entries
                .iter()
                .find(|item| item.id == entry.id)
                .unwrap()
                .status,
            "deleted"
        );
        let _ = std::fs::remove_dir_all(base);
    }

    #[cfg(unix)]
    #[test]
    fn public_quarantine_record_cannot_redirect_an_elevated_restore() {
        let base = std::env::current_dir()
            .unwrap()
            .join("target")
            .join(format!("security-center-record-{}", uuid::Uuid::new_v4()));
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
                action: CandidateAction::Quarantine,
            },
        )
        .unwrap();
        write_manifests(
            &center,
            &QuarantineManifest {
                version: 1,
                entries: vec![entry.clone()],
            },
        )
        .unwrap();

        let redirected = base.join("must-not-be-written");
        let mut public = read_public_manifest(&center);
        public.entries[0].original_path = redirected.display().to_string();
        let bytes = serde_json::to_vec(&public).unwrap();
        write_root_file(&public_manifest_path(&center), &bytes, 0o600).unwrap();
        apply_quarantine_operation(
            &data,
            &center,
            &QuarantineOperation {
                ids: vec![entry.id],
                overwrite: false,
            },
            false,
        )
        .unwrap();
        assert_eq!(std::fs::read(&original).unwrap(), b"payload");
        assert!(!redirected.exists());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn malformed_private_quarantine_record_fails_closed() {
        let root =
            std::env::temp_dir().join(format!("security-private-record-{}", uuid::Uuid::new_v4()));
        let vault = root.join("quarantine-vault");
        std::fs::create_dir_all(&vault).unwrap();
        std::fs::write(vault.join("manifest.json"), b"not a quarantine manifest").unwrap();
        assert!(read_private_manifest(&root).is_err());

        let id = uuid::Uuid::new_v4().to_string();
        let forged = QuarantineManifest {
            version: 1,
            entries: vec![QuarantineEntry {
                id,
                original_path: std::env::temp_dir()
                    .join("security-original")
                    .display()
                    .to_string(),
                detected_by: "test".into(),
                reason: "forged redirect".into(),
                action: "quarantine".into(),
                quarantined_ms: 1,
                size: 1,
                status: "quarantined".into(),
                vault_path: std::env::temp_dir()
                    .join("attacker-payload")
                    .display()
                    .to_string(),
                mode: 0,
                uid: 0,
                gid: 0,
            }],
        };
        std::fs::write(
            vault.join("manifest.json"),
            serde_json::to_vec(&forged).unwrap(),
        )
        .unwrap();
        assert!(read_private_manifest(&root).is_err());
        let _ = std::fs::remove_dir_all(root);
    }

    #[cfg(windows)]
    #[test]
    fn windows_handle_paths_compare_across_verbatim_prefixes() {
        assert!(windows_paths_equal(
            Path::new(r"\\?\C:\Users\example\Downloads"),
            Path::new(r"c:\users\example\downloads\")
        ));
        assert!(windows_paths_equal(
            Path::new(r"\\?\UNC\server\share\folder"),
            Path::new(r"\\server\share\folder")
        ));
        assert!(!windows_paths_equal(
            Path::new(r"C:\Users\example\Downloads"),
            Path::new(r"C:\Windows\System32")
        ));
    }

    #[cfg(windows)]
    #[test]
    fn windows_quarantine_move_is_bound_to_open_handles() {
        let base =
            std::env::temp_dir().join(format!("security-windows-move-{}", uuid::Uuid::new_v4()));
        let source_parent = base.join("source");
        let destination_parent = base.join("destination");
        std::fs::create_dir_all(&source_parent).unwrap();
        std::fs::create_dir_all(&destination_parent).unwrap();
        let source = source_parent.join("payload.bin");
        let destination = destination_parent.join("payload.bin");
        std::fs::write(&source, b"payload").unwrap();
        verified_rename(&source, &destination).unwrap();
        assert!(!source.exists());
        assert_eq!(std::fs::read(&destination).unwrap(), b"payload");
        let _ = std::fs::remove_dir_all(base);
    }

    #[cfg(windows)]
    #[test]
    fn precreated_user_writable_windows_security_folder_is_refused() {
        let root = std::env::temp_dir().join(format!(
            "security-precreated-windows-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir(&root).unwrap();
        assert!(!security_scan::windows_admin_controlled(&root, true));
        assert!(secure_create_dir(&root, 0o700, false).is_err());
        let _ = std::fs::remove_dir_all(root);
    }
}
