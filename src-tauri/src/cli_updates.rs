//! Periodic, publisher-owned CLI maintenance. A user-local OS lease coordinates every Consilium
//! profile and terminal process sharing the same installed executables.
use crate::{
    agent_updates,
    agents::{self, Kind},
    engine::Engine,
    one_shot, setup,
};
use std::{
    fs::{self, File, OpenOptions, TryLockError},
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

/// How long after launch AI turns wait for the first update check. Being offline or a slow
/// release server must not hold a chat for longer.
const STARTUP_HOLD: Duration = Duration::from_secs(20);
/// How long the restart after a startup update keeps trying for the lease. Installing can outlast
/// `STARTUP_HOLD`, so this is counted from the restart attempt.
const RESTART_RETRY: Duration = Duration::from_secs(15);
const CHECK_EVERY: Duration = Duration::from_secs(30 * 60);
const IDLE_RETRY: Duration = Duration::from_secs(30);
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
const UPDATE_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// A just-replaced executable is hundreds of megabytes that antivirus or Gatekeeper scans on its
/// first launch, so the check after an update waits longer than an ordinary version probe.
const VERIFY_TIMEOUT: Duration = Duration::from_secs(60);
const VERIFY_ATTEMPTS: u32 = 2;
const VERIFY_RETRY: Duration = Duration::from_secs(5);
/// Only the end of the publisher's output is kept, for the note and the failure record.
const LOG_TAIL: u64 = 4 * 1024;
const REASON_CHARS: usize = 240;
const SPARE_DRAIN_WINDOW: Duration = Duration::from_secs(2 * 60);
const MANUAL_SETUP_WINDOW: Duration = Duration::from_secs(10 * 60);
/// An update that has waited this long gets one note saying what it is waiting for.
const WAITING_NOTE_AFTER: Duration = Duration::from_secs(60 * 60);
const KINDS: [Kind; 4] = [
    Kind::Codex,
    Kind::ClaudeCode,
    Kind::Antigravity,
    Kind::GeminiCli,
];

fn maintenance_dir() -> Option<PathBuf> {
    Some(
        dirs::data_local_dir()?
            .join(crate::IDENTIFIER)
            .join("cli-maintenance"),
    )
}

/// A held maintenance lock. The operating system also releases it if this process ends.
#[derive(Debug)]
pub(crate) struct Lease(File);

impl Drop for Lease {
    /// Unlocks before closing. A program this process is starting at that moment briefly has its
    /// own copy of the file, and closing alone would leave the lock held until that copy is gone.
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

fn lock_at(dir: &Path, exclusive: bool) -> Result<Lease, TryLockError> {
    fs::create_dir_all(dir).map_err(TryLockError::Error)?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("maintenance.lock"))
        .map_err(TryLockError::Error)?;
    if exclusive {
        file.try_lock()?;
    } else {
        file.try_lock_shared()?;
    }
    Ok(Lease(file))
}

/// Normal work stays available if the lock folder cannot be created. Maintenance itself fails
/// closed unless it owns the exclusive lease.
pub(crate) struct MaintenanceBusy;

pub(crate) fn try_shared() -> Result<Option<Lease>, MaintenanceBusy> {
    match maintenance_dir().map(|dir| lock_at(&dir, false)) {
        Some(Ok(file)) => Ok(Some(file)),
        Some(Err(TryLockError::WouldBlock)) => Err(MaintenanceBusy),
        _ => Ok(None),
    }
}

pub(crate) async fn wait_shared(cancel: &CancellationToken) -> Result<Option<Lease>, String> {
    loop {
        if cancel.is_cancelled() {
            return Err("stopped".into());
        }
        if let Ok(lease) = try_shared() {
            return Ok(lease);
        }
        tokio::select! {
            _ = cancel.cancelled() => return Err("stopped".into()),
            _ = tokio::time::sleep(Duration::from_millis(250)) => {}
        }
    }
}

fn exclusive() -> Option<Lease> {
    lock_at(&maintenance_dir()?, true).ok()
}

// Individual provider turns and specialist runs hold the shared maintenance lease. A long-lived
// journal entry can contain many queued answers and should not indefinitely prevent an update.
fn safe_to_interrupt() -> bool {
    work_in_progress().is_none()
}

fn work_in_progress() -> Option<&'static str> {
    if crate::runcmd::running() != 0 || !crate::runcmd::running_keys().is_empty() {
        Some("a command started from a chat is still running")
    } else if crate::training::work_in_progress() {
        Some("model training is running")
    } else if crate::voice_packs::work_in_progress() {
        Some("a voice pack is being installed or used")
    } else {
        None
    }
}

/// Markers are read by their modification time. Write a changing value: replacing an empty file
/// with an empty file is not certain to move that time on Windows.
fn touch_marker(dir: &Path, name: &str) {
    let _ = fs::write(dir.join(name), crate::store::now_ms().to_string());
}

fn recent_marker(dir: &Path, name: &str, window: Duration) -> bool {
    fs::metadata(dir.join(name))
        .ok()
        .and_then(|metadata| metadata.modified().ok())
        .and_then(|modified| modified.elapsed().ok())
        .is_some_and(|age| age < window)
}

pub(crate) fn maintenance_requested() -> bool {
    maintenance_dir().is_some_and(|dir| recent_marker(&dir, "drain-spares", SPARE_DRAIN_WINDOW))
}

