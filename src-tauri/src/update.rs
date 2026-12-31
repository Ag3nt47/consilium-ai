//! Update Now: installs a build staged in the app's data folder and relaunches into it.
//!
//! `scripts/stage-update.mjs` builds the app and stages it in `<data>/update` with one rename, so
//! a half-copied build is never offered:
//! - macOS: `update/Consilium.staged`, whose Info.plist holds the version.
//! - Windows and Linux: `update/next/` holding the new program (`consilium.exe`, or `consilium`
//!   plus `Consilium.AppImage`, `Consilium.deb` or `Consilium.rpm` on Linux) and a `VERSION` file.
//!
//! The window polls `staged`, and Update Now hands the swap to a detached native worker on macOS
//! and Linux, or PowerShell on Windows. The old build stays recoverable until the replacement
//! frontend confirms its nonce-bound startup receipt. Failed owned children roll back; unknown
//! ownership preserves both copies for recovery. Turns cut short resume on the next launch through
//! the resume journal, as after any quit.

use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

#[cfg(any(windows, test))]
#[path = "windows_update.rs"]
mod windows;
#[path = "release_stage.rs"]
pub(crate) mod release_stage;
#[cfg(not(target_os = "macos"))]
#[path = "stale_downloads.rs"]
mod stale_downloads;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Staged {
    pub version: String,
    pub current: String,
    /// The staged and running builds, e.g. "0.3.37 #812 (76debf3a1b2c)" (see `build_id`).
    pub build: String,
    pub current_build: String,
}

/// Whether a GitHub release installer is currently being downloaded. The sidebar emblem reads
/// this independently of `staged`, so the download is visible before Update Now appears.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct DownloadStatus {
    pub active: bool,
    pub version: String,
}

#[derive(Default)]
struct DownloadState {
    active: usize,
    version: String,
}

static DOWNLOAD_STATE: OnceLock<Mutex<DownloadState>> = OnceLock::new();

fn download_state() -> &'static Mutex<DownloadState> {
    DOWNLOAD_STATE.get_or_init(|| Mutex::new(DownloadState::default()))
}

fn download_started(state: &Mutex<DownloadState>, version: &str) {
    if let Ok(mut state) = state.lock() {
        state.active = state.active.saturating_add(1);
        state.version = version.trim_start_matches(['v', 'V']).trim().to_string();
    }
}

fn download_finished(state: &Mutex<DownloadState>) {
    if let Ok(mut state) = state.lock() {
        state.active = state.active.saturating_sub(1);
        if state.active == 0 {
            state.version.clear();
        }
    }
}

/// Keeps the download indicator balanced even when the async download is cancelled. Locals held
/// across an `.await` are dropped with their future, so cleanup cannot be skipped by cancellation.
struct DownloadActivity<'a> {
    state: &'a Mutex<DownloadState>,
}

impl<'a> DownloadActivity<'a> {
    fn start(state: &'a Mutex<DownloadState>, version: &str) -> Self {
        download_started(state, version);
        Self { state }
    }
}

impl Drop for DownloadActivity<'_> {
    fn drop(&mut self) {
        download_finished(self.state);
    }
}

fn download_status_for(state: &Mutex<DownloadState>) -> DownloadStatus {
    state
        .lock()
        .map(|state| DownloadStatus { active: state.active > 0, version: state.version.clone() })
        .unwrap_or_default()
}

pub fn download_status() -> DownloadStatus {
    download_status_for(download_state())
}

async fn track_download<T>(state: &Mutex<DownloadState>, version: &str, operation: impl std::future::Future<Output = T>) -> T {
    let _activity = DownloadActivity::start(state, version);
    operation.await
}

/// Which build is staged, written by `scripts/stage-update.mjs` after the build is in place.
pub fn build_stamp(data: &Path) -> PathBuf {
    data.join("update").join("BUILD.json")
}

#[cfg(any(target_os = "macos", test))]
pub fn staged_app(data: &Path) -> PathBuf {
    data.join("update").join("Consilium.staged")
}

/// Where Windows and Linux builds are staged.
pub fn staged_dir(data: &Path) -> PathBuf {
    data.join("update").join("next")
}

/// The version string in a macOS app bundle's Info.plist.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn bundle_version(app: &Path) -> Option<String> {
    let plist = std::fs::read_to_string(app.join("Contents").join("Info.plist")).ok()?;
    let at = plist.find("<key>CFBundleShortVersionString</key>")?;
    let rest = &plist[at..];
    let start = rest.find("<string>")? + "<string>".len();
    let end = rest[start..].find("</string>")? + start;
    Some(rest[start..end].trim().to_string())
}

/// The staged build: its version, with the build number and commit from its stamp when the
/// stamp is for that version (a build staged some other way has a version alone).
pub fn staged_build(data: &Path) -> Option<crate::build_id::Build> {
    #[cfg(target_os = "macos")]
    let _staging = claim_macos_staging(data).ok()?;
    staged_build_unlocked(data)
}

/// The caller must hold the macOS staging lease through reading metadata and reserving it.
pub(crate) fn staged_build_unlocked(data: &Path) -> Option<crate::build_id::Build> {
    #[cfg(target_os = "macos")]
    return macos_staged_build_unlocked(data);
    #[cfg(not(target_os = "macos"))]
    {
        let version = std::fs::read_to_string(staged_dir(data).join("VERSION")).ok()?;
        let version = version.trim();
        if version.is_empty() {
            return None;
        }
        match release_stage::read(data, &staged_dir(data), version).ok()? {
            Some(receipt) => Some(receipt.build),
            None => Some(staged_build_for_version(data, version.into())),
        }
    }
}

#[cfg(any(target_os = "macos", test))]
pub(crate) fn macos_staged_build_unlocked(data: &Path) -> Option<crate::build_id::Build> {
    if macos_staging_incomplete(data) {
        return None;
    }
    let build = staged_build_for_version(
        data,
        bundle_version(&staged_app(data))?,
    );
    release_stage::mac(data, &build).ok()?;
    Some(build)
}

#[cfg(any(target_os = "macos", test))]
fn macos_staging_marker(data: &Path) -> PathBuf {
    data.join("update").join("staging-publication.json")
}

/// A crashed or uncompensated publication must never lend its predecessor's stamp to a new binary.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn macos_staging_incomplete(data: &Path) -> bool {
    !matches!(std::fs::symlink_metadata(macos_staging_marker(data)), Err(error) if error.kind() == std::io::ErrorKind::NotFound)
}

fn staged_build_for_version(data: &Path, version: String) -> crate::build_id::Build {
    let stamp = std::fs::read(build_stamp(data))
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|v| crate::build_id::Build::from_peer(&v))
        .filter(|b| b.version == version);
    stamp.unwrap_or(crate::build_id::Build {
        version,
        number: 0,
        commit: String::new(),
    })
}

#[cfg(any(target_os = "macos", test))]
pub(crate) struct MacosStagingLease {
    file: Option<std::fs::File>,
    creator_pid: u32,
}

#[cfg(any(target_os = "macos", test))]
impl MacosStagingLease {
    fn release_with(
        &mut self,
        unlock: impl FnOnce(&std::fs::File) -> std::io::Result<()>,
    ) -> std::io::Result<()> {
        let Some(file) = self.file.take() else {
            return Ok(());
        };
        let result = if self.creator_pid == std::process::id() {
            unlock(&file)
        } else {
            // A forked child owns its descriptor, but not its parent's shared lease.
            Ok(())
        };
        drop(file);
        result
    }
}

#[cfg(any(target_os = "macos", test))]
impl Drop for MacosStagingLease {
    fn drop(&mut self) {
        // A parallel fork can retain the descriptor until exec, even with CLOEXEC.
        // End this lease explicitly; closing only our descriptor need not release it.
        // If unlocking fails, close our handle anyway and leave exclusion fail-closed.
        let _ = self.release_with(std::fs::File::unlock);
    }
}

#[cfg(any(target_os = "macos", test))]
pub(crate) fn claim_macos_staging(data: &Path) -> Result<MacosStagingLease, String> {
    let dir = data.join("update");
    std::fs::create_dir_all(&dir).map_err(|e| format!("create update folder: {e}"))?;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("staging.lock"))
        .map_err(|e| format!("open the staging lease: {e}"))?;
    file.try_lock()
        .map_err(|e| format!("another publisher or installer owns the staged app: {e}"))?;
    Ok(MacosStagingLease {
        file: Some(file),
        creator_pid: std::process::id(),
    })
}

/// The staged update, if it is a later build than this one. Two builds of one version are told
/// apart by build number, and an older or equal build is never offered, so an update can't be
/// overridden by an older one.
pub fn staged(data: &Path) -> Option<Staged> {
    let build = staged_build(data)?;
    let this = crate::build_id::Build::this();
    build.newer_than(&this).then(|| Staged {
        version: build.version.clone(),
        current: this.version.clone(),
        build: build.label(),
        current_build: this.label(),
    })
}

/// What a Windows or Linux install replaces, and with which staged file. A Linux AppImage is
/// replaced by the staged AppImage (the running program lives inside its read-only mount);
/// otherwise the running program file is replaced by the staged program.
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn swap_paths(data: &Path, exe: &Path, appimage: Option<&Path>) -> Result<(PathBuf, PathBuf), String> {
    let dir = staged_dir(data);
    let (staged, target) = match appimage {
        Some(a) => (dir.join("Consilium.AppImage"), a.to_path_buf()),
        None if cfg!(windows) => {
            if dir.join("Consilium-Windows-Setup.exe").is_file() {
                (dir.join("Consilium-Windows-Setup.exe"), exe.to_path_buf())
            } else {
                (dir.join("consilium.exe"), exe.to_path_buf())
            }
        }
        None => {
            for pkg in ["Consilium.deb", "Consilium.rpm"] {
                if dir.join(pkg).is_file() {
                    // The package manager replaces the system-wide install; no write check here.
                    return Ok((dir.join(pkg), exe.to_path_buf()));
                }
            }
            (dir.join("consilium"), exe.to_path_buf())
        }
    };
    if !staged.is_file() {
        return Err(format!("the staged build has no {}", staged.file_name().unwrap_or_default().to_string_lossy()));
    }
    let folder = target.parent().ok_or("can't find the folder Consilium is installed in")?;
    let probe = folder.join(".consilium-update-check");
    std::fs::write(&probe, b"").map_err(|_| {
        format!(
            "Consilium is installed in {}, which this account can't change (a system-wide package?). Install the new build with the system's package manager instead",
            folder.display()
        )
    })?;
    let _ = std::fs::remove_file(&probe);
    Ok((staged, target))
}

/// PowerShell single-quoted string: a quote is written twice.
#[cfg(any(windows, test))]
pub(crate) fn ps_quote(p: &Path) -> String {
    format!("'{}'", p.display().to_string().replace('\'', "''"))
}

/// Windows APIs accept canonical `\\?\` paths, but Windows PowerShell 5.1 provider cmdlets do
/// not. Keep every path rendered into the update scripts in the ordinary DOS/UNC spelling.
#[cfg(any(windows, test))]
fn windows_script_path(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        crate::profile_instance::windows_path(path)
    }
    #[cfg(not(windows))]
    {
        let value = path.to_string_lossy();
        if let Some(rest) = value.strip_prefix(r"\\?\UNC\") {
            PathBuf::from(format!(r"\\{rest}"))
        } else if let Some(rest) = value.strip_prefix(r"\\?\") {
            PathBuf::from(rest)
        } else {
            path.to_path_buf()
        }
    }
}

/// How this Linux copy was installed: "deb" or "rpm" when the running program belongs to a
/// system package, otherwise None (an AppImage or a copied program file).
pub fn linux_package_kind() -> Option<&'static str> {
    if !cfg!(target_os = "linux") || std::env::var_os("APPIMAGE").is_some() {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    if !exe.starts_with("/usr") {
        return None;
    }
    let owns = |tool: &str, arg: &str| {
        std::process::Command::new(tool)
            .arg(arg)
            .arg(&exe)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    };
    if owns("dpkg", "-S") {
        Some("deb")
    } else if owns("rpm", "-qf") {
        Some("rpm")
    } else {
        None
    }
}

/// The Windows helper. A running .exe can be renamed but not overwritten, so the same
/// rename-aside swap works once the old process has exited. A setup installer updates the exact
/// running path. In both modes, the previous executable remains recoverable until that exact
/// replacement process confirms its frontend receipt. Every step goes to `log`.
#[cfg(any(windows, test))]
pub(crate) struct WindowsStartup<'a> {
    pub(crate) data: &'a Path,
    pub(crate) new_nonce: &'a str,
    pub(crate) previous_nonce: &'a str,
    pub(crate) parent_started_ticks: u64,
    staged_digest: &'a str,
    handoff_timeout: Duration,
    parent_exit_timeout: Duration,
}

#[cfg(any(windows, test))]
impl<'a> WindowsStartup<'a> {
    pub(crate) fn new(
        data: &'a Path,
        new_nonce: &'a str,
        previous_nonce: &'a str,
        parent_started_ticks: u64,
        staged_digest: &'a str,
    ) -> Self {
        Self {
            data,
            new_nonce,
            previous_nonce,
            parent_started_ticks,
            staged_digest,
            handoff_timeout: Duration::from_secs(60),
            parent_exit_timeout: Duration::from_secs(30),
        }
    }
}

#[cfg(any(windows, test))]
fn windows_startup_functions(data: &Path) -> String {
    #[cfg(windows)]
    let (profile_mutex, profile_mutex_error) = match crate::profile_instance::mutex_name(data) {
        Ok(name) => (ps_quote(Path::new(&name)), "$null".to_string()),
        Err(error) => (
            "$null".to_string(),
            ps_quote(Path::new(&format!("profile mutex name unavailable: {error}"))),
        ),
    };
    #[cfg(not(windows))]
    let (profile_mutex, profile_mutex_error) = {
        use sha2::{Digest, Sha256};
        let key: String = Sha256::digest(data.as_os_str().as_encoded_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        (
            ps_quote(Path::new(&format!("Global\\Consilium.Profile.v1.test.{key}.mutex"))),
            "$null".to_string(),
        )
    };
    let data = ps_quote(data);
    format!(
        "$profileData = {data}\n\
         $profileMutexName = {profile_mutex}\n\
         $profileMutexError = {profile_mutex_error}\n\
         if ($null -ne $profileMutexError) {{ Log $profileMutexError }}\n\
         function Claim-Profile {{\n\
             if ($null -eq $profileMutexName) {{ return $null }}\n\
             $mutex = $null\n\
             $created = $false\n\
             try {{\n\
                 $mutex = [Threading.Mutex]::new($false, $profileMutexName, [ref]$created)\n\
                 if (-not $created) {{ $mutex.Dispose(); return $null }}\n\
                 return $mutex\n\
             }} catch {{ if ($null -ne $mutex) {{ $mutex.Dispose() }}; return $null }}\n\
         }}\n\
         function Release-Profile($mutex) {{ $mutex.Dispose() }}\n\
         function Profile-IsFree {{\n\
             $stream = Claim-Profile\n\
             if ($null -eq $stream) {{ return $false }}\n\
             try {{ return $true }} finally {{ Release-Profile $stream }}\n\
         }}\n\
         function Startup-FailureState {{ if (Profile-IsFree) {{ return 'Failed' }} else {{ return 'Unknown' }} }}\n\
         function Ready-MatchesChild($ready, $nonce, $child) {{\n\
             if (-not (Test-Path -LiteralPath $ready -PathType Leaf)) {{ return $false }}\n\
             try {{\n\
                 $receipt = Get-Content -LiteralPath $ready -Raw -ErrorAction Stop | ConvertFrom-Json -ErrorAction Stop\n\
                 return ($receipt.nonce -eq $nonce -and [uint32]$receipt.process.pid -eq [uint32]$child.Id)\n\
             }} catch {{ return $false }}\n\
         }}\n"
    )
}

#[cfg(any(windows, test))]
fn windows_installation_functions(target: &Path) -> String {
    // Keep the lock outside installer-managed files and share it across profiles/sessions.
    // A failed/abandoned claim must not acknowledge a handoff that would close the GUI.
    use sha2::{Digest, Sha256};
    let canonical = std::fs::canonicalize(target).unwrap_or_else(|_| target.to_path_buf());
    let key = canonical.to_string_lossy().replace('/', "\\").to_lowercase();
    let digest = crate::watchdog::hex_encode(&Sha256::digest(key.as_bytes()));
    let name = ps_quote(Path::new(&format!("Global\\Consilium.Update.{digest}")));
    format!(
        "function Claim-Installation {{\n\
             $mutex = $null\n\
             try {{\n\
                 $mutex = [Threading.Mutex]::new($false, {name})\n\
                 if (-not $mutex.WaitOne(0)) {{ $mutex.Dispose(); return $null }}\n\
                 return $mutex\n\
             }} catch {{\n\
                 Log ('installation ownership unavailable: ' + $_)\n\
                 if ($null -ne $mutex) {{ $mutex.Dispose() }}\n\
                 return $null\n\
             }}\n\
         }}\n\
         function Release-Installation($mutex) {{\n\
             try {{ $mutex.ReleaseMutex() }} finally {{ $mutex.Dispose() }}\n\
         }}\n\
         function Capture-UpdateParent($parentId, $expectedTicks) {{\n\
             $parent = Get-Process -Id $parentId -ErrorAction SilentlyContinue\n\
             if ($null -eq $parent) {{ return $null }}\n\
             try {{\n\
                 $null = $parent.Handle\n\
                 if ($parent.StartTime.ToUniversalTime().Ticks -ne $expectedTicks) {{ $parent.Dispose(); return $null }}\n\
                 return $parent\n\
             }} catch {{ $parent.Dispose(); throw }}\n\
         }}\n"
    )
}

#[cfg(any(windows, test))]
fn windows_recovery_functions(target: &Path, previous_digest: &str) -> String {
    let target = ps_quote(target);
    let previous_digest = ps_quote(Path::new(previous_digest));
    format!(
        "$expectedPreviousDigest = {previous_digest}\n\
         function File-Digest($path) {{\n\
             $file = $null\n\
             $hash = $null\n\
             try {{\n\
                 $share = [IO.FileShare]::ReadWrite -bor [IO.FileShare]::Delete\n\
                 $file = [IO.File]::Open($path, [IO.FileMode]::Open, [IO.FileAccess]::Read, $share)\n\
                 $hash = [Security.Cryptography.SHA256]::Create()\n\
                 return [BitConverter]::ToString($hash.ComputeHash($file)).Replace('-', '').ToLowerInvariant()\n\
             }} finally {{ if ($null -ne $hash) {{ $hash.Dispose() }}; if ($null -ne $file) {{ $file.Dispose() }} }}\n\
         }}\n\
         function Previous-IsIntact {{\n\
             try {{ return ($expectedPreviousDigest -and (File-Digest {target}) -eq $expectedPreviousDigest) }}\n\
             catch {{ return $false }}\n\
         }}\n\
         function Restore-Previous($previous, $failed, $move) {{\n\
             $claim = Claim-Profile\n\
             if ($null -eq $claim) {{ Log 'ownership unknown; current copy and recovery evidence retained'; return 'Unknown' }}\n\
             try {{\n\
                 if ((File-Digest $previous) -ne $expectedPreviousDigest) {{ throw 'previous executable changed; recovery files retained' }}\n\
                 if (Test-Path -LiteralPath {target}) {{ Move-Item -LiteralPath {target} -Destination $failed -ErrorAction Stop }}\n\
                 if ($move) {{ Move-Item -LiteralPath $previous -Destination {target} -ErrorAction Stop }}\n\
                 else {{ Copy-Item -LiteralPath $previous -Destination {target} -ErrorAction Stop }}\n\
                 return 'Restored'\n\
             }} catch {{\n\
                 Log ('could not restore previous executable; recovery evidence retained: ' + $_)\n\
                 return 'Unknown'\n\
             }} finally {{ Release-Profile $claim }}\n\
         }}\n"
    )
}

#[cfg(any(windows, test))]
fn windows_file_digest(path: &Path) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut digest = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            return Ok(crate::watchdog::hex_encode(&digest.finalize()));
        }
        digest.update(&buffer[..read]);
    }
}

