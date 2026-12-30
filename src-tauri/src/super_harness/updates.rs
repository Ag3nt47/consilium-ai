//! SwitchBlade's own updates, apart from Consilium's.
//!
//! A newer SwitchBlade release is downloaded into `<data>/switchblade`, checked against GitHub's
//! checksum, tried on questions with known answers, and only then used. It runs as a child process
//! that gets questions on its input and has no arguments, environment or project folder. The engine
//! built into Consilium answers whenever the newer one is absent, fails or takes too long.
//!
//! The source follows `update_source`: nothing is contacted until this computer's owner connects a
//! repository of their own, and SwitchBlade then comes from the same verified GitHub account.
use super::{built_in, Answer};
use crate::{update, update_source};
use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{mpsc, Mutex, MutexGuard};
use std::time::Duration;

const REPOSITORY: &str = "Local-A.I.-Super-Harness";
const PROTOCOL: u64 = 1;
const CHECK_EVERY: Duration = Duration::from_secs(60 * 60);
/// Antivirus may scan a new program before it first runs.
const START: Duration = Duration::from_secs(30);
/// Far beyond the sandbox's own time limits.
const REPLY: Duration = Duration::from_secs(5);
/// A program that ran a moment ago starts at once. A chat may be waiting.
const RESTART: Duration = Duration::from_secs(3);
/// Several times the size of a release so far.
const MAX_PROGRAM: usize = 160 * 1024 * 1024;
const MAX_LISTING: usize = 1024 * 1024;
const MAX_LINE: u64 = 1024 * 1024;
/// Failures in a row before the built-in engine takes over until the next start or release.
const FAILURES: u8 = 3;
const RECEIPT: &str = "current.json";

/// Which file of a release fits this computer.
const PLATFORM: Option<&str> = if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    Some("linux-x86_64")
} else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
    Some("linux-arm64")
} else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    Some("macos-arm64")
} else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
    Some("macos-x86_64")
} else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
    Some("windows-x86_64.exe")
} else {
    None
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    #[default]
    Idle,
    Checking,
    Downloading,
}

/// What the window shows beside SwitchBlade.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Status {
    /// The engine that answers now, and the one built into Consilium.
    pub version: String,
    pub built_in: String,
    pub state: State,
    /// The newest release found, once a check has finished.
    pub latest: Option<String>,
    pub checked_at: Option<u64>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Receipt {
    version: String,
    sha256: String,
}

/// A newer engine that is running. Dropping it ends the process.
struct Engine {
    version: Version,
    program: PathBuf,
    child: Child,
    input: ChildStdin,
    lines: mpsc::Receiver<String>,
    asked: u64,
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Engine {
    fn start(program: &Path, version: &Version, wait: Duration) -> Result<Self, String> {
        let mut command = Command::new(program);
        command.arg("engine").env_clear().stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        if let Some(folder) = program.parent() {
            command.current_dir(folder);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
            // Windows needs it to load its own libraries.
            if let Some(root) = std::env::var_os("SystemRoot") {
                command.env("SystemRoot", root);
            }
        }
        // Another program starting at this instant can still hold the file that was just written.
        let mut spawned = command.spawn();
        for _ in 0..20 {
            if !spawned.as_ref().is_err_and(|e| e.kind() == std::io::ErrorKind::ExecutableFileBusy) {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
            spawned = command.spawn();
        }
        let mut child = spawned.map_err(|e| format!("SwitchBlade {version} did not start: {e}"))?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("SwitchBlade {version} did not start."));
        };
        let (send, lines) = mpsc::channel();
        std::thread::spawn(move || {
            let mut output = BufReader::new(output);
            loop {
                let mut line = String::new();
                match output.by_ref().take(MAX_LINE).read_line(&mut line) {
                    Ok(n) if n > 0 && line.ends_with('\n') && send.send(line).is_ok() => {}
                    _ => return,
                }
            }
        });
        let engine = Self { version: version.clone(), program: program.to_owned(), child, input, lines, asked: 0 };
        let hello = engine.line(wait)?;
        if hello["engine"] != json!(version.to_string()) || hello["protocol"] != json!(PROTOCOL) {
            return Err(format!("SwitchBlade {version} does not work with this version of Consilium."));
        }
        Ok(engine)
    }

