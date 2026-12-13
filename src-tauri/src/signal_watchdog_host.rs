//! Windows starts the Signal recovery listener outside Consilium's GUI process and job.

use crate::update::{ps_quote, start_windows_helper};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[path = "signal_watchdog_owner.rs"]
mod owner;
#[path = "signal_watchdog_refresh.rs"]
mod refresh;

fn fingerprint(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut digest = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        digest.update(&buffer[..read]);
    }
    Ok(crate::watchdog::hex_encode(&digest.finalize()))
}

fn copy_worker(dir: &Path) -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| format!("couldn't find Consilium: {e}"))?;
    let expected =
        fingerprint(&exe).map_err(|e| format!("couldn't identify this Consilium build: {e}"))?;
    let worker = dir.join(format!("worker-{expected}.exe"));
    if fingerprint(&worker).is_ok_and(|digest| digest == expected) {
        return Ok(worker);
    }
    let staged = dir.join(format!("worker-{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| {
        fs::copy(exe, &staged).map_err(|e| format!("couldn't copy the Signal watchdog: {e}"))?;
        if fingerprint(&staged)
            .map_err(|e| format!("couldn't verify the Signal watchdog copy: {e}"))?
            != expected
        {
            return Err("the Signal watchdog copy didn't match Consilium".into());
        }
        fs::rename(&staged, &worker)
            .map_err(|e| format!("couldn't save the Signal watchdog copy: {e}"))
    })();
    if result.is_err() {
        let _ = fs::remove_file(staged);
    }
    result.map(|()| worker)
}

/// Startup identity, published after local state loads and a subscriber is constructed.
/// This certifies worker initialization; Signal connectivity is reported separately.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct ReadyRecord {
    schema: u8,
    pid: u32,
    started_ticks: u64,
    executable: PathBuf,
    sha256: String,
    profile: PathBuf,
    target: PathBuf,
    attempt: String,
}

/// Must remain inside the worker's profile-lock scope and drop before that lock.
pub(crate) struct Registration {
    path: PathBuf,
    record: ReadyRecord,
}

impl Registration {
    pub(crate) fn publish(data: &Path, target: &Path) -> Result<Self, String> {
        let attempt = match std::env::var("CONSILIUM_SIGNAL_START_TOKEN") {
            Ok(value) => uuid::Uuid::parse_str(&value)
                .map_err(|_| "invalid Signal watchdog startup token".to_owned())?,
            Err(std::env::VarError::NotPresent) => uuid::Uuid::new_v4(),
            Err(_) => return Err("invalid Signal watchdog startup token".into()),
        };
        let profile = fs::canonicalize(data)
            .map_err(|e| format!("couldn't identify the watchdog profile: {e}"))?;
        let executable = std::env::current_exe()
            .and_then(fs::canonicalize)
            .map_err(|e| format!("couldn't identify the watchdog executable: {e}"))?;
        let target = fs::canonicalize(target)
            .map_err(|e| format!("couldn't identify the watchdog target: {e}"))?;
        let dir = profile.join("watchdog");
        fs::create_dir_all(&dir)
            .map_err(|e| format!("couldn't prepare watchdog readiness: {e}"))?;
        let record = ReadyRecord {
            schema: 1,
            pid: std::process::id(),
            started_ticks: crate::restart::windows::started_ticks(std::process::id())?,
            sha256: fingerprint(&executable)
                .map_err(|e| format!("couldn't hash the watchdog executable: {e}"))?,
            executable,
            profile,
            target,
            attempt: attempt.to_string(),
        };
        Self::write(dir.join("signal-worker-ready.json"), record)
    }

    fn write(path: PathBuf, record: ReadyRecord) -> Result<Self, String> {
        let bytes = serde_json::to_vec(&record)
            .map_err(|e| format!("couldn't encode watchdog readiness: {e}"))?;
        crate::link::write_private(&path, &bytes)?;
        Ok(Self { path, record })
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        // The profile lock still serializes this read/remove with successor workers.
        let own_record = fs::read(&self.path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<ReadyRecord>(&bytes).ok())
            .is_some_and(|record| record == self.record);
        if own_record {
            let _ = fs::remove_file(&self.path);
        }
    }
}

