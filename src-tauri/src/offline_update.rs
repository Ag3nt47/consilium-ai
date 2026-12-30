//! Publishes locally built offline update candidates after GitHub becomes reachable again.
//!
//! `scripts/offline-update.mjs` performs the expensive and security-sensitive part while offline:
//! it requires a clean committed tree, runs the local gates, stages the exact build, and writes a
//! durable candidate ledger. This module never rebuilds or runs candidate code. It validates the
//! immutable commit and trusted origin, pushes that commit to a fresh `ai/offline/...` branch, and
//! opens a PR against main so normal GitHub CI and council review still gate integration.

use crate::one_shot::{self, End};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

const LEDGER_VERSION: u32 = 1;
const MAX_CANDIDATES: usize = 32;
const MAX_LEDGER_BYTES: u64 = 1024 * 1024;
const CHECK_EVERY: Duration = Duration::from_secs(60);
const RETRY_AFTER_MS: u64 = 5 * 60_000;
const COMMAND_LIMIT: Duration = Duration::from_secs(120);
static CONVERSATION_LOADED: AtomicBool = AtomicBool::new(false);

pub(crate) fn trusted_remote(remote: &str, repository: &str) -> bool {
    crate::update_source::valid(repository) && [
        format!("https://github.com/{repository}"),
        format!("https://github.com/{repository}.git"),
        format!("git@github.com:{repository}.git"), // consilium-allow-secret-scan (GitHub SSH remote)
        format!("ssh://git@github.com/{repository}.git"), // consilium-allow-secret-scan (GitHub SSH URL)
    ].iter().any(|allowed| remote.eq_ignore_ascii_case(allowed))
}

