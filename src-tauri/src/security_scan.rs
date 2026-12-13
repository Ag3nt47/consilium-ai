//! Optional, low-priority host scanning with Zero Breach Toolkit.
//!
//! The scanner is deliberately external: Consilium never silently downloads security software.
//! Once the person installs the pinned, reviewed scanner into the app data folder, this adapter
//! runs its read-only quick scan only after the machine has stayed idle for five minutes. A new AI
//! turn or heavy host pressure stops the scan and leaves it due for the next idle window.

use crate::engine::Engine;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const DEFAULT_INTERVAL_HOURS: u32 = 24 * 7;
const MIN_INTERVAL_HOURS: u32 = 24;
const MAX_INTERVAL_HOURS: u32 = 24 * 30;
const IDLE_TICKS_REQUIRED: u8 = 5;
const START_PRESSURE_LIMIT: u8 = 35;
const STOP_PRESSURE_LIMIT: u8 = 75;
/// Memory alone only blocks a scan near exhaustion: macOS and Windows keep most RAM in use as
/// cache, so an ordinary 8 GB Mac sits at 60-70% and a 35% combined gate would never open.
const MEMORY_LIMIT: u8 = 90;
const RETRY_DELAY_MS: u64 = 15 * 60 * 1_000;
/// GitHub release v3.0.2 standalone Python asset, reviewed and pinned on 2026-11-16.
const ZERO_BREACH_SHA256: &str = "0b6df5f02c6b13256b735bfb55c1ef0a31ff0c762550910be9f66b4f5090dafb";