    fn line(&self, wait: Duration) -> Result<Value, String> {
        let line = self.lines.recv_timeout(wait).map_err(|_| format!("SwitchBlade {} did not answer.", self.version))?;
        serde_json::from_str(&line).map_err(|_| format!("SwitchBlade {} gave an unreadable answer.", self.version))
    }

    fn ask(&mut self, task: &str) -> Result<Answer, String> {
        self.asked += 1;
        let question = json!({"id": self.asked, "task": task});
        writeln!(self.input, "{question}").map_err(|_| format!("SwitchBlade {} stopped.", self.version))?;
        let reply = self.line(REPLY)?;
        let bad = || format!("SwitchBlade {} gave an unreadable answer.", self.version);
        if reply["id"] != json!(self.asked) || !reply["error"].is_null() {
            return Err(bad());
        }
        Ok(Answer {
            route: reply["route"].as_str().filter(|r| r.len() < 64).ok_or_else(bad)?.to_owned(),
            answer: serde_json::from_value(reply["answer"].clone()).map_err(|_| bad())?,
            hint: reply["hint"].as_str().ok_or_else(bad)?.to_owned(),
            location: serde_json::from_value(reply["location"].clone()).map_err(|_| bad())?,
        })
    }

    /// Questions a sound engine answers, and one it has to leave alone.
    fn try_out(&mut self) -> Result<(), String> {
        let code = |line: &str| format!("What does this Python code print? Output only.\n```python\n{line}\n```");
        for (task, want) in [
            ("What is 17.5% of 360?".to_owned(), Some("63")),
            (code("print(sum(n * n for n in range(6)))"), Some("55")),
            (code("print(open('current.json').read())"), None),
        ] {
            if self.ask(&task)?.answer.as_deref() != want {
                return Err(format!("SwitchBlade {} failed its first questions, so it was not installed.", self.version));
            }
        }
        Ok(())
    }
}

#[derive(Default)]
struct Slot {
    engine: Option<Engine>,
    failures: u8,
    /// A release given up while it ran. Automatic checks do not fetch it again.
    dropped: Option<Version>,
}

static SLOT: Mutex<Slot> = Mutex::new(Slot { engine: None, failures: 0, dropped: None });
static STATUS: Mutex<Status> = Mutex::new(Status {
    version: String::new(),
    built_in: String::new(),
    state: State::Idle,
    latest: None,
    checked_at: None,
    error: None,
});
/// One check at a time.
static CHECK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn hold<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn status() -> Status {
    let mut status = hold(&STATUS).clone();
    status.built_in = super::version().into();
    if status.version.is_empty() {
        status.version.clone_from(&status.built_in);
    }
    status
}

fn note(change: impl FnOnce(&mut Status)) {
    change(&mut hold(&STATUS));
}

impl Slot {
    fn plan(&mut self, task: &str) -> Option<Answer> {
        let engine = self.engine.as_mut()?;
        match engine.ask(task) {
            Ok(answer) => {
                self.failures = 0;
                Some(answer)
            }
            Err(why) => {
                self.failures += 1;
                let (program, version) = (engine.program.clone(), engine.version.clone());
                // Its next line could belong to this question, so it starts afresh.
                self.engine = None;
                if self.failures < FAILURES {
                    self.engine = Engine::start(&program, &version, RESTART).ok();
                }
                if self.engine.is_none() {
                    self.dropped = Some(version);
                    note(|s| {
                        s.version.clear();
                        s.error = Some(format!("{why} The built-in SwitchBlade {} is used instead.", super::version()));
                    });
                }
                None
            }
        }
    }
}

/// The newer engine's answer, or the built-in one's.
pub(super) fn plan(task: &str) -> Answer {
    let answer = hold(&SLOT).plan(task);
    answer.unwrap_or_else(|| built_in(task))
}

fn folder(data: &Path) -> PathBuf {
    data.join("switchblade")
}