/// The setup terminal is detached so the person can read and confirm its command. Give that
/// workflow first use of the publisher's installer; a newly opened terminal must not race an
/// unattended update already in progress.
pub(crate) fn manual_setup() -> Result<Option<Lease>, String> {
    let lease =
        try_shared().map_err(|_| "AI CLI maintenance is running. Retry Setup when it finishes.")?;
    if let Some(dir) = maintenance_dir() {
        touch_marker(&dir, "manual-setup");
    }
    Ok(lease)
}

fn request_spare_drain(dir: &Path) {
    touch_marker(dir, "drain-spares");
    agents::drop_spares();
}

fn pending_marker(engine: &Engine) -> PathBuf {
    engine.data.join("cli-update-restart.pending")
}

fn mark_updated(engine: &Engine) {
    let _ = crate::store::write_atomic(
        &pending_marker(engine),
        std::process::id().to_string().as_bytes(),
    );
}

fn label(kind: Kind) -> &'static str {
    match kind {
        Kind::Codex => "Codex CLI",
        Kind::ClaudeCode => "Claude Code",
        Kind::Antigravity => "Antigravity CLI",
        Kind::GeminiCli => "Gemini CLI",
        _ => "AI CLI",
    }
}

fn note(engine: &Engine, message: &str) {
    if let Some(chat) = engine
        .store
        .list()
        .into_iter()
        .find(|c| !crate::peer_sync::is_mirror(&c.id))
    {
        let _ = engine.note(&chat.id, message);
    }
}

async fn read_command(
    dir: &Path,
    program: &Path,
    args: &[&str],
    timeout: Duration,
) -> Option<String> {
    let mut command = agents::command(program);
    command.current_dir(dir).args(args);
    let limits = one_shot::Limits { time: timeout, keep: one_shot::ANSWER, stop: None };
    let output = one_shot::run(command, None, limits).await.ok()?;
    if !output.success() {
        return None;
    }
    Some(String::from_utf8(output.stdout.into_bytes()).ok()?.trim().to_owned())
}

async fn version(dir: &Path, path: &Path) -> Option<String> {
    version_within(dir, path, PROBE_TIMEOUT).await
}

async fn version_within(dir: &Path, path: &Path, timeout: Duration) -> Option<String> {
    let output = read_command(dir, path, &["--version"], timeout).await?;
    agent_updates::semantic_version(&output).map(|v| v.to_string())
}

/// The version installed after an update attempt. A launcher can be missing for a moment while it
/// is swapped, and the first launch can be slow, so one silent probe doesn't mean the update failed.
async fn installed_after(dir: &Path, path: &Path) -> Option<String> {
    for attempt in 0..VERIFY_ATTEMPTS {
        if attempt > 0 {
            tokio::time::sleep(VERIFY_RETRY).await;
        }
        if let Some(found) = version_within(dir, path, VERIFY_TIMEOUT).await {
            return Some(found);
        }
    }
    None
}

fn canonical(path: &Path) -> Option<PathBuf> {
    fs::canonicalize(path).ok()
}

/// npm may live outside its global prefix on Windows. Verify both the package root and the
/// launcher's prefix before giving npm an automatic update command.
fn npm_owns(path: &Path, prefix: &Path, root: &Path, package: &str) -> bool {
    let Some(prefix) = canonical(prefix) else {
        return false;
    };
    let Some(root) = canonical(root) else {
        return false;
    };
    let package_dir = root.join(package);
    let Ok(metadata) = fs::symlink_metadata(&package_dir) else {
        return false;
    };
    if metadata.file_type().is_symlink() {
        return false;
    }
    let Some(installed) = canonical(&package_dir) else {
        return false;
    };
    let Some(resolved) = canonical(path) else {
        return false;
    };
    resolved.starts_with(&installed)
        || path.parent().and_then(canonical).is_some_and(|parent| {
            (parent == prefix || parent == prefix.join("bin"))
                && agent_updates::node_package(path, package)
        })
}

async fn verified_npm(dir: &Path, path: &Path, package: &str) -> Option<PathBuf> {
    let npm = setup::npm_next_to(path).or_else(setup::npm)?;
    let prefix = read_command(dir, &npm, &["prefix", "-g"], PROBE_TIMEOUT).await?;
    let root = read_command(dir, &npm, &["root", "-g"], PROBE_TIMEOUT).await?;
    npm_owns(path, Path::new(&prefix), Path::new(&root), package).then_some(npm)
}

async fn plan(dir: &Path, kind: Kind, path: &Path) -> Option<setup::UpdatePlan> {
    let package = match kind {
        Kind::Codex if agent_updates::node_package(path, "@openai/codex") => Some("@openai/codex"),
        Kind::ClaudeCode if agent_updates::node_package(path, "@anthropic-ai/claude-code") => {
            Some("@anthropic-ai/claude-code")
        }
        Kind::GeminiCli => Some("@google/gemini-cli"),
        _ => None,
    };
    let npm = match package {
        Some(package) => Some(verified_npm(dir, path, package).await?),
        None => None,
    };
    setup::update_plan(kind, path, npm).ok()
}

/// Claude's desktop app and its own bundled copy are also called `claude` but don't use this
/// installation. A program whose location can't be read is assumed to use it.
fn uses_installation(kind: Kind, path: &Path, running: Option<&Path>) -> bool {
    if kind != Kind::ClaudeCode || agent_updates::node_package(path, "@anthropic-ai/claude-code") {
        return true;
    }
    let (Some(running), Some(installed)) = (running.and_then(canonical), canonical(path)) else {
        return true;
    };
    let (Some(running), Some(installed)) = (running.parent(), installed.parent()) else {
        return true;
    };
    // Versions sit side by side in one folder, so a session on an older one matches too. Windows
    // keeps the launcher in `.local/bin` and the versions in `.local/share/claude/versions`.
    running == installed
        || installed
            .parent()
            .and_then(|root| canonical(&root.join("share").join("claude").join("versions")))
            .is_some_and(|versions| running == versions)
}