fn default_auto_remove() -> bool {
    false
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ScanSettings {
    /// Enabled by default, but inert until the separately approved scanner is installed.
    pub enabled: bool,
    pub interval_hours: u32,
    #[serde(default = "default_auto_remove")]
    pub auto_remove_malicious_extensions: bool,
}

impl Default for ScanSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            interval_hours: DEFAULT_INTERVAL_HOURS,
            auto_remove_malicious_extensions: false,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct ScanRecord {
    last_started_ms: u64,
    last_finished_ms: u64,
    last_exit_code: Option<i32>,
    last_summary: String,
    last_report: Option<String>,
}

#[derive(Debug, Default)]
struct Runtime {
    running: bool,
    idle_ticks: u8,
    retry_after_ms: u64,
    paused_reason: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScanStatus {
    pub installed: bool,
    pub verified: bool,
    pub tool_path: String,
    pub enabled: bool,
    pub interval_hours: u32,
    pub auto_remove_malicious_extensions: bool,
    pub running: bool,
    pub last_started_ms: u64,
    pub last_finished_ms: u64,
    pub last_exit_code: Option<i32>,
    pub last_summary: String,
    pub last_report: Option<String>,
    pub paused_reason: String,
}

pub struct Scanner {
    root: PathBuf,
    settings_path: PathBuf,
    record_path: PathBuf,
    settings: Mutex<ScanSettings>,
    record: Mutex<ScanRecord>,
    runtime: Mutex<Runtime>,
}

impl Scanner {
    pub fn open(data: &Path) -> Arc<Self> {
        let root = data.join("security");
        let settings_path = root.join("scanner.json");
        let record_path = root.join("last-scan.json");
        let mut settings: ScanSettings = read_json(&settings_path).unwrap_or_default();
        // Remediation now goes through Security Center's explicit native authorization and
        // reversible quarantine boundary. Older builds could silently remove a browser extension
        // after a scan; never carry that setting forward into the safer workflow.
        settings.auto_remove_malicious_extensions = false;
        let record = read_json(&record_path).unwrap_or_default();
        Arc::new(Self {
            root,
            settings_path,
            record_path,
            settings: Mutex::new(settings),
            record: Mutex::new(record),
            runtime: Mutex::new(Runtime::default()),
        })
    }

    /// Expected path for the pinned, cross-platform standalone scanner. Keeping it inside the app
    /// data folder prevents PATH substitution and gives every operating system one layout.
    fn tool_path(&self) -> PathBuf {
        self.root.join("zero-breach/zero-breach-toolkit.py")
    }

    /// The reviewed scanner and the private folder used by an explicit Security Center run.
    /// This does not start anything; the caller still creates unique report names and keeps the
    /// operation read-only.
    pub(crate) fn manual_scan_paths(&self) -> Result<(PathBuf, PathBuf), String> {
        let tool = self.tool_path();
        if !tool.is_file() {
            return Err(format!("Zero Breach isn't installed at {}", tool.display()));
        }
        verify_tool(&tool)?;
        let reports = self.root.join("reports");
        private_dir(&reports)?;
        Ok((tool, reports))
    }

    pub fn status(&self) -> ScanStatus {
        let tool = self.tool_path();
        let settings = self
            .settings
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let record = self
            .record
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let runtime = self.runtime.lock().unwrap_or_else(|p| p.into_inner());
        let installed = tool.is_file();
        let verified = installed && verify_tool(&tool).is_ok();
        ScanStatus {
            installed,
            verified,
            tool_path: tool.display().to_string(),
            enabled: settings.enabled,
            interval_hours: settings.interval_hours,
            auto_remove_malicious_extensions: settings.auto_remove_malicious_extensions,
            running: runtime.running,
            last_started_ms: record.last_started_ms,
            last_finished_ms: record.last_finished_ms,
            last_exit_code: record.last_exit_code,
            last_summary: record.last_summary,
            last_report: record.last_report,
            paused_reason: runtime.paused_reason.clone(),
        }
    }

    pub fn save_settings(&self, mut next: ScanSettings) -> Result<ScanStatus, String> {
        next.interval_hours = next
            .interval_hours
            .clamp(MIN_INTERVAL_HOURS, MAX_INTERVAL_HOURS);
        // Kept in the serialized shape for backwards compatibility. Security Center applies only
        // high-confidence scanner rules after one visible native authorization, so this older
        // extension-deletion path remains off.
        next.auto_remove_malicious_extensions = false;
        write_private_json(&self.settings_path, &next)?;
        *self.settings.lock().unwrap_or_else(|p| p.into_inner()) = next;
        Ok(self.status())
    }

    /// Schedules one immediate run, still respecting the idle/resource gate.
    pub fn request_run(&self) -> Result<ScanStatus, String> {
        let tool = self.tool_path();
        if !tool.is_file() {
            return Err(format!("Zero Breach isn't installed at {}", tool.display()));
        }
        verify_tool(&tool)?;
        let mut record = self.record.lock().unwrap_or_else(|p| p.into_inner());
        record.last_finished_ms = 0;
        record.last_summary = "Waiting for five idle minutes before the requested scan.".into();
        write_private_json(&self.record_path, &*record)?;
        let mut runtime = self.runtime.lock().unwrap_or_else(|p| p.into_inner());
        runtime.idle_ticks = 0;
        runtime.retry_after_ms = 0;
        runtime.paused_reason = "Waiting for the computer to be idle.".into();
        drop(runtime);
        drop(record);
        Ok(self.status())
    }

    pub async fn watch(self: Arc<Self>, engine: Arc<Engine>) {
        // Do not contend with application startup, resumed turns, or update checks.
        tokio::time::sleep(Duration::from_secs(60)).await;
        loop {
            self.tick(engine.clone());
            tokio::time::sleep(Duration::from_secs(60)).await;
        }
    }

    fn tick(self: &Arc<Self>, engine: Arc<Engine>) {
        let settings = self
            .settings
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let tool = self.tool_path();
        let now = crate::store::now_ms();
        let mut runtime = self.runtime.lock().unwrap_or_else(|p| p.into_inner());
        if runtime.running {
            return;
        }
        if !settings.enabled {
            runtime.idle_ticks = 0;
            runtime.paused_reason = "Background scans are off.".into();
            return;
        }
        if !tool.is_file() {
            runtime.idle_ticks = 0;
            runtime.paused_reason = "Waiting for the approved Zero Breach install.".into();
            return;
        }
        if let Err(error) = verify_tool(&tool) {
            runtime.idle_ticks = 0;
            runtime.paused_reason = error;
            return;
        }
        let record = self
            .record
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let interval_ms = u64::from(settings.interval_hours) * 60 * 60 * 1_000;
        if record.last_finished_ms > 0 && now.saturating_sub(record.last_finished_ms) < interval_ms
        {
            runtime.idle_ticks = 0;
            runtime.paused_reason = "Next scheduled scan is not due yet.".into();
            return;
        }
        if now < runtime.retry_after_ms {
            runtime.paused_reason = "A paused scan will retry after the computer settles.".into();
            return;
        }
        if !engine.running_ids().is_empty() {
            runtime.idle_ticks = 0;
            runtime.paused_reason = "Paused while an AI is working.".into();
            return;
        }
        let pressure = scan_load(&crate::pressure::sample());
        if pressure > START_PRESSURE_LIMIT {
            runtime.idle_ticks = 0;
            runtime.paused_reason = format!("Waiting for lower system load ({pressure}%).");
            return;
        }
        runtime.idle_ticks = runtime.idle_ticks.saturating_add(1);
        if runtime.idle_ticks < IDLE_TICKS_REQUIRED {
            runtime.paused_reason = format!(
                "Idle check {}/{}; the scan starts only after five quiet minutes.",
                runtime.idle_ticks, IDLE_TICKS_REQUIRED
            );
            return;
        }
        runtime.running = true;
        runtime.idle_ticks = 0;
        runtime.paused_reason.clear();
        drop(runtime);

        let scanner = self.clone();
        tauri::async_runtime::spawn(async move {
            let scanner_for_run = scanner.clone();
            let result =
                tokio::task::spawn_blocking(move || scanner_for_run.run(tool, engine)).await;
            if let Err(e) = result {
                scanner.finish(None, format!("Scanner task failed: {e}"), None);
            }
        });
    }

    fn run(&self, tool: PathBuf, engine: Arc<Engine>) {
        if let Err(error) = verify_tool(&tool) {
            self.finish(None, error, None);
            return;
        }
        let started = crate::store::now_ms();
        {
            let mut record = self.record.lock().unwrap_or_else(|p| p.into_inner());
            record.last_started_ms = started;
            record.last_summary = "Quick read-only scan is running.".into();
            record.last_exit_code = None;
            let _ = write_private_json(&self.record_path, &*record);
        }
        let reports = self.root.join("reports");
        if let Err(e) = private_dir(&reports) {
            self.finish(None, e, None);
            return;
        }
        let json = reports.join(format!("zero-breach-{started}.json"));
        let text = reports.join(format!("zero-breach-{started}.txt"));
        let log_path = reports.join(format!("zero-breach-{started}.log"));
        let log = match File::create(&log_path) {
            Ok(file) => file,
            Err(e) => {
                self.finish(
                    None,
                    format!("Couldn't create the private scan log: {e}"),
                    None,
                );
                return;
            }
        };
        set_private_file(&log_path);
        let mut command = command_for(&tool);
        let stdout = match log.try_clone() {
            Ok(file) => file,
            Err(e) => {
                self.finish(
                    None,
                    format!("Couldn't prepare the private scan log: {e}"),
                    None,
                );
                return;
            }
        };
        command
            .args(["--quick", "--no-menu", "--json"])
            .arg(&json)
            .args(["--report"])
            .arg(&text)
            .stdin(Stdio::null())
            .stdout(Stdio::from(stdout))
            .stderr(Stdio::from(log));
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(e) => {
                self.finish(None, format!("Couldn't start Zero Breach: {e}"), None);
                return;
            }
        };
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    let code = status.code();
                    let summary = match code {
                        Some(0) => "No known indicators or evidence gaps were reported by this scan.".to_string(),
                        Some(2) => "Zero Breach reported one or more actionable matches. Review the private report.".to_string(),
                        Some(3) => "No actionable match was reported, but some evidence could not be checked.".to_string(),
                        Some(c) => return self.finish(Some(c), format!("Zero Breach ended with exit code {c}."), None),
                        None => "Zero Breach was interrupted before it returned a result.".to_string(),
                    };
                    set_private_file(&json);
                    set_private_file(&text);
                    self.finish(code, summary, Some(text));
                    return;
                }
                Ok(None) => {}
                Err(e) => {
                    let _ = child.kill();
                    self.finish(None, format!("Couldn't monitor Zero Breach: {e}"), None);
                    return;
                }
            }
            let busy = !engine.running_ids().is_empty();
            let pressure = scan_load(&crate::pressure::sample());
            if busy || pressure >= STOP_PRESSURE_LIMIT {
                let _ = child.kill();
                let _ = child.wait();
                let why = if busy {
                    "Paused because AI work started; it will retry in the next idle window."
                        .to_string()
                } else {
                    format!(
                        "Paused because system load reached {pressure}%; it will retry when idle."
                    )
                };
                let mut runtime = self.runtime.lock().unwrap_or_else(|p| p.into_inner());
                runtime.running = false;
                runtime.retry_after_ms = crate::store::now_ms().saturating_add(RETRY_DELAY_MS);
                runtime.paused_reason = why.clone();
                drop(runtime);
                let mut record = self.record.lock().unwrap_or_else(|p| p.into_inner());
                record.last_summary = why;
                record.last_exit_code = None;
                let _ = write_private_json(&self.record_path, &*record);
                return;
            }
            std::thread::sleep(Duration::from_secs(5));
        }
    }

    fn finish(&self, code: Option<i32>, summary: String, report: Option<PathBuf>) {
        let mut record = self.record.lock().unwrap_or_else(|p| p.into_inner());
        record.last_finished_ms = crate::store::now_ms();
        record.last_exit_code = code;
        record.last_summary = summary;
        record.last_report = report.map(|p| p.display().to_string());
        let _ = write_private_json(&self.record_path, &*record);
        drop(record);
        let mut runtime = self.runtime.lock().unwrap_or_else(|p| p.into_inner());
        runtime.running = false;
        runtime.paused_reason.clear();
    }
}