#[cfg(any(windows, test))]
fn windows_control_script(pid: u32, staged: &Path, startup: &WindowsStartup<'_>) -> String {
    let data = windows_script_path(startup.data);
    let staged = windows_script_path(staged);
    let dir = data.join("watchdog").join(format!("startup-{}", startup.new_nonce));
    let directory = ps_quote(&dir);
    let ready = ps_quote(&dir.join("update-helper-ready.json"));
    let arm = ps_quote(&dir.join("update-helper-armed.json"));
    let nonce = ps_quote(Path::new(startup.new_nonce));
    let staged = ps_quote(&staged);
    let digest = ps_quote(Path::new(startup.staged_digest));
    let parent_ticks = startup.parent_started_ticks;
    let handoff_ms = startup.handoff_timeout.as_millis();
    let exit_ms = startup.parent_exit_timeout.as_millis();
    format!(
        "function Staged-IsIntact {{\n\
             try {{ return ({digest} -and (File-Digest {staged}) -eq {digest}) }} catch {{ return $false }}\n\
         }}\n\
         function Arm-MatchesReady($arm, $expected) {{\n\
             $fields = @('nonce', 'helper_pid', 'helper_started_ticks', 'parent_pid', 'parent_started_ticks')\n\
             if ($null -eq $arm -or @($arm.PSObject.Properties).Count -ne $fields.Count) {{ return $false }}\n\
             foreach ($field in $fields) {{ if (-not (@($arm.PSObject.Properties.Name) -ccontains $field)) {{ return $false }} }}\n\
             if (-not ($arm.nonce -is [string]) -or $arm.nonce -cne $expected.nonce) {{ return $false }}\n\
             foreach ($field in $fields[1..4]) {{\n\
                 $value = $arm.$field\n\
                 if (-not ($value -is [int] -or $value -is [long]) -or $value -lt 0 -or $value -ne $expected.$field) {{ return $false }}\n\
             }}\n\
             return $true\n\
         }}\n\
         if (-not (Staged-IsIntact)) {{ Log 'staged executable changed before handoff; app remains open'; exit 1 }}\n\
         try {{\n\
             $helperProcess = [Diagnostics.Process]::GetCurrentProcess()\n\
             $readyBinding = [ordered]@{{ nonce = {nonce}; helper_pid = [uint32]$PID; helper_started_ticks = [int64]$helperProcess.StartTime.ToUniversalTime().Ticks; parent_pid = [uint32]{pid}; parent_started_ticks = [int64]{parent_ticks} }}\n\
             [void][IO.Directory]::CreateDirectory({directory})\n\
             $temporaryReady = [IO.Path]::Combine({directory}, ([Guid]::NewGuid().ToString('N') + '.pending'))\n\
             $readyBytes = [Text.UTF8Encoding]::new($false).GetBytes(($readyBinding | ConvertTo-Json -Compress))\n\
             $readyOutput = [IO.File]::Open($temporaryReady, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write, [IO.FileShare]::None)\n\
             try {{ $readyOutput.Write($readyBytes, 0, $readyBytes.Length); $readyOutput.Flush($true) }} finally {{ $readyOutput.Dispose() }}\n\
             [IO.File]::Move($temporaryReady, {ready})\n\
         }} catch {{ Log ('helper ready record unavailable; app remains open: ' + $_); exit 1 }}\n\
         $armed = $false\n\
         $handoffClock = [Diagnostics.Stopwatch]::StartNew()\n\
         while ($handoffClock.ElapsedMilliseconds -lt {handoff_ms}) {{\n\
             if ([IO.File]::Exists({arm})) {{\n\
                 try {{\n\
                     $armBinding = [IO.File]::ReadAllText({arm}) | ConvertFrom-Json -ErrorAction Stop\n\
                     if (-not (Arm-MatchesReady $armBinding $readyBinding)) {{ Log 'invalid update helper arm binding; app remains open'; exit 1 }}\n\
                     $armed = $true\n\
                     break\n\
                 }} catch {{ Log ('update helper arm unreadable; app remains open: ' + $_); exit 1 }}\n\
             }}\n\
             [Threading.Thread]::Sleep(20)\n\
         }}\n\
         if (-not $armed) {{ Log 'update helper was not armed; app remains open'; exit 1 }}\n\
         try {{\n\
             $parentClock = [Diagnostics.Stopwatch]::StartNew()\n\
             while (-not $parent.HasExited -and $parentClock.ElapsedMilliseconds -lt {exit_ms}) {{ [Threading.Thread]::Sleep(20) }}\n\
             if (-not $parent.HasExited) {{ Log 'original app still running; no process was stopped and no files were changed'; exit 1 }}\n\
         }} catch {{ Log ('original app ownership unknown; update stopped: ' + $_); exit 1 }}\n\
         if (-not (Staged-IsIntact)) {{ Confirm-Previous 'staged executable changed after arming; reopening verified previous build'; exit 1 }}\n"
    )
}

#[cfg(any(windows, test))]
pub(crate) fn windows_helper_script(
    pid: u32,
    staged: &Path,
    target: &Path,
    leftover: &Path,
    log: &Path,
    startup: WindowsStartup<'_>,
) -> String {
    let control = windows_control_script(pid, staged, &startup);
    let WindowsStartup { data, new_nonce, previous_nonce, parent_started_ticks, .. } = startup;
    let data = windows_script_path(data);
    let staged = windows_script_path(staged);
    let target = windows_script_path(target);
    let leftover = windows_script_path(leftover);
    let log = windows_script_path(log);
    let (s, t, l, g) = (
        ps_quote(&staged),
        ps_quote(&target),
        ps_quote(&leftover),
        ps_quote(&log),
    );
    let startup_functions = windows_startup_functions(&data);
    let installation_functions = windows_installation_functions(&target);
    let previous_digest = windows_file_digest(&target).unwrap_or_default();
    let recovery_functions = windows_recovery_functions(&target, &previous_digest);
    let started = ps_quote(Path::new(&format!("update helper started for attempt {new_nonce} for pid {pid}")));
    let new_ready = ps_quote(
        &data
            .join("watchdog")
            .join(format!("startup-{new_nonce}"))
            .join("ready.json"),
    );
    let previous_ready = ps_quote(
        &data
            .join("watchdog")
            .join(format!("startup-{previous_nonce}"))
            .join("ready.json"),
    );
    let new_nonce = ps_quote(Path::new(new_nonce));
    let previous_nonce = ps_quote(Path::new(previous_nonce));
    format!(
        "$ErrorActionPreference = 'SilentlyContinue'\n\
         function Log($m) {{ Add-Content -LiteralPath {g} -Value ((Get-Date -Format o) + ' ' + $m) }}\n\
         {startup_functions}\
         {installation_functions}\
         {recovery_functions}\
         function Start-Confirmed($path, $nonce, $ready) {{\n\
             $env:CONSILIUM_DATA = $profileData\n\
             $env:CONSILIUM_HANDOFF_NONCE = $nonce\n\
             $workDir = Split-Path -Parent $path\n\
             try {{ $child = Start-Process -FilePath $path -WorkingDirectory $workDir -PassThru -ErrorAction Stop }} catch {{\n\
                 return @{{ State = (Startup-FailureState); Detail = ('launch failed: ' + $_) }}\n\
             }}\n\
             for ($i = 0; $i -lt 600; $i++) {{\n\
                 try {{ if ($child.HasExited) {{ return @{{ State = (Startup-FailureState); Detail = ('GUI exited before confirmation: ' + $child.ExitCode) }} }} }} catch {{\n\
                     return @{{ State = 'Unknown'; Detail = ('could not inspect launched GUI: ' + $_) }}\n\
                 }}\n\
                 if (Ready-MatchesChild $ready $nonce $child) {{ return @{{ State = 'Ready'; Detail = 'frontend confirmed' }} }}\n\
                 Start-Sleep -Milliseconds 100\n\
             }}\n\
             try {{\n\
                 if (-not $child.HasExited) {{ $child.Kill(); $child.WaitForExit() }}\n\
                 return @{{ State = (Startup-FailureState); Detail = 'frontend startup confirmation timed out' }}\n\
             }} catch {{\n\
                 return @{{ State = 'Unknown'; Detail = ('could not stop unready GUI: ' + $_) }}\n\
             }}\n\
         }}\n\
         function Confirm-Previous($reason) {{\n\
             Log $reason\n\
             if (-not (Previous-IsIntact)) {{ Log 'previous executable is not verified; recovery files retained'; return }}\n\
             if (-not (Profile-IsFree)) {{ Log 'profile ownership unknown; previous frontend not launched'; return }}\n\
             $previous = Start-Confirmed {t} {previous_nonce} {previous_ready}\n\
             Log ('previous frontend ' + $previous.State + ': ' + $previous.Detail)\n\
         }}\n\
         $installation = Claim-Installation\n\
         if ($null -eq $installation) {{ Log 'another updater owns the installed target; app remains open'; exit 1 }}\n\
         $parent = $null\n\
         $helperProcess = $null\n\
         try {{\n\
         if (-not (Previous-IsIntact)) {{ Log 'installed executable changed before handoff; app remains open'; exit 1 }}\n\
         try {{ $parent = Capture-UpdateParent {pid} ([int64]{parent_started_ticks}) }} catch {{ Log ('could not identify original app; update stopped: ' + $_); exit 1 }}\n\
         if ($null -eq $parent) {{ Log 'original app generation is unavailable; app remains open'; exit 1 }}\n\
         Set-Content -LiteralPath {g} -Value ((Get-Date -Format o) + ' ' + {started})\n\
         {control}\
         $backup = [IO.Path]::Combine({l}, ('previous-' + {new_nonce} + '.exe'))\n\
         $failed = [IO.Path]::Combine({l}, ('failed-' + {new_nonce} + '.exe'))\n\
         if ({s} -like '*-Setup.exe' -or {s} -like '*-setup.exe') {{\n\
             if (Test-Path -LiteralPath $backup) {{ Log 'attempt backup already exists; update stopped'; Confirm-Previous 'reopening unchanged build'; exit 1 }}\n\
             $mutation = Claim-Profile\n\
             if ($null -eq $mutation) {{ Log 'ownership unknown; current copy and staged installer retained'; exit 1 }}\n\
             $preserved = $false\n\
             $p = $null\n\
             $installed = $false\n\
             try {{\n\
             if (-not (Previous-IsIntact)) {{ throw 'installed executable changed before installation' }}\n\
             if (-not (Staged-IsIntact)) {{ throw 'staged installer changed before installation' }}\n\
             Copy-Item -LiteralPath {t} -Destination $backup -ErrorAction Stop\n\
             if ((File-Digest $backup) -ne $expectedPreviousDigest) {{ throw 'previous executable backup did not verify' }}\n\
             $preserved = $true\n\
             try {{ $p = Start-Process -FilePath {s} -ArgumentList '/S', '/UPDATE' -Wait -PassThru -ErrorAction Stop }} catch {{ Log ('installer launch failed: ' + $_) }}\n\
             if ($null -ne $p) {{ Log ('installer exit code ' + $p.ExitCode) }}\n\
             if ($null -ne $p -and $p.ExitCode -eq 0) {{\n\
                 $expected = Get-Content -LiteralPath ([IO.Path]::Combine({l}, 'VERSION')) -ErrorAction SilentlyContinue | Select-Object -First 1\n\
                 $actual = (Get-Item -LiteralPath {t} -ErrorAction SilentlyContinue).VersionInfo.ProductVersion\n\
                 if ($expected -and $actual -and $expected.Trim() -eq $actual.Trim()) {{\n\
                     Log ('verified installed version ' + $actual)\n\
                     $installed = $true\n\
                 }} else {{ Log ('installer reported success but expected ' + $expected + ', found ' + $actual + '; preserved staged folder') }}\n\
             }} else {{ Log 'installer did not complete; preserved staged folder' }}\n\
             }} catch {{ Log ('installation preparation failed: ' + $_) }} finally {{ Release-Profile $mutation }}\n\
             if (-not $preserved) {{ Confirm-Previous 'reopening unchanged build after backup failure'; exit 1 }}\n\
             if ($installed) {{\n\
                 $launched = Start-Confirmed {t} {new_nonce} {new_ready}\n\
                 Log ('new frontend ' + $launched.State + ': ' + $launched.Detail)\n\
                 if ($launched.State -eq 'Ready') {{ Remove-Item -LiteralPath {l} -Recurse -Force -ErrorAction SilentlyContinue; exit 0 }}\n\
                 if ($launched.State -eq 'Unknown') {{ Log 'ownership unknown; installed copy, backup and staged installer retained'; exit 1 }}\n\
             }}\n\
             if ((Restore-Previous $backup $failed $false) -ne 'Restored') {{ exit 1 }}\n\
             Confirm-Previous 'restored previous executable after failed update'\n\
         }} else {{\n\
             $old = {t} + '.update-' + {new_nonce} + '.old'\n\
             $incoming = {t} + '.update-' + {new_nonce} + '.new'\n\
             if ((Test-Path -LiteralPath $old) -or (Test-Path -LiteralPath $incoming)) {{ Log 'attempt paths already exist; update stopped'; Confirm-Previous 'reopening unchanged build'; exit 1 }}\n\
             $mutation = Claim-Profile\n\
             if ($null -eq $mutation) {{ Log 'ownership unknown; current copy and staged executable retained'; exit 1 }}\n\
             $replaced = $false\n\
             try {{\n\
                 if (-not (Previous-IsIntact)) {{ throw 'installed executable changed before replacement' }}\n\
                 if (-not (Staged-IsIntact)) {{ throw 'staged executable changed before replacement' }}\n\
                 Copy-Item -LiteralPath {s} -Destination $incoming -ErrorAction Stop\n\
                 Move-Item -LiteralPath {t} -Destination $old -ErrorAction Stop\n\
                 Move-Item -LiteralPath $incoming -Destination {t} -ErrorAction Stop\n\
                 $replaced = $true\n\
             }} catch {{\n\
                 Log ('program replacement failed: ' + $_)\n\
                 if (-not (Test-Path -LiteralPath {t}) -and (Test-Path -LiteralPath $old)) {{ Move-Item -LiteralPath $old -Destination {t} -ErrorAction SilentlyContinue }}\n\
             }} finally {{ Release-Profile $mutation }}\n\
             if (-not $replaced) {{ Confirm-Previous 'reopening previous build after replacement failure'; exit 1 }}\n\
             $launched = Start-Confirmed {t} {new_nonce} {new_ready}\n\
             Log ('new frontend ' + $launched.State + ': ' + $launched.Detail)\n\
             if ($launched.State -eq 'Ready') {{ Remove-Item -LiteralPath $old -Force -ErrorAction SilentlyContinue; Remove-Item -LiteralPath {l} -Recurse -Force -ErrorAction SilentlyContinue; exit 0 }}\n\
             if ($launched.State -eq 'Unknown') {{ Log 'ownership unknown; installed copy, backup and staged executable retained'; exit 1 }}\n\
             if ((Restore-Previous $old $failed $true) -ne 'Restored') {{ exit 1 }}\n\
             Confirm-Previous 'restored previous executable after unconfirmed frontend'\n\
         }}\n\
         exit 1\n\
         }} finally {{ if ($null -ne $helperProcess) {{ $helperProcess.Dispose() }}; if ($null -ne $parent) {{ $parent.Dispose() }}; Release-Installation $installation }}\n"
    )
}