fn pull_url(url: &str, repository: &str) -> bool {
    let prefix = format!("https://github.com/{repository}/pull/");
    url.get(..prefix.len()).is_some_and(|value| value.eq_ignore_ascii_case(&prefix))
        && url.get(prefix.len()..).is_some_and(|id| !id.is_empty() && id.bytes().all(|c| c.is_ascii_digit()))
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Check {
    name: String,
    ok: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Candidate {
    schema: u32,
    id: String,
    repo: PathBuf,
    remote: String,
    commit: String,
    base_commit: String,
    local_branch: String,
    publish_branch: String,
    target_branch: String,
    title: String,
    version: String,
    build_number: u64,
    queued_at_ms: u64,
    checks: Vec<Check>,
    state: String,
    detail: String,
    #[serde(default)]
    last_attempt_ms: Option<u64>,
    #[serde(default)]
    pr_url: Option<String>,
    /// Recorded by the running offline build, not by the staging script.
    #[serde(default)]
    installed_at_ms: Option<u64>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
struct Ledger {
    version: u32,
    candidates: Vec<Candidate>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Item {
    pub commit: String,
    pub branch: String,
    pub state: String,
    pub detail: String,
    pub pr_url: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Status {
    pub pending: usize,
    pub publishing: usize,
    pub published: usize,
    pub failed: usize,
    pub items: Vec<Item>,
    pub error: Option<String>,
}

fn dir(data: &Path) -> PathBuf {
    data.join("offline-updates")
}

fn ledger_path(data: &Path) -> PathBuf {
    dir(data).join("candidates.json")
}

fn lock_path(data: &Path) -> PathBuf {
    dir(data).join("candidates.lock")
}

fn now_ms() -> u64 {
    crate::store::now_ms()
}

fn short(value: &str) -> String {
    value.chars().take(12).collect()
}

fn bounded(value: &str) -> String {
    value
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("command failed")
        .trim()
        .chars()
        .take(240)
        .collect()
}

fn valid_hex(value: &str) -> bool {
    value.len() == 40 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn valid_branch(value: &str) -> bool {
    let Some(rest) = value.strip_prefix("ai/offline/") else {
        return false;
    };
    let Some((device, leaf)) = rest.split_once('/') else {
        return false;
    };
    !device.is_empty()
        && !leaf.is_empty()
        && !value.contains("..")
        && !value.ends_with('.')
        && !value.ends_with('/')
        && !value
            .split('/')
            .any(|part| part.to_ascii_lowercase().ends_with(".lock"))
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-/".contains(&byte))
}

fn valid(candidate: &Candidate, repository: &str) -> bool {
    candidate.schema == LEDGER_VERSION
        && candidate.repo.is_absolute()
        && trusted_remote(&candidate.remote, repository)
        && valid_hex(&candidate.commit)
        && valid_hex(&candidate.base_commit)
        && valid_branch(&candidate.publish_branch)
        && candidate.target_branch == "main"
        && matches!(
            candidate.state.as_str(),
            "pending" | "publishing" | "published" | "failed"
        )
        && !candidate.title.trim().is_empty()
        && candidate.title.len() <= 120
        && !candidate
            .title
            .chars()
            .any(|character| matches!(character, '\r' | '\n'))
        && candidate.queued_at_ms > 0
        && candidate.checks.len() >= 3
        && candidate.checks.len() <= 16
        && candidate
            .checks
            .iter()
            .all(|check| check.ok && !check.name.trim().is_empty() && check.name.len() <= 80)
        && candidate.local_branch.len() <= 200
        && candidate.detail.len() <= 500
}

fn read_ledger(data: &Path) -> Result<Ledger, String> {
    let path = ledger_path(data);
    let backup = path.with_extension("json.bak");
    if !path.exists() && !backup.exists() {
        return Ok(Ledger {
            version: LEDGER_VERSION,
            candidates: Vec::new(),
        });
    }
    let source = if path.exists() { &path } else { &backup };
    let size = std::fs::metadata(source)
        .map_err(|e| format!("inspect {}: {e}", source.display()))?
        .len();
    if size > MAX_LEDGER_BYTES {
        return Err("offline-update ledger exceeds 1 MiB".into());
    }
    let bytes = std::fs::read(source).map_err(|e| format!("read {}: {e}", source.display()))?;
    let ledger: Ledger =
        serde_json::from_slice(&bytes).map_err(|e| format!("parse {}: {e}", source.display()))?;
    if ledger.version != LEDGER_VERSION {
        return Err(format!(
            "unsupported offline-update ledger version {}",
            ledger.version
        ));
    }
    if ledger.candidates.len() > MAX_CANDIDATES {
        return Err(format!(
            "offline-update ledger exceeds {MAX_CANDIDATES} candidates"
        ));
    }
    Ok(ledger)
}

fn write_ledger(data: &Path, ledger: &Ledger) -> Result<(), String> {
    let folder = dir(data);
    std::fs::create_dir_all(&folder).map_err(|e| format!("create {}: {e}", folder.display()))?;
    let tmp = folder.join(format!("candidates.{}.tmp", std::process::id()));
    let path = ledger_path(data);
    let backup = path.with_extension("json.bak");
    let mut bytes = serde_json::to_vec_pretty(ledger).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    std::fs::write(&tmp, bytes).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| format!("protect {}: {e}", tmp.display()))?;
    }
    let _ = std::fs::remove_file(&backup);
    if path.exists() {
        std::fs::rename(&path, &backup)
            .map_err(|e| format!("preserve offline-update ledger: {e}"))?;
    }
    if let Err(error) = std::fs::rename(&tmp, &path) {
        if backup.exists() && !path.exists() {
            let _ = std::fs::rename(&backup, &path);
        }
        return Err(format!("commit offline-update ledger: {error}"));
    }
    let _ = std::fs::remove_file(backup);
    Ok(())
}

struct QueueLock(PathBuf);

impl Drop for QueueLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn lock(data: &Path) -> Option<QueueLock> {
    let folder = dir(data);
    std::fs::create_dir_all(&folder).ok()?;
    let path = lock_path(data);
    if let Ok(meta) = std::fs::metadata(&path) {
        let stale = meta
            .modified()
            .ok()
            .and_then(|modified| SystemTime::now().duration_since(modified).ok())
            .is_some_and(|age| age > Duration::from_secs(2 * 60 * 60));
        if stale {
            let _ = std::fs::remove_file(&path);
        }
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .ok()?;
    use std::io::Write;
    let _ = writeln!(file, "{}", std::process::id());
    Some(QueueLock(path))
}

fn record_installed_build(ledger: &mut Ledger, running: &crate::build_id::Build, at: u64, repository: &str) -> bool {
    if !running.reproducible() || running.commit.len() < 7 {
        return false;
    }
    let mut changed = false;
    for candidate in &mut ledger.candidates {
        if candidate.installed_at_ms.is_none()
            && candidate.state != "published"
            && valid(candidate, repository)
            && candidate.version == running.version
            && candidate.build_number == running.number
            && candidate
                .commit
                .get(..running.commit.len())
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case(&running.commit))
        {
            candidate.installed_at_ms = Some(at);
            candidate.detail =
                "The exact offline build started; waiting to reconnect to GitHub.".into();
            changed = true;
        }
    }
    changed
}

/// A successful UI conversation load confirms that the running candidate reached the app.
pub fn note_conversation_loaded(data: &Path) {
    if CONVERSATION_LOADED.swap(true, Ordering::AcqRel) {
        return;
    }
    let Ok(repository) = crate::update_source::require(data) else { return };
    let Some(_lock) = lock(data) else { return };
    let Ok(mut ledger) = read_ledger(data) else {
        return;
    };
    if record_installed_build(&mut ledger, &crate::build_id::Build::this(), now_ms(), &repository) {
        let _ = write_ledger(data, &ledger);
    }
}

pub fn status(data: &Path) -> Status {
    let Ok(repository) = crate::update_source::require(data) else { return Status::default() };
    let ledger = match read_ledger(data) {
        Ok(ledger) => ledger,
        Err(error) => {
            return Status {
                error: Some(error),
                ..Status::default()
            }
        }
    };
    let mut status = Status::default();
    for candidate in ledger.candidates {
        if !trusted_remote(&candidate.remote, &repository) {
            continue;
        }
        match candidate.state.as_str() {
            "pending" => status.pending += 1,
            "publishing" => status.publishing += 1,
            "published" => status.published += 1,
            "failed" => status.failed += 1,
            _ => status.failed += 1,
        }
        let detail = if candidate.state == "pending" && candidate.installed_at_ms.is_none() {
            "Built and staged locally; waiting for this build to start.".into()
        } else {
            candidate.detail
        };
        status.items.push(Item {
            commit: short(&candidate.commit),
            branch: candidate.publish_branch,
            state: candidate.state,
            detail,
            pr_url: candidate.pr_url.filter(|url| pull_url(url, &repository)),
        });
    }
    status
}

async fn output(program: &Path, repo: &Path, args: &[String]) -> Result<String, String> {
    let mut command = tokio::process::Command::new(program);
    command
        .current_dir(repo)
        .args(args)
        .env("GH_PROMPT_DISABLED", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .env("NO_COLOR", "1");
    let limits = one_shot::Limits { time: COMMAND_LIMIT, keep: one_shot::ANSWER, stop: None };
    let result = one_shot::run(command, None, limits)
        .await
        .map_err(|e| format!("couldn't start {}: {e}", program.display()))?;
    if result.success() {
        return Ok(result.stdout.text().trim().to_string());
    }
    match result.end {
        End::Exited(_) => {
            let (stderr, stdout) = (result.stderr.text(), result.stdout.text());
            Err(bounded(if stderr.trim().is_empty() { &stdout } else { &stderr }))
        }
        End::TooMuch => Err(format!("{} printed far too much", program.display())),
        End::OutOfTime | End::Stopped => Err(format!("{} timed out", program.display())),
    }
}

fn tool(name: &str) -> PathBuf {
    crate::bridge::find_tool(name).unwrap_or_else(|| PathBuf::from(name))
}

async fn git(repo: &Path, args: &[&str]) -> Result<String, String> {
    output(
        &tool("git"),
        repo,
        &args
            .iter()
            .map(|arg| (*arg).to_string())
            .collect::<Vec<_>>(),
    )
    .await
}

enum PublishError {
    Waiting(String),
    Failed(String),
}

impl PublishError {
    fn failed(error: impl Into<String>) -> Self {
        Self::Failed(error.into())
    }
}

async fn publish(data: &Path, candidate: &Candidate, repository: &str) -> Result<String, PublishError> {
    if !valid(candidate, repository) {
        return Err(PublishError::failed("candidate metadata failed validation"));
    }
    let repo = std::fs::canonicalize(&candidate.repo)
        .map_err(|e| PublishError::failed(format!("source checkout is unavailable: {e}")))?;
    if !repo.join(".git").exists() {
        return Err(PublishError::failed("source path is not a Git worktree"));
    }
    let actual_remote = git(&repo, &["remote", "get-url", "origin"])
        .await
        .map_err(PublishError::failed)?;
    let push_remote = git(&repo, &["remote", "get-url", "--push", "--all", "origin"])
        .await
        .map_err(PublishError::failed)?;
    if actual_remote != candidate.remote || !trusted_remote(&actual_remote, repository) || !trusted_remote(&push_remote, repository) {
        return Err(PublishError::failed(
            "the source checkout's GitHub origin changed after the offline build",
        ));
    }
    let commit_object = format!("{}^{{commit}}", candidate.commit);
    git(&repo, &["cat-file", "-e", &commit_object])
        .await
        .map_err(PublishError::failed)?;
    git(
        &repo,
        &[
            "merge-base",
            "--is-ancestor",
            &candidate.base_commit,
            &candidate.commit,
        ],
    )
    .await
    .map_err(PublishError::failed)?;
    // The offline queue survives disconnects and account switches. Recheck ownership
    // only when there is a real candidate to publish, before any network write.
    crate::update_source::ensure_current(data, repository).map_err(PublishError::Waiting)?;
    crate::update_source::verify(data, repository).await.map_err(PublishError::Waiting)?;
    crate::update_source::ensure_current(data, repository).map_err(PublishError::Waiting)?;
    git(
        &repo,
        &["-c", "http.followRedirects=false", "ls-remote", "--exit-code", "origin", "refs/heads/main"],
    )
    .await
    .map_err(PublishError::Waiting)?;
    let refspec = format!(
        "{}:refs/heads/{}",
        candidate.commit, candidate.publish_branch
    );
    crate::update_source::ensure_current(data, repository).map_err(PublishError::Waiting)?;
    git(&repo, &["-c", "http.followRedirects=false", "push", "--porcelain", "origin", &refspec])
        .await
        .map_err(PublishError::failed)?;

    let gh = crate::bridge::find_tool("gh").ok_or_else(|| {
        PublishError::failed(
            "GitHub CLI is not installed; the branch is pushed and PR creation will retry",
        )
    })?;
    let view = vec![
        "pr".into(),
        "view".into(),
        candidate.publish_branch.clone(),
        "--repo".into(),
        format!("github.com/{repository}"),
        "--json".into(),
        "url".into(),
        "--jq".into(),
        ".url".into(),
    ];
    if let Ok(url) = output(&gh, &repo, &view).await {
        if pull_url(&url, repository) {
            return Ok(url);
        }
    }
    let body = format!(
        "Offline local-AI update candidate.\n\n- Source commit: `{}`\n- Offline base: `{}`\n- Local checks: {}\n- Local build: Consilium {} #{}\n\nThe candidate was built and installed locally while disconnected. It still requires normal GitHub CI and independent review before merging to `main`.",
        candidate.commit,
        candidate.base_commit,
        candidate.checks.iter().map(|check| check.name.as_str()).collect::<Vec<_>>().join(", "),
        candidate.version,
        candidate.build_number,
    );
    let create = vec![
        "pr".into(),
        "create".into(),
        "--repo".into(),
        format!("github.com/{repository}"),
        "--base".into(),
        "main".into(),
        "--head".into(),
        candidate.publish_branch.clone(),
        "--title".into(),
        candidate.title.clone(),
        "--body".into(),
        body,
    ];
    crate::update_source::ensure_current(data, repository).map_err(PublishError::Waiting)?;
    let url = output(&gh, &repo, &create)
        .await
        .map_err(PublishError::failed)?;
    let url = url
        .lines()
        .find(|line| pull_url(line, repository))
        .ok_or_else(|| PublishError::failed("GitHub accepted the branch but returned no PR URL"))?;
    Ok(url.to_string())
}

fn tell(engine: &Arc<crate::engine::Engine>, text: &str) {
    if let Some(conversation) = engine
        .store
        .list()
        .into_iter()
        .find(|item| !crate::peer_sync::is_mirror(&item.id))
    {
        let _ = engine.note(&conversation.id, text);
    }
}

fn retry_due(candidate: &Candidate, now: u64) -> bool {
    candidate.installed_at_ms.is_some()
        && matches!(
            candidate.state.as_str(),
            "pending" | "publishing" | "failed"
        )
        && candidate
            .last_attempt_ms
            .is_none_or(|at| now.saturating_sub(at) >= RETRY_AFTER_MS)
}

fn begin_publish(data: &Path, repository: &str) -> Option<Candidate> {
    if !CONVERSATION_LOADED.load(Ordering::Acquire) {
        return None;
    }
    let _lock = lock(data)?;
    let mut ledger = read_ledger(data).ok()?;
    let now = now_ms();
    let mut changed = record_installed_build(&mut ledger, &crate::build_id::Build::this(), now, repository);
    let mut attempt = None;
    for candidate in &mut ledger.candidates {
        if !trusted_remote(&candidate.remote, repository) || !retry_due(candidate, now) {
            continue;
        }
        changed = true;
        candidate.last_attempt_ms = Some(now);
        if !valid(candidate, repository) {
            candidate.state = "failed".into();
            candidate.detail = "Candidate metadata failed validation; it was not pushed.".into();
            continue;
        }
        candidate.state = "publishing".into();
        candidate.detail = "Checking GitHub and publishing the immutable candidate branch.".into();
        attempt = Some(candidate.clone());
        // Only one candidate per pass since they share connectivity and authentication.
        break;
    }
    if changed {
        write_ledger(data, &ledger).ok()?;
    }
    attempt
}

fn finish_publish(
    data: &Path,
    attempt: &Candidate,
    result: Result<String, PublishError>,
) -> Option<String> {
    let _lock = lock(data)?;
    let mut ledger = read_ledger(data).ok()?;
    let candidate = ledger.candidates.iter_mut().find(|candidate| {
        candidate.commit == attempt.commit
            && candidate.remote == attempt.remote
            && candidate.publish_branch == attempt.publish_branch
            && candidate.state == "publishing"
            && candidate.last_attempt_ms == attempt.last_attempt_ms
    })?;
    let url = match result {
        Ok(url) => {
            candidate.state = "published".into();
            candidate.detail =
                "Pushed after reconnection; awaiting GitHub CI and council review before main."
                    .into();
            candidate.pr_url = Some(url.clone());
            Some(url)
        }
        Err(PublishError::Waiting(error)) => {
            candidate.state = "pending".into();
            candidate.detail = format!(
                "Built and installed locally; GitHub is unavailable, so publication remains queued: {}",
                bounded(&error)
            );
            None
        }
        Err(PublishError::Failed(error)) => {
            candidate.state = "failed".into();
            candidate.detail = format!("Publish is queued for retry: {}", bounded(&error));
            None
        }
    };
    write_ledger(data, &ledger).ok()?;
    url
}

async fn process(engine: &Arc<crate::engine::Engine>, data: &Path) {
    let Ok(repository) = crate::update_source::require(data) else { return };
    let Some(attempt) = begin_publish(data, &repository) else {
        return;
    };
    // Keep the crash-recoverable ledger unlocked across network calls. If GitHub creates
    // the PR before the process exits, the next attempt finds it by the same branch.
    let result = publish(data, &attempt, &repository).await;
    if let Some(url) = finish_publish(data, &attempt, result) {
        tell(engine, &format!(
            "Offline update {} reconnected with PR {url}. Its exact commit was pushed to `{}`; GitHub CI and independent review still gate `main`.",
            short(&attempt.commit), attempt.publish_branch
        ));
    }
}

pub fn start(engine: Arc<crate::engine::Engine>, data: PathBuf) {
    engine.clone().spawn_task(Box::pin(async move {
        tokio::time::sleep(Duration::from_secs(10)).await;
        loop {
            process(&engine, &data).await;
            tokio::time::sleep(CHECK_EVERY).await;
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate() -> Candidate {
        Candidate {
            schema: 1,
            id: "a".repeat(12),
            repo: PathBuf::from(if cfg!(windows) {
                r"C:\work\consilium"
            } else {
                "/work/consilium"
            }),
            remote: "https://github.com/alice/app.git".into(),
            commit: "a".repeat(40),
            base_commit: "b".repeat(40),
            local_branch: "ai/local/work".into(),
            publish_branch: "ai/offline/laptop/20261213t120000-aaaaaaaaaaaa".into(),
            target_branch: "main".into(),
            title: "Offline update".into(),
            version: "0.3.77".into(),
            build_number: 900,
            queued_at_ms: 1,
            checks: vec!["secrets", "parity", "tests"]
                .into_iter()
                .map(|name| Check {
                    name: name.into(),
                    ok: true,
                })
                .collect(),
            state: "pending".into(),
            detail: "waiting".into(),
            last_attempt_ms: None,
            pr_url: None,
            installed_at_ms: None,
        }
    }

    #[test]
    fn candidate_validation_fails_closed_before_any_git_or_github_command() {
        assert!(!valid(&candidate(), "other/app"));
        assert!(trusted_remote("git@github.com:ALICE/app.git", "alice/app")); // consilium-allow-secret-scan (test GitHub SSH remote)
        assert!(!trusted_remote("https://github.com/alice/app.git\nhttps://github.com/other/app.git", "alice/app"));
        assert!(!pull_url("https://github.com/other/app/pull/1", "alice/app"));
        assert!(!pull_url("https://github.com/alice/app/pull/1/../../", "alice/app"));
        let valid = |c: &Candidate| super::valid(c, "alice/app");
        assert!(valid(&candidate()));
        assert!(!valid(&Candidate {
            remote: "https://example.com/repo".into(),
            ..candidate()
        }));
        assert!(!valid(&Candidate {
            commit: "short".into(),
            ..candidate()
        }));
        assert!(!valid(&Candidate {
            target_branch: "release".into(),
            ..candidate()
        }));
        assert!(!valid(&Candidate {
            publish_branch: "main".into(),
            ..candidate()
        }));
        assert!(!valid(&Candidate {
            publish_branch: "ai/offline/pc/../main".into(),
            ..candidate()
        }));
        assert!(!valid(&Candidate {
            title: "bad\nbody".into(),
            ..candidate()
        }));
    }

    #[test]
    fn status_keeps_pending_and_published_candidates_visible() {
        let root = std::env::temp_dir().join(format!(
            "consilium-offline-update-status-{}",
            uuid::Uuid::new_v4()
        ));
        let mut first = candidate();
        let mut second = candidate();
        second.commit = "c".repeat(40);
        second.publish_branch = "ai/offline/laptop/20261213t120001-cccccccccccc".into();
        second.state = "published".into();
        second.pr_url = Some("https://github.com/alice/app/pull/1".into());
        write_ledger(
            &root,
            &Ledger {
                version: 1,
                candidates: vec![first.clone(), second],
            },
        )
        .unwrap();
        assert!(status(&root).items.is_empty());
        std::fs::write(root.join("update-source.json"), r#"{"repository":"other/app"}"#).unwrap();
        assert!(status(&root).items.is_empty());
        std::fs::write(root.join("update-source.json"), r#"{"repository":"alice/app"}"#).unwrap();
        let found = status(&root);
        assert_eq!((found.pending, found.published, found.failed), (1, 1, 0));
        assert_eq!(found.items[0].commit, "aaaaaaaaaaaa");
        assert_eq!(
            found.items[1].pr_url.as_deref(),
            Some("https://github.com/alice/app/pull/1")
        );
        first.state = "failed".into();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn exact_running_build_unlocks_publish_across_a_restart() {
        let root = std::env::temp_dir().join(format!(
            "consilium-offline-update-install-{}",
            uuid::Uuid::new_v4()
        ));
        let mut ledger = Ledger {
            version: LEDGER_VERSION,
            candidates: vec![candidate()],
        };
        let mut running = crate::build_id::Build {
            version: "0.3.77".into(),
            number: 900,
            commit: "bbbbbbbbbbbb".into(),
        };
        assert!(!retry_due(&ledger.candidates[0], 5));
        assert!(!record_installed_build(&mut ledger, &running, 5, "alice/app"));
        running.commit = "aaaaaaaaaaaa+dirty".into();
        assert!(!record_installed_build(&mut ledger, &running, 5, "alice/app"));
        running.commit = "aaaaaaaaaaaa".into();
        assert!(!record_installed_build(&mut ledger, &running, 5, "other/app"));
        assert!(record_installed_build(&mut ledger, &running, 5, "alice/app"));
        write_ledger(&root, &ledger).unwrap();

        let mut loaded = read_ledger(&root).unwrap();
        running.number -= 1;
        assert!(!record_installed_build(&mut loaded, &running, 10, "alice/app"));
        assert_eq!(loaded.candidates[0].installed_at_ms, Some(5));
        assert!(retry_due(&loaded.candidates[0], 10));
        std::fs::remove_dir_all(root).unwrap();
    }
}