/// Load figure the scan gates use: processor use, unless memory is close to running out.
fn scan_load(p: &crate::pressure::SystemPressure) -> u8 {
    if p.memory_percent >= MEMORY_LIMIT {
        p.memory_percent
    } else {
        p.cpu_percent
    }
}

pub(crate) fn command_for(tool: &Path) -> Command {
    if tool
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.eq_ignore_ascii_case("py"))
    {
        let python = if cfg!(windows) {
            find_program("python.exe").or_else(|| find_program("python3.exe"))
        } else {
            find_program("python3").or_else(|| Some(PathBuf::from("/usr/bin/python3")))
        }
        .unwrap_or_else(|| PathBuf::from("python3"));
        let mut command = Command::new(python);
        // Isolated mode ignores PYTHON* environment variables and the user site directory.  The
        // security-center worker also stages the verified script in a root-owned directory before
        // invoking it, so a same-named module beside the installed copy cannot be imported with
        // administrator privileges.  `-B` avoids creating root-owned bytecode in either location.
        command.args(["-I", "-B", "-X", "utf8"]).arg(tool);
        hide_console(command)
    } else {
        hide_console(Command::new(tool))
    }
}

#[cfg(windows)]
fn windows_known_folder_path(id: &windows_sys::core::GUID) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::SHGetKnownFolderPath;

    let mut raw = std::ptr::null_mut();
    if unsafe { SHGetKnownFolderPath(id, 0, std::ptr::null_mut(), &mut raw) } < 0
        || raw.is_null()
    {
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

/// True only when the exact Windows file/directory is not a reparse point, is owned by SYSTEM or
/// Administrators, and grants no write-like ACE to another identity.  This is deliberately more
/// restrictive than ordinary Program Files policy because this executable will run elevated.
#[cfg(windows)]
pub(crate) fn windows_admin_controlled(path: &Path, directory: bool) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{
        CloseHandle, LocalFree, GENERIC_ALL, GENERIC_WRITE, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSidToSidW, GetSecurityInfo, SE_FILE_OBJECT,
    };
    use windows_sys::Win32::Security::{
        EqualSid, GetAce, GetAclInformation, IsWellKnownSid, ACCESS_ALLOWED_ACE, ACE_HEADER,
        ACL_SIZE_INFORMATION, AclSizeInformation, DACL_SECURITY_INFORMATION, INHERIT_ONLY_ACE,
        OWNER_SECURITY_INFORMATION, PSID, WinBuiltinAdministratorsSid, WinLocalSystemSid,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, DELETE,
        FILE_APPEND_DATA, FILE_ATTRIBUTE_REPARSE_POINT, FILE_DELETE_CHILD,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE,
        FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_WRITE_ATTRIBUTES, FILE_WRITE_DATA, FILE_WRITE_EA,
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
            READ_CONTROL,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            flags,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return false;
    }
    let trusted = (|| {
        let mut file: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        if unsafe { GetFileInformationByHandle(handle, &mut file) } == 0
            || file.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
        {
            return false;
        }
        let mut owner = std::ptr::null_mut();
        let mut dacl = std::ptr::null_mut();
        let mut descriptor = std::ptr::null_mut();
        if unsafe {
            GetSecurityInfo(
                handle,
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut owner,
                std::ptr::null_mut(),
                &mut dacl,
                std::ptr::null_mut(),
                &mut descriptor,
            )
        } != 0
            || descriptor.is_null()
            || owner.is_null()
            || dacl.is_null()
        {
            if !descriptor.is_null() {
                unsafe { LocalFree(descriptor) };
            }
            return false;
        }
        let trusted_installer_text: Vec<u16> =
            "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464\0"
                .encode_utf16()
                .collect();
        let mut trusted_installer: PSID = std::ptr::null_mut();
        let has_trusted_installer = unsafe {
            ConvertStringSidToSidW(trusted_installer_text.as_ptr(), &mut trusted_installer)
        } != 0;
        let trusted_identity = |sid: PSID| {
            (unsafe { IsWellKnownSid(sid, WinBuiltinAdministratorsSid) }) != 0
                || (unsafe { IsWellKnownSid(sid, WinLocalSystemSid) }) != 0
                || (has_trusted_installer && (unsafe { EqualSid(sid, trusted_installer) }) != 0)
        };
        let result = (|| {
            if !trusted_identity(owner) {
                return false;
            }
            let mut size: ACL_SIZE_INFORMATION = unsafe { std::mem::zeroed() };
            if unsafe {
                GetAclInformation(
                    dacl,
                    (&mut size as *mut ACL_SIZE_INFORMATION).cast(),
                    std::mem::size_of::<ACL_SIZE_INFORMATION>() as u32,
                    AclSizeInformation,
                )
            } == 0
            {
                return false;
            }
            let dangerous = GENERIC_ALL
                | GENERIC_WRITE
                | DELETE
                | WRITE_DAC
                | WRITE_OWNER
                | FILE_WRITE_DATA
                | FILE_APPEND_DATA
                | FILE_WRITE_EA
                | FILE_WRITE_ATTRIBUTES
                | FILE_DELETE_CHILD;
            for index in 0..size.AceCount {
                let mut raw = std::ptr::null_mut();
                if unsafe { GetAce(dacl, index, &mut raw) } == 0 || raw.is_null() {
                    return false;
                }
                let header = unsafe { &*(raw as *const ACE_HEADER) };
                // An inherit-only CREATOR OWNER rule does not grant its placeholder SID access to
                // this object. Treating it as a live writer rejects normal protected Program
                // Files installations without improving the privilege boundary.
                if u32::from(header.AceFlags) & INHERIT_ONLY_ACE != 0 {
                    continue;
                }
                // ACCESS_ALLOWED, ACCESS_ALLOWED_OBJECT, and their callback variants.
                if ![0_u8, 5, 9, 11].contains(&header.AceType) {
                    continue;
                }
                let mask = unsafe { *(raw.cast::<u8>().add(4).cast::<u32>()) };
                if mask & dangerous == 0 {
                    continue;
                }
                if header.AceType != 0 {
                    return false;
                }
                let allowed = unsafe { &*(raw as *const ACCESS_ALLOWED_ACE) };
                let sid = (&allowed.SidStart as *const u32).cast_mut().cast();
                if !trusted_identity(sid) {
                    return false;
                }
            }
            true
        })();
        if has_trusted_installer {
            unsafe { LocalFree(trusted_installer) };
        }
        unsafe { LocalFree(descriptor) };
        result
    })();
    unsafe { CloseHandle(handle) };
    trusted
}