const LAUNCH_WORKER: &str = r#"
$ErrorActionPreference = 'Stop'
function Write-Log([string]$message) {
    [IO.File]::AppendAllText($logPath, "$( [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds() ) $message" + [Environment]::NewLine)
}
try {
    $wait = [Diagnostics.Stopwatch]::StartNew()
    while (-not (Test-Path -LiteralPath $armPath)) {
        if ($wait.Elapsed.TotalSeconds -ge 30) { return }
        Start-Sleep -Milliseconds 100
    }
    $env:CONSILIUM_DATA = $dataOverride
    $targetArg = '"' + $target + '"'
    $process = Start-Process -FilePath $worker `
        -ArgumentList @('--signal-watchdog-worker', '--coordinate', $targetArg, $attempt) `
        -WorkingDirectory ([IO.Path]::GetDirectoryName($target)) -WindowStyle Hidden `
        -RedirectStandardError $errorLog -PassThru
    Write-Log "started Signal watchdog coordinator $($process.Id)"
} catch {
    Write-Log "couldn't launch Signal watchdog coordinator (error $($_.Exception.HResult))"
    exit 1
} finally {
    Remove-Item -LiteralPath $armPath, $PSCommandPath -ErrorAction SilentlyContinue
}
"#;

/// Windows PowerShell 5.1's `Start-Process -RedirectStandardError` throws
/// FileNotFoundException (0x80070002) for verbatim `\\?\` paths, so the launch
/// script only ever receives plain Win32 paths.
fn launch_path(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(unc) = text.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{unc}"))
    } else if let Some(plain) = text.strip_prefix(r"\\?\") {
        PathBuf::from(plain)
    } else {
        path.to_path_buf()
    }
}

/// Only one launcher per profile can prepare the copy and wait for the worker to acquire its lock.
pub(crate) fn start(data: &Path, target: &Path) -> Result<(), String> {
    if !crate::signal_watchdog::configured(data) {
        return Ok(());
    }
    let data =
        fs::canonicalize(data).map_err(|e| format!("couldn't find Consilium's profile: {e}"))?;
    let target = fs::canonicalize(target).map_err(|e| format!("couldn't find Consilium: {e}"))?;
    let dir = data.join("watchdog");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let launch_lock = refresh::launch_lock(&dir)?;
    let worker = copy_worker(&dir)?;
    let attempt = uuid::Uuid::new_v4().to_string();
    let helper = dir.join(format!("signal-{attempt}.ps1"));
    let launcher = dir.join(format!("signal-{attempt}-launch.ps1"));
    let arm = dir.join(format!("signal-{attempt}.arm"));
    let result_path = refresh::result_path(&data, &attempt);
    let script = format!(
        "\u{feff}$worker = {}\n$target = {}\n$dataOverride = {}\n\
         $armPath = {}\n$logPath = {}\n$errorLog = {}\n$attempt = '{}'\n{}",
        ps_quote(&launch_path(&worker)),
        ps_quote(&launch_path(&target)),
        ps_quote(&launch_path(&data)),
        ps_quote(&launch_path(&arm)),
        ps_quote(&launch_path(&dir.join("signal-launch.log"))),
        ps_quote(&launch_path(
            &dir.join(format!("signal-coordinator-{attempt}.stderr.log"))
        )),
        attempt,
        LAUNCH_WORKER,
    );
    fs::write(&helper, script).map_err(|e| e.to_string())?;
    let launched = start_windows_helper(&helper, &launcher);
    let _ = fs::remove_file(launcher);
    if let Err(error) = launched {
        let _ = fs::remove_file(helper);
        return Err(error);
    }
    fs::write(&arm, b"armed\n").map_err(|e| e.to_string())?;
    // The detached native coordinator now acquires and retains this lock.
    drop(launch_lock);
    let deadline = Instant::now() + Duration::from_secs(90);
    while Instant::now() < deadline {
        if let Some(report) = refresh::read_json::<refresh::Report>(&result_path) {
            if report.schema == 1 && report.attempt == attempt {
                let _ = fs::remove_file(&result_path);
                return report.error.map_or(Ok(()), Err);
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err("the detached watchdog coordinator did not report its result; see watchdog logs".into())
}

pub(crate) fn coordinate(data: &Path, target: &Path, attempt: &str) -> Result<(), String> {
    refresh::run(data, target, attempt)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn readiness_fixture() -> ReadyRecord {
        ReadyRecord {
            schema: 1,
            pid: 123,
            started_ticks: 456,
            executable: PathBuf::from("worker.exe"),
            sha256: "a".repeat(64),
            profile: PathBuf::from("profile"),
            target: PathBuf::from("consilium.exe"),
            attempt: uuid::Uuid::new_v4().to_string(),
        }
    }

    fn readiness_path() -> PathBuf {
        std::env::temp_dir().join(format!("consilium-ready-{}.json", uuid::Uuid::new_v4()))
    }

    #[test]
    fn readiness_registration_roundtrips_and_removes_its_record() {
        let path = readiness_path();
        let record = readiness_fixture();
        let registration = Registration::write(path.clone(), record.clone()).unwrap();
        let stored: ReadyRecord = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(stored, record);
        drop(registration);
        assert!(!path.exists());
    }

    #[test]
    fn readiness_cleanup_preserves_a_different_identity_or_attempt() {
        let mutations: [fn(&mut ReadyRecord); 8] = [
            |r| r.schema = 2,
            |r| r.pid += 1,
            |r| r.started_ticks += 1,
            |r| r.executable = PathBuf::from("other-worker.exe"),
            |r| r.sha256 = "b".repeat(64),
            |r| r.profile = PathBuf::from("other-profile"),
            |r| r.target = PathBuf::from("other-target.exe"),
            |r| r.attempt = uuid::Uuid::new_v4().to_string(),
        ];
        for mutate in mutations {
            let path = readiness_path();
            let record = readiness_fixture();
            let registration = Registration::write(path.clone(), record.clone()).unwrap();
            let mut successor = record;
            mutate(&mut successor);
            let bytes = serde_json::to_vec(&successor).unwrap();
            fs::write(&path, &bytes).unwrap();
            drop(registration);
            assert_eq!(fs::read(&path).unwrap(), bytes);
            fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn readiness_cleanup_preserves_an_unreadable_record() {
        let path = readiness_path();
        let registration = Registration::write(path.clone(), readiness_fixture()).unwrap();
        fs::write(&path, b"{").unwrap();
        drop(registration);
        assert_eq!(fs::read(&path).unwrap(), b"{");
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn fingerprint_keeps_standard_sha256_and_multibuffer_hex_digests() {
        let path =
            std::env::temp_dir().join(format!("consilium-watchdog-hash-{}", uuid::Uuid::new_v4()));
        for (bytes, expected) in [
            (
                Vec::new(),
                "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            ),
            (
                b"abc".to_vec(),
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            ),
            (
                vec![b'a'; 70_000],
                "66915c0872933db504e7578828dd85b7e74a4e0a061f9756793b89c4151bd4b5",
            ),
        ] {
            fs::write(&path, bytes).unwrap();
            assert_eq!(fingerprint(&path).unwrap(), expected);
        }
        fs::remove_file(path).unwrap();
    }
}

#[cfg(test)]
mod launch_path_tests {
    use super::launch_path;
    use std::path::{Path, PathBuf};

    #[test]
    fn strips_verbatim_drive_prefix() {
        assert_eq!(
            launch_path(Path::new(
                r"\\?\C:\Users\example\watchdog\signal-coordinator-x.stderr.log"
            )),
            PathBuf::from(r"C:\Users\example\watchdog\signal-coordinator-x.stderr.log")
        );
    }

    #[test]
    fn converts_verbatim_unc_to_plain_unc() {
        assert_eq!(
            launch_path(Path::new(r"\\?\UNC\server\share\watchdog")),
            PathBuf::from(r"\\server\share\watchdog")
        );
    }

    #[test]
    fn leaves_plain_paths_unchanged() {
        for plain in [
            r"C:\Program Files\Consilium\consilium.exe",
            r"\\server\share\x",
            "relative\\x",
        ] {
            assert_eq!(launch_path(Path::new(plain)), PathBuf::from(plain));
        }
    }
}