fn program(data: &Path, version: &Version) -> PathBuf {
    folder(data).join(format!("switchblade-{version}{}", std::env::consts::EXE_SUFFIX))
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn newer(version: &str, than: &str) -> Option<Version> {
    let version = Version::parse(update::release_version(version)?).ok()?;
    (version > Version::parse(than).ok()?).then_some(version)
}

/// Removes every file of this folder that is not in use. A program that still runs on Windows
/// stays until the next time.
fn tidy(data: &Path, keep: Option<&Path>) {
    for entry in fs::read_dir(folder(data)).into_iter().flatten().flatten() {
        let (path, name) = (entry.path(), entry.file_name());
        let ours = name.to_str().is_some_and(|n| n.starts_with("switchblade-") || n.starts_with("pending-") || n == RECEIPT);
        if ours && keep.is_none_or(|k| k != path && name != RECEIPT) {
            let _ = fs::remove_file(path);
        }
    }
}

/// Starts the release installed earlier, unless Consilium now has a newer one inside.
fn resume(data: &Path) {
    let Ok(text) = fs::read(folder(data).join(RECEIPT)) else { return };
    let started = (|| {
        let receipt: Receipt = serde_json::from_slice(&text).map_err(|_| "SwitchBlade's update record is damaged.")?;
        let Some(version) = newer(&receipt.version, super::version()) else { return Ok(None) };
        let path = program(data, &version);
        let bytes = fs::read(&path).map_err(|_| format!("SwitchBlade {version} is missing."))?;
        if sha256(&bytes) != receipt.sha256 {
            return Err(format!("SwitchBlade {version} was changed on this computer, so it was removed."));
        }
        Engine::start(&path, &version, START).map(Some)
    })();
    match started {
        Ok(Some(engine)) => adopt(data, engine),
        Ok(None) => tidy(data, None),
        Err(why) => {
            tidy(data, None);
            note(|s| s.error = Some(why));
        }
    }
}

fn adopt(data: &Path, engine: Engine) {
    let (version, path) = (engine.version.to_string(), engine.program.clone());
    // The one before stops here, so that its file can go.
    *hold(&SLOT) = Slot { engine: Some(engine), failures: 0, dropped: None };
    tidy(data, Some(&path));
    note(|s| {
        s.version = version;
        s.error = None;
    });
}

#[derive(Debug, PartialEq)]
struct Release {
    version: String,
    url: String,
    digest: String,
}

/// The file for this computer in GitHub's description of a release.
fn pick(listing: &[u8], platform: &str) -> Result<Release, String> {
    let unreadable = "GitHub returned an unreadable SwitchBlade release.";
    let listing: Value = serde_json::from_slice(listing).map_err(|_| unreadable)?;
    if listing["draft"] != json!(false) || listing["prerelease"] != json!(false) {
        return Err(unreadable.into());
    }
    let version = listing["tag_name"].as_str().and_then(update::release_version).ok_or(unreadable)?;
    let name = format!("lash-{version}-{platform}");
    let file = listing["assets"].as_array().into_iter().flatten().find(|a| a["name"] == json!(name));
    let file = file.ok_or_else(|| format!("SwitchBlade {version} has no download for this computer yet."))?;
    let text = |key: &str| file[key].as_str().unwrap_or_default().to_owned();
    Ok(Release { version: version.into(), url: text("browser_download_url"), digest: text("digest") })
}

/// SwitchBlade's repository on the GitHub account whose releases this computer accepts.
async fn source(data: &Path) -> Result<Option<(String, String)>, String> {
    let Some(app) = update_source::verified(data).await? else { return Ok(None) };
    let Some((owner, _)) = app.split_once('/') else { return Ok(None) };
    let repository = update_source::verify(data, &format!("{owner}/{REPOSITORY}")).await?;
    Ok(Some((app, repository)))
}

async fn fetch(client: &reqwest::Client, url: &str, most: usize) -> Result<Vec<u8>, String> {
    let reply = client.get(url).send().await.map_err(|e| format!("GitHub did not answer: {}", e.without_url()))?;
    if !reply.status().is_success() {
        return Err(format!("GitHub returned HTTP {}", reply.status().as_u16()));
    }
    crate::web_answer::bytes(reply, most).await.map_err(|why| format!("The SwitchBlade download stopped: {why}"))
}

/// Puts a checked download in place, tries it, and records it.
fn install(data: &Path, version: &Version, bytes: &[u8]) -> Result<Engine, String> {
    let folder = folder(data);
    let failed = |e: std::io::Error| format!("Could not save SwitchBlade {version}: {e}");
    fs::create_dir_all(&folder).map_err(failed)?;
    let pending = folder.join(format!("pending-{}", uuid::Uuid::new_v4()));
    let path = program(data, version);
    let result = (|| {
        let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&pending).map_err(failed)?;
        file.write_all(bytes).and_then(|()| file.sync_all()).map_err(failed)?;
        drop(file);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&pending, fs::Permissions::from_mode(0o700)).map_err(failed)?;
        }
        fs::rename(&pending, &path).map_err(failed)?;
        let mut engine = Engine::start(&path, version, START)?;
        engine.try_out()?;
        let receipt = Receipt { version: version.to_string(), sha256: sha256(bytes) };
        let receipt = serde_json::to_vec(&receipt).map_err(|e| e.to_string())?;
        crate::store::write_atomic(&folder.join(RECEIPT), &receipt).map_err(failed)?;
        Ok(engine)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&pending);
        let _ = fs::remove_file(&path);
    }
    result
}

