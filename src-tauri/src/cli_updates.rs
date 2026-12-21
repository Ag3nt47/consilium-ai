//! Periodic, publisher-owned CLI maintenance. A user-local OS lease coordinates every Consilium
//! profile and terminal process sharing the same installed executables.
use crate::{
    agent_updates,
    agents::{self, Kind},
    engine::Engine,
    setup,
};
use std::{
    fs::{self, File, OpenOptions, TryLockError},
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

const INITIAL_DELAY: Duration = Duration::from_secs(90);
const CHECK_EVERY: Duration = Duration::from_secs(30 * 60);
const IDLE_RETRY: Duration = Duration::from_secs(30);
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
const UPDATE_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const SPARE_DRAIN_WINDOW: Duration = Duration::from_secs(2 * 60);
const MANUAL_SETUP_WINDOW: Duration = Duration::from_secs(10 * 60);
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

fn lock_at(dir: &Path, exclusive: bool) -> Result<File, TryLockError> {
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
    Ok(file)
}

/// Normal work stays available if the lock folder cannot be created. Maintenance itself fails
/// closed unless it owns the exclusive lease.
pub(crate) struct MaintenanceBusy;

pub(crate) fn try_shared() -> Result<Option<File>, MaintenanceBusy> {
    match maintenance_dir().map(|dir| lock_at(&dir, false)) {
        Some(Ok(file)) => Ok(Some(file)),
        Some(Err(TryLockError::WouldBlock)) => Err(MaintenanceBusy),
        _ => Ok(None),
    }
}

pub(crate) async fn wait_shared(cancel: &CancellationToken) -> Result<Option<File>, String> {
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

fn exclusive() -> Option<File> {
    lock_at(&maintenance_dir()?, true).ok()
}

// Individual provider turns and specialist runs hold the shared maintenance lease. A long-lived
// journal entry can contain many queued answers and should not indefinitely prevent an update.
fn safe_to_interrupt() -> bool {
    crate::runcmd::running() == 0
        && crate::runcmd::running_keys().is_empty()
        && !crate::training::work_in_progress()
        && !crate::voice_packs::work_in_progress()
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
pub(crate) fn manual_setup() -> Result<Option<File>, String> {
    let lease =
        try_shared().map_err(|_| "AI CLI maintenance is running. Retry Setup when it finishes.")?;
    if let Some(dir) = maintenance_dir() {
        let _ = fs::write(dir.join("manual-setup"), b"");
    }
    Ok(lease)
}

fn request_spare_drain(dir: &Path) {
    let _ = fs::write(dir.join("drain-spares"), b"");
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

async fn read_command(dir: &Path, program: &Path, args: &[&str]) -> Option<String> {
    let mut command = agents::command(program);
    command.current_dir(dir).args(args).stderr(Stdio::null());
    let output = tokio::time::timeout(PROBE_TIMEOUT, command.output())
        .await
        .ok()?
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8(output.stdout).ok()?.trim().to_owned())
}

async fn version(dir: &Path, path: &Path) -> Option<String> {
    let output = read_command(dir, path, &["--version"]).await?;
    agent_updates::semantic_version(&output).map(|v| v.to_string())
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
    let prefix = read_command(dir, &npm, &["prefix", "-g"]).await?;
    let root = read_command(dir, &npm, &["root", "-g"]).await?;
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

// Independent terminal sessions cannot participate in Consilium's lease. Defer if the
// publisher tool appears active. Only inspect Node command lines when updating an npm CLI.
fn publisher_process_running(kind: Kind, path: &Path) -> bool {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let Ok(mut system) = System::new() else {
        return true;
    };
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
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
        matches_name(process, name)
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

async fn install(dir: &Path, plan: &setup::UpdatePlan) -> bool {
    let mut command = agents::command(&plan.executable);
    command
        .current_dir(dir)
        .args(plan.args)
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let Ok(mut child) = command.spawn() else {
        return false;
    };
    let pid = child.id();
    let _registered = crate::reaper::Registered::new(pid);
    match tokio::time::timeout(UPDATE_TIMEOUT, child.wait()).await {
        Ok(Ok(status)) => status.success(),
        _ => {
            agents::kill_tree(pid, &mut child).await;
            false
        }
    }
}

#[derive(serde::Deserialize, serde::Serialize)]
struct FailedAttempt {
    install: String,
    before: String,
    latest: String,
    at: u64,
}

fn failed_attempt_file(dir: &Path, kind: Kind, path: &Path) -> PathBuf {
    let provider = match kind {
        Kind::Codex => "codex",
        Kind::ClaudeCode => "claude",
        Kind::Antigravity => "agy",
        Kind::GeminiCli => "gemini",
        _ => "api",
    };
    dir.join(format!("failed-{provider}-{}.json", install_key(path)))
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

/// Detect outside the exclusive lease so ordinary requests aren't blocked by publisher HTTP checks.
async fn candidate(dir: &Path, kind: Kind) -> Option<(PathBuf, String, String)> {
    let lease = try_shared().ok()??;
    let path = agents::find(kind)?;
    if !agent_updates::automatic_supported(kind, &path) {
        return None;
    }
    let before = version(dir, &path).await?;
    drop(lease);
    let check = agent_updates::check(kind, &path, &before).await;
    let latest = check.latest_version?;
    if failure_recent(dir, kind, &path, &before, &latest, crate::store::now_ms()) {
        return None;
    }
    agent_updates::newer_stable(&before, &latest).then_some((path, latest, check.source))
}

/// A scan can update multiple tools before a single restart; if new work starts, leave the
/// remaining tools for a later scan. All version/ownership checks are repeated under the lease.
async fn scan(
    engine: &Engine,
    dir: &Path,
    retry_after: &mut [Instant; KINDS.len()],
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
            continue;
        };
        if recent_marker(dir, "manual-setup", MANUAL_SETUP_WINDOW) {
            deferred = true;
            break;
        }
        request_spare_drain(dir);
        let Some(_lease) = exclusive() else {
            deferred = true;
            break;
        };
        if !safe_to_interrupt()
            || !engine.config.get().auto_update_agent_clis
            || recent_marker(dir, "manual-setup", MANUAL_SETUP_WINDOW)
        {
            deferred = true;
            break;
        }
        let Ok(_exit_claim) = crate::restart::ExitClaim::take(&engine.data) else {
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
        remember_failure(dir, kind, &path, &before, &latest, crate::store::now_ms());
        let installed = install(dir, &plan).await;
        let after = version(dir, &path).await;
        retry_after[index] = Instant::now() + CHECK_EVERY;
        if installed
            && agents::find(kind).as_ref() == Some(&path)
            && after
                .as_deref()
                .is_some_and(|after| agent_updates::newer_stable(&before, after))
        {
            changed = true;
            let _ = fs::remove_file(failed_attempt_file(dir, kind, &path));
            mark_updated(engine);
            note(
                engine,
                &format!(
                    "{} updated to {}. Consilium will restart when idle.",
                    label(kind),
                    after.unwrap()
                ),
            );
        } else {
            remember_failure(
                dir,
                kind,
                &path,
                after.as_deref().unwrap_or(&before),
                &latest,
                crate::store::now_ms(),
            );
            note(engine, &format!("{} automatic update could not verify a newer installed version. Retrying on a future check.", label(kind)));
        }
    }
    (changed, deferred)
}

pub(crate) fn start(engine: Arc<Engine>) {
    tauri::async_runtime::spawn(async move {
        let Some(dir) = maintenance_dir() else { return };
        tokio::time::sleep(INITIAL_DELAY).await;
        let mut next_check = Instant::now();
        let mut retry_after = [Instant::now(); KINDS.len()];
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
                if pending_restart && safe_to_interrupt() {
                    request_spare_drain(&dir);
                    if let Some(lease) = exclusive() {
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
                    let (changed, deferred) = scan(&engine, &dir, &mut retry_after).await;
                    pending_restart = changed;
                    next_check = Instant::now() + if deferred { IDLE_RETRY } else { CHECK_EVERY };
                }
            }
            tokio::time::sleep(IDLE_RETRY).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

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