// Independent terminal sessions cannot participate in Consilium's lease. Defer if the
// publisher tool appears active. Only inspect Node command lines when updating an npm CLI.
fn publisher_process_running(kind: Kind, path: &Path) -> bool {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let Ok(mut system) = System::new() else {
        return true;
    };
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_exe(UpdateKind::Always),
    );
    let name = match kind {
        Kind::Codex => "codex",
        Kind::ClaudeCode => "claude",
        Kind::Antigravity => "agy",
        Kind::GeminiCli => "gemini",
        _ => return false,
    };
    let matches_name = |process: &sysinfo::Process, name: &str| {
        let process_name = process.name().to_string_lossy();
        process_name.eq_ignore_ascii_case(name)
            || process_name.eq_ignore_ascii_case(&format!("{name}.exe"))
    };
    if system.processes().values().any(|process| {
        matches_name(process, name) && uses_installation(kind, path, process.exe())
            || kind == Kind::Codex
                && [
                    "codexcli",
                    "codex-app-server",
                    "codex-app-serve",
                    "app-server-daemon",
                    "app-server-daem",
                ]
                .iter()
                .any(|alias| matches_name(process, alias))
    }) {
        return true;
    }
    let package = match kind {
        Kind::Codex => "@openai/codex",
        Kind::ClaudeCode => "@anthropic-ai/claude-code",
        Kind::GeminiCli => "@google/gemini-cli",
        _ => return false,
    };
    if !agent_updates::node_package(path, package) {
        return false;
    }
    let node_pids: Vec<_> = system
        .processes()
        .values()
        .filter(|process| {
            matches_name(process, "node")
                || process
                    .name()
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .starts_with("npm")
        })
        .map(|process| process.pid())
        .collect();
    if node_pids.is_empty() {
        return false;
    }
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&node_pids),
        true,
        ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always),
    );
    node_pids
        .iter()
        .filter_map(|pid| system.process(*pid))
        .any(|process| {
            process.cmd().iter().any(|arg| {
                arg.to_string_lossy()
                    .replace('\\', "/")
                    .to_ascii_lowercase()
                    .contains(package)
            })
        })
}

fn provider(kind: Kind) -> &'static str {
    match kind {
        Kind::Codex => "codex",
        Kind::ClaudeCode => "claude",
        Kind::Antigravity => "agy",
        Kind::GeminiCli => "gemini",
        _ => "api",
    }
}

/// Run the publisher's updater, keeping its output so a failure can say why.
async fn install(dir: &Path, kind: Kind, plan: &setup::UpdatePlan) -> Result<(), String> {
    let log = dir.join(format!("update-{}.log", provider(kind)));
    let (out, err) = match File::create(&log).and_then(|out| Ok((out.try_clone()?, out))) {
        Ok((err, out)) => (Stdio::from(out), Stdio::from(err)),
        Err(_) => (Stdio::null(), Stdio::null()),
    };
    let mut command = agents::command(&plan.executable);
    command
        .current_dir(dir)
        .args(plan.args)
        .stdout(out)
        .stderr(err);
    let mut child = command
        .spawn()
        .map_err(|error| format!("the updater could not start: {error}"))?;
    let pid = child.id();
    let _registered = crate::reaper::Registered::new(pid);
    match tokio::time::timeout(UPDATE_TIMEOUT, child.wait()).await {
        Ok(Ok(status)) if status.success() => Ok(()),
        Ok(Ok(status)) => {
            Err(last_line(&log).unwrap_or_else(|| format!("the updater ended with {status}")))
        }
        Ok(Err(error)) => Err(format!("the updater could not be followed: {error}")),
        Err(_) => {
            agents::kill_tree(pid, &mut child).await;
            Err(format!(
                "the updater did not finish within {} minutes",
                UPDATE_TIMEOUT.as_secs() / 60
            ))
        }
    }
}

/// The last non-empty line the updater printed, shortened for a chat note.
fn last_line(log: &Path) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = File::open(log).ok()?;
    let length = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(length.saturating_sub(LOG_TAIL)))
        .ok()?;
    let mut tail = Vec::new();
    file.take(LOG_TAIL).read_to_end(&mut tail).ok()?;
    String::from_utf8_lossy(&tail)
        .lines()
        .rev()
        .map(|line| line.chars().filter(|c| !c.is_control()).collect::<String>())
        .map(|line| line.trim().chars().take(REASON_CHARS).collect::<String>())
        .find(|line| !line.is_empty())
}

/// What an attempt achieved. The version now installed decides: an updater can exit with an error
/// after replacing the program, and can exit cleanly without changing anything.
fn outcome(
    before: &str,
    after: Option<&str>,
    same_launcher: bool,
    installed: Result<(), String>,
) -> Result<String, String> {
    if let Some(after) = after {
        if same_launcher && agent_updates::newer_stable(before, after) {
            return Ok(after.to_owned());
        }
    }
    installed?;
    Err(match after {
        Some(_) if !same_launcher => "a different installation is now selected".into(),
        Some(after) => format!("the updater finished but {after} is still installed"),
        None => "the updated program did not report its version".into(),
    })
}

#[derive(serde::Deserialize, serde::Serialize)]
struct FailedAttempt {
    install: String,
    before: String,
    latest: String,
    at: u64,
}

fn failed_attempt_file(dir: &Path, kind: Kind, path: &Path) -> PathBuf {
    dir.join(format!(
        "failed-{}-{}.json",
        provider(kind),
        install_key(path)
    ))
}