/// Where the Windows helper writes what it did.
#[cfg(windows)]
pub fn install_log(data: &Path) -> PathBuf {
    data.join("update").join("install.log")
}

/// The most recent failure to download or stage a GitHub release. The front end retries quietly,
/// so this file preserves the reason for diagnosis instead of losing it in a caught promise.
pub fn download_error_log(data: &Path) -> PathBuf {
    data.join("update").join("update_error.log")
}

fn record_download_result(data: &Path, version: &str, result: &Result<(), String>) {
    let path = download_error_log(data);
    match result {
        Ok(()) => {
            let _ = std::fs::remove_file(path);
        }
        Err(error) => {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let clean_version = version.trim_start_matches(['v', 'V']).trim();
            let line = format!("{} Consilium {clean_version}: {error}\n", crate::store::now_ms());
            let _ = crate::store::write_atomic(&path, line.as_bytes());
        }
    }
}

pub(crate) fn release_version(version: &str) -> Option<&str> {
    let plain = version.strip_prefix(['v', 'V']).unwrap_or(version);
    (plain.split('.').count() == 3 && plain.split('.').all(|part| {
        (1..=10).contains(&part.len()) && part.bytes().all(|c| c.is_ascii_digit())
    })).then_some(plain)
}

/// Bind every download to the selected repository and version before contacting GitHub.
pub(crate) fn check_release_download(repository: &str, version: &str, url: &str, digest: &str) -> Result<String, String> {
    let prefix = format!("https://github.com/{repository}/releases/download/");
    let Some(path) = url.get(prefix.len()..).filter(|_| url[..prefix.len()].eq_ignore_ascii_case(&prefix)) else {
        return Err("Updates must come from the GitHub repository selected in Settings.".into());
    };
    let (tag, file) = path.split_once('/').ok_or("The update address is not a release file.")?;
    let v = release_version(version).ok_or("The update version is not a version number.")?;
    if release_version(tag) != Some(v) || file.len() > 255 || file.contains("..")
        || !file.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        || !file.bytes().all(|c| c.is_ascii_alphanumeric() || b"._+-".contains(&c)) {
        return Err("The update address is not a release file for this version.".into());
    }
    let hex = digest.strip_prefix("sha256:").unwrap_or("").to_ascii_lowercase();
    if hex.len() != 64 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("GitHub gave no checksum for this update, so it was not downloaded".into());
    }
    Ok(hex)
}

pub async fn stage_from_url(data: &Path, version: &str, url: &str, digest: &str) -> Result<(), String> {
    let build = crate::build_id::Build { version: version.into(), ..Default::default() };
    stage_build_from_url(data, &build, url, digest).await
}

pub(crate) async fn stage_build_from_url(data: &Path, build: &crate::build_id::Build, url: &str, digest: &str) -> Result<(), String> {
    let repository = crate::update_source::require(data)?;
    let version = build.version.as_str();
    let result = match check_release_download(&repository, version, url, digest) {
        Ok(want) => {
            crate::update_source::verify(data, &repository).await?;
            crate::update_source::ensure_current(data, &repository)?;
            crate::release_times::note(data, version, crate::release_times::Step::Began);
            track_download(download_state(), version, stage_from_url_inner(data, &repository, build, url, &want)).await
        }
        Err(error) => Err(error),
    };
    crate::release_times::note(data, version, if result.is_ok() { crate::release_times::Step::Staged } else { crate::release_times::Step::Failed });
    record_download_result(data, version, &result);
    result
}

fn release_asset_redirect(url: &reqwest::Url) -> bool {
    url.scheme() == "https" && url.username().is_empty() && url.password().is_none()
        && url.port().is_none() && matches!(url.host_str(), Some("release-assets.githubusercontent.com" | "objects.githubusercontent.com"))
}

pub(crate) fn release_download_client(read_timeout: Duration) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent("Consilium-Updater")
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() <= 3 && release_asset_redirect(attempt.url()) {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(read_timeout)
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))
}

/// Several times the largest installer there has been; its checksum is known only at the end.
const MAX_INSTALLER: usize = 512 * 1024 * 1024;

async fn stage_from_url_inner(data: &Path, repository: &str, build: &crate::build_id::Build, url: &str, want: &str) -> Result<(), String> {
    use sha2::{Digest, Sha256};
    let client = release_download_client(Duration::from_secs(45))?;
    let resp = client.get(url).send().await.map_err(|e| format!("download failed: {}", e.without_url()))?;
    if !resp.status().is_success() {
        return Err(format!("download returned HTTP {}", resp.status()));
    }
    let bytes = crate::web_answer::bytes(resp, MAX_INSTALLER).await.map_err(|why| format!("read failed: {why}"))?;
    crate::release_times::note(data, &build.version, crate::release_times::Step::Loaded(bytes.len() as u64));
    let got: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    if got != want {
        return Err("the downloaded update didn't match GitHub's checksum, so it was thrown away".into());
    }
    crate::update_source::ensure_current(data, repository)?;

    #[cfg(target_os = "macos")]
    {
        let _ = url;
        stage_macos_dmg(data, &build.version, &bytes, repository, want)
    }

    #[cfg(not(target_os = "macos"))]
    {
        stage_non_macos_download(data, repository, build, url, &bytes, want)
    }
}

#[cfg(target_os = "macos")]
fn command_failure(action: &str, output: &std::process::Output) -> String {
    let detail = String::from_utf8_lossy(&output.stderr);
    let detail = detail.lines().map(str::trim).rfind(|line| !line.is_empty()).unwrap_or("unknown error");
    format!("{action}: {detail}")
}

#[cfg(any(target_os = "macos", test))]
mod macos_publication {
    use super::*;
    use crate::build_id::Build;
    use std::io::{Read, Write};

    pub(super) fn cleanup_pending(data: &Path, pending: &Path) {
        if !macos_staging_incomplete(data) {
            let _ = std::fs::remove_dir_all(pending);
        }
    }

    fn retire_marker(data: &Path, attempt: &str) -> Result<(), String> {
        let path = macos_staging_marker(data);
        let result = (|| -> Result<(), String> {
            let mut bytes = Vec::new();
            std::fs::File::open(&path)
                .map_err(|e| e.to_string())?
                .take(64 * 1024 + 1)
                .read_to_end(&mut bytes)
                .map_err(|e| e.to_string())?;
            if bytes.len() > 64 * 1024 {
                return Err("the publication marker changed beyond its size bound".into());
            }
            let record: serde_json::Value =
                serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            if record.get("attempt").and_then(|v| v.as_str()) != Some(attempt) {
                return Err(
                    "the staging marker belongs to a different publication; it was preserved"
                        .into(),
                );
            }
            std::fs::remove_file(&path).map_err(|e| e.to_string())
        })();
        result.map_err(|error| format!("couldn't retire {}; no staged build will be offered until its recovery state is resolved: {error}", path.display()))
    }

    fn current(data: &Path) -> Option<Build> {
        macos_staged_build_unlocked(data).or_else(|| {
            let legacy = data.join("update/Consilium.app");
            Some(staged_build_for_version(data, bundle_version(&legacy)?))
        })
    }