#[cfg(windows)]
fn trusted_windows_python() -> Option<PathBuf> {
    use windows_sys::Win32::UI::Shell::{FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX86};

    let mut candidates = Vec::new();
    for root in [
        windows_known_folder_path(&FOLDERID_ProgramFiles),
        windows_known_folder_path(&FOLDERID_ProgramFilesX86),
    ]
    .into_iter()
    .flatten()
    {
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if !name.starts_with("python") {
                continue;
            }
            let directory = entry.path();
            let executable = directory.join("python.exe");
            if executable.is_file()
                && windows_admin_controlled(&directory, true)
                && windows_admin_controlled(&executable, false)
            {
                candidates.push(executable);
            }
        }
    }
    candidates.sort();
    candidates.pop()
}

/// Builds the command used by the short-lived administrator worker.  Privileged execution must
/// never resolve an interpreter from the requesting user's PATH: same-user malware can replace a
/// per-user Python while the authorization prompt is open.  Unix installations use the fixed,
/// operating-system-managed interpreter and a minimal environment. Windows accepts only a
/// system-wide Program Files interpreter whose owner and ACL are administrator-controlled.
pub(crate) fn privileged_command_for(tool: &Path, home: &Path) -> Result<Command, String> {
    if !tool
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("py"))
    {
        return Err("the privileged scanner must be the reviewed Python source file".into());
    }

    #[cfg(windows)]
    {
        let python = trusted_windows_python().ok_or(
            "Zero Breach's elevated pass needs an administrator-managed Program Files Python on Windows; user PATH interpreters are refused.",
        )?;
        let system = windows_system_directory();
        let windows = system.parent().unwrap_or_else(|| Path::new(r"C:\Windows"));
        let mut command = Command::new(python);
        command
            .env_clear()
            .env("PATH", &system)
            .env("SystemRoot", windows)
            .env("HOME", home)
            .env("USERPROFILE", home)
            .current_dir(tool.parent().ok_or("the staged scanner has no parent folder")?)
            .args(["-I", "-B", "-X", "utf8"])
            .arg(tool);
        return Ok(hide_console(command));
    }

    #[cfg(unix)]
    {
        let python = Path::new("/usr/bin/python3");
        let metadata = std::fs::symlink_metadata(python)
            .map_err(|error| format!("The protected Python interpreter is unavailable: {error}"))?;
        if !metadata.is_file() && !metadata.file_type().is_symlink() {
            return Err("The protected Python interpreter is not a file.".into());
        }
        let resolved = std::fs::canonicalize(python)
            .map_err(|error| format!("The protected Python interpreter is invalid: {error}"))?;
        if !resolved.starts_with("/usr") || resolved.starts_with("/usr/local") {
            return Err(
                "The protected Python interpreter resolves outside the operating-system Python tree."
                    .into(),
            );
        }
        let mut command = Command::new(python);
        command
            .env_clear()
            .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
            .env("HOME", home)
            .args(["-I", "-B", "-X", "utf8"])
            .arg(tool);
        Ok(hide_console(command))
    }
}