/// Records are named after the resolved executable, which changes with every native update. Drop
/// the ones whose backoff has ended so old versions don't leave files behind.
fn prune_failures(dir: &Path, now: u64) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("failed-") || !name.ends_with(".json") {
            continue;
        }
        let expired = fs::read(entry.path())
            .ok()
            .and_then(|bytes| serde_json::from_slice::<FailedAttempt>(&bytes).ok())
            .is_some_and(|failed| now.saturating_sub(failed.at) >= CHECK_EVERY.as_millis() as u64);
        if expired {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn install_key(path: &Path) -> String {
    use sha2::{Digest, Sha256};
    let path = canonical(path).unwrap_or_else(|| path.to_path_buf());
    crate::watchdog::hex_encode(&Sha256::digest(path.as_os_str().as_encoded_bytes()))
}

fn failure_recent(
    dir: &Path,
    kind: Kind,
    path: &Path,
    before: &str,
    latest: &str,
    now: u64,
) -> bool {
    let Ok(bytes) = fs::read(failed_attempt_file(dir, kind, path)) else {
        return false;
    };
    let Ok(failed) = serde_json::from_slice::<FailedAttempt>(&bytes) else {
        return false;
    };
    failed.install == install_key(path)
        && failed.before == before
        && failed.latest == latest
        && now >= failed.at
        && now - failed.at < CHECK_EVERY.as_millis() as u64
}

fn remember_failure(dir: &Path, kind: Kind, path: &Path, before: &str, latest: &str, now: u64) {
    let failed = FailedAttempt {
        install: install_key(path),
        before: before.into(),
        latest: latest.into(),
        at: now,
    };
    if let Ok(bytes) = serde_json::to_vec(&failed) {
        let _ = crate::store::write_atomic(&failed_attempt_file(dir, kind, path), &bytes);
    }
}

/// The last result of each tool's check, so a check that changed nothing can still be explained.
#[derive(Debug, Default, PartialEq, serde::Deserialize, serde::Serialize)]
struct LastCheck {
    installed: Option<String>,
    latest: Option<String>,
    result: String,
    at: u64,
}

fn last_check_file(dir: &Path, kind: Kind) -> PathBuf {
    dir.join(format!("last-check-{}.json", provider(kind)))
}

fn record_check(dir: &Path, kind: Kind, check: &LastCheck) {
    if let Ok(bytes) = serde_json::to_vec(check) {
        let _ = crate::store::write_atomic(&last_check_file(dir, kind), &bytes);
    }
}

/// Keep the versions the check just found and replace only its result.
fn record_waiting(dir: &Path, kind: Kind, latest: &str, reason: &str) {
    let mut check = fs::read(last_check_file(dir, kind))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<LastCheck>(&bytes).ok())
        .unwrap_or_default();
    check.latest = Some(latest.into());
    check.result = format!("waiting: {reason}");
    check.at = crate::store::now_ms();
    record_check(dir, kind, &check);
}

/// How long one thing has been waiting, and whether the person has been told.
#[derive(Default)]
struct Waiting(Option<(String, Instant, bool)>);

impl Waiting {
    fn clear(&mut self) {
        self.0 = None;
    }

    /// True once, when `what` has been waiting for `WAITING_NOTE_AFTER`.
    fn note_due(&mut self, what: &str, now: Instant) -> bool {
        match &mut self.0 {
            Some((current, since, noted)) if current == what => {
                let due = !*noted && now.duration_since(*since) >= WAITING_NOTE_AFTER;
                *noted |= due;
                due
            }
            waiting => {
                *waiting = Some((what.to_owned(), now, false));
                false
            }
        }
    }
}

/// Record why an available update was not installed, and say so once if it keeps happening.
fn waiting_for(
    engine: &Engine,
    dir: &Path,
    kind: Kind,
    waiting: &mut Waiting,
    latest: &str,
    reason: &str,
) {
    record_waiting(dir, kind, latest, reason);
    if waiting.note_due(latest, Instant::now()) {
        note(
            engine,
            &format!(
                "{} {latest} is available but not installed yet: {reason}. Consilium keeps trying.",
                label(kind)
            ),
        );
    }
}

/// Detect outside the exclusive lease so ordinary requests aren't blocked by publisher HTTP checks.
async fn candidate(dir: &Path, kind: Kind) -> Option<(PathBuf, String, String)> {
    let lease = try_shared().ok()??;
    let path = agents::find(kind)?;
    let mut seen = LastCheck {
        at: crate::store::now_ms(),
        ..Default::default()
    };
    let found = inspect(dir, kind, &path, lease, &mut seen).await;
    record_check(dir, kind, &seen);
    found.map(|(latest, source)| (path, latest, source))
}

async fn inspect(
    dir: &Path,
    kind: Kind,
    path: &Path,
    lease: Lease,
    seen: &mut LastCheck,
) -> Option<(String, String)> {
    if let Some(reason) = agent_updates::automatic_hold(kind, path) {
        seen.result = format!("not updated by Consilium: {reason}");
        return None;
    }
    let Some(before) = version(dir, path).await else {
        seen.result = "the installed program did not report its version".into();
        return None;
    };
    drop(lease);
    seen.installed = Some(before.clone());
    let check = agent_updates::check(kind, path, &before).await;
    let Some(latest) = check.latest_version else {
        seen.result = check
            .error
            .unwrap_or_else(|| format!("no release to compare with: {}", check.source));
        return None;
    };
    seen.latest = Some(latest.clone());
    if failure_recent(dir, kind, path, &before, &latest, crate::store::now_ms()) {
        seen.result = "waiting to retry after a failed attempt".into();
        return None;
    }
    if !agent_updates::newer_stable(&before, &latest) {
        seen.result = format!("up to date with the {}", check.source);
        return None;
    }
    seen.result = "update available".into();
    Some((latest, check.source))
}