async fn look(data: &Path, skip: Option<&str>) -> Result<Option<String>, String> {
    let platform = PLATFORM.ok_or("SwitchBlade has no separate download for this computer. It updates with Consilium.")?;
    let Some((app, repository)) = source(data).await? else {
        return Err("Connect your GitHub repository in Settings → Updates to update SwitchBlade.".into());
    };
    let client = update::release_download_client(Duration::from_secs(45))?;
    let listing = fetch(&client, &format!("https://api.github.com/repos/{repository}/releases/latest"), MAX_LISTING).await?;
    let release = pick(&listing, platform)?;
    note(|s| s.latest = Some(release.version.clone()));
    let Some(version) = newer(&release.version, &status().version) else { return Ok(None) };
    if skip == Some(release.version.as_str()) {
        return Err(hold(&STATUS).error.clone().unwrap_or_else(|| format!("SwitchBlade {version} could not be installed.")));
    }
    let want = update::check_release_download(&repository, &release.version, &release.url, &release.digest)?;
    note(|s| s.state = State::Downloading);
    let bytes = fetch(&client, &release.url, MAX_PROGRAM).await?;
    if sha256(&bytes) != want {
        return Err("The SwitchBlade download didn't match GitHub's checksum, so it was thrown away.".into());
    }
    update_source::ensure_current(data, &app)?;
    let home = data.to_owned();
    tokio::task::spawn_blocking(move || install(&home, &version, &bytes).map(|engine| adopt(&home, engine)))
        .await
        .map_err(|_| "The SwitchBlade update stopped.")??;
    Ok(Some(release.version))
}

/// Looks for a newer release and installs it. `skip` is a version that failed here before.
async fn check(data: &Path, skip: Option<&str>) -> Result<Option<String>, String> {
    let _one = CHECK.lock().await;
    note(|s| s.state = State::Checking);
    let result = look(data, skip).await;
    note(|s| {
        s.state = State::Idle;
        s.checked_at = Some(crate::store::now_ms());
        s.error = result.as_ref().err().cloned();
    });
    result
}

/// Check for updates, in SwitchBlade's settings.
pub async fn check_now(data: &Path) -> Result<Status, String> {
    check(data, None).await?;
    Ok(status())
}

/// Resumes the installed release, then looks for a newer one at launch and every hour.
pub fn start(config: std::sync::Arc<crate::config::Config>, data: PathBuf) {
    tauri::async_runtime::spawn(async move {
        let home = data.clone();
        let _ = tokio::task::spawn_blocking(move || resume(&home)).await;
        let mut failed: Option<String> = None;
        loop {
            let connected = matches!(update_source::get(&data), Ok(Some(_)));
            if connected && PLATFORM.is_some() && config.get().auto_update_switchblade {
                let dropped = hold(&SLOT).dropped.as_ref().map(Version::to_string);
                let result = check(&data, dropped.or(failed).as_deref()).await;
                let now = status();
                // A release that does not work here is not fetched again every hour.
                failed = now.latest.filter(|latest| result.is_err() && newer(latest, &now.version).is_some() && program_failed(&result));
            }
            tokio::time::sleep(CHECK_EVERY).await;
        }
    });
}

/// Whether the release itself was at fault, not the connection.
fn program_failed(result: &Result<Option<String>, String>) -> bool {
    result.as_ref().is_err_and(|why| why.starts_with("SwitchBlade "))
}

#[cfg(test)]
#[path = "updates_tests.rs"]
mod tests;