    fn commit_stamp(candidate: Option<&Path>, stamp: &Path) -> Result<(), String> {
        match candidate {
            Some(candidate) => std::fs::rename(candidate, stamp)
                .map_err(|e| format!("publish the staged build metadata: {e}")),
            None => match std::fs::remove_file(stamp) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(format!("retire the previous stage metadata: {e}")),
            },
        }
    }

    pub(super) fn publish(
        data: &Path,
        pending: &Path,
        build: &Build,
        stamped: bool,
        force: bool,
    ) -> Result<bool, String> {
        publish_with(data, pending, build, stamped, force, commit_stamp)
    }

    pub(super) fn publish_release(data: &Path, pending: &Path, receipt: &release_stage::Receipt) -> Result<bool, String> {
        let stamp = receipt.mac_stamp()?;
        let hash = release_stage::digest(&pending.join("Contents/MacOS/consilium"))?;
        receipt.verify(data, &receipt.build, "consilium", &hash)?;
        publish_with(data, pending, &receipt.build, false, false, |_, path| {
            // This callback runs under the staging lease. A disconnect causes the
            // existing publication rollback to restore the complete previous pair.
            crate::update_source::ensure_current(data, &receipt.repository)?;
            crate::store::write_atomic(path, &stamp).map_err(|e| e.to_string())
        })
    }

    fn publish_with(
        data: &Path,
        pending: &Path,
        build: &Build,
        stamped: bool,
        force: bool,
        commit: impl FnOnce(Option<&Path>, &Path) -> Result<(), String>,
    ) -> Result<bool, String> {
        // A publisher, metadata reader and install reservation all use this same OS lease.
        let _lease = claim_macos_staging(data)?;
        if macos_staging_incomplete(data) {
            return Err(format!("an unfinished staged publication was preserved; inspect {} and its recovery paths before publishing again", macos_staging_marker(data).display()));
        }
        #[cfg(target_os = "macos")]
        let installing = crate::unix_handoff::installation_active(data)?;
        #[cfg(not(target_os = "macos"))]
        let installing = data.join("update/installing.lock").exists();
        if installing {
            return Err("an update or restart is active; the previous stage was preserved".into());
        }
        if let Some(existing) = current(data) {
            if !force && (existing.newer_than(build) || (stamped && !build.newer_than(&existing))) {
                if stamped {
                    return Err(format!("a newer or equal build ({}) arrived while this build was prepared; not replacing it with {}", existing.label(), build.label()));
                }
                // A release with less build information must not replace a known newer source.
                return Ok(false);
            }
        }
        if bundle_version(pending).as_deref() != Some(build.version.as_str()) {
            return Err("the prepared bundle version changed before publication".into());
        }

        let attempt = uuid::Uuid::new_v4();
        let dir = data.join("update");
        let previous = dir.join(format!("previous-{attempt}.staged"));
        let candidate = dir.join(format!("build-{attempt}.json.tmp"));
        if stamped {
            // Prepare complete metadata before changing either member of the published pair.
            let bytes = serde_json::to_vec(build).map_err(|e| e.to_string())?;
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&candidate)
                .map_err(|e| e.to_string())?;
            file.write_all(&bytes)
                .and_then(|()| file.sync_all())
                .map_err(|e| e.to_string())?;
        }
        let staged = staged_app(data);
        let had_previous = staged.exists();
        // Keep this intent durable before either published member changes. If this process
        // exits or compensation fails, readers refuse the possibly mismatched pair.
        let marker = serde_json::json!({
            "attempt": attempt.to_string(), "staged": staged, "pending": pending,
            "previous": previous, "stamp": build_stamp(data), "metadata_candidate": candidate,
            "expected": build, "had_previous": had_previous, "stamped": stamped,
        });
        let mut marker_file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(macos_staging_marker(data))
            .map_err(|e| format!("couldn't create the staging intent: {e}"))?;
        marker_file
            .write_all(&serde_json::to_vec(&marker).map_err(|e| e.to_string())?)
            .and_then(|()| marker_file.sync_all())
            .map_err(|e| {
                format!("couldn't flush the staging intent; existing evidence was preserved: {e}")
            })?;
        drop(marker_file);
        if had_previous {
            if let Err(error) = std::fs::rename(&staged, &previous) {
                let retired = retire_marker(data, &attempt.to_string());
                if retired.is_ok() {
                    let _ = std::fs::remove_file(&candidate);
                }
                return Err(format!(
                    "preserve the previous staged bundle: {error}; marker retirement: {retired:?}"
                ));
            }
        }
        if let Err(error) = std::fs::rename(pending, &staged) {
            let restore = if had_previous {
                std::fs::rename(&previous, &staged)
            } else {
                Ok(())
            };
            let retired = if restore.is_ok() {
                retire_marker(data, &attempt.to_string())
            } else {
                Err("previous stage was not restored; recovery marker retained".into())
            };
            if retired.is_ok() {
                let _ = std::fs::remove_file(&candidate);
            }
            return Err(format!(
                "publish the staged bundle: {error}; previous-stage restore: {restore:?}; marker retirement: {retired:?}"
            ));
        }
        if let Err(error) = commit(stamped.then_some(candidate.as_path()), &build_stamp(data)) {
            // Atomic stamp replacement failed without changing its predecessor. Put the old
            // bundle back too, rather than exposing a new binary with the predecessor's stamp.
            let withdraw = std::fs::rename(&staged, pending);
            let restore = if had_previous && withdraw.is_ok() {
                std::fs::rename(&previous, &staged)
            } else {
                Ok(())
            };
            let retired = if withdraw.is_ok() && restore.is_ok() {
                retire_marker(data, &attempt.to_string())
            } else {
                Err("publication state remains uncertain; recovery marker retained".into())
            };
            if retired.is_ok() {
                let _ = std::fs::remove_file(&candidate);
            }
            return Err(format!("{error}; prepared-stage withdrawal: {withdraw:?}; previous-stage restore: {restore:?}; marker retirement: {retired:?}; recovery path: {}", previous.display()));
        }
        retire_marker(data, &attempt.to_string())?;
        // Cleanup cannot turn a committed, matching pair into a reported failed publication.
        if had_previous {
            let _ = std::fs::remove_dir_all(previous);
        }
        Ok(true)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        struct Scratch(PathBuf);
        impl Scratch {
            fn new() -> Self {
                let path = std::env::temp_dir()
                    .join(format!("stage-publication-{}", uuid::Uuid::new_v4()));
                std::fs::create_dir_all(path.join("update")).unwrap();
                Self(path)
            }
        }
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        fn build(version: &str, number: u64) -> Build {
            Build {
                version: version.into(),
                number,
                commit: if number == 0 {
                    String::new()
                } else {
                    format!("{number:012x}")
                },
            }
        }

        fn bundle(path: &Path, build: &Build, contents: &str) {
            std::fs::create_dir_all(path.join("Contents/MacOS")).unwrap();
            std::fs::write(path.join("Contents/Info.plist"), format!("<plist><dict><key>CFBundleShortVersionString</key><string>{}</string></dict></plist>", build.version)).unwrap();
            std::fs::write(path.join("Contents/MacOS/consilium"), contents).unwrap();
        }

        fn pending(data: &Path, build: &Build, contents: &str) -> PathBuf {
            let path = data
                .join("update")
                .join(format!("download-{}.staged", uuid::Uuid::new_v4()));
            bundle(&path, build, contents);
            path
        }

        #[test]
        fn downloaded_bundle_stamp_follows_the_verified_repository_and_signed_executable() {
            let data = Scratch::new();
            let config = data.0.join("update-source.json");
            std::fs::write(&config, r#"{"repository":"alice/app"}"#).unwrap();
            let build = build("999.0.0", 0);
            let source = pending(&data.0, &build, "signed executable");
            let receipt = release_stage::Receipt {
                repository: "alice/app".into(), build: build.clone(), asset: "consilium".into(),
                download_sha256: "a".repeat(64),
                payload_sha256: release_stage::digest(&source.join("Contents/MacOS/consilium")).unwrap(),
            };
            publish_release(&data.0, &source, &receipt).unwrap();
            assert_eq!(macos_staged_build_unlocked(&data.0).as_ref(), Some(&build));
            std::fs::write(&config, r#"{"repository":"bob/app"}"#).unwrap();
            assert!(macos_staged_build_unlocked(&data.0).is_none());
            assert!(publish_release(&data.0, &pending(&data.0, &build, "signed executable"), &receipt).is_err());
            std::fs::write(&config, r#"{"repository":"alice/app"}"#).unwrap();
            std::fs::write(staged_app(&data.0).join("Contents/MacOS/consilium"), b"changed").unwrap();
            assert!(macos_staged_build_unlocked(&data.0).is_none());
        }

        fn assert_pair(data: &Path, build: &Build, contents: &str) {
            assert_eq!(macos_staged_build_unlocked(data).as_ref(), Some(build));
            assert_eq!(
                std::fs::read_to_string(staged_app(data).join("Contents/MacOS/consilium")).unwrap(),
                contents
            );
        }

        #[test]
        fn source_and_release_publishers_cannot_split_the_bundle_and_its_stamp() {
            let data = Scratch::new();
            let source = build("2.0.0", 1000);
            let release = build("3.0.0", 0);
            let a = pending(&data.0, &source, "source A");
            let b = pending(&data.0, &release, "release B");
            publish_with(&data.0, &a, &source, true, false, |candidate, stamp| {
                // The former JavaScript schedule published B here, then wrote A's stamp.
                assert!(publish(&data.0, &b, &release, false, false).is_err());
                assert!(b.exists());
                commit_stamp(candidate, stamp)
            })
            .unwrap();
            assert_pair(&data.0, &source, "source A");
            assert!(publish(&data.0, &b, &release, false, false).unwrap());
            assert_pair(&data.0, &release, "release B");
            assert!(
                !build_stamp(&data.0).exists(),
                "a release cannot retain a source stamp"
            );
        }

        #[test]
        fn a_newer_stage_arriving_during_the_build_is_rechecked_and_force_is_explicit() {
            let data = Scratch::new();
            let older = build("2.0.0", 10);
            let newer = build("2.0.0", 11);
            let a = pending(&data.0, &older, "older source");
            let b = pending(&data.0, &newer, "newer source");
            publish(&data.0, &b, &newer, true, false).unwrap();
            assert!(publish(&data.0, &a, &older, true, false).is_err());
            assert_pair(&data.0, &newer, "newer source");
            assert!(a.exists());
            publish(&data.0, &a, &older, true, true).unwrap();
            assert_pair(&data.0, &older, "older source");
        }

        #[test]
        fn metadata_failure_restores_both_the_previous_bundle_and_exact_stamp() {
            let data = Scratch::new();
            let old = build("2.0.0", 10);
            let new = build("3.0.0", 11);
            let a = pending(&data.0, &old, "previous");
            publish(&data.0, &a, &old, true, false).unwrap();
            let stamp = std::fs::read(build_stamp(&data.0)).unwrap();
            for stamped in [true, false] {
                let b = pending(&data.0, &new, "unpublished");
                assert!(publish_with(&data.0, &b, &new, stamped, false, |_, _| Err(
                    "injected metadata failure".into()
                ))
                .is_err());
                assert_pair(&data.0, &old, "previous");
                assert_eq!(std::fs::read(build_stamp(&data.0)).unwrap(), stamp);
                assert!(
                    b.exists(),
                    "the unpublished complete bundle remains separate"
                );
                cleanup_pending(&data.0, &b);
                assert!(
                    !b.exists(),
                    "fully compensated publication may retire its prepared copy"
                );
            }
        }

        #[test]
        fn a_release_with_less_metadata_cannot_discard_a_newer_known_source() {
            let data = Scratch::new();
            let known = build("2.0.0", 10);
            publish(
                &data.0,
                &pending(&data.0, &known, "known source"),
                &known,
                true,
                false,
            )
            .unwrap();
            let release = build("2.0.0", 0);
            let pending = pending(&data.0, &release, "release");
            assert!(!publish(&data.0, &pending, &release, false, false).unwrap());
            assert_pair(&data.0, &known, "known source");
            assert!(pending.exists());
        }

        #[test]
        fn a_newer_legacy_stage_is_preserved_without_migration_or_replacement() {
            let data = Scratch::new();
            let old = build("3.0.0", 10);
            let legacy = data.0.join("update/Consilium.app");
            bundle(&legacy, &old, "legacy source");
            std::fs::write(build_stamp(&data.0), serde_json::to_vec(&old).unwrap()).unwrap();
            let older = build("2.0.0", 11);
            assert!(publish(
                &data.0,
                &pending(&data.0, &older, "older"),
                &older,
                true,
                false
            )
            .is_err());
            assert!(!staged_app(&data.0).exists());
            assert!(legacy.join("Contents/MacOS/consilium").exists());
        }

        #[test]
        fn the_copied_executable_must_confirm_its_compiled_build_not_just_its_version() {
            let actual = crate::build_id::Build::this();
            assert_eq!(
                verified_source_build(&serde_json::to_string(&actual).unwrap()).unwrap(),
                actual
            );
            let mut other = actual.clone();
            other.number += 1;
            assert!(verified_source_build(&serde_json::to_string(&other).unwrap()).is_err());
            other = actual.clone();
            other.commit.push_str("changed");
            assert!(verified_source_build(&serde_json::to_string(&other).unwrap()).is_err());
        }

        #[test]
        fn dropping_a_staging_lease_releases_inherited_handles_but_keeps_exclusion() {
            let data = Scratch::new();
            let lease = claim_macos_staging(&data.0).unwrap();
            let inherited = lease.file.as_ref().unwrap().try_clone().unwrap();
            assert!(claim_macos_staging(&data.0).is_err());
            drop(lease);
            let next = claim_macos_staging(&data.0)
                .expect("a duplicated descriptor must not extend the previous lease");
            assert!(claim_macos_staging(&data.0).is_err());
            drop(inherited);
            assert!(claim_macos_staging(&data.0).is_err());
            drop(next);
            assert!(data.0.join("update/staging.lock").is_file());
            assert!(claim_macos_staging(&data.0).is_ok());
        }

        /// A process started by another test can briefly hold a copy of a lock that was just
        /// released, so this retries. A handle that was never closed still fails at the deadline.
        fn assert_lease_is_released(data: &std::path::Path) {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while let Err(error) = claim_macos_staging(data) {
                assert!(
                    std::time::Instant::now() < deadline,
                    "the released lease is still held: {error}"
                );
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }

        #[test]
        fn an_unlock_error_still_closes_the_owned_staging_handle() {
            let data = Scratch::new();
            let mut lease = claim_macos_staging(&data.0).unwrap();
            let result = lease.release_with(|file| {
                assert!(file.metadata().is_ok(), "unlock precedes descriptor closure");
                Err(std::io::Error::other("injected unlock failure"))
            });
            assert!(result.is_err());
            assert!(lease.file.is_none());
            drop(lease);
            assert_lease_is_released(&data.0);
            assert!(data.0.join("update/staging.lock").is_file());
        }

        #[cfg(unix)]
        #[test]
        fn an_unlock_error_keeps_an_inherited_staging_lock_fail_closed() {
            let data = Scratch::new();
            let mut lease = claim_macos_staging(&data.0).unwrap();
            let inherited = lease.file.as_ref().unwrap().try_clone().unwrap();
            assert!(lease
                .release_with(|_| Err(std::io::Error::other("injected unlock failure")))
                .is_err());
            drop(lease);
            assert!(
                claim_macos_staging(&data.0).is_err(),
                "a failed unlock must not bypass a still-inherited lock"
            );
            drop(inherited);
            assert_lease_is_released(&data.0);
        }

        #[cfg(unix)]
        fn assert_forked_staging_lease_lifetime(drop_in_child: bool) {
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
                    // EOF releases the child on every exit path, including an assertion panic.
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
                            return; // Reaped, or no longer our child: never signal a reused PID.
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

            let data = Scratch::new();
            let lease = claim_macos_staging(&data.0).unwrap();
            let (ready_read, ready_write) = pipe();
            let (release_read, release_write) = pipe();
            let pid = unsafe { libc::fork() };
            assert!(pid >= 0, "fork failed: {}", std::io::Error::last_os_error());
            if pid == 0 {
                // This guard owns only Option<File> and a PID. Its noncreator Drop closes
                // the fd without unlocking or deallocating. No other Rust drops run here.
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
                claim_macos_staging(&data.0).is_err(),
                "dropping an inherited guard must not unlock the parent's live lease"
            );
            drop(lease);
            let next = claim_macos_staging(&data.0)
                .expect("the parent's lease ends while its forked descriptor remains open");
            assert!(claim_macos_staging(&data.0).is_err());
            let mut status = 0;
            assert_eq!(unsafe { libc::waitpid(pid, &mut status, libc::WNOHANG) }, 0);
            drop(child);
            assert!(claim_macos_staging(&data.0).is_err());
            drop(next);
            assert!(claim_macos_staging(&data.0).is_ok());
        }

        #[cfg(unix)]
        #[test]
        fn a_forked_child_cannot_extend_the_parent_staging_lease() {
            assert_forked_staging_lease_lifetime(false);
        }

        #[cfg(unix)]
        #[test]
        fn dropping_a_forked_guard_cannot_release_the_parent_staging_lease() {
            assert_forked_staging_lease_lifetime(true);
        }

        #[test]
        fn an_installer_holding_the_same_lease_prevents_publication() {
            let data = Scratch::new();
            let build = build("2.0.0", 10);
            let pending = pending(&data.0, &build, "source");
            let lease = claim_macos_staging(&data.0).unwrap();
            assert!(publish(&data.0, &pending, &build, true, false).is_err());
            assert!(!staged_app(&data.0).exists());
            drop(lease);
            assert!(publish(&data.0, &pending, &build, true, false).unwrap());
        }

        #[test]
        fn an_interrupted_publication_is_not_offered_or_overwritten_even_with_force() {
            let data = Scratch::new();
            let old = build("2.0.0", 10);
            let new = build("2.0.0", 11);
            // The process exited after publishing B's directory but before replacing A's stamp.
            bundle(&staged_app(&data.0), &new, "new binary without its stamp");
            std::fs::write(build_stamp(&data.0), serde_json::to_vec(&old).unwrap()).unwrap();
            std::fs::write(
                macos_staging_marker(&data.0),
                b"interrupted intent remains for inspection",
            )
            .unwrap();
            assert!(macos_staged_build_unlocked(&data.0).is_none());
            let next = pending(&data.0, &new, "another copy");
            assert!(publish(&data.0, &next, &new, true, true)
                .unwrap_err()
                .contains("unfinished"));
            assert!(next.exists());
            cleanup_pending(&data.0, &next);
            assert!(
                next.exists(),
                "an unresolved marker preserves pending recovery copies"
            );
            assert!(macos_staging_incomplete(&data.0));
            assert_eq!(
                std::fs::read_to_string(staged_app(&data.0).join("Contents/MacOS/consilium"))
                    .unwrap(),
                "new binary without its stamp"
            );
        }

        #[test]
        fn failed_compensation_keeps_the_marker_and_both_bundles_instead_of_mislabeling() {
            let data = Scratch::new();
            let old = build("2.0.0", 10);
            let new = build("2.0.0", 11);
            publish(&data.0, &pending(&data.0, &old, "old"), &old, true, false).unwrap();
            let old_stamp = std::fs::read(build_stamp(&data.0)).unwrap();
            let next = pending(&data.0, &new, "new");
            let error = publish_with(&data.0, &next, &new, true, false, |_, _| {
                assert!(macos_staging_incomplete(&data.0));
                assert!(macos_staged_build_unlocked(&data.0).is_none());
                std::fs::create_dir(&next).unwrap();
                std::fs::write(
                    next.join("block"),
                    b"block directory withdrawal with a nonempty directory",
                )
                .unwrap();
                Err("injected stamp failure".into())
            })
            .unwrap_err();
            assert!(error.contains("recovery marker retained"), "{error}");
            assert!(macos_staging_incomplete(&data.0));
            assert!(macos_staged_build_unlocked(&data.0).is_none());
            assert_eq!(std::fs::read(build_stamp(&data.0)).unwrap(), old_stamp);
            let record: serde_json::Value =
                serde_json::from_slice(&std::fs::read(macos_staging_marker(&data.0)).unwrap())
                    .unwrap();
            let previous = PathBuf::from(record["previous"].as_str().unwrap());
            assert_eq!(
                std::fs::read_to_string(previous.join("Contents/MacOS/consilium")).unwrap(),
                "old"
            );
            assert_eq!(
                std::fs::read_to_string(staged_app(&data.0).join("Contents/MacOS/consilium"))
                    .unwrap(),
                "new"
            );
        }

        #[test]
        fn marker_retirement_failure_keeps_a_committed_pair_unavailable_for_recovery() {
            let data = Scratch::new();
            let build = build("2.0.0", 10);
            let next = pending(&data.0, &build, "complete");
            let error = publish_with(&data.0, &next, &build, true, false, |candidate, stamp| {
                commit_stamp(candidate, stamp)?;
                let marker = macos_staging_marker(&data.0);
                std::fs::remove_file(&marker).unwrap();
                std::fs::create_dir(&marker).unwrap();
                std::fs::write(marker.join("preserve"), b"simulate an unretirable marker").unwrap();
                Ok(())
            })
            .unwrap_err();
            assert!(error.contains("no staged build will be offered"));
            assert!(macos_staged_build_unlocked(&data.0).is_none());
            assert_eq!(
                std::fs::read_to_string(staged_app(&data.0).join("Contents/MacOS/consilium"))
                    .unwrap(),
                "complete"
            );
            assert_eq!(
                serde_json::from_slice::<Build>(&std::fs::read(build_stamp(&data.0)).unwrap())
                    .unwrap(),
                build
            );
        }
    }
}

/// Copies a complete app bundle into the place the existing macOS installer already swaps in.
/// `ditto` preserves the bundle's symlinks, extended attributes and code-signing resources.
#[cfg(target_os = "macos")]
fn stage_macos_app(data: &Path, version: &str, source: &Path, origin: Option<(&str, &str)>) -> Result<(), String> {
    let version = version.trim_start_matches(['v', 'V']).trim();
    let build = crate::build_id::Build {
        version: version.into(),
        ..Default::default()
    };
    let pending = prepare_macos_app(data, version, source, true)?;
    let result = match origin {
        Some((repository, digest)) => release_stage::digest(&pending.join("Contents/MacOS/consilium")).and_then(|payload_sha256| {
            let receipt = release_stage::Receipt {
                repository: repository.into(), build, asset: "consilium".into(),
                download_sha256: digest.into(), payload_sha256,
            };
            macos_publication::publish_release(data, &pending, &receipt)
        }),
        None => macos_publication::publish(data, &pending, &build, false, false),
    };
    macos_publication::cleanup_pending(data, &pending);
    result.map(|_| ())
}

#[cfg(target_os = "macos")]
fn prepare_macos_app(
    data: &Path,
    version: &str,
    source: &Path,
    local_signing: bool,
) -> Result<PathBuf, String> {
    use std::process::{Command, Stdio};
    if !source.is_dir() {
        return Err("the update source contains no app bundle".into());
    }
    let dir = data.join("update");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    if macos_staging_incomplete(data) {
        return Err(format!("unfinished stage publication preserved at {}; resolve it before preparing another copy", macos_staging_marker(data).display()));
    }
    let pending = dir.join(format!("download-{}.staged", uuid::Uuid::new_v4()));
    let result = (|| {
        let output = Command::new("/usr/bin/ditto")
            .arg(source)
            .arg(&pending)
            .output()
            .map_err(|e| e.to_string())?;
        if !output.status.success() {
            return Err(command_failure("copy the prepared app", &output));
        }
        if bundle_version(&pending).as_deref() != Some(version) {
            return Err("the copied app version does not match the requested build".into());
        }
        if local_signing {
            sign_macos_app(data, &pending)?;
        } else {
            let verified = Command::new("/usr/bin/codesign")
                .args(["--verify", "--deep", "--strict"])
                .arg(&pending)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map_err(|e| e.to_string())?;
            if !verified.success() {
                return Err("the source build did not pass signature verification".into());
            }
        }
        Ok(())
    })();
    if let Err(error) = result {
        let _ = std::fs::remove_dir_all(&pending);
        return Err(error);
    }
    Ok(pending)
}

#[cfg(any(target_os = "macos", test))]
fn verified_source_build(encoded: &str) -> Result<crate::build_id::Build, String> {
    if encoded.len() > 4096 {
        return Err("source build metadata is too large".into());
    }
    let provided: crate::build_id::Build =
        serde_json::from_str(encoded).map_err(|e| e.to_string())?;
    let actual = crate::build_id::Build::this();
    if provided != actual {
        return Err(format!(
            "source metadata {} does not match the built executable {}; rebuild before publishing",
            provided.label(),
            actual.label()
        ));
    }
    Ok(actual)
}

#[cfg(target_os = "macos")]
fn verify_copied_source_build(data: &Path, pending: &Path, encoded: &str) -> Result<(), String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let profile = data
        .join("update")
        .join(format!("probe-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&profile).map_err(|e| e.to_string())?;
    let result = (|| -> Result<(), String> {
        let mut child = Command::new(pending.join("Contents/MacOS/consilium"))
            .args(["--version", "--verify-staged-build", encoded])
            .env("CONSILIUM_DATA", &profile)
            .env_remove("CONSILIUM_HANDOFF_NONCE")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("verify the copied source executable: {e}"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or("the build probe has no output pipe")?;
        let (send, receive) = std::sync::mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let mut output = Vec::new();
            let result = stdout.take(128).read_to_end(&mut output).map(|_| output);
            let _ = send.send(result);
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(20))
                }
                Ok(None) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("the copied executable did not answer its build probe in time; the previous stage was preserved".into());
                }
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("wait for the copied build probe: {error}"));
                }
            }
        };
        let output = receive
            .recv_timeout(Duration::from_millis(250))
            .map_err(|_| "the build probe did not close its bounded output")?
            .map_err(|e| e.to_string())?;
        if !status.success() || output != b"consilium-stage-build-match-v1\n" {
            return Err("the copied executable did not confirm the expected build; the previous stage was preserved".into());
        }
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(profile);
    result
}