/// The scan runs in the background while the computer is idle; on Windows a console program
/// started from a GUI app gets its own visible window unless told not to.
#[cfg_attr(not(windows), allow(unused_mut))]
fn hide_console(mut command: Command) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    command
}

fn find_program(name: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|p| p.join(name))
            .find(|p| p.is_file())
    })
}

pub(crate) fn verify_tool(path: &Path) -> Result<(), String> {
    verified_tool_bytes(path).map(|_| ())
}

/// Reads and verifies the exact bytes which a privileged caller can then stage in a trusted
/// directory.  Returning the verified buffer closes the verify-then-copy race that would exist if
/// the source path were opened a second time after its digest was checked.
pub(crate) fn verified_tool_bytes(path: &Path) -> Result<Vec<u8>, String> {
    let bytes = fs::read(path)
        .map_err(|e| format!("Couldn't read the Zero Breach scanner: {e}"))?;
    let digest = Sha256::digest(&bytes);
    let actual: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    if actual == ZERO_BREACH_SHA256 {
        Ok(bytes)
    } else {
        Err(
            "The Zero Breach scanner doesn't match the reviewed v3.0.2 SHA-256; it will not run."
                .into(),
        )
    }
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

fn write_private_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        private_dir(parent)?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(
        &tmp,
        serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    set_private_file(&tmp);
    crate::store::replace_file(&tmp, path).map_err(|e| e.to_string())?;
    set_private_file(path);
    Ok(())
}

pub(crate) fn private_dir(path: &Path) -> Result<(), String> {
    fs::create_dir_all(path).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub(crate) fn set_private_file(_path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(_path, fs::Permissions::from_mode(0o600));
    }
}

/// Extracts all valid Chromium extension IDs (32 chars in a..=p) from a Zero Breach report.
pub fn parse_malicious_extension_ids(report_json: &str) -> Vec<String> {
    let mut ids = std::collections::BTreeSet::new();
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(report_json) {
        if let Some(doors) = value.get("doors").and_then(|d| d.as_array()) {
            for door in doors {
                if door.get("door").and_then(|d| d.as_str()) == Some("browser:malicious-extension") {
                    if let Some(observed) = door.get("observed").and_then(|o| o.as_str()) {
                        for segment in observed.split('[') {
                            if let Some(candidate) = segment.split(']').next() {
                                if candidate.len() == 32 && candidate.chars().all(|c| ('a'..='p').contains(&c)) {
                                    ids.insert(candidate.to_string());
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    ids.into_iter().collect()
}

pub fn chromium_user_data_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            let app_sup = PathBuf::from(home).join("Library/Application Support");
            roots.push(app_sup.join("Google/Chrome"));
            roots.push(app_sup.join("Google/Chrome Canary"));
            roots.push(app_sup.join("Chromium"));
            roots.push(app_sup.join("Microsoft Edge"));
            roots.push(app_sup.join("Microsoft Edge Canary"));
            roots.push(app_sup.join("Microsoft Edge Dev"));
            roots.push(app_sup.join("BraveSoftware/Brave-Browser"));
            roots.push(app_sup.join("Vivaldi"));
            roots.push(app_sup.join("Arc/User Data"));
        }
    }
    #[cfg(windows)]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let local_dir = PathBuf::from(local);
            roots.push(local_dir.join("Google\\Chrome\\User Data"));
            roots.push(local_dir.join("Google\\Chrome SxS\\User Data"));
            roots.push(local_dir.join("Microsoft\\Edge\\User Data"));
            roots.push(local_dir.join("Microsoft\\Edge SxS\\User Data"));
            roots.push(local_dir.join("Microsoft\\Edge Dev\\User Data"));
            roots.push(local_dir.join("BraveSoftware\\Brave-Browser\\User Data"));
            roots.push(local_dir.join("Chromium\\User Data"));
            roots.push(local_dir.join("Vivaldi\\User Data"));
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(home) = std::env::var_os("HOME") {
            let cfg = PathBuf::from(home).join(".config");
            roots.push(cfg.join("google-chrome"));
            roots.push(cfg.join("google-chrome-beta"));
            roots.push(cfg.join("google-chrome-unstable"));
            roots.push(cfg.join("chromium"));
            roots.push(cfg.join("microsoft-edge"));
            roots.push(cfg.join("microsoft-edge-dev"));
            roots.push(cfg.join("BraveSoftware/Brave-Browser"));
            roots.push(cfg.join("vivaldi"));
        }
    }
    roots.retain(|r| r.is_dir());
    roots
}

pub fn remove_browser_extension_in_roots(roots: &[PathBuf], extension_id: &str) -> Vec<PathBuf> {
    if extension_id.len() != 32 || !extension_id.chars().all(|c| ('a'..='p').contains(&c)) {
        return Vec::new();
    }
    let mut removed = Vec::new();
    let subdirs = [
        "Extensions",
        "Sync Extension Settings",
        "Local Extension Settings",
        "Extension Rules",
        "Extension State",
    ];

    for root in roots {
        let entries = match fs::read_dir(root) {
            Ok(e) => e,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let profile_path = entry.path();
            if !profile_path.is_dir() {
                continue;
            }
            for sub in &subdirs {
                let target = profile_path.join(sub).join(extension_id);
                if target.is_dir() && fs::remove_dir_all(&target).is_ok() {
                    removed.push(target);
                }
            }
        }
    }
    removed
}

pub fn browser_for_root(root: &Path) -> &'static str {
    let s = root.to_string_lossy().to_ascii_lowercase();
    if s.contains("edge") {
        "Microsoft Edge"
    } else if s.contains("brave") {
        "Brave"
    } else if s.contains("vivaldi") {
        "Vivaldi"
    } else if s.contains("arc") {
        "Arc"
    } else if s.contains("chromium") {
        "Chromium"
    } else {
        "Google Chrome"
    }
}

pub fn browser_process_names(browser: &str) -> &'static [&'static str] {
    match browser {
        "Microsoft Edge" => &[
            "msedge",
            "msedge.exe",
            "microsoft edge",
            "microsoft-edge",
            "microsoft edge dev",
            "microsoft edge canary",
        ],
        "Brave" => &["brave", "brave.exe", "brave browser", "brave-browser"],
        "Vivaldi" => &["vivaldi", "vivaldi.exe"],
        "Arc" => &["arc", "arc.exe"],
        "Chromium" => &["chromium", "chromium.exe", "chromium-browser"],
        _ => &[
            "chrome",
            "chrome.exe",
            "google chrome",
            "google-chrome",
            "google-chrome-beta",
            "google-chrome-unstable",
            "google chrome canary",
        ],
    }
}

pub fn is_browser_running(browser: &str, active_processes: &[String]) -> bool {
    let targets = browser_process_names(browser);
    active_processes.iter().any(|proc_name| {
        let p_lower = proc_name.to_ascii_lowercase();
        let trimmed = p_lower.strip_suffix(".exe").unwrap_or(&p_lower);
        targets.iter().any(|&target| {
            let t_trimmed = target.strip_suffix(".exe").unwrap_or(target);
            trimmed == t_trimmed || p_lower.starts_with(target)
        })
    })
}

#[allow(dead_code)]
pub fn running_processes() -> Result<Vec<String>, String> {
    running_processes_with(sysinfo::System::new())
}

fn running_processes_with(system: Result<sysinfo::System, sysinfo::Error>) -> Result<Vec<String>, String> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate};
    let mut sys = system.map_err(|e| format!("Couldn't inspect running browsers; extensions were left unchanged: {e}"))?;
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing(),
    );
    Ok(sys.processes()
        .values()
        .map(|p| p.name().to_string_lossy().into_owned())
        .collect())
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RemovalOutcome {
    pub removed_ids: Vec<String>,
    pub skipped_browsers: Vec<String>,
}

pub fn remove_browser_extensions_safe(
    roots: &[PathBuf],
    extension_ids: &[String],
    active_processes: &[String],
) -> RemovalOutcome {
    let mut outcome = RemovalOutcome::default();
    for root in roots {
        let browser = browser_for_root(root);
        if is_browser_running(browser, active_processes) {
            if !outcome.skipped_browsers.iter().any(|b| b == browser) {
                outcome.skipped_browsers.push(browser.to_string());
            }
            continue;
        }
        for id in extension_ids {
            let paths = remove_browser_extension_in_roots(std::slice::from_ref(root), id);
            if !paths.is_empty() && !outcome.removed_ids.iter().any(|r| r == id) {
                outcome.removed_ids.push(id.clone());
            }
        }
    }
    outcome
}

#[allow(dead_code)]
pub fn auto_remove_malicious_extensions_with_processes(
    report_path: &Path,
    active_processes: &[String],
) -> Result<RemovalOutcome, String> {
    let content = fs::read_to_string(report_path).map_err(|e| e.to_string())?;
    let ids = parse_malicious_extension_ids(&content);
    if ids.is_empty() {
        return Ok(RemovalOutcome::default());
    }
    let roots = chromium_user_data_roots();
    Ok(remove_browser_extensions_safe(&roots, &ids, active_processes))
}

#[allow(dead_code)]
pub fn auto_remove_malicious_extensions(report_path: &Path) -> Result<RemovalOutcome, String> {
    let procs = running_processes()?;
    auto_remove_malicious_extensions_with_processes(report_path, &procs)
}

#[cfg(test)]
mod tests {
    #[test]
    fn python_scanner_uses_isolated_mode_without_bytecode() {
        let command = super::command_for(std::path::Path::new("scanner.py"));
        let args: Vec<_> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(&args[..4], &["-I", "-B", "-X", "utf8"]);
        assert_eq!(args.last().map(String::as_str), Some("scanner.py"));
    }

    #[cfg(unix)]
    #[test]
    fn privileged_python_is_fixed_and_does_not_inherit_the_user_path() {
        let command = super::privileged_command_for(
            std::path::Path::new("scanner.py"),
            std::path::Path::new("/Users/security-test"),
        )
        .unwrap();
        assert_eq!(command.get_program(), "/usr/bin/python3");
        let environment: std::collections::BTreeMap<_, _> = command
            .get_envs()
            .map(|(key, value)| {
                (
                    key.to_string_lossy().into_owned(),
                    value.map(|value| value.to_string_lossy().into_owned()),
                )
            })
            .collect();
        assert_eq!(
            environment.get("PATH").and_then(|value| value.as_deref()),
            Some("/usr/bin:/bin:/usr/sbin:/sbin")
        );
        assert_eq!(
            environment.get("HOME").and_then(|value| value.as_deref()),
            Some("/Users/security-test")
        );
    }

    #[test]
    fn failed_browser_inventory_is_an_error_instead_of_an_empty_process_list() {
        let denied = sysinfo::Error::Io(std::io::ErrorKind::PermissionDenied.into());
        let error = super::running_processes_with(Err(denied)).unwrap_err();
        assert!(error.contains("Couldn't inspect running browsers"));
        assert!(error.contains("extensions were left unchanged"));
    }

    #[test]
    fn ordinary_memory_use_does_not_block_an_idle_scan() {
        let mut p = crate::pressure::sample();
        p.cpu_percent = 10;
        p.memory_percent = 65;
        assert_eq!(scan_load(&p), 10);
        p.memory_percent = 95;
        assert_eq!(scan_load(&p), 95);
    }

    use super::*;

    #[test]
    fn settings_are_private_and_interval_is_bounded() {
        let root =
            std::env::temp_dir().join(format!("consilium-security-{}", uuid::Uuid::new_v4()));
        let scanner = Scanner::open(&root);
        scanner
            .save_settings(ScanSettings {
                enabled: false,
                interval_hours: 1,
                auto_remove_malicious_extensions: true,
            })
            .unwrap();
        let status = scanner.status();
        assert!(!status.enabled);
        assert_eq!(status.interval_hours, MIN_INTERVAL_HOURS);
        assert!(!status.auto_remove_malicious_extensions);
        let again = Scanner::open(&root);
        assert_eq!(again.status().interval_hours, MIN_INTERVAL_HOURS);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(root.join("security/scanner.json"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
        }
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn missing_tool_is_reported_without_running_anything() {
        let root =
            std::env::temp_dir().join(format!("consilium-security-{}", uuid::Uuid::new_v4()));
        let scanner = Scanner::open(&root);
        assert!(!scanner.status().installed);
        assert!(scanner
            .request_run()
            .unwrap_err()
            .contains("isn't installed"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn an_unreviewed_scanner_is_refused() {
        let root =
            std::env::temp_dir().join(format!("consilium-security-{}", uuid::Uuid::new_v4()));
        let scanner = Scanner::open(&root);
        let tool = scanner.tool_path();
        private_dir(tool.parent().unwrap()).unwrap();
        fs::write(&tool, b"print('not the reviewed release')").unwrap();
        let status = scanner.status();
        assert!(status.installed);
        assert!(!status.verified);
        assert!(scanner.request_run().unwrap_err().contains("doesn't match"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn parses_malicious_extension_ids_from_report_doors() {
        let json = r#"{
            "doors": [
                {
                    "door": "browser:malicious-extension",
                    "observed": "Protecto Whois Search™ [dkcjihabohaldgjkdmenepolojcjdaah] in chrome Default - malicious"
                },
                {
                    "door": "browser:malicious-extension",
                    "observed": "Verify Site Safety for Chrome [dkcjihabohaldgjkdmenepolojcjdaah] in edge Default - malicious"
                },
                {
                    "door": "browser:ad-blocker",
                    "observed": "uBlock Origin"
                }
            ]
        }"#;
        let ids = parse_malicious_extension_ids(json);
        assert_eq!(ids, vec!["dkcjihabohaldgjkdmenepolojcjdaah".to_string()]);
    }

    #[test]
    fn removes_matching_extension_directories_and_preserves_others() {
        let root =
            std::env::temp_dir().join(format!("consilium-ext-test-{}", uuid::Uuid::new_v4()));
        let profile = root.join("Default");
        let bad_id = "dkcjihabohaldgjkdmenepolojcjdaah";
        let good_id = "cjpalhdlnbpafiamejdnhcphjbkeiagm";

        let bad_ext = profile.join("Extensions").join(bad_id).join("1.0.0");
        let bad_sync = profile.join("Sync Extension Settings").join(bad_id);
        let good_ext = profile.join("Extensions").join(good_id).join("1.0.0");

        fs::create_dir_all(&bad_ext).unwrap();
        fs::create_dir_all(&bad_sync).unwrap();
        fs::create_dir_all(&good_ext).unwrap();
        fs::write(bad_ext.join("manifest.json"), b"{}").unwrap();
        fs::write(good_ext.join("manifest.json"), b"{}").unwrap();

        let removed = remove_browser_extension_in_roots(std::slice::from_ref(&root), bad_id);
        assert_eq!(removed.len(), 2);
        assert!(!profile.join("Extensions").join(bad_id).exists());
        assert!(!profile.join("Sync Extension Settings").join(bad_id).exists());
        assert!(profile.join("Extensions").join(good_id).exists());

        let invalid = remove_browser_extension_in_roots(std::slice::from_ref(&root), "../../etc/passwd");
        assert!(invalid.is_empty());

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn legacy_auto_remove_setting_is_forced_off() {
        let root =
            std::env::temp_dir().join(format!("consilium-sec-test-{}", uuid::Uuid::new_v4()));
        let scanner = Scanner::open(&root);
        let status = scanner.status();
        assert!(!status.auto_remove_malicious_extensions);

        scanner
            .save_settings(ScanSettings {
                enabled: true,
                interval_hours: 48,
                auto_remove_malicious_extensions: true,
            })
            .unwrap();

        let updated = scanner.status();
        assert!(!updated.auto_remove_malicious_extensions);
        assert_eq!(updated.interval_hours, 48);

        let reloaded = Scanner::open(&root);
        assert!(!reloaded.status().auto_remove_malicious_extensions);

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn skips_extension_cleanup_when_browser_is_running() {
        let root =
            std::env::temp_dir().join(format!("consilium-running-browser-test-{}", uuid::Uuid::new_v4()));
        let profile = root.join("Default");
        let bad_id = "dkcjihabohaldgjkdmenepolojcjdaah";

        let bad_ext = profile.join("Extensions").join(bad_id).join("1.0.0");
        fs::create_dir_all(&bad_ext).unwrap();
        fs::write(bad_ext.join("manifest.json"), b"{}").unwrap();

        // When browser process (e.g. "Google Chrome") is active, nothing is deleted.
        let active = vec!["Google Chrome".to_string()];
        let outcome = remove_browser_extensions_safe(
            std::slice::from_ref(&root),
            &[bad_id.to_string()],
            &active,
        );
        assert!(outcome.removed_ids.is_empty());
        assert_eq!(outcome.skipped_browsers, vec!["Google Chrome".to_string()]);
        assert!(bad_ext.exists(), "Extension files must not be deleted while browser is running");

        // When browser is closed, cleanup proceeds.
        let closed: Vec<String> = Vec::new();
        let outcome_closed = remove_browser_extensions_safe(
            std::slice::from_ref(&root),
            &[bad_id.to_string()],
            &closed,
        );
        assert_eq!(outcome_closed.removed_ids, vec![bad_id.to_string()]);
        assert!(outcome_closed.skipped_browsers.is_empty());
        assert!(!bad_ext.exists(), "Extension files should be removed once browser is closed");

        let _ = fs::remove_dir_all(root);
    }
}