const SETUP_OPEN: &str = "an AI Setup window was opened in the last few minutes";

/// A scan can update multiple tools before a single restart; if new work starts, leave the
/// remaining tools for a later scan. All version/ownership checks are repeated under the lease.
async fn scan(
    engine: &Engine,
    dir: &Path,
    retry_after: &mut [Instant; KINDS.len()],
    waiting: &mut [Waiting; KINDS.len()],
) -> (bool, bool) {
    let mut changed = false;
    let mut deferred = false;
    for (index, kind) in KINDS.into_iter().enumerate() {
        if Instant::now() < retry_after[index] {
            continue;
        }
        if !engine.config.get().auto_update_agent_clis {
            break;
        }
        let Some((path, latest, source)) = candidate(dir, kind).await else {
            waiting[index].clear();
            continue;
        };
        if recent_marker(dir, "manual-setup", MANUAL_SETUP_WINDOW) {
            waiting_for(engine, dir, kind, &mut waiting[index], &latest, SETUP_OPEN);
            deferred = true;
            break;
        }
        request_spare_drain(dir);
        let Some(_lease) =
            retry_during_startup(STARTUP.get(), Duration::from_secs(1), exclusive).await
        else {
            waiting_for(
                engine,
                dir,
                kind,
                &mut waiting[index],
                &latest,
                "an AI is answering or another Consilium window is using the AI programs",
            );
            deferred = true;
            break;
        };
        if let Some(gate) = STARTUP.get() {
            gate.updating.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        if !safe_to_interrupt()
            || !engine.config.get().auto_update_agent_clis
            || recent_marker(dir, "manual-setup", MANUAL_SETUP_WINDOW)
        {
            waiting_for(
                engine,
                dir,
                kind,
                &mut waiting[index],
                &latest,
                work_in_progress().unwrap_or(SETUP_OPEN),
            );
            deferred = true;
            break;
        }
        let Ok(_exit_claim) = crate::restart::ExitClaim::take(&engine.data) else {
            waiting_for(
                engine,
                dir,
                kind,
                &mut waiting[index],
                &latest,
                "Consilium is already preparing a restart or update",
            );
            deferred = true;
            break;
        };
        if agents::find(kind).as_ref() != Some(&path)
            || !agent_updates::automatic_supported(kind, &path)
        {
            continue;
        }
        let Some(before) = version(dir, &path).await else {
            continue;
        };
        if !agent_updates::newer_stable(&before, &latest)
            || failure_recent(dir, kind, &path, &before, &latest, crate::store::now_ms())
        {
            continue;
        }
        // Re-read publisher settings under the lease. Claude can change its stable/latest
        // selection during detection; never pass a stale channel to its install-aware updater.
        if agent_updates::automatic_source(kind, &path, &before).as_deref() != Some(source.as_str())
        {
            deferred = true;
            break;
        }
        let Some(plan) = plan(dir, kind, &path).await else {
            retry_after[index] = Instant::now() + CHECK_EVERY;
            remember_failure(dir, kind, &path, &before, &latest, crate::store::now_ms());
            note(
                engine,
                &format!(
                    "{} {} is available; use its publisher's setup to update this installation.",
                    label(kind),
                    latest
                ),
            );
            continue;
        };
        if !safe_to_interrupt() || !engine.config.get().auto_update_agent_clis {
            deferred = true;
            break;
        }
        // The app owns these waiting Antigravity children. Do not terminate independent CLI sessions.
        agents::drop_spares();
        let selected_path = path.clone();
        if !matches!(
            tauri::async_runtime::spawn_blocking(move || publisher_process_running(
                kind,
                &selected_path
            ))
            .await,
            Ok(false)
        ) {
            waiting_for(
                engine,
                dir,
                kind,
                &mut waiting[index],
                &latest,
                "the program is open outside Consilium, so close its other windows and terminals",
            );
            retry_after[index] = Instant::now() + CHECK_EVERY;
            continue;
        }
        if !safe_to_interrupt() || !engine.config.get().auto_update_agent_clis {
            break;
        }
        note(
            engine,
            &format!(
                "Updating {} automatically from {} (publisher release {}).",
                label(kind),
                before,
                latest
            ),
        );
        // Persist an attempt before launching so a crash during a package replacement also
        // receives backoff on the next launch.
        // Resolve its name now: the update moves the launcher to another versioned file.
        let attempt = failed_attempt_file(dir, kind, &path);
        waiting[index].clear();
        remember_failure(dir, kind, &path, &before, &latest, crate::store::now_ms());
        let installed = install(dir, kind, &plan).await;
        let after = installed_after(dir, &path).await;
        let same_launcher = agents::find(kind).as_ref() == Some(&path);
        retry_after[index] = Instant::now() + CHECK_EVERY;
        match outcome(&before, after.as_deref(), same_launcher, installed) {
            Ok(now_installed) => {
                changed = true;
                let _ = fs::remove_file(&attempt);
                let _ = fs::remove_file(failed_attempt_file(dir, kind, &path));
                mark_updated(engine);
                note(
                    engine,
                    &format!(
                        "{} updated to {}. Consilium will restart when idle.",
                        label(kind),
                        now_installed
                    ),
                );
            }
            Err(reason) => {
                remember_failure(
                    dir,
                    kind,
                    &path,
                    after.as_deref().unwrap_or(&before),
                    &latest,
                    crate::store::now_ms(),
                );
                note(
                    engine,
                    &format!(
                        "{} was not updated to {}: {}. Retrying on a future check.",
                        label(kind),
                        latest,
                        reason.trim_end_matches('.')
                    ),
                );
            }
        }
    }
    (changed, deferred)
}

/// Holds AI turns after launch until the first update check has finished.
struct StartupGate {
    since: Instant,
    limit: Duration,
    /// An update has the AI programs locked, so the time limit no longer applies.
    updating: std::sync::atomic::AtomicBool,
    done: CancellationToken,
}

impl StartupGate {
    fn new(limit: Duration) -> Self {
        Self {
            since: Instant::now(),
            limit,
            updating: std::sync::atomic::AtomicBool::new(false),
            done: CancellationToken::new(),
        }
    }

    /// Turns are still being held and the time limit has not passed.
    fn holding(&self) -> bool {
        !self.done.is_cancelled() && self.since.elapsed() < self.limit
    }

    async fn wait(&self, cancel: &CancellationToken) {
        tokio::select! {
            _ = self.done.cancelled() => return,
            _ = cancel.cancelled() => return,
            _ = tokio::time::sleep(self.limit.saturating_sub(self.since.elapsed())) => {}
        }
        if self.updating.load(std::sync::atomic::Ordering::SeqCst) {
            tokio::select! {
                _ = self.done.cancelled() => {}
                _ = cancel.cancelled() => {}
            }
        }
    }
}

/// Unset in processes that never run the update loop, such as the terminal command.
static STARTUP: std::sync::OnceLock<StartupGate> = std::sync::OnceLock::new();

/// Waits for the first update check after launch. Call it before taking the shared lease: a turn
/// that already holds the lease would block the update it is waiting for.
pub(crate) async fn wait_startup(cancel: &CancellationToken) {
    if let Some(gate) = STARTUP.get() {
        gate.wait(cancel).await;
    }
}

/// Tries `take` once, and keeps trying while the startup gate holds turns: a status check at
/// launch can hold the shared lease for a few seconds.
async fn retry_during_startup<T>(
    gate: Option<&StartupGate>,
    every: Duration,
    mut take: impl FnMut() -> Option<T>,
) -> Option<T> {
    loop {
        if let Some(taken) = take() {
            return Some(taken);
        }
        if !gate.is_some_and(StartupGate::holding) {
            return None;
        }
        tokio::time::sleep(every).await;
    }
}

/// Opens the startup gate when dropped, so a check that ends early or panics never holds turns.
struct OpenOnDrop(CancellationToken);

impl Drop for OpenOnDrop {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

pub(crate) fn start(engine: Arc<Engine>) {
    // Close the gate before returning, so no turn can start ahead of the first check.
    let gate = STARTUP.get_or_init(|| StartupGate::new(STARTUP_HOLD));
    let mut startup = Some(OpenOnDrop(gate.done.clone()));
    tauri::async_runtime::spawn(async move {
        let Some(dir) = maintenance_dir() else {
            drop(startup.take());
            return;
        };
        prune_failures(&dir, crate::store::now_ms());
        let mut next_check = Instant::now();
        let mut retry_after = [Instant::now(); KINDS.len()];
        let mut waiting: [Waiting; KINDS.len()] = Default::default();
        let mut waiting_restart = Waiting::default();
        // A newly launched process has already accomplished a previous process's restart.
        let marker = pending_marker(&engine);
        let mut pending_restart =
            fs::read_to_string(&marker).is_ok_and(|pid| pid == std::process::id().to_string());
        if !pending_restart {
            let _ = fs::remove_file(&marker);
        }
        loop {
            if maintenance_requested() {
                agents::drop_spares();
            }
            if engine.config.get().auto_update_agent_clis {
                if pending_restart && waiting_restart.note_due("restart", Instant::now()) {
                    note(
                        &engine,
                        &format!(
                            "An AI program was updated, but Consilium hasn't restarted yet: {}. It checks for more updates after the restart.",
                            work_in_progress().unwrap_or("an AI is still answering")
                        ),
                    );
                }
                if pending_restart && safe_to_interrupt() {
                    request_spare_drain(&dir);
                    let window = startup.is_some().then(|| StartupGate::new(RESTART_RETRY));
                    let lease =
                        retry_during_startup(window.as_ref(), Duration::from_secs(1), exclusive)
                            .await;
                    if let Some(lease) = lease {
                        // Journaled work remains recoverable; no new local provider turn, specialist,
                        // or command can begin before the process exits.
                        if safe_to_interrupt()
                            && engine.config.get().auto_update_agent_clis
                            && matches!(
                                tauri::async_runtime::spawn_blocking(crate::restart_this_computer)
                                    .await,
                                Ok(Ok(()))
                            )
                        {
                            std::mem::forget(lease);
                            return;
                        }
                    }
                } else if !pending_restart && Instant::now() >= next_check {
                    let (changed, deferred) =
                        scan(&engine, &dir, &mut retry_after, &mut waiting).await;
                    pending_restart = changed;
                    next_check = Instant::now() + if deferred { IDLE_RETRY } else { CHECK_EVERY };
                    if changed {
                        // Try the restart now, before a waiting turn can start.
                        continue;
                    }
                }
            }
            drop(startup.take());
            tokio::time::sleep(IDLE_RETRY).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOON: Duration = Duration::from_millis(50);
    const LONG: Duration = Duration::from_secs(60);

    async fn still_waiting(gate: &StartupGate, cancel: &CancellationToken) -> bool {
        tokio::time::timeout(SOON * 4, gate.wait(cancel)).await.is_err()
    }

    #[tokio::test]
    async fn a_busy_lease_is_retried_only_during_the_startup_hold() {
        let every = Duration::from_millis(5);
        let mut tries = 0;
        let mut third_time = || {
            tries += 1;
            (tries == 3).then_some(())
        };
        let gate = StartupGate::new(LONG);
        assert!(retry_during_startup(Some(&gate), every, &mut third_time).await.is_some());

        let mut tries = 0;
        let mut never = || {
            tries += 1;
            None::<()>
        };
        gate.done.cancel();
        assert!(retry_during_startup(Some(&gate), every, &mut never).await.is_none());
        assert!(retry_during_startup(None, every, &mut never).await.is_none());
        assert_eq!(tries, 2);

        let short = StartupGate::new(SOON);
        assert!(retry_during_startup(Some(&short), every, || None::<()>).await.is_none());
    }

    #[tokio::test]
    async fn turns_wait_for_the_startup_check_to_finish() {
        let gate = StartupGate::new(LONG);
        let cancel = CancellationToken::new();
        assert!(still_waiting(&gate, &cancel).await);
        drop(OpenOnDrop(gate.done.clone()));
        assert!(!still_waiting(&gate, &cancel).await);
    }

    #[tokio::test]
    async fn a_slow_startup_check_stops_holding_turns_at_the_limit() {
        let gate = StartupGate::new(SOON);
        assert!(!still_waiting(&gate, &CancellationToken::new()).await);
    }

    #[tokio::test]
    async fn a_startup_update_holds_turns_past_the_limit() {
        let gate = StartupGate::new(SOON);
        let cancel = CancellationToken::new();
        gate.updating.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(still_waiting(&gate, &cancel).await);
        gate.done.cancel();
        assert!(!still_waiting(&gate, &cancel).await);
    }

    #[tokio::test]
    async fn a_stopped_turn_leaves_the_startup_wait() {
        let gate = StartupGate::new(LONG);
        let cancel = CancellationToken::new();
        cancel.cancel();
        assert!(!still_waiting(&gate, &cancel).await);
    }

    #[test]
    fn shared_work_and_maintenance_exclude_each_other() {
        let dir =
            std::env::temp_dir().join(format!("consilium-cli-lease-{}", uuid::Uuid::new_v4()));
        let a = lock_at(&dir, false).unwrap();
        let b = lock_at(&dir, false).unwrap();
        assert!(matches!(lock_at(&dir, true), Err(TryLockError::WouldBlock)));
        drop((a, b));
        let maintenance = lock_at(&dir, true).unwrap();
        assert!(matches!(
            lock_at(&dir, false),
            Err(TryLockError::WouldBlock)
        ));
        assert!(matches!(lock_at(&dir, true), Err(TryLockError::WouldBlock)));
        drop(maintenance);
        assert!(lock_at(&dir, true).is_ok());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_released_lease_is_free_even_while_a_starting_program_has_a_copy() {
        let dir =
            std::env::temp_dir().join(format!("consilium-cli-copy-{}", uuid::Uuid::new_v4()));
        for exclusive in [false, true] {
            let lease = lock_at(&dir, exclusive).unwrap();
            // Stands in for the copy a child process holds between fork and exec.
            let copy = lease.0.try_clone().unwrap();
            drop(lease);
            assert!(lock_at(&dir, true).is_ok());
            drop(copy);
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn failed_attempt_backoff_survives_a_new_worker_and_is_install_specific() {
        let dir =
            std::env::temp_dir().join(format!("consilium-cli-failure-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("claude");
        let other = dir.join("other-claude");
        fs::write(&path, b"fixture").unwrap();
        fs::write(&other, b"fixture").unwrap();
        remember_failure(&dir, Kind::ClaudeCode, &path, "1.0.0", "1.1.0", 1000);
        assert!(failure_recent(
            &dir,
            Kind::ClaudeCode,
            &path,
            "1.0.0",
            "1.1.0",
            1001
        ));
        assert!(!failure_recent(
            &dir,
            Kind::ClaudeCode,
            &other,
            "1.0.0",
            "1.1.0",
            1001
        ));
        assert!(!failure_recent(
            &dir,
            Kind::ClaudeCode,
            &path,
            "1.0.0",
            "1.2.0",
            1001
        ));
        assert!(!failure_recent(
            &dir,
            Kind::ClaudeCode,
            &path,
            "1.0.0",
            "1.1.0",
            1000 + CHECK_EVERY.as_millis() as u64
        ));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rewriting_a_marker_always_renews_it() {
        let dir =
            std::env::temp_dir().join(format!("consilium-cli-marker-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        touch_marker(&dir, "drain-spares");
        let file = File::options()
            .write(true)
            .open(dir.join("drain-spares"))
            .unwrap();
        file.set_modified(std::time::SystemTime::now() - 2 * SPARE_DRAIN_WINDOW)
            .unwrap();
        drop(file);
        assert!(!recent_marker(&dir, "drain-spares", SPARE_DRAIN_WINDOW));
        touch_marker(&dir, "drain-spares");
        assert!(recent_marker(&dir, "drain-spares", SPARE_DRAIN_WINDOW));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_waiting_record_keeps_the_installed_version() {
        let dir =
            std::env::temp_dir().join(format!("consilium-cli-check-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let found = LastCheck {
            installed: Some("2.1.354".into()),
            latest: Some("2.1.356".into()),
            result: "update available".into(),
            at: 1,
        };
        record_check(&dir, Kind::ClaudeCode, &found);
        record_waiting(&dir, Kind::ClaudeCode, "2.1.356", "it is open");
        let bytes = fs::read(last_check_file(&dir, Kind::ClaudeCode)).unwrap();
        let saved: LastCheck = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(saved.installed.as_deref(), Some("2.1.354"));
        assert_eq!(saved.result, "waiting: it is open");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_waiting_update_is_mentioned_once_per_release() {
        let start = Instant::now();
        let later = start + WAITING_NOTE_AFTER;
        let mut waiting = Waiting::default();
        assert!(!waiting.note_due("2.1.356", start));
        assert!(!waiting.note_due("2.1.356", later - Duration::from_secs(1)));
        assert!(waiting.note_due("2.1.356", later));
        assert!(!waiting.note_due("2.1.356", later + WAITING_NOTE_AFTER));
        // A newer release starts its own wait, and so does one after the wait ended.
        assert!(!waiting.note_due("2.1.357", later));
        assert!(waiting.note_due("2.1.357", later + WAITING_NOTE_AFTER));
        waiting.clear();
        assert!(!waiting.note_due("2.1.357", later + WAITING_NOTE_AFTER));
    }

    #[test]
    fn only_programs_from_this_installation_hold_back_a_claude_update() {
        let dir =
            std::env::temp_dir().join(format!("consilium-cli-running-{}", uuid::Uuid::new_v4()));
        let versions = dir.join("share").join("claude").join("versions");
        for folder in [&dir.join("bin"), &dir.join("desktop"), &versions] {
            fs::create_dir_all(folder).unwrap();
        }
        let installed = dir.join("bin").join("claude.exe");
        let desktop = dir.join("desktop").join("claude.exe");
        let (older, newer) = (versions.join("2.1.354"), versions.join("2.1.356"));
        for file in [&installed, &desktop, &older, &newer] {
            fs::write(file, b"fixture").unwrap();
        }
        let blocks = |running| uses_installation(Kind::ClaudeCode, &installed, running);
        assert!(blocks(Some(&installed)));
        assert!(blocks(Some(&older)), "a version behind the launcher");
        assert!(!blocks(Some(&desktop)));
        assert!(blocks(None));
        // On macOS and Linux the launcher is a link to the current version.
        let linked = |running| uses_installation(Kind::ClaudeCode, &newer, running);
        assert!(linked(Some(&older)), "an older version beside the current one");
        assert!(!linked(Some(&desktop)));
        assert!(uses_installation(Kind::Codex, &installed, Some(&desktop)));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_installed_version_decides_whether_an_update_worked() {
        let failed = || Err("EBUSY: file in use".to_string());
        // An updater that reports an error after replacing the program still updated it.
        assert_eq!(
            outcome("2.1.355", Some("2.1.356"), true, failed()),
            Ok("2.1.356".into())
        );
        assert_eq!(
            outcome("2.1.355", Some("2.1.355"), true, failed()),
            Err("EBUSY: file in use".into())
        );
        assert!(outcome("2.1.355", Some("2.1.355"), true, Ok(())).is_err());
        assert!(outcome("2.1.355", Some("2.1.356"), false, Ok(())).is_err());
        assert!(outcome("2.1.355", None, true, Ok(())).is_err());
    }

    #[test]
    fn the_updaters_last_line_explains_a_failure() {
        let log =
            std::env::temp_dir().join(format!("consilium-cli-log-{}.log", uuid::Uuid::new_v4()));
        assert_eq!(last_line(&log), None);
        fs::write(&log, "Checking for updates\nError: disk is full\r\n\n").unwrap();
        assert_eq!(last_line(&log).as_deref(), Some("Error: disk is full"));
        fs::write(&log, "x".repeat(10_000)).unwrap();
        assert_eq!(last_line(&log).unwrap().len(), REASON_CHARS);
        fs::remove_file(log).unwrap();
    }

    #[test]
    fn expired_failure_records_are_pruned_and_current_ones_kept() {
        let dir =
            std::env::temp_dir().join(format!("consilium-cli-prune-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let old = dir.join("2.1.355");
        let current = dir.join("2.1.356");
        fs::write(&old, b"fixture").unwrap();
        fs::write(&current, b"fixture").unwrap();
        let hour = 60 * 60 * 1000;
        remember_failure(&dir, Kind::ClaudeCode, &old, "2.1.355", "2.1.356", 1000);
        remember_failure(&dir, Kind::ClaudeCode, &current, "2.1.356", "2.1.357", hour);
        prune_failures(&dir, hour + 1);
        assert!(!failed_attempt_file(&dir, Kind::ClaudeCode, &old).exists());
        assert!(failed_attempt_file(&dir, Kind::ClaudeCode, &current).exists());
        assert!(old.exists() && current.exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn npm_requires_selected_launchers_own_prefix_and_package() {
        let dir =
            std::env::temp_dir().join(format!("consilium-npm-owner-{}", uuid::Uuid::new_v4()));
        let root = dir.join("node_modules");
        let pkg = root.join("@google/gemini-cli");
        let bin = dir.join("bin");
        let other = dir.join("other");
        fs::create_dir_all(&pkg).unwrap();
        fs::create_dir_all(&bin).unwrap();
        fs::create_dir_all(&other).unwrap();
        let launcher = bin.join("gemini");
        fs::write(&launcher, "/node_modules/@google/gemini-cli/dist/index.js").unwrap();
        assert!(npm_owns(&launcher, &dir, &root, "@google/gemini-cli"));
        assert!(!npm_owns(&launcher, &other, &root, "@google/gemini-cli"));
        assert!(!npm_owns(&launcher, &dir, &root, "@openai/codex"));
        fs::remove_dir_all(dir).unwrap();
    }
}