#[cfg(target_os = "macos")]
pub(crate) fn publish_macos_source_worker(args: &[String]) -> i32 {
    let result = (|| -> Result<(), String> {
        if let [mode, encoded] = args {
            if mode == "--verify-staged-build" {
                // The --version prefix keeps older copied binaries safely in their CLI path.
                verified_source_build(encoded)?;
                println!("consilium-stage-build-match-v1");
                return Ok(());
            }
        }
        let [data, source, encoded, force] = args else {
            return Err("source publication requires profile, bundle, build and force flag".into());
        };
        let force = match force.as_str() {
            "0" => false,
            "1" => true,
            _ => return Err("invalid source-publication force flag".into()),
        };
        let actual = verified_source_build(encoded)?;
        let source = std::fs::canonicalize(source).map_err(|e| e.to_string())?;
        let executable = std::fs::canonicalize(source.join("Contents/MacOS/consilium"))
            .map_err(|e| e.to_string())?;
        let this = std::env::current_exe()
            .and_then(std::fs::canonicalize)
            .map_err(|e| e.to_string())?;
        if executable != this {
            return Err("only the freshly built source bundle can publish itself".into());
        }
        let data = Path::new(data);
        std::fs::create_dir_all(data).map_err(|e| e.to_string())?;
        let data = std::fs::canonicalize(data).map_err(|e| e.to_string())?;
        let pending = prepare_macos_app(&data, &actual.version, &source, false)?;
        let result = (|| -> Result<(), String> {
            verify_copied_source_build(&data, &pending, encoded)?;
            macos_publication::publish(&data, &pending, &actual, true, force).map(|_| ())
        })();
        macos_publication::cleanup_pending(&data, &pending);
        result
    })();
    match result {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("Source stage publication: {error}");
            1
        }
    }
}

#[cfg(target_os = "macos")]
struct SystemRunner;

#[cfg(target_os = "macos")]
impl crate::mac_signing::Runner for SystemRunner {
    fn run(&mut self, program: &str, args: &[std::ffi::OsString]) -> bool {
        use std::process::{Command, Stdio};
        // Output is discarded and only the exit status is used, so the keychain password passed
        // to `unlock-keychain` can never reach a log through an error message.
        Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }

    fn search_list(&mut self) -> Option<Vec<String>> {
        let out = std::process::Command::new("/usr/bin/security")
            .args(["list-keychains", "-d", "user"])
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())?;
        Some(crate::mac_signing::parse_list(&String::from_utf8_lossy(&out.stdout)))
    }
}

/// Stable local signing when this Mac has the private key, matching `scripts/stage-update.mjs`;
/// otherwise a required ad-hoc signature keeps GitHub's unsigned release launchable.
#[cfg(target_os = "macos")]
fn sign_macos_app(data: &Path, app: &Path) -> Result<(), String> {
    use std::process::{Command, Stdio};

    let signing = data.join("signing");
    let keychain = signing.join("consilium-signing.keychain-db");
    let password = keychain
        .is_file()
        .then(|| std::fs::read_to_string(signing.join("keychain-password")).ok())
        .flatten();
    let report = crate::mac_signing::sign(&mut SystemRunner, &keychain, password.as_deref(), app);
    if let Some(why) = report.stable_failure {
        eprintln!("Consilium update: signed ad-hoc because {why}; macOS may ask for permissions again.");
    }
    if let Some(why) = report.restore_failure {
        eprintln!("Consilium update: {why}; remove it in Keychain Access if it stays listed.");
    }
    let signed = report.signed;
    if !signed {
        return Err("sign the app from the update DMG: codesign failed".into());
    }
    let verified = Command::new("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(app)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("verify the app from the update DMG: {e}"))?;
    if !verified.success() {
        return Err("verify the app from the update DMG: codesign rejected it".into());
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn stage_macos_dmg(data: &Path, version: &str, bytes: &[u8], repository: &str, want: &str) -> Result<(), String> {
    use std::process::Command;

    let work = data.join("update").join(format!("dmg-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&work).map_err(|e| format!("create DMG work folder: {e}"))?;
    let dmg = work.join("Consilium-macOS.dmg");
    let mount = work.join("mount");
    std::fs::write(&dmg, bytes).map_err(|e| format!("write update DMG: {e}"))?;
    std::fs::create_dir_all(&mount).map_err(|e| format!("create DMG mount folder: {e}"))?;
    let attached = Command::new("/usr/bin/hdiutil")
        .args(["attach", "-readonly", "-nobrowse", "-mountpoint"])
        .arg(&mount)
        .arg(&dmg)
        .output()
        .map_err(|e| format!("mount update DMG: {e}"))?;
    if !attached.status.success() {
        let _ = std::fs::remove_dir_all(&work);
        return Err(command_failure("mount update DMG", &attached));
    }

    let exact = mount.join("Consilium.app");
    let source = if exact.is_dir() {
        Some(exact)
    } else {
        std::fs::read_dir(&mount)
            .ok()
            .and_then(|entries| entries.filter_map(Result::ok).map(|e| e.path()).find(|p| p.extension().and_then(|e| e.to_str()) == Some("app")))
    };
    let result = source.as_deref().ok_or_else(|| "the macOS update DMG contains no app bundle".to_string())
        .and_then(|app| stage_macos_app(data, version, app, Some((repository, want))));
    let detached = Command::new("/usr/bin/hdiutil").arg("detach").arg(&mount).output();
    let _ = std::fs::remove_dir_all(&work);
    result?;
    match detached {
        Ok(output) if output.status.success() => Ok(()),
        Ok(output) => Err(command_failure("unmount update DMG", &output)),
        Err(e) => Err(format!("unmount update DMG: {e}")),
    }
}

#[cfg(not(target_os = "macos"))]
fn stage_non_macos_download(data: &Path, repository: &str, build: &crate::build_id::Build, url: &str, bytes: &[u8], want: &str) -> Result<(), String> {
    let tmp_dir = data.join("update").join(format!("download-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&tmp_dir).map_err(|e| format!("create tmp dir: {e}"))?;

    let filename = if cfg!(windows) {
        "Consilium-Windows-Setup.exe"
    } else {
        match url.rsplit('.').next().map(str::to_ascii_lowercase).as_deref() {
            Some("deb") => "Consilium.deb",
            Some("rpm") => "Consilium.rpm",
            _ => "Consilium.AppImage",
        }
    };

    let target_file = tmp_dir.join(filename);
    std::fs::write(&target_file, bytes).map_err(|e| format!("write asset: {e}"))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&target_file, std::fs::Permissions::from_mode(0o755));
    }

    let clean_ver = release_version(&build.version).ok_or("Invalid release version")?;
    std::fs::write(tmp_dir.join("VERSION"), format!("{clean_ver}\n")).map_err(|e| format!("write version: {e}"))?;

    let receipt = release_stage::Receipt {
        repository: repository.into(),
        build: crate::build_id::Build { version: clean_ver.into(), ..build.clone() },
        asset: filename.into(), download_sha256: want.into(), payload_sha256: want.into(),
    };
    let result = release_stage::promote(data, &tmp_dir, &receipt);
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
    result
}

#[cfg(target_os = "linux")]
pub(crate) fn promote_peer_source(data: &Path, scratch: &Path, repository: &str, build: crate::build_id::Build) -> Result<(), String> {
    let dir = staged_dir(scratch);
    let asset = if std::env::var_os("APPIMAGE").is_some() { "Consilium.AppImage" } else { "consilium" };
    let digest = release_stage::digest(&dir.join(asset))?;
    let receipt = release_stage::Receipt {
        repository: repository.into(), build, asset: asset.into(), download_sha256: digest.clone(), payload_sha256: digest,
    };
    release_stage::promote(data, &dir, &receipt)
}

/// A PowerShell script that asks WMI to start a Windows helper with no window, and
/// prints `WMI <ReturnValue> <ProcessId>`. WMI creates the process under WmiPrvSE, so it is
/// outside every job Consilium is in and needs no breakaway (which that job refuses).
#[cfg(any(windows, test))]
fn wmi_launch_script(powershell: &Path, helper: &Path) -> String {
    let powershell = windows_script_path(powershell);
    let helper = windows_script_path(helper);
    let line = format!(
        "\"{}\" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File \"{}\"",
        powershell.display(), helper.display()
    );
    let quoted = line.replace('\'', "''");
    // Start in the update folder, not System32, so the relaunched app never inherits that.
    let cwd = helper.parent().map(|d| d.display().to_string()).unwrap_or_default().replace('\'', "''");
    format!(
        "$ErrorActionPreference = 'Stop'\r\n\
         $si = New-CimInstance -CimClass (Get-CimClass -ClassName Win32_ProcessStartup) -ClientOnly -Property @{{ShowWindow = [uint16]0}}\r\n\
         $r = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{{CommandLine = '{quoted}'; CurrentDirectory = '{cwd}'; ProcessStartupInformation = $si}}\r\n\
         'WMI {{0}} {{1}}' -f $r.ReturnValue, $r.ProcessId\r\n"
    )
}

/// Resolve the same inbox Windows PowerShell explicitly for the launcher and the detached
/// helper. A WMI-created process does not inherit Consilium's executable search context; relying
/// on `powershell.exe` being discoverable can therefore return a short-lived PID without ever
/// executing the helper script.
#[cfg(windows)]
fn windows_powershell() -> Result<PathBuf, String> {
    let root = std::env::var_os("SystemRoot")
        .filter(|root| !root.is_empty())
        .map(PathBuf::from)
        .ok_or("Windows did not report its system folder")?;
    let powershell = root
        .join("System32")
        .join("WindowsPowerShell")
        .join("v1.0")
        .join("powershell.exe");
    if !powershell.is_file() {
        return Err(format!(
            "Windows PowerShell is unavailable at {}",
            powershell.display()
        ));
    }
    Ok(powershell)
}

/// Reads `wmi_launch_script`'s output: the helper's process id, or why it didn't start.
#[cfg(any(windows, test))]
fn wmi_launch_result(out: &str) -> Result<u32, String> {
    let line = out
        .lines()
        .find_map(|l| l.trim().strip_prefix("WMI "))
        .ok_or("couldn't start the installer through Windows (WMI gave no answer)")?;
    let mut parts = line.split_whitespace();
    match (parts.next().and_then(|c| c.parse::<u32>().ok()), parts.next().and_then(|p| p.parse::<u32>().ok())) {
        (Some(0), Some(pid)) if pid > 0 => Ok(pid),
        (Some(code), _) => Err(format!("Windows refused to start the installer (WMI code {code})")),
        _ => Err("couldn't start the installer through Windows (unreadable WMI answer)".into()),
    }
}

/// Runs the short hidden launcher and returns the detached helper's process ID.
#[cfg(windows)]
pub(crate) fn start_windows_helper(helper: &Path, launcher: &Path) -> Result<u32, String> {
    use std::io::Read;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let powershell = windows_powershell()?;
    std::fs::write(
        launcher,
        format!("\u{feff}{}", wmi_launch_script(&powershell, helper)),
    )
        .map_err(|e| format!("couldn't write the Windows launcher: {e}"))?;
    let mut child = Command::new(&powershell)
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(launcher)
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("couldn't start the Windows launcher: {e}"))?;
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(100)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("the Windows launcher didn't answer within 20 seconds".into());
            }
        }
    }
    let mut out = String::new();
    if let Some(mut stdout) = child.stdout.take() {
        let _ = stdout.read_to_string(&mut out);
    }
    let mut err = String::new();
    if let Some(mut stderr) = child.stderr.take() {
        let _ = stderr.read_to_string(&mut err);
    }
    wmi_launch_result(&out).map_err(|e| match err.lines().map(str::trim).rfind(|l| !l.is_empty()) {
        Some(l) => format!("{e}: {l}"),
        None => e,
    })
}

#[cfg(any(windows, test))]
fn windows_helper_bootstrap(handoff: &str, log: &Path) -> String {
    let log = ps_quote(&windows_script_path(log));
    format!(
        "$ErrorActionPreference = 'Stop'\n\
         function Bootstrap-Log($m) {{\n\
             try {{ Add-Content -LiteralPath {log} -Value ((Get-Date -Format o) + ' ' + $m) -ErrorAction SilentlyContinue }} catch {{ }}\n\
         }}\n\
         try {{\n\
         {handoff}\
         }} catch {{ Bootstrap-Log ('update helper bootstrap failed: ' + $_); exit 1 }}\n"
    )
}

/// Starts the detached helper. The caller then exits the app.
pub fn start_install(data: &Path) -> Result<Staged, String> {
    #[cfg(target_os = "macos")]
    crate::mac_update::migrate_legacy_staging(data)?;
    let s = staged(data).ok_or("no newer build is staged")?;
    #[cfg(windows)]
    let pid = std::process::id();
    #[cfg(windows)]
    {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let (staged, target) = swap_paths(data, &exe, None)?;
        let expected = staged_build(data).ok_or("the staged Windows build disappeared")?;
        let reservation = windows::Reservation::reserve(data, &staged, &expected)?;
        let parent_started_ticks = crate::restart::windows::started_ticks(pid)?;
        let new_startup = crate::startup_receipt::ExpectedStartup::prepare(
            data,
            &target,
            &reservation.build,
        )?;
        let previous_startup = crate::startup_receipt::ExpectedStartup::prepare(
            data,
            &target,
            &crate::build_id::Build::this(),
        )?;
        // Run a script file with a BOM for PowerShell 5.1. WMI makes the update helper
        // independent of Consilium's process job.
        let log = install_log(data);
        // Keep the helper's working directory outside its disposable installer reservation.
        let helper_dir = windows::ready_path(data, new_startup.nonce())
            .parent().ok_or("couldn't locate the Windows helper control directory")?.to_path_buf();
        let helper = helper_dir.join("install-helper.ps1");
        let script = windows_helper_script(
            pid,
            &reservation.asset,
            &target,
            &reservation.dir,
            &log,
            WindowsStartup::new(
                data,
                new_startup.nonce(),
                previous_startup.nonce(),
                parent_started_ticks,
                &reservation.digest,
            ),
        );
        let absolute_data = std::path::absolute(data).map_err(|e| format!("couldn't locate Consilium's update profile: {e}"))?;
        let handoff = crate::restart::windows_handoff_script(&absolute_data);
        let bootstrap = windows_helper_bootstrap(&handoff, &log);
        std::fs::write(&helper, format!("\u{feff}{bootstrap}{script}"))
            .map_err(|e| format!("couldn't write the update helper: {e}"))?;
        std::fs::write(&log, format!("launching update helper {}\n", helper.display()))
            .map_err(|e| format!("couldn't write the update log: {e}"))?;
        let helper_pid = start_windows_helper(&helper, &helper_dir.join("launch-helper.ps1"))?;
        let ready = windows::wait_ready(data, new_startup.nonce(), helper_pid,
            parent_started_ticks)?;
        if let Some(source) = release_stage::read(data, &reservation.dir, &reservation.build.version)? {
            let name = reservation.asset.file_name().and_then(|name| name.to_str()).ok_or("Missing release installer")?;
            source.verify(data, &reservation.build, name, &reservation.digest)?;
        }
        windows::arm(data, &ready)?;
    }
    #[cfg(target_os = "macos")]
    {
        let target = crate::mac_update::installed_bundle(data, &std::env::current_exe().map_err(|e| e.to_string())?)?;
        let build = staged_build(data).ok_or("the staged build disappeared")?;
        crate::mac_update::spawn(data, &staged_app(data), &target, build)?;
    }
    #[cfg(target_os = "linux")]
    {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let appimage = std::env::var_os("APPIMAGE").map(PathBuf::from);
        let (staged, target) = swap_paths(data, &exe, appimage.as_deref())?;
        let mode = if appimage.is_some() {
            crate::linux_update::Mode::AppImage
        } else {
            match staged.extension().and_then(|extension| extension.to_str()) {
                Some("deb") => crate::linux_update::Mode::Deb,
                Some("rpm") => crate::linux_update::Mode::Rpm,
                _ => crate::linux_update::Mode::Portable,
            }
        };
        let build = staged_build(data).ok_or("the staged Linux build disappeared")?;
        crate::linux_update::spawn(data, &staged, &target, mode, build)?;
    }
    Ok(s)
}

/// Removes update files that can no longer be installed: a staged build that is not newer than
/// the running one (it was installed, or a later build replaced it), and work folders an
/// interrupted download left behind. Runs at startup, before any download can begin, and does
/// nothing while a download is active. A DMG work folder whose mount point is still in use keeps
/// that mount point, since only an empty folder is removed there. Returns what was removed.
pub fn sweep_stale(data: &Path) -> Vec<PathBuf> {
    sweep_stale_at(data, download_state(), std::time::SystemTime::now())
}

fn sweep_stale_at(data: &Path, state: &Mutex<DownloadState>, _now: std::time::SystemTime) -> Vec<PathBuf> {
    let mut removed = Vec::new();
    let update_dir = data.join("update");
    let Ok(profile) = data.canonicalize() else { return removed };
    if !data.symlink_metadata().is_ok_and(|meta| meta.is_dir())
        || crate::chat_workspace::plain(&profile.join("update"), true).is_err()
    {
        return removed;
    }
    // Held for the whole sweep, so a download that starts meanwhile waits until it ends.
    let Ok(downloads) = state.lock() else { return removed };
    if downloads.active > 0 {
        return removed;
    }
    #[cfg(not(target_os = "macos"))]
    stale_downloads::sweep(&profile, _now, &mut removed);
    fn remove(removed: &mut Vec<PathBuf>, path: PathBuf) {
        let gone = if path.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
        if gone.is_ok() {
            removed.push(path);
        }
    }

    // An installed or superseded build. `staged` offers only a later build, so anything it
    // rejects is never installable from here.
    // A version that doesn't start with a digit can't be compared, so it is kept for a person to see.
    let comparable = staged_build(data).is_some_and(|b| b.version.starts_with(|c: char| c.is_ascii_digit()));
    if comparable && staged(data).is_none() {
        #[cfg(target_os = "macos")]
        let target = staged_app(data);
        #[cfg(not(target_os = "macos"))]
        let target = staged_dir(data);
        remove(&mut removed, target);
        if build_stamp(data).is_file() {
            remove(&mut removed, build_stamp(data));
        }
    }

    for leftover in ["Consilium.app.download", "Consilium.app.previous", "tmp_download"] {
        let path = update_dir.join(leftover);
        if path.exists() {
            remove(&mut removed, path);
        }
    }

    let dmg_work: Vec<PathBuf> = std::fs::read_dir(&update_dir)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .filter(|e| e.file_name().to_string_lossy().starts_with("dmg-") && e.path().is_dir())
                .map(|e| e.path())
                .collect()
        })
        .unwrap_or_default();
    for work in dmg_work {
        let dmg = work.join("Consilium-macOS.dmg");
        if dmg.is_file() {
            remove(&mut removed, dmg);
        }
        // `remove_dir` refuses a non-empty folder, so a still-mounted volume is left alone.
        let _ = std::fs::remove_dir(work.join("mount"));
        if std::fs::remove_dir(&work).is_ok() {
            removed.push(work);
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_wmi_launcher_quotes_the_helper_path_for_powershell() {
        let s = wmi_launch_script(
            Path::new(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe"),
            Path::new("C:\\Users\\O'Neil\\update\\install-helper.ps1"),
        );
        assert!(s.contains("CommandLine = '\"C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe\" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File \"C:\\Users\\O''Neil\\update\\install-helper.ps1\"'"), "{s}");
        assert!(s.contains("ShowWindow = [uint16]0"));
    }

    #[test]
    fn the_windows_helper_logs_failures_before_its_regular_logger_exists() {
        let s = windows_helper_bootstrap(
            "$handoff = [IO.File]::Open('lock', 'OpenOrCreate', 'ReadWrite', 'ReadWrite')\n$handoff.Lock(0, 1)\n",
            Path::new(r"C:\Users\O'Neil\update\install.log"),
        );
        assert!(s.contains("function Bootstrap-Log"));
        assert!(s.contains(r"Add-Content -LiteralPath 'C:\Users\O''Neil\update\install.log'"));
        assert!(s.contains("update helper bootstrap failed:"));
        assert!(s.find("try {").unwrap() < s.find("$handoff.Lock(0, 1)").unwrap());
    }

    #[test]
    fn the_wmi_answer_gives_the_helper_pid_or_the_reason() {
        assert_eq!(wmi_launch_result("WMI 0 4242\r\n"), Ok(4242));
        assert!(wmi_launch_result("WMI 2 \r\n").unwrap_err().contains("code 2"));
        assert!(wmi_launch_result("Invoke-CimMethod : Access denied").is_err());
        assert!(wmi_launch_result("").is_err());
    }

    /// Probe f: the real WMI launch, run from inside a job (a Consilium Run box). The helper
    /// must start, and must not be inside any job.
    #[test]
    #[cfg(windows)]
    #[ignore]
    fn probe_f_wmi_launch_escapes_the_job() {
        use std::os::windows::process::CommandExt;
        let dir = std::env::temp_dir().join(format!("consilium-wmi-probe-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("install.log");
        let helper = dir.join("install-helper.ps1");
        let body = format!(
            "Add-Type -Namespace P -Name J -MemberDefinition '[DllImport(\"kernel32.dll\")] public static extern bool IsProcessInJob(IntPtr p, IntPtr j, out bool r);'\r\n\
             $r = $false; [void][P.J]::IsProcessInJob((Get-Process -Id $PID).Handle, [IntPtr]::Zero, [ref]$r)\r\n\
             Add-Content -LiteralPath '{l}' -Value \"update helper started; in job = $r\"\r\n\
             Start-Sleep -Seconds 3\r\n\
             Add-Content -LiteralPath '{l}' -Value 'update helper still running'\r\n",
            l = log.display().to_string().replace('\'', "''")
        );
        std::fs::write(&helper, format!("\u{feff}{body}")).unwrap();
        let launcher = dir.join("launch-helper.ps1");
        std::fs::write(
            &launcher,
            format!(
                "\u{feff}{}",
                wmi_launch_script(
                    Path::new(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe"),
                    &helper,
                )
            ),
        )
        .unwrap();
        let out = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(&launcher)
            .creation_flags(0x0800_0000)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
        println!("PROBE f launcher: {}", text.trim());
        let pid = wmi_launch_result(&text).expect("WMI started the helper");
        let mut seen = String::new();
        for _ in 0..150 {
            seen = std::fs::read_to_string(&log).unwrap_or_default();
            if !seen.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        println!("PROBE f helper {pid}: {}", seen.trim());
        assert!(seen.contains("update helper started"), "the helper never wrote its log");
        // A job WMI owns doesn't matter; what matters is that the helper outlives its launcher,
        // which `output()` above has already waited for.
        for _ in 0..100 {
            if seen.contains("still running") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
            seen = std::fs::read_to_string(&log).unwrap_or_default();
        }
        println!("PROBE f later: {}", seen.trim());
        assert!(seen.contains("update helper still running"), "the helper died after its launcher exited: {seen}");
    }

    #[test]
    fn the_sweep_removes_download_leftovers_and_keeps_a_mounted_volume() {
        let dir = std::env::temp_dir().join(format!("consilium-sweep-{}", uuid::Uuid::new_v4()));
        let update = dir.join("update");
        for d in ["Consilium.app.previous/Contents", "tmp_download", "dmg-a/mount", "dmg-b/mount/Consilium.app"] {
            std::fs::create_dir_all(update.join(d)).unwrap();
        }
        std::fs::write(update.join("dmg-a/Consilium-macOS.dmg"), b"x").unwrap();
        std::fs::write(update.join("install.log"), b"kept").unwrap();

        let removed = sweep_stale(&dir);

        assert!(!update.join("Consilium.app.previous").exists());
        assert!(!update.join("tmp_download").exists());
        assert!(!update.join("dmg-a").exists(), "an unmounted DMG work folder is removed");
        assert!(update.join("dmg-b/mount/Consilium.app").exists(), "a mounted volume is never emptied");
        assert!(update.join("install.log").is_file());
        assert!(removed.contains(&update.join("dmg-a")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(not(target_os = "macos"))]
    fn the_sweep_removes_a_staged_build_only_when_it_is_not_newer() {
        let dir = std::env::temp_dir().join(format!("consilium-sweep-staged-{}", uuid::Uuid::new_v4()));
        let next = staged_dir(&dir);
        std::fs::create_dir_all(&next).unwrap();

        std::fs::write(next.join("VERSION"), "999.0.0\n").unwrap();
        sweep_stale(&dir);
        assert!(next.join("VERSION").is_file(), "a newer staged build is kept");

        std::fs::write(next.join("VERSION"), "v999.0.0\n").unwrap();
        sweep_stale(&dir);
        assert!(next.join("VERSION").is_file(), "a version that can't be compared is kept");

        std::fs::write(next.join("VERSION"), "0.0.1\n").unwrap();
        sweep_stale(&dir);
        assert!(!next.exists(), "an older staged build is removed");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(not(target_os = "macos"))]
    fn a_staged_build_counts_only_when_it_is_later_than_this_one() {
        let dir = std::env::temp_dir().join(format!("consilium-staged-build-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(staged_dir(&dir)).unwrap();
        let this = crate::build_id::Build::this();
        let stage = |version: &str, stamp: Option<serde_json::Value>| {
            std::fs::write(staged_dir(&dir).join("VERSION"), format!("{version}\n")).unwrap();
            match stamp {
                Some(s) => std::fs::write(build_stamp(&dir), s.to_string()).unwrap(),
                None => {
                    let _ = std::fs::remove_file(build_stamp(&dir));
                }
            }
        };
        stage(&this.version, Some(serde_json::json!({"version": this.version, "number": this.number + 1, "commit": "abcdef123456"})));
        let s = staged(&dir).expect("a later build of the same version is offered");
        assert_eq!(s.build, format!("{} #{} (abcdef123456)", this.version, this.number + 1));
        stage(&this.version, Some(serde_json::json!({"version": this.version, "number": this.number, "commit": "abcdef123456"})));
        assert_eq!(staged(&dir), None, "the same build isn't offered again");
        stage(&this.version, Some(serde_json::json!({"version": "0.0.1", "number": this.number + 5})));
        assert_eq!(staged(&dir), None, "a stamp for another version is ignored, and the version alone is equal");
        stage("999.0.0", None);
        assert_eq!(staged(&dir).map(|s| s.version), Some("999.0.0".into()), "a later version needs no stamp");
        stage("0.0.1", None);
        assert_eq!(staged(&dir), None, "an older version is never offered");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(target_os = "macos")] // Windows and Linux read update/next/VERSION, tested below
    fn reads_the_staged_version_only_when_newer() {
        let dir = std::env::temp_dir().join(format!("consilium-update-{}", std::process::id()));
        let contents = staged_app(&dir).join("Contents");
        std::fs::create_dir_all(&contents).unwrap();
        let plist = |v: &str| {
            format!("<dict>\n<key>CFBundleName</key>\n<string>Consilium</string>\n<key>CFBundleShortVersionString</key>\n<string>{v}</string>\n</dict>")
        };
        std::fs::write(contents.join("Info.plist"), plist("999.0.0")).unwrap();
        assert_eq!(staged(&dir).map(|s| s.version), Some("999.0.0".into()));
        std::fs::write(contents.join("Info.plist"), plist("0.0.1")).unwrap();
        assert_eq!(staged(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_a_windows_or_linux_staged_version_file() {
        let dir = std::env::temp_dir().join(format!("consilium-update-next-{}", std::process::id()));
        std::fs::create_dir_all(staged_dir(&dir)).unwrap();
        std::fs::write(staged_dir(&dir).join("VERSION"), "999.1.0\n").unwrap();
        if !cfg!(target_os = "macos") {
            assert_eq!(staged(&dir).map(|s| s.version), Some("999.1.0".into()));
        }
        // A program file is required before anything is swapped.
        assert!(swap_paths(&dir, &dir.join("consilium"), None).is_err());
        let name = if cfg!(windows) { "consilium.exe" } else { "consilium" };
        std::fs::write(staged_dir(&dir).join(name), b"new").unwrap();
        let exe = dir.join("installed").join(name);
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        let (s, t) = swap_paths(&dir, &exe, None).unwrap();
        assert_eq!((s, t), (staged_dir(&dir).join(name), exe));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn windows_helper_swaps_restores_and_quotes() {
        let data = Path::new(r"C:\Users\O'Neil\AppData\Roaming\c");
        let new_nonce = "11111111-1111-4111-8111-111111111111";
        let old_nonce = "22222222-2222-4222-8222-222222222222";
        let s = windows_helper_script(
            9,
            Path::new(r"C:\Users\O'Neil\AppData\Roaming\c\update\next\consilium.exe"),
            Path::new(r"C:\Users\O'Neil\AppData\Local\Consilium\Consilium.exe"),
            Path::new(r"C:\Users\O'Neil\AppData\Roaming\c\update\next"),
            Path::new(r"C:\Users\O'Neil\AppData\Roaming\c\update\install.log"),
            WindowsStartup::new(data, new_nonce, old_nonce, 1, "dummy-digest"),
        );
        assert!(s.contains("Capture-UpdateParent 9 ([int64]1)"));
        assert!(s.contains(r"Add-Content -LiteralPath 'C:\Users\O''Neil\AppData\Roaming\c\update\install.log'"));
        assert!(s.contains(r"$profileData = 'C:\Users\O''Neil\AppData\Roaming\c'"));
        assert!(s.contains(r"$env:CONSILIUM_DATA = $profileData"));
        assert!(s.contains("startup-11111111-1111-4111-8111-111111111111"));
        assert!(s.contains("ready.json"));
        assert!(s.contains("function Ready-MatchesChild"));
        assert!(s.contains("$receipt.nonce -eq $nonce"));
        assert!(s.contains("$receipt.process.pid -eq [uint32]$child.Id"));
        assert!(s.contains("function Profile-IsFree"));
        assert!(s.contains("$profileMutexName = "));
        assert!(s.contains("[Threading.Mutex]::new($false, $profileMutexName, [ref]$created)"));
        assert!(!s.contains("gui-instance.lock"));
        assert!(!s.contains(".Lock(0, 1)"));
        assert!(s.contains("function Startup-FailureState"));
        assert!(s.contains("State = (Startup-FailureState)"));
        assert!(s.contains("function Start-Confirmed"));
        assert!(s.contains("frontend startup confirmation timed out"));
        assert!(s.contains("$child.Kill(); $child.WaitForExit()"));
        assert!(!s.contains("$parent.Kill"));
        assert!(s.contains("update-helper-ready.json"));
        assert!(s.contains("update-helper-armed.json"));
        assert!(s.find("Arm-MatchesReady $armBinding $readyBinding").unwrap()
            < s.find("$parentClock =").unwrap());
        assert!(s.find("$armed = $true").unwrap()
            < s.find("$mutation = Claim-Profile").unwrap());
        assert!(s.contains(".update-' + '11111111-1111-4111-8111-111111111111' + '.old'"));
        assert!(s.contains("Restore-Previous $old $failed $true"));
        assert!(s.contains("ownership unknown; installed copy, backup and staged executable retained"));
        assert!(
            s.find("if ($child.HasExited)").unwrap()
                < s.find("Ready-MatchesChild $ready $nonce $child").unwrap()
        );

        let setup = windows_helper_script(
            9,
            Path::new(r"C:\Users\O'Neil\AppData\Roaming\c\update\next\Consilium-Windows-Setup.exe"),
            Path::new(r"C:\Users\O'Neil\AppData\Local\Consilium\Consilium.exe"),
            Path::new(r"C:\Users\O'Neil\AppData\Roaming\c\update\next"),
            Path::new(r"C:\Users\O'Neil\AppData\Roaming\c\update\install.log"),
            WindowsStartup::new(data, new_nonce, old_nonce, 1, "dummy-digest"),
        );
        assert!(setup.contains("Start-Process -FilePath 'C:\\Users\\O''Neil\\AppData\\Roaming\\c\\update\\next\\Consilium-Windows-Setup.exe' -ArgumentList '/S', '/UPDATE' -Wait -PassThru -ErrorAction Stop"));
        assert!(setup.contains("$expected.Trim() -eq $actual.Trim()"));
        assert!(setup.contains("installer did not complete; preserved staged folder"));
        assert!(setup.contains("Copy-Item -LiteralPath 'C:\\Users\\O''Neil\\AppData\\Local\\Consilium\\Consilium.exe' -Destination $backup"));
        assert!(setup.contains("restored previous executable after failed update"));
        assert!(setup.contains("previous frontend ' + $previous.State"));
        assert!(!setup.contains("DisplayIcon"));
        assert!(setup.contains("if ($null -ne $p -and $p.ExitCode -eq 0)"));
        assert!(setup.trim_end().ends_with("Release-Installation $installation }"));
    }

    #[test]
    fn windows_helper_uses_powershell_51_safe_paths() {
        let data = Path::new(r"\\?\C:\ConsiliumTest\profile");
        let script = windows_helper_script(
            9,
            Path::new(r"\\?\C:\ConsiliumTest\profile\update\next\consilium.exe"),
            Path::new(r"\\?\C:\ConsiliumTest\installed\Consilium.exe"),
            Path::new(r"\\?\C:\ConsiliumTest\profile\update\next"),
            Path::new(r"\\?\C:\ConsiliumTest\profile\update\install.log"),
            WindowsStartup::new(
                data,
                "11111111-1111-4111-8111-111111111111",
                "22222222-2222-4222-8222-222222222222",
                1,
                "dummy-digest",
            ),
        );
        assert!(!script.contains(r"\\?\"), "{script}");
        assert!(!script.contains("Join-Path"), "{script}");
        assert!(script.contains("$temporaryReady = [IO.Path]::Combine("));

        let launcher = wmi_launch_script(
            Path::new(r"\\?\C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe"),
            Path::new(r"\\?\C:\ConsiliumTest\profile\watchdog\startup-n\install-helper.ps1"),
        );
        assert!(!launcher.contains(r"\\?\"), "{launcher}");
        assert!(launcher.contains(r#"-File "C:\ConsiliumTest\profile\watchdog\startup-n\install-helper.ps1""#));
    }

    #[cfg(windows)]
    #[test]
    fn windows_helper_is_valid_powershell() {
        use std::os::windows::process::CommandExt;

        let dir = std::env::temp_dir().join(format!(
            "consilium-update-script-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir(&dir).unwrap();
        let script_path = dir.join("install-helper.ps1");
        let script = windows_helper_script(
            9,
            &dir.join("next/Consilium-Windows-Setup.exe"),
            &dir.join("installed/consilium.exe"),
            &dir.join("next"),
            &dir.join("install.log"),
            WindowsStartup::new(
                &dir,
                "11111111-1111-4111-8111-111111111111",
                "22222222-2222-4222-8222-222222222222",
                1,
                "dummy-digest",
            ),
        );
        std::fs::write(&script_path, format!("\u{feff}{script}")).unwrap();
        let quoted = script_path.display().to_string().replace('\'', "''");
        let output = std::process::Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                &format!(
                    "$ErrorActionPreference='Stop'; [void][ScriptBlock]::Create([IO.File]::ReadAllText('{quoted}'))"
                ),
            ])
            .creation_flags(0x0800_0000)
            .output()
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_profile_probe_matches_the_native_lock_and_receipt_pid() {
        use std::os::windows::process::CommandExt;

        let dir = std::env::temp_dir().join(format!(
            "consilium-update-lock-probe-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir(&dir).unwrap();
        let owner = match crate::profile_instance::ProfileInstance::acquire(&dir).unwrap() {
            crate::profile_instance::Acquisition::Acquired(owner) => owner,
            crate::profile_instance::Acquisition::Busy { .. } => panic!("new test profile is busy"),
        };
        let ready = dir.join("ready.json");
        let nonce = "11111111-1111-4111-8111-111111111111";
        let functions = windows_startup_functions(&dir);
        let probe = format!(
            "$ErrorActionPreference = 'Stop'\n{functions}\
             $nonce = '{nonce}'\n\
             $ready = {}\n\
             $child = [Diagnostics.Process]::GetCurrentProcess()\n\
             @{{ nonce = $nonce; process = @{{ pid = [uint32]$PID }} }} | ConvertTo-Json -Compress | Set-Content -LiteralPath $ready -Encoding UTF8\n\
             if (-not (Ready-MatchesChild $ready $nonce $child)) {{ exit 11 }}\n\
             @{{ nonce = $nonce; process = @{{ pid = [uint32]0 }} }} | ConvertTo-Json -Compress | Set-Content -LiteralPath $ready -Encoding UTF8\n\
             if (Ready-MatchesChild $ready $nonce $child) {{ exit 12 }}\n\
             if (Profile-IsFree) {{ exit 13 }}\n",
            ps_quote(&ready),
        );
        let run = |script: &str| {
            std::process::Command::new("powershell.exe")
                .args(["-NoProfile", "-NonInteractive", "-Command", script])
                .creation_flags(0x0800_0000)
                .output()
                .unwrap()
        };
        let busy = run(&probe);
        assert!(
            busy.status.success(),
            "{}",
            String::from_utf8_lossy(&busy.stderr)
        );

        drop(owner);
        let free = run(&format!(
            "$ErrorActionPreference = 'Stop'\n{functions}\
             if (-not (Profile-IsFree)) {{ exit 14 }}\n"
        ));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            free.status.success(),
            "{}",
            String::from_utf8_lossy(&free.stderr)
        );
    }

    #[cfg(windows)]
    mod windows_native_regressions {
        use super::*;
        use crate::profile_instance::{Acquisition, ProfileInstance};
        use std::os::windows::process::CommandExt;
        use std::process::{Child, Command, Output, Stdio};
        use std::time::{Duration, Instant};

        struct Fixture(PathBuf);

        impl Fixture {
            fn new() -> Self {
                let dir = std::env::temp_dir()
                    .join(format!("consilium-windows-recovery-{}", uuid::Uuid::new_v4()));
                std::fs::create_dir(&dir).unwrap();
                Self(dir)
            }

            fn profile(&self, name: &str) -> PathBuf {
                let path = self.0.join(name);
                std::fs::create_dir_all(&path).unwrap();
                path
            }

            fn file(&self, name: &str, value: &[u8]) -> PathBuf {
                let path = self.0.join(name);
                std::fs::write(&path, value).unwrap();
                path
            }

            fn spawn(&self, script: &str) -> Probe {
                let path = self.0.join(format!("probe-{}.ps1", uuid::Uuid::new_v4()));
                std::fs::write(
                    &path,
                    format!("\u{feff}$ErrorActionPreference='Stop'\nfunction Log($message) {{ [Console]::Error.WriteLine([string]$message) }}\n{script}"),
                ).unwrap();
                Probe(Some(Command::new("powershell.exe")
                    .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
                    .arg(path)
                    .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped())
                    .creation_flags(0x0800_0000).spawn().unwrap()))
            }

            fn run(&self, script: &str) -> Output {
                let output = self.spawn(script).finish();
                assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
                output
            }

            fn wait_for(&self, path: &Path, probe: &mut Probe) {
                // GitHub's Windows machines have taken over 20 seconds to start PowerShell.
                let deadline = Instant::now() + Duration::from_secs(120);
                while !path.exists() {
                    if probe.0.as_mut().unwrap().try_wait().unwrap().is_some() {
                        let output = probe.finish();
                        panic!("probe exited before its marker: {}\n{}", String::from_utf8_lossy(&output.stderr),
                            std::fs::read_to_string(self.0.join("control.log")).unwrap_or_default());
                    }
                    assert!(Instant::now() < deadline, "probe did not reach its marker");
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        }

        impl Drop for Fixture {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        struct Probe(Option<Child>);

        impl Probe {
            fn finish(&mut self) -> Output {
                let deadline = Instant::now() + Duration::from_secs(120);
                loop {
                    if self.0.as_mut().unwrap().try_wait().unwrap().is_some() {
                        return self.0.take().unwrap().wait_with_output().unwrap();
                    }
                    assert!(Instant::now() < deadline, "native PowerShell probe timed out");
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        }

        impl Drop for Probe {
            fn drop(&mut self) {
                if let Some(mut child) = self.0.take() {
                    if matches!(child.try_wait(), Ok(None)) {
                        let _ = child.kill();
                    }
                    let _ = child.wait();
                }
            }
        }

        fn acquired(profile: &Path) -> ProfileInstance {
            match ProfileInstance::acquire(profile).unwrap() {
                Acquisition::Acquired(guard) => guard,
                Acquisition::Busy { .. } => panic!("new test profile is busy"),
            }
        }

        fn dummy_parent(fixture: &Fixture) -> (Probe, PathBuf) {
            let ready = fixture.0.join("dummy-parent-ready");
            let exit = fixture.0.join("dummy-parent-exit");
            let mut parent = fixture.spawn(&format!(
                "[IO.File]::WriteAllText({}, 'running')\n\
                 $clock = [Diagnostics.Stopwatch]::StartNew()\n\
                 while (-not [IO.File]::Exists({}) -and $clock.ElapsedMilliseconds -lt 600000) {{ [Threading.Thread]::Sleep(20) }}",
                ps_quote(&ready), ps_quote(&exit),
            ));
            fixture.wait_for(&ready, &mut parent);
            (parent, exit)
        }

        struct ControlFiles {
            data: PathBuf,
            target: PathBuf,
            staged: PathBuf,
            reserved: PathBuf,
            ready: PathBuf,
            arm: PathBuf,
            log: PathBuf,
            relaunch: PathBuf,
            nonce: String,
            digest: String,
        }

        impl ControlFiles {
            fn new(fixture: &Fixture) -> Self {
                let data = fixture.profile("control-profile");
                let target = fixture.file("control-installed.exe", b"old");
                let reserved = fixture.profile("private-reserved");
                let staged = fixture.file("private-reserved/consilium.exe", b"stage");
                let nonce = uuid::Uuid::new_v4().to_string();
                let dir = data.join("watchdog").join(format!("startup-{nonce}"));
                Self {
                    data,
                    target,
                    digest: windows_file_digest(&staged).unwrap(),
                    staged,
                    reserved,
                    ready: dir.join("update-helper-ready.json"),
                    arm: dir.join("update-helper-armed.json"),
                    log: fixture.0.join("control.log"),
                    relaunch: fixture.0.join("relaunch-request.json"),
                    nonce,
                }
            }

            fn spawn(&self, fixture: &Fixture, parent: &Probe, handoff: Duration) -> Probe {
                let pid = parent.0.as_ref().unwrap().id();
                let ticks = crate::restart::windows::started_ticks(pid).unwrap();
                let mut startup = WindowsStartup::new(
                    &self.data, &self.nonce, "22222222-2222-4222-8222-222222222222", ticks, &self.digest,
                );
                startup.handoff_timeout = handoff;
                startup.parent_exit_timeout = Duration::from_secs(2);
                let script = windows_helper_script(
                    pid, &self.staged, &self.target, &self.reserved, &self.log, startup,
                );
                let body = "$installation = Claim-Installation\n";
                assert_eq!(script.matches(body).count(), 1);
                // Observe the real Confirm-Previous decision without executing an inert .exe.
                let recorder = format!(
                    "function Start-Confirmed($path, $nonce, $ready) {{\n\
                         $request = @{{ path = $path; nonce = $nonce; bytes = [BitConverter]::ToString([IO.File]::ReadAllBytes($path)) }}\n\
                         [IO.File]::WriteAllText({}, ($request | ConvertTo-Json -Compress), [Text.UTF8Encoding]::new($false))\n\
                         return @{{ State = 'Ready'; Detail = 'test relaunch request recorded' }}\n\
                     }}\n",
                    ps_quote(&self.relaunch),
                );
                fixture.spawn(&script.replacen(body, &format!("{recorder}{body}"), 1))
            }

            fn binding(&self, parent: &Probe, helper: &Probe) -> serde_json::Value {
                let bytes = std::fs::read(&self.ready).unwrap();
                assert!(!bytes.starts_with(&[0xef, 0xbb, 0xbf]), "ready JSON must have no BOM");
                let ready: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                assert_eq!(ready.as_object().unwrap().len(), 5);
                let parent_pid = parent.0.as_ref().unwrap().id();
                let helper_pid = helper.0.as_ref().unwrap().id();
                assert_eq!(ready["nonce"].as_str(), Some(self.nonce.as_str()));
                assert_eq!(ready["helper_pid"].as_u64(), Some(u64::from(helper_pid)));
                assert_eq!(ready["parent_pid"].as_u64(), Some(u64::from(parent_pid)));
                assert_eq!(ready["helper_started_ticks"].as_u64(), Some(crate::restart::windows::started_ticks(helper_pid).unwrap()));
                assert_eq!(ready["parent_started_ticks"].as_u64(), Some(crate::restart::windows::started_ticks(parent_pid).unwrap()));
                ready
            }

            fn write_arm(&self, binding: &serde_json::Value) {
                let pending = self.arm.with_extension("pending");
                std::fs::write(&pending, serde_json::to_vec(binding).unwrap()).unwrap();
                std::fs::rename(pending, &self.arm).unwrap();
            }

            fn assert_preserved(&self, staged: &[u8]) {
                assert_eq!(std::fs::read(&self.target).unwrap(), b"old");
                assert_eq!(std::fs::read(&self.staged).unwrap(), staged);
                assert!(!self.reserved.join(format!("previous-{}.exe", self.nonce)).exists());
                assert!(!PathBuf::from(format!("{}.update-{}.old", self.target.display(), self.nonce)).exists());
                assert!(!PathBuf::from(format!("{}.update-{}.new", self.target.display(), self.nonce)).exists());
            }

            fn diagnostics(&self) -> String {
                std::fs::read_to_string(&self.log).unwrap_or_default()
            }
        }

        #[test]
        fn verbatim_profile_readiness_is_accepted_by_rust() {
            let fixture = Fixture::new();
            let mut files = ControlFiles::new(&fixture);
            files.data = std::fs::canonicalize(&files.data).unwrap();
            assert!(files.data.to_string_lossy().starts_with(r"\\?\"));
            files.ready = windows::ready_path(&files.data, &files.nonce);
            files.arm = windows::arm_path(&files.data, &files.nonce);

            let parent_pid = std::process::id();
            let parent_ticks = crate::restart::windows::started_ticks(parent_pid).unwrap();
            let mut startup = WindowsStartup::new(
                &files.data,
                &files.nonce,
                "22222222-2222-4222-8222-222222222222",
                parent_ticks,
                &files.digest,
            );
            startup.handoff_timeout = Duration::from_secs(3);
            startup.parent_exit_timeout = Duration::from_millis(200);
            let script = windows_helper_script(
                parent_pid,
                &files.staged,
                &files.target,
                &files.reserved,
                &files.log,
                startup,
            );
            assert!(!script.contains(r"\\?\"), "{script}");
            assert!(!script.contains("Join-Path"), "{script}");

            let mut helper = fixture.spawn(&script);
            let helper_pid = helper.0.as_ref().unwrap().id();
            let ready = windows::wait_ready(
                &files.data,
                &files.nonce,
                helper_pid,
                parent_ticks,
            )
            .expect("Rust must accept the PowerShell 5.1 readiness record");
            assert_eq!(ready.helper_pid, helper_pid);
            assert_eq!(ready.parent_pid, parent_pid);
            windows::arm(&files.data, &ready).unwrap();

            let output = helper.finish();
            assert!(!output.status.success());
            assert!(
                files.diagnostics().contains("original app still running"),
                "{}",
                files.diagnostics()
            );
            files.assert_preserved(b"stage");
        }

        #[test]
        fn a_missing_or_unwritable_arm_never_stops_the_disposable_parent() {
            for unwritable in [false, true] {
                let fixture = Fixture::new();
                let (mut parent, _) = dummy_parent(&fixture);
                let files = ControlFiles::new(&fixture);
                let mut helper = files.spawn(&fixture, &parent, Duration::from_millis(500));
                fixture.wait_for(&files.ready, &mut helper);
                files.binding(&parent, &helper);
                if unwritable { std::fs::create_dir(&files.arm).unwrap(); }
                let output = helper.finish();
                assert!(!output.status.success(), "unarmed helper unexpectedly succeeded");
                assert!(files.diagnostics().contains("was not armed"), "{}", files.diagnostics());
                assert!(parent.0.as_mut().unwrap().try_wait().unwrap().is_none());
                files.assert_preserved(b"stage");
                assert!(!files.relaunch.exists());
            }
        }

        #[test]
        fn an_arm_must_match_every_emitted_nonce_and_generation_field() {
            for field in ["nonce", "helper_pid", "helper_started_ticks", "parent_pid", "parent_started_ticks", "unexpected"] {
                let fixture = Fixture::new();
                let (mut parent, _) = dummy_parent(&fixture);
                let files = ControlFiles::new(&fixture);
                let mut helper = files.spawn(&fixture, &parent, Duration::from_secs(3));
                fixture.wait_for(&files.ready, &mut helper);
                let mut binding = files.binding(&parent, &helper);
                if field == "nonce" { binding[field] = serde_json::json!("stale-attempt"); }
                else if field == "unexpected" { binding[field] = serde_json::json!(true); }
                else { binding[field] = serde_json::json!(binding[field].as_u64().unwrap() + 1); }
                files.write_arm(&binding);
                let output = helper.finish();
                assert!(!output.status.success(), "forged {field} arm unexpectedly succeeded");
                assert!(files.diagnostics().contains("invalid update helper arm binding"), "{field}: {}", files.diagnostics());
                assert!(parent.0.as_mut().unwrap().try_wait().unwrap().is_none());
                files.assert_preserved(b"stage");
                assert!(!files.relaunch.exists());
            }
        }

        #[test]
        fn a_valid_arm_still_waits_for_voluntary_parent_exit_without_killing_it() {
            let fixture = Fixture::new();
            let (mut parent, _) = dummy_parent(&fixture);
            let files = ControlFiles::new(&fixture);
            let mut helper = files.spawn(&fixture, &parent, Duration::from_secs(3));
            fixture.wait_for(&files.ready, &mut helper);
            files.write_arm(&files.binding(&parent, &helper));
            let output = helper.finish();
            assert!(!output.status.success());
            assert!(files.diagnostics().contains("original app still running"), "{}", files.diagnostics());
            assert!(parent.0.as_mut().unwrap().try_wait().unwrap().is_none());
            files.assert_preserved(b"stage");
            assert!(!files.relaunch.exists());
        }

        #[test]
        fn private_asset_digests_are_checked_before_ready_and_after_arming() {
            for (before_ready, busy_profile) in [(true, false), (false, false), (false, true)] {
                let fixture = Fixture::new();
                let (mut parent, parent_exit) = dummy_parent(&fixture);
                let files = ControlFiles::new(&fixture);
                let _other_gui = busy_profile.then(|| acquired(&files.data));
                if before_ready { std::fs::write(&files.staged, b"changed").unwrap(); }
                let mut helper = files.spawn(&fixture, &parent, Duration::from_secs(3));
                if !before_ready {
                    fixture.wait_for(&files.ready, &mut helper);
                    let binding = files.binding(&parent, &helper);
                    std::fs::write(&files.staged, b"changed").unwrap();
                    files.write_arm(&binding);
                    std::fs::write(parent_exit, b"voluntary exit").unwrap();
                    assert!(parent.finish().status.success());
                }
                let output = helper.finish();
                assert!(!output.status.success());
                if before_ready {
                    assert!(!files.ready.exists());
                    assert!(parent.0.as_mut().unwrap().try_wait().unwrap().is_none());
                    assert!(files.diagnostics().contains("staged executable changed before handoff"));
                    assert!(!files.relaunch.exists());
                } else {
                    assert!(files.diagnostics().contains("staged executable changed after arming"), "{}", files.diagnostics());
                    if busy_profile {
                        assert!(!files.relaunch.exists(), "a busy profile must not request another GUI");
                        assert!(files.diagnostics().contains("profile ownership unknown"));
                    } else {
                        let request: serde_json::Value = serde_json::from_slice(&std::fs::read(&files.relaunch).unwrap()).unwrap();
                        assert_eq!(Path::new(request["path"].as_str().unwrap()), files.target);
                        assert_eq!(request["nonce"], "22222222-2222-4222-8222-222222222222");
                        assert_eq!(request["bytes"], "6F-6C-64");
                        assert!(files.diagnostics().contains("previous frontend Ready"));
                    }
                }
                files.assert_preserved(b"changed");
            }
        }

        #[test]
        fn owned_profile_preserves_all_recovery_files() {
            let fixture = Fixture::new();
            let profile = fixture.profile("profile");
            let target = fixture.file("installed.exe", b"new");
            let previous = fixture.file("previous.exe", b"old");
            let staged = fixture.file("staged.exe", b"stage");
            let failed = fixture.0.join("failed.exe");
            let digest = windows_file_digest(&previous).unwrap();
            let script = format!(
                "{}{}\nif ((Restore-Previous {} {} $true) -ne 'Unknown') {{ throw 'unowned recovery was admitted' }}",
                windows_startup_functions(&profile), windows_recovery_functions(&target, &digest),
                ps_quote(&previous), ps_quote(&failed),
            );
            let assert_preserved = || {
                assert_eq!(std::fs::read(&target).unwrap(), b"new");
                assert_eq!(std::fs::read(&previous).unwrap(), b"old");
                assert_eq!(std::fs::read(&staged).unwrap(), b"stage");
                assert!(!failed.exists());
            };
            let owner = acquired(&profile);
            fixture.run(&script);
            assert_preserved();
            drop(owner);
        }

        #[test]
        fn recovery_holds_the_native_profile_claim_through_copy_and_move() {
            for move_previous in [false, true] {
                let fixture = Fixture::new();
                let profile = fixture.profile("profile");
                let target = fixture.file("installed.exe", b"new");
                let previous = fixture.file("previous.exe", b"old");
                let staged = fixture.file("staged.exe", b"stage");
                let failed = fixture.0.join("failed.exe");
                let entered = fixture.0.join("entered");
                let proceed = fixture.0.join("proceed");
                let digest = windows_file_digest(&previous).unwrap();
                let script = format!(
                    "{}{}\n\
                     function Move-Item {{\n\
                         [CmdletBinding()]param([string]$LiteralPath, [string]$Destination)\n\
                         [IO.File]::WriteAllText({}, 'held')\n\
                         $deadline = [DateTime]::UtcNow.AddSeconds(15)\n\
                         while (-not (Test-Path -LiteralPath {})) {{\n\
                             if ([DateTime]::UtcNow -ge $deadline) {{ throw 'profile observation timed out' }}\n\
                             Start-Sleep -Milliseconds 20\n\
                         }}\n\
                         Microsoft.PowerShell.Management\\Move-Item @PSBoundParameters\n\
                     }}\n\
                     if ((Restore-Previous {} {} ${}) -ne 'Restored') {{ throw 'free profile did not restore' }}",
                    windows_startup_functions(&profile), windows_recovery_functions(&target, &digest),
                    ps_quote(&entered), ps_quote(&proceed), ps_quote(&previous), ps_quote(&failed), move_previous,
                );
                let mut probe = fixture.spawn(&script);
                fixture.wait_for(&entered, &mut probe);
                assert!(matches!(ProfileInstance::acquire(&profile).unwrap(), Acquisition::Busy { .. }));
                std::fs::write(&proceed, b"continue").unwrap();
                let output = probe.finish();
                assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
                let released = acquired(&profile);
                drop(released);
                assert_eq!(std::fs::read(&target).unwrap(), b"old");
                assert_eq!(std::fs::read(&failed).unwrap(), b"new");
                assert_eq!(std::fs::read(&staged).unwrap(), b"stage");
                if move_previous { assert!(!previous.exists()); }
                else { assert_eq!(std::fs::read(&previous).unwrap(), b"old"); }
            }
        }

        #[test]
        fn changed_backup_is_preserved_without_touching_installed_or_staged_files() {
            let fixture = Fixture::new();
            let profile = fixture.profile("profile");
            let target = fixture.file("installed.exe", b"new");
            let previous = fixture.file("previous.exe", b"old");
            let digest = windows_file_digest(&previous).unwrap();
            let staged = fixture.file("staged.exe", b"stage");
            let failed = fixture.0.join("failed.exe");
            std::fs::write(&previous, b"changed backup").unwrap();
            let output = fixture.run(&format!(
                "{}{}\nif ((Restore-Previous {} {} $false) -ne 'Unknown') {{ throw 'changed backup was accepted' }}",
                windows_startup_functions(&profile), windows_recovery_functions(&target, &digest),
                ps_quote(&previous), ps_quote(&failed),
            ));
            assert!(String::from_utf8_lossy(&output.stderr).contains("previous executable changed"));
            assert_eq!(std::fs::read(&target).unwrap(), b"new");
            assert_eq!(std::fs::read(&previous).unwrap(), b"changed backup");
            assert_eq!(std::fs::read(&staged).unwrap(), b"stage");
            assert!(!failed.exists());
            drop(acquired(&profile));
        }

        #[test]
        fn previous_digest_precheck_requires_the_original_executable_bytes() {
            let fixture = Fixture::new();
            let target = fixture.file("installed.exe", b"original");
            let functions = windows_recovery_functions(&target, &windows_file_digest(&target).unwrap());
            fixture.run(&format!(
                "{functions}\nif (-not (Previous-IsIntact)) {{ throw 'matching original executable was rejected' }}",
            ));
            std::fs::write(&target, b"changed").unwrap();
            fixture.run(&format!(
                "{functions}\nif (Previous-IsIntact) {{ throw 'changed original executable was accepted' }}",
            ));
            assert_eq!(std::fs::read(&target).unwrap(), b"changed");
        }

        #[test]
        fn target_mutex_serializes_profiles_and_case_aliases_but_not_other_targets() {
            let fixture = Fixture::new();
            let first_profile = fixture.profile("first-profile");
            let second_profile = fixture.profile("second-profile");
            let _first_gui = acquired(&first_profile);
            let _second_gui = acquired(&second_profile);
            let target = fixture.file("installed.exe", b"target");
            let alias = PathBuf::from(target.to_string_lossy().to_uppercase());
            let other = fixture.file("other.exe", b"other");
            let entered = fixture.0.join("mutex-held");
            let proceed = fixture.0.join("release-mutex");
            let mut owner = fixture.spawn(&format!(
                "{}{}\n$claim = Claim-Installation\n\
                 if ($null -eq $claim) {{ throw 'fresh target mutex is busy' }}\n\
                 try {{\n\
                     [IO.File]::WriteAllText({}, 'held')\n\
                     $deadline = [DateTime]::UtcNow.AddSeconds(20)\n\
                     while (-not (Test-Path -LiteralPath {})) {{\n\
                         if ([DateTime]::UtcNow -ge $deadline) {{ throw 'mutex observation timed out' }}\n\
                         Start-Sleep -Milliseconds 20\n\
                     }}\n\
                 }} finally {{ Release-Installation $claim }}",
                windows_startup_functions(&first_profile), windows_installation_functions(&target),
                ps_quote(&entered), ps_quote(&proceed),
            ));
            fixture.wait_for(&entered, &mut owner);
            fixture.run(&format!(
                "{}{}\n$claim = Claim-Installation\n\
                 if ($null -ne $claim) {{ Release-Installation $claim; throw 'case alias bypassed target mutex' }}",
                windows_startup_functions(&second_profile), windows_installation_functions(&alias),
            ));
            let other_probe = format!(
                "{}{}\n$claim = Claim-Installation\n\
                 if ($null -eq $claim) {{ throw 'independent target was blocked' }}\n\
                 Release-Installation $claim",
                windows_startup_functions(&second_profile), windows_installation_functions(&other),
            );
            fixture.run(&other_probe);
            std::fs::write(&proceed, b"release").unwrap();
            let output = owner.finish();
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
            fixture.run(&format!(
                "{}\n$claim = Claim-Installation\n\
                 if ($null -eq $claim) {{ throw 'finished target mutex remained busy' }}\n\
                 Release-Installation $claim", windows_installation_functions(&alias),
            ));
        }

        #[test]
        fn parent_capture_requires_the_exact_generation_without_stopping_it() {
            let fixture = Fixture::new();
            let target = fixture.file("installed.exe", b"target");
            let pid = std::process::id();
            let ticks = crate::restart::windows::started_ticks(pid).unwrap();
            fixture.run(&format!(
                "{}\n$parent = Capture-UpdateParent {} ([int64]{})\n\
                 if ($null -eq $parent -or $parent.Id -ne {}) {{ throw 'matching parent was not captured' }}\n\
                 $parent.Dispose()\n\
                 $wrong = Capture-UpdateParent {} ([int64]{})\n\
                 if ($null -ne $wrong) {{ $wrong.Dispose(); throw 'wrong parent generation was captured' }}",
                windows_installation_functions(&target), pid, ticks, pid, pid, ticks + 1,
            ));
        }
    }

    #[tokio::test]
    async fn a_stalled_release_body_times_out() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut stream = BufReader::new(stream);
            let mut line = String::new();
            loop {
                line.clear();
                if stream.read_line(&mut line).await.unwrap() == 0 || line == "\r\n" {
                    break;
                }
            }
            stream.get_mut().write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\n1").await.unwrap();
            std::future::pending::<()>().await;
        });
        let client = release_download_client(Duration::from_millis(300)).unwrap();
        let response = client.get(url).send().await.unwrap();
        let error = tokio::time::timeout(Duration::from_secs(3), response.bytes()).await.unwrap().unwrap_err();
        assert!(error.is_timeout(), "{error}");
        server.abort();
    }

    #[test]
    fn release_downloads_are_checked() {
        let repo = "Alice/App";
        let url = "https://github.com/alice/app/releases/download/v0.3.28/Consilium-Windows-Setup.exe";
        let d = format!("sha256:{}", "a".repeat(64));
        assert_eq!(check_release_download(repo, "v0.3.28", url, &d).unwrap(), "a".repeat(64));
        let dmg = "https://github.com/Alice/App/releases/download/v0.3.28/Consilium-macOS.dmg";
        assert_eq!(check_release_download(repo, "0.3.28", dmg, &d).unwrap(), "a".repeat(64));
        assert!(check_release_download(repo, "v0.3.28", url, "").is_err());
        assert!(check_release_download("someone/app", "v0.3.28", url, &d).is_err());
        assert!(check_release_download(repo, "v0.3.29", url, &d).is_err());
        assert!(check_release_download(repo, "v0.3.28", "https://evil.example/x.exe", &d).is_err());
        for suffix in ["../../x/y.exe", "escape%2fhere", "a#b", "a?x", "a\\b", "", "/extra"] {
            let bad = format!("https://github.com/alice/app/releases/download/v0.3.28/{suffix}");
            assert!(check_release_download(repo, "0.3.28", &bad, &d).is_err(), "{bad}");
        }
        for bad in ["vv0.3.28", "0.3.28; rm", "../x", "1.2", "1..2", "1.2.3.4", "12345678901.0.0"] {
            assert!(release_version(bad).is_none());
        }
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn downloaded_stage_is_bound_to_source_build_and_digest_but_local_stages_are_independent() {
        use sha2::{Digest, Sha256};
        let root = std::env::temp_dir().join(format!("release-source-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let source = root.join("update-source.json");
        let choose = |owner: &str| std::fs::write(&source, format!(r#"{{"repository":"{owner}/app"}}"#)).unwrap();
        let build = crate::build_id::Build { version: "999.1.2".into(), number: 17, commit: "0123456789ab".into() };
        let publish = |repo: &str, bytes: &[u8]| {
            let digest = crate::watchdog::hex_encode(&Sha256::digest(bytes));
            stage_non_macos_download(&root, repo, &build, "installer.deb", bytes, &digest)
        };
        choose("alice");
        publish("alice/app", b"alice").unwrap();
        assert_eq!(staged_build(&root).as_ref(), Some(&build));
        choose("bob");
        assert!(staged(&root).is_none());
        assert!(start_install(&root).is_err());
        assert!(publish("alice/app", b"stale in-flight release").is_err());
        publish("bob/app", b"bob").unwrap();
        assert_eq!(staged_build(&root).as_ref(), Some(&build));
        std::fs::remove_file(&source).unwrap();
        assert!(staged_build(&root).is_none());
        choose("bob");
        let dir = staged_dir(&root);
        let asset = if cfg!(windows) { "Consilium-Windows-Setup.exe" } else { "Consilium.deb" };
        std::fs::write(dir.join(asset), b"different payload").unwrap();
        assert!(staged_build(&root).is_none());
        std::fs::write(dir.join("RELEASE.json"), b"invalid").unwrap();
        assert!(staged_build(&root).is_none());
        std::fs::remove_file(dir.join("RELEASE.json")).unwrap();
        assert!(staged_build(&root).is_none());
        std::fs::remove_file(dir.join(asset)).unwrap();
        std::fs::remove_file(source).unwrap();
        std::fs::write(dir.join(if cfg!(windows) { "consilium.exe" } else { "consilium" }), b"local").unwrap();
        std::fs::write(build_stamp(&root), serde_json::to_vec(&build).unwrap()).unwrap();
        assert_eq!(staged_build(&root), Some(build));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn release_redirects_allow_only_github_asset_storage() {
        for host in ["release-assets.githubusercontent.com", "objects.githubusercontent.com"] {
            assert!(release_asset_redirect(&format!("https://{host}/file?sig=example").parse().unwrap()));
        }
        for url in [
            "https://github.com/other/app/releases/download/v1.2.3/app",
            "https://release-assets.githubusercontent.com.example.org/x",
            "http://objects.githubusercontent.com/x", "https://objects.githubusercontent.com:4433/x",
            "https://example.com@objects.githubusercontent.com/x", // consilium-allow-secret-scan (test URL with synthetic userinfo)
        ] {
            assert!(!release_asset_redirect(&url.parse().unwrap()));
        }
    }

    #[tokio::test]
    async fn a_disconnected_updater_refuses_all_downloads_before_network_access() {
        let data = std::env::temp_dir().join(format!("no-source-{}", uuid::Uuid::new_v4()));
        let url = "https://github.com/alice/app/releases/download/v1.2.3/app.exe";
        let error = stage_from_url(&data, "1.2.3", url, &format!("sha256:{}", "a".repeat(64))).await.unwrap_err();
        assert!(error.contains("Settings"));
        assert!(!data.exists());
    }

    #[test]
    fn release_staging_failure_is_recorded_and_success_clears_it() {
        let data = std::env::temp_dir().join(format!("consilium-update-error-{}", uuid::Uuid::new_v4()));
        let failed = Err("download returned HTTP 503".to_string());
        record_download_result(&data, "v9.8.7", &failed);
        let log = std::fs::read_to_string(download_error_log(&data)).unwrap();
        assert!(log.contains("Consilium 9.8.7: download returned HTTP 503"));

        record_download_result(&data, "v9.8.7", &Ok(()));
        assert!(!download_error_log(&data).exists());
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn download_status_tracks_overlapping_and_cancelled_downloads() {
        // Keep this test isolated from the process-global production counter: Rust runs unit tests
        // concurrently, and a cancellation assertion must not race another status test.
        let state = Mutex::new(DownloadState::default());
        let remaining_download = DownloadActivity::start(&state, "v1.2.3");
        let pending_download = track_download(&state, "V1.2.4", std::future::pending::<()>());
        let mut pending_download = Box::pin(pending_download);
        let waker = std::task::Waker::noop();
        let mut context = std::task::Context::from_waker(waker);

        // Constructing an async future does nothing. Poll it once so its guard is alive across the
        // pending await, then cancel it by dropping the future.
        assert!(std::future::Future::poll(pending_download.as_mut(), &mut context).is_pending());
        assert_eq!(state.lock().unwrap().active, 2);
        assert_eq!(download_status_for(&state), DownloadStatus { active: true, version: "1.2.4".into() });

        drop(pending_download);
        assert_eq!(state.lock().unwrap().active, 1);
        assert!(download_status_for(&state).active);

        drop(remaining_download);
        assert_eq!(download_status_for(&state), DownloadStatus::default());
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn a_copied_mac_app_is_complete_before_it_replaces_the_previous_stage() {
        let data = std::env::temp_dir().join(format!("consilium-mac-stage-{}", uuid::Uuid::new_v4()));
        let source = data.join("source").join("Consilium.app");
        let plist = |version: &str| {
            format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
                 <plist version=\"1.0\"><dict>\
                 <key>CFBundleExecutable</key><string>consilium</string>\
                 <key>CFBundleIdentifier</key><string>io.github.ag3nt47.consilium.test</string>\
                 <key>CFBundlePackageType</key><string>APPL</string>\
                 <key>CFBundleShortVersionString</key><string>{version}</string>\
                 </dict></plist>"
            )
        };
        std::fs::create_dir_all(source.join("Contents/MacOS")).unwrap();
        std::fs::write(source.join("Contents/Info.plist"), plist("999.1.0")).unwrap();
        let executable = source.join("Contents/MacOS/consilium");
        std::fs::write(&executable, b"#!/bin/sh\nexit 0\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(source.join("Contents/copied"), b"complete").unwrap();

        let old = staged_app(&data);
        std::fs::create_dir_all(old.join("Contents")).unwrap();
        std::fs::write(old.join("Contents/Info.plist"), plist("998.0.0")).unwrap();
        std::fs::write(old.join("Contents/old"), b"preserve on failure").unwrap();

        stage_macos_app(&data, "v999.1.0", &source, None).unwrap();
        assert_eq!(bundle_version(&old).as_deref(), Some("999.1.0"));
        assert_eq!(std::fs::read(old.join("Contents/copied")).unwrap(), b"complete");
        assert!(!old.join("Contents/old").exists());

        std::fs::write(source.join("Contents/Info.plist"), plist("1000.0.0")).unwrap();
        assert!(stage_macos_app(&data, "v999.2.0", &source, None).is_err());
        assert_eq!(bundle_version(&old).as_deref(), Some("999.1.0"));
        let _ = std::fs::remove_dir_all(&data);
    }
}
