//! GitHub checks for the projects being worked on, read with the GitHub CLI (`gh`) so the AIs
//! don't have to keep running `gh run list` themselves.
//!
//! One background watcher checks each active project's default branch about once a minute. The
//! title bar shows the result as a green, red or amber light, every AI's prompt carries the last
//! result, and a Consilium note goes into the conversation when the newest commit's checks finish
//! (passed or failed), so a failure is noticed straight away.

#[path = "ci_draft.rs"]
pub(crate) mod draft;

use crate::one_shot::{self, End, Keep, Limits};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// A project's checks are read from GitHub at most this often.
const REFRESH_EVERY: Duration = Duration::from_secs(60);
const GH_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CiStatus {
    /// Folder name of the project.
    pub project: String,
    pub path: String,
    pub branch: String,
    /// Short ID of the newest commit that has checks.
    pub commit: Option<String>,
    /// "pass", "fail", "running", "none" (no checks on GitHub) or "error" (couldn't ask).
    pub state: String,
    /// Each workflow and job that failed, such as "CI › Rust core (windows-latest)".
    pub failed: Vec<String>,
    /// How many workflow runs belong to that commit.
    pub runs: usize,
    /// Page to open: the failing run, or the newest one.
    pub url: Option<String>,
    pub detail: Option<String>,
    /// When this was read, ms since the epoch.
    pub checked_at: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Run {
    database_id: u64,
    status: String,
    #[serde(default)]
    conclusion: Option<String>,
    head_sha: String,
    workflow_name: String,
    url: String,
}

static CACHE: Mutex<Option<HashMap<PathBuf, (Instant, CiStatus)>>> = Mutex::new(None);

fn gh() -> Option<PathBuf> {
    crate::bridge::find_tool("gh")
}

pub fn request_draft_installers(data: &Path, repository: &str) -> Result<Option<String>, String> {
    crate::update_source::ensure_current(data, repository)?;
    let program = gh().ok_or("Install and sign in to the GitHub CLI to build installers.")?;
    let output = run(&program, data, &[
        "workflow", "run", "release.yml", "--repo", &format!("github.com/{repository}"),
        "--ref", "main", "--raw-field", "draft_only=true",
    ])?;
    Ok(installer_run_url(repository, &output))
}

fn installer_run_url(repository: &str, output: &str) -> Option<String> {
    let prefix = format!("https://github.com/{repository}/actions/runs/");
    output.lines().map(str::trim).find_map(|line| {
        let id = line.strip_prefix(&prefix)?;
        (!id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit())).then(|| line.to_string())
    })
}

#[test]
fn draft_installer_links_are_scoped_to_the_selected_repository() {
    let url = "https://github.com/alice/app/actions/runs/123";
    assert_eq!(installer_run_url("alice/app", url).as_deref(), Some(url));
    assert_eq!(installer_run_url("other/app", url), None);
    assert_eq!(installer_run_url("alice/app", &format!("{url}/jobs")), None);
}

/// Runs a command in `dir` with a hard timeout, returning stdout when it succeeds.
fn run(program: &Path, dir: &Path, args: &[&str]) -> Result<String, String> {
    run_with_timeout(program, dir, args, GH_TIMEOUT)
}

/// Runs a command in `dir`, returning stdout when it succeeds. Never longer than `timeout`, and
/// never past `one_shot::ANSWER` of output.
pub(crate) fn run_with_timeout(program: &Path, dir: &Path, args: &[&str], timeout: Duration) -> Result<String, String> {
    capped_run_with_timeout(program, dir, args, timeout, one_shot::ANSWER)
}

/// `run_with_timeout` for a program that should say little: past `keep` it is stopped.
pub(crate) fn capped_run_with_timeout(program: &Path, dir: &Path, args: &[&str], timeout: Duration, keep: Keep) -> Result<String, String> {
    let mut command = Command::new(program);
    command
        .current_dir(dir)
        .args(args)
        .env("GH_PROMPT_DISABLED", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .env("NO_COLOR", "1");
    let out = one_shot::run_blocking(command, Limits { time: timeout, keep, stop: None }).map_err(|e| e.to_string())?;
    match out.end {
        End::Exited(status) if status.success() => Ok(out.stdout.text()),
        End::Exited(_) => Err(out.stderr.text().lines().next().unwrap_or("gh failed").trim().chars().take(160).collect()),
        End::TooMuch => Err("the answer was far too large".into()),
        End::OutOfTime | End::Stopped => Err("GitHub didn't answer in time".into()),
    }
}

const GH_MISSING: &str = "The GitHub CLI (gh) is not installed. Install it, run gh auth login for github.com and try again.";
const GH_SIGNED_OUT: &str = "The GitHub CLI is not signed in to github.com. Run gh auth login for github.com and try again.";
const GH_UNREACHABLE: &str = "Could not reach GitHub. Check this computer's connection and try again.";
const GH_LIMITED: &str = "GitHub is limiting requests from this account right now. Try again in a few minutes.";
const GH_REFUSED: &str = "GitHub could not complete the request. Try again; if it keeps failing, run gh auth status to check the sign-in.";
const GH_SLOW: &str = "GitHub did not answer within 20 seconds. This computer or its connection may be busy; try again shortly. The sign-in was not checked.";

/// Why `gh` exited with an error, from its exit code and what it printed. The text it printed is
/// only matched, never shown, so nothing from it can reach the window or a conversation.
/// `gh` exits with 4 when a command needs a sign-in it doesn't have.
fn gh_failure(code: Option<i32>, stderr: &str) -> &'static str {
    let said = stderr.to_ascii_lowercase();
    let says = |needles: &[&str]| needles.iter().any(|needle| said.contains(needle));
    if code == Some(4) || says(&["gh auth login", "bad credentials", "http 401"]) {
        GH_SIGNED_OUT
    } else if says(&["rate limit"]) {
        GH_LIMITED
    } else if says(&["error connecting", "internet connection", "dial tcp", "no such host", "tls handshake", "i/o timeout", "connection refused", "connection reset", "network is unreachable"]) {
        GH_UNREACHABLE
    } else {
        GH_REFUSED
    }
}

#[test]
fn a_failed_github_request_names_its_own_cause() {
    assert_eq!(gh_failure(Some(4), "To get started with GitHub CLI, please run:  gh auth login"), GH_SIGNED_OUT);
    assert_eq!(gh_failure(Some(1), "gh: Bad credentials (HTTP 401)"), GH_SIGNED_OUT);
    assert_eq!(gh_failure(Some(1), "error connecting to api.github.com\ncheck your internet connection or https://githubstatus.com"), GH_UNREACHABLE);
    assert_eq!(gh_failure(Some(1), "Post \"https://api.github.com/graphql\": dial tcp: lookup api.github.com: no such host"), GH_UNREACHABLE);
    assert_eq!(gh_failure(Some(1), "gh: API rate limit exceeded for user ID 1. (HTTP 403)"), GH_LIMITED);
    assert_eq!(gh_failure(Some(1), "gh: Something went wrong (HTTP 502)"), GH_REFUSED);
    assert_eq!(gh_failure(None, ""), GH_REFUSED);
    assert!(GH_SLOW.contains(&format!("{} seconds", GH_TIMEOUT.as_secs())));
    // Only a missing sign-in sends the reader to gh auth login.
    for other in [GH_UNREACHABLE, GH_LIMITED, GH_REFUSED, GH_SLOW] {
        assert!(!other.contains("gh auth login"), "{other}");
    }
}

pub(crate) async fn github_output(data: &Path, args: &[&str]) -> Result<String, String> {
    let gh = gh().ok_or(GH_MISSING)?;
    let mut command = tokio::process::Command::new(&gh);
    command.current_dir(data).args(args).env("GH_PROMPT_DISABLED", "1");
    let output = one_shot::run(command, None, Limits { time: GH_TIMEOUT, keep: one_shot::ANSWER, stop: None })
        .await
        .map_err(|_| "Could not start the GitHub CLI.")?;
    match output.end {
        End::Exited(status) if status.success() => {}
        End::Exited(status) => return Err(gh_failure(status.code(), &output.stderr.text()).into()),
        End::TooMuch => return Err("GitHub returned an invalid response.".into()),
        End::OutOfTime | End::Stopped => return Err(GH_SLOW.into()),
    }
    String::from_utf8(output.stdout.into_bytes()).map_err(|_| "GitHub returned an invalid response.".into())
}

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    run(Path::new("git"), dir, args).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// The branch GitHub's checks are read for: the remote's default branch, else the current one.
fn branch_of(dir: &Path) -> String {
    git(dir, &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"])
        .and_then(|r| r.strip_prefix("origin/").map(str::to_string))
        .or_else(|| git(dir, &["rev-parse", "--abbrev-ref", "HEAD"]))
        .unwrap_or_else(|| "main".into())
}

fn has_github_remote(dir: &Path) -> bool {
    git(dir, &["remote", "get-url", "origin"]).is_some_and(|u| u.contains("github.com"))
}

/// Works out the overall state from the runs of one commit. A failure anywhere wins; then
/// anything still queued or running; then success. Runs GitHub cancelled because a newer push
/// replaced them don't count either way.
fn summarize(runs: &[&Run]) -> &'static str {
    const FAILED: [&str; 4] = ["failure", "timed_out", "startup_failure", "action_required"];
    if runs.iter().any(|r| r.conclusion.as_deref().is_some_and(|c| FAILED.contains(&c))) {
        "fail"
    } else if runs.iter().any(|r| r.status != "completed") {
        "running"
    } else if runs.iter().any(|r| r.conclusion.as_deref() == Some("success")) {
        "pass"
    } else {
        "none"
    }
}

/// The proposal watcher needs exact identity and a settled result. A short SHA from
/// the status light, a cancelled workflow or a failed runner startup cannot authorize work.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum PushResult { Waiting, Failed, Passed, Inconclusive }

fn push_result(runs: &[Run], base: &str) -> PushResult {
    if runs.len() >= 100 || runs.iter().any(|r| r.head_sha != base) {
        return PushResult::Inconclusive;
    }
    if runs.is_empty() || runs.iter().any(|r| r.status != "completed") {
        return PushResult::Waiting;
    }
    if runs.iter().any(|r| !matches!(r.conclusion.as_deref(), Some("success" | "failure" | "skipped" | "neutral"))) {
        return PushResult::Inconclusive;
    }
    if runs.iter().any(|r| r.conclusion.as_deref() == Some("failure")) {
        PushResult::Failed
    } else if runs.iter().any(|r| r.conclusion.as_deref() == Some("success")) {
        PushResult::Passed
    } else {
        PushResult::Inconclusive
    }
}

pub(crate) async fn watched_push(data: &Path, slug: &str, base: &str) -> Result<PushResult, String> {
    let answer = github_output(data, &[
        "run", "list", "--repo", &format!("github.com/{slug}"), "--commit", base,
        "--event", "push", "--limit", "100", "--json", "databaseId,status,conclusion,headSha,workflowName,url",
    ]).await?;
    let runs: Vec<Run> = serde_json::from_str(&answer).map_err(|_| "GitHub returned unreadable checks.")?;
    Ok(push_result(&runs, base))
}

/// Picks the newest commit with checks worth reporting: its runs, newest first. A commit whose
/// runs were all cancelled (replaced by a newer push) is skipped.
fn newest_commit(runs: &[Run]) -> Vec<&Run> {
    let mut order: Vec<&str> = Vec::new();
    for r in runs {
        if !order.contains(&r.head_sha.as_str()) {
            order.push(&r.head_sha);
        }
    }
    for sha in order {
        let these: Vec<&Run> = runs.iter().filter(|r| r.head_sha == sha).collect();
        let all_cancelled = these.iter().all(|r| r.conclusion.as_deref() == Some("cancelled"));
        if !all_cancelled {
            return these;
        }
    }
    Vec::new()
}

fn now_ms() -> u64 {
    crate::store::now_ms()
}

/// Reads the checks for one project from GitHub, ignoring the cache.
fn fetch(dir: &Path) -> CiStatus {
    let project = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let branch = branch_of(dir);
    let mut status = CiStatus {
        project,
        path: dir.display().to_string(),
        branch: branch.clone(),
        commit: None,
        state: "error".into(),
        failed: Vec::new(),
        runs: 0,
        url: None,
        detail: None,
        checked_at: now_ms(),
    };
    let Some(gh) = gh() else {
        status.detail = Some("The GitHub CLI (gh) isn't installed".into());
        return status;
    };
    let json = match run(
        &gh,
        dir,
        &["run", "list", "--branch", &branch, "--limit", "20", "--json",
          "databaseId,status,conclusion,headSha,workflowName,url"],
    ) {
        Ok(j) => j,
        Err(e) => {
            status.detail = Some(e);
            return status;
        }
    };
    let all: Vec<Run> = match serde_json::from_str(&json) {
        Ok(r) => r,
        Err(e) => {
            status.detail = Some(format!("Unexpected answer from gh: {e}"));
            return status;
        }
    };
    let runs = newest_commit(&all);
    apply_run_summary(&mut status, &runs);
    if status.state == "fail" {
        for r in runs.iter().filter(|r| summarize(&[r]) == "fail") {
            let id = r.database_id.to_string();
            let jobs = run(&gh, dir, &["run", "view", &id, "--json", "jobs", "-q",
                r#".jobs[] | select(.conclusion=="failure" or .conclusion=="timed_out") | .name"#]);
            let names: Vec<String> = jobs
                .ok()
                .map(|j| j.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect())
                .unwrap_or_default();
            if names.is_empty() {
                status.failed.push(r.workflow_name.clone());
            } else {
                status.failed.extend(names.into_iter().map(|n| format!("{} › {n}", r.workflow_name)));
            }
        }
    }
    status
}

fn apply_run_summary(status: &mut CiStatus, runs: &[&Run]) {
    status.state = summarize(runs).into();
    status.runs = runs.len();
    status.commit = runs.first().map(|run| run.head_sha.chars().take(7).collect());
    status.url = runs.iter().find(|run| summarize(&[run]) == "fail")
        .or(runs.first()).map(|run| run.url.clone());
}

pub async fn github_project_status(data: &Path, github: &str, branch: &str) -> Result<CiStatus, String> {
    if !crate::project_tree::valid_slug(github) {
        return Err("Invalid GitHub repository name.".into());
    }
    let mut status = CiStatus {
        project: github.into(),
        path: format!("https://github.com/{github}"),
        branch: branch.into(),
        commit: None,
        state: "error".into(),
        failed: Vec::new(),
        runs: 0,
        url: None,
        detail: None,
        checked_at: now_ms(),
    };
    let branch_arg = format!("--branch={branch}");
    let json = github_output(data, &[
        "run", "list", "--repo", &format!("github.com/{github}"), &branch_arg,
        "--limit", "20", "--json", "databaseId,status,conclusion,headSha,workflowName,url",
    ]).await;
    match json.and_then(|answer| serde_json::from_str::<Vec<Run>>(&answer).map_err(|e| e.to_string())) {
        Ok(all) => {
            let runs = newest_commit(&all);
            apply_run_summary(&mut status, &runs);
            status.failed.extend(runs.iter().filter(|run| summarize(&[run]) == "fail").map(|run| run.workflow_name.clone()));
        }
        Err(detail) => status.detail = Some(detail),
    }
    Ok(status)
}

/// The project's checks, read from GitHub if the last read is older than a minute.
pub fn check(dir: &Path) -> CiStatus {
    if let Some((at, s)) = CACHE.lock().unwrap().as_ref().and_then(|c| c.get(dir)).cloned() {
        if at.elapsed() < REFRESH_EVERY {
            return s;
        }
    }
    let fresh = fetch(dir);
    CACHE
        .lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .insert(dir.to_path_buf(), (Instant::now(), fresh.clone()));
    fresh
}

/// The cached checks for projects in `workspace`, without asking GitHub.
pub(crate) fn cached_in(workspace: &Path) -> Vec<CiStatus> {
    let mut out: Vec<CiStatus> = CACHE
        .lock()
        .unwrap()
        .as_ref()
        .map(|c| {
            c.iter()
                .filter(|(p, _)| p.starts_with(workspace))
                .map(|(_, (_, s))| s.clone())
                .collect()
        })
        .unwrap_or_default();
    out.sort_by(|a, b| a.project.cmp(&b.project));
    out
}

fn same_commit(expected: &str, actual: &str) -> bool {
    let expected = expected.to_ascii_lowercase();
    let actual = actual.to_ascii_lowercase();
    expected == actual
        || (expected.len() >= 7
            && actual.len() >= 7
            && (expected.starts_with(&actual) || actual.starts_with(&expected)))
}

/// Whether `commit` is the default-branch commit whose checks the watcher is currently following.
/// A PR head, superseded or completed commit, or commit with no checks cannot produce a future
/// watcher event and must not be allowed to put an agent to sleep.
pub fn tracks_commit(workspace: &Path, commit: &str) -> bool {
    cached_in(workspace).into_iter().any(|status| {
        status.state == "running"
            && status.commit.as_deref().is_some_and(|tracked| same_commit(tracked, commit))
    })
}

/// Checks for each active project with a GitHub remote in `workspace`.
pub fn for_workspace(workspace: &Path) -> Vec<CiStatus> {
    crate::projects::active(workspace)
        .into_iter()
        .map(|p| PathBuf::from(p.path))
        .filter(|p| has_github_remote(p))
        .map(|p| check(&p))
        .collect()
}

fn ago(ms: u64) -> String {
    let s = ms / 1000;
    if s < 90 { format!("{s} s ago") } else { format!("{} min ago", s / 60) }
}

/// The project chooser reads checks for any GitHub project it lists, not only active ones. Those
/// reads live in their own cache so browsing doesn't add projects to the AIs' prompt or to the
/// watcher's notes.
static LOOKUP: Mutex<Option<HashMap<PathBuf, (Instant, CiStatus)>>> = Mutex::new(None);
const LOOKUP_EVERY: Duration = Duration::from_secs(120);
/// At most this many projects per request, so one wide folder can't start dozens of `gh` calls.
pub const LOOKUP_MAX: usize = 24;

fn fresh_in(cache: &Mutex<Option<HashMap<PathBuf, (Instant, CiStatus)>>>, dir: &Path, max: Duration) -> Option<CiStatus> {
    cache
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|c| c.get(dir))
        .filter(|(at, _)| at.elapsed() < max)
        .map(|(_, s)| s.clone())
}

/// Checks for project folders the update menu's chooser shows. Folders outside `workspace` or
/// without a GitHub `origin` are skipped. Uses the watcher's reading when it is fresh; otherwise
/// asks GitHub, several projects at once.
pub fn for_paths(workspace: &Path, paths: &[String]) -> Vec<CiStatus> {
    let Ok(root) = workspace.canonicalize() else { return Vec::new() };
    // (path as the chooser sent it, real folder): answers carry the chooser's path back.
    let mut dirs: Vec<(&String, PathBuf)> = Vec::new();
    for p in paths {
        let Ok(dir) = Path::new(p).canonicalize() else { continue };
        if dir.starts_with(&root) && dir.is_dir() && !dirs.iter().any(|(_, d)| *d == dir) {
            dirs.push((p, dir));
        }
        if dirs.len() == LOOKUP_MAX {
            break;
        }
    }
    std::thread::scope(|scope| {
        let jobs: Vec<_> = dirs
            .iter()
            .map(|(asked, dir)| {
                scope.spawn(move || {
                    let found = fresh_in(&CACHE, dir, REFRESH_EVERY).or_else(|| fresh_in(&LOOKUP, dir, LOOKUP_EVERY));
                    let mut s = match found {
                        Some(s) => s,
                        None if !has_github_remote(dir) => return None,
                        None => {
                            let s = fetch(dir);
                            LOOKUP.lock().unwrap().get_or_insert_with(HashMap::new).insert(dir.clone(), (Instant::now(), s.clone()));
                            s
                        }
                    };
                    s.path = (*asked).clone();
                    Some(s)
                })
            })
            .collect();
        jobs.into_iter().filter_map(|j| j.join().ok().flatten()).collect()
    })
}

/// One line per project for the AIs' prompt, from the cache only. Empty when nothing is known.
pub fn for_prompt(workspace: &Path) -> String {
    let list = cached_in(workspace);
    if list.is_empty() {
        return String::new();
    }
    let now = now_ms();
    let mut out = String::from(
        "\n\nGitHub checks (Consilium reads these every minute and posts a note when they finish; \
you don't need to poll `gh run list` yourself, only to look at a failure's details):",
    );
    for s in list {
        let what = match s.state.as_str() {
            "pass" => "passing".to_string(),
            "running" => "still running".to_string(),
            "fail" => format!("FAILING: {}", s.failed.join(", ")),
            "none" => "no checks found".to_string(),
            _ => format!("unknown ({})", s.detail.as_deref().unwrap_or("couldn't ask GitHub")),
        };
        out.push_str(&format!(
            "\n- {} {}{}: {what}{} (checked {})",
            s.project,
            s.branch,
            s.commit.as_deref().map(|c| format!(" @{c}")).unwrap_or_default(),
            if s.state == "fail" { s.url.as_deref().map(|u| format!(", {u}")).unwrap_or_default() } else { String::new() },
            ago(now.saturating_sub(s.checked_at)),
        ));
    }
    out
}

/// What the council is asked when a commit's checks fail.
pub const FIX_ASK: &str = "Council: please fix this. Agree among yourselves who takes it (claim it \
with a TASK: line so the others don't duplicate it), read the failing job's log with \
`gh run view <id> --log-failed`, fix the cause or a flaky test, run the tests, commit and push to \
main. Everyone else: only review, and don't push while the fix is in progress.";

/// The note posted when a commit's checks finish, or None if there's nothing new to say.
/// `last` is the (commit, state) last announced for this project.
pub fn transition_note(last: Option<&(String, String)>, s: &CiStatus) -> Option<String> {
    let commit = s.commit.clone()?;
    if s.state != "pass" && s.state != "fail" {
        return None;
    }
    if last.is_some_and(|(c, st)| *c == commit && *st == s.state) {
        return None;
    }
    let was_failing = last.is_some_and(|(_, st)| st == "fail");
    Some(match s.state.as_str() {
        "fail" => format!(
            "GitHub checks failed for {} {} @{commit}: {}. {}",
            s.project,
            s.branch,
            if s.failed.is_empty() { "see the run".into() } else { s.failed.join(", ") },
            s.url.as_deref().unwrap_or("")
        )
        .trim_end()
        .to_string(),
        _ if was_failing => format!("GitHub checks pass again for {} {} @{commit}.", s.project, s.branch),
        _ => format!("GitHub checks passed for {} {} @{commit} ({} workflow{}).", s.project, s.branch, s.runs, if s.runs == 1 { "" } else { "s" }),
    })
}

/// A review-first failure never starts an unsolicited council turn, even if the
/// revision is malformed. Explicit CI waiters still receive their terminal event.
fn response(s: &CiStatus, note: String, first_chat: bool, review: bool) -> (String, bool) {
    if s.state == "fail" && review {
        let text = match draft::plan(s) {
            Some(plan) => format!("GitHub checks failed. Local fix draft: {}. Open the project in Control Room → Proposed updates → New proposal to review it. Wait for approval before making changes.", plan.title),
            None => "GitHub checks failed. No fix was requested because the commit could not be verified.".into(),
        };
        (text, false)
    } else if s.state == "fail" && first_chat {
        (format!("{note}\n\n{FIX_ASK}"), true)
    } else {
        (note, false)
    }
}

/// Background watcher: once a minute, checks the projects of every conversation used in the last
/// day and posts a note in each of them when a commit's checks finish. Nothing is posted for the
/// state found on the first pass after Consilium starts, so a restart doesn't repeat old news.
pub async fn watch(engine: std::sync::Arc<crate::engine::Engine>) {
    const RECENT_MS: u64 = 24 * 60 * 60 * 1000;
    let mut announced: HashMap<PathBuf, (String, String)> = HashMap::new();
    let mut first = true;
    loop {
        let e = engine.clone();
        let snapshot = announced.clone();
        let quiet = first;
        let result = tauri::async_runtime::spawn_blocking(move || {
            let now = now_ms();
            if let Ok(expired) = crate::waiting::take_expired(e.store.dir(), now) {
                for (conversation, waiters) in expired {
                    let _ = e.note_wait_expired(&conversation, waiters);
                }
            }
            let default_ws = e.config.get().default_workspace;
            let review = crate::features::is_on(&e.data, crate::update_proposal::SWITCH);
            let mut refresh_drafts = false;
            // Workspace → conversations using it.
            let mut by_ws: HashMap<PathBuf, Vec<String>> = HashMap::new();
            for m in e.store.list() {
                if now.saturating_sub(m.updated) > RECENT_MS {
                    continue;
                }
                if let Some(w) = m.workspace.clone().or_else(|| default_ws.clone()).filter(|w| !w.is_empty()) {
                    by_ws.entry(PathBuf::from(w)).or_default().push(m.id);
                }
            }
            let mut updates: Vec<(PathBuf, (String, String))> = Vec::new();
            for (ws, convs) in by_ws {
                if !ws.is_dir() {
                    continue;
                }
                for s in for_workspace(&ws) {
                    let key = PathBuf::from(&s.path);
                    if review && (s.state == "fail" || snapshot.get(&key).is_some_and(|(_, state)| state == "fail")) {
                        refresh_drafts = true;
                    }
                    let Some(commit) = s.commit.clone() else { continue };
                    if s.state != "pass" && s.state != "fail" {
                        continue;
                    }
                    let changed = (!quiet).then(|| transition_note(snapshot.get(&key), &s)).flatten();
                    for (i, c) in convs.iter().enumerate() {
                        let waiting = !crate::waiting::ci_waiters(e.store.dir(), c, &commit).is_empty();
                        // A wait can be recorded after this terminal state was announced, or the
                        // state can finish while Consilium is closed. In either case synthesize
                        // the same terminal note for that waiter instead of waiting for a new CI
                        // transition that will never come.
                        let Some(note) = changed
                            .clone()
                            .or_else(|| waiting.then(|| transition_note(None, &s).expect("terminal CI state has a note")))
                        else {
                            continue;
                        };
                        let announce = changed.is_some();
                        let (text, ask_council) = response(&s, note, announce && i == 0, review);
                        let _ = e.note_ci(c, &text, &commit, announce, ask_council);
                    }
                    updates.push((key, (commit, s.state.clone())));
                }
            }
            if refresh_drafts {
                e.ui.signal(crate::update_proposal::CHANGED, &serde_json::json!({}));
            }
            updates
        })
        .await;
        if let Ok(updates) = result {
            announced.extend(updates);
        }
        first = false;
        tokio::time::sleep(REFRESH_EVERY).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(sha: &str, status: &str, conclusion: Option<&str>) -> Run {
        Run {
            database_id: 1,
            status: status.into(),
            conclusion: conclusion.map(str::to_string),
            head_sha: sha.into(),
            workflow_name: "CI".into(),
            url: "u".into(),
        }
    }

    #[test]
    fn a_watched_push_requires_an_exact_settled_failure() {
        use PushResult::*;
        let base = "e".repeat(40);
        let failed = r(&base, "completed", Some("failure"));
        let passed = r(&base, "completed", Some("success"));
        assert_eq!(push_result(&[], &base), Waiting);
        assert_eq!(push_result(&[passed.clone(), failed.clone()], &base), Failed);
        assert_eq!(push_result(&[passed], &base), Passed);
        assert_eq!(push_result(&[failed.clone(), r(&base, "queued", None)], &base), Waiting);
        for other in ["cancelled", "timed_out", "action_required", "startup_failure", "unknown"] {
            assert_eq!(push_result(&[failed.clone(), r(&base, "completed", Some(other))], &base), Inconclusive);
        }
        assert_eq!(push_result(&[failed.clone(), r(&base[..7], "completed", Some("failure"))], &base), Inconclusive);
        assert_eq!(push_result(&vec![failed; 100], &base), Inconclusive);
    }

    #[test]
    fn a_failure_wins_then_running_then_pass() {
        let ok = r("a", "completed", Some("success"));
        let bad = r("a", "completed", Some("failure"));
        let going = r("a", "in_progress", None);
        assert_eq!(summarize(&[&ok, &bad, &going]), "fail");
        assert_eq!(summarize(&[&ok, &going]), "running");
        assert_eq!(summarize(&[&ok]), "pass");
        assert_eq!(summarize(&[]), "none");
    }

    #[test]
    fn commits_replaced_by_a_newer_push_are_skipped() {
        let runs = vec![
            r("new", "completed", Some("cancelled")),
            r("old", "completed", Some("success")),
            r("old", "completed", Some("success")),
        ];
        let picked = newest_commit(&runs);
        assert_eq!(picked.len(), 2);
        assert!(picked.iter().all(|x| x.head_sha == "old"));
        let runs = vec![r("new", "queued", None), r("old", "completed", Some("failure"))];
        assert_eq!(summarize(&newest_commit(&runs)), "running");
    }

    #[test]
    fn notes_only_when_a_commit_finishes_with_a_new_result() {
        let mut s = CiStatus {
            project: "app".into(),
            path: "/p/app".into(),
            branch: "main".into(),
            commit: Some("abc1234".into()),
            state: "fail".into(),
            failed: vec!["CI › Rust core (windows-latest)".into()],
            runs: 2,
            url: Some("https://x".into()),
            detail: None,
            checked_at: 0,
        };
        let note = transition_note(None, &s).unwrap();
        assert!(note.contains("failed") && note.contains("windows-latest") && note.contains("@abc1234"));
        let (draft, ask) = response(&s, note.clone(), true, true);
        assert!(!ask && draft.contains("Local fix draft") && draft.contains("Rust"));
        assert!(!draft.contains(FIX_ASK) && !draft.contains("https://x"));
        assert!(response(&s, note.clone(), true, false).1);
        assert_eq!(response(&s, note.clone(), false, false), (note, false));
        let last = ("abc1234".to_string(), "fail".to_string());
        assert_eq!(transition_note(Some(&last), &s), None);
        s.commit = Some("def5678".into());
        s.state = "pass".into();
        assert!(transition_note(Some(&last), &s).unwrap().contains("pass again"));
        s.state = "running".into();
        assert_eq!(transition_note(Some(&last), &s), None);
    }

    #[test]
    fn chooser_lookups_stay_inside_the_workspace_and_out_of_the_prompt() {
        let base = std::env::temp_dir().join(format!("ci-lookup-{}", std::process::id()));
        let ws = base.join("ws");
        let inside = ws.join("app");
        let outside = base.join("elsewhere");
        std::fs::create_dir_all(&inside).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let s = CiStatus {
            project: "app".into(), path: inside.display().to_string(), branch: "main".into(),
            commit: Some("abc1234".into()), state: "pass".into(), failed: vec![], runs: 1,
            url: None, detail: None, checked_at: now_ms(),
        };
        let out_s = CiStatus { project: "elsewhere".into(), path: outside.display().to_string(), ..s.clone() };
        {
            let mut l = LOOKUP.lock().unwrap();
            let m = l.get_or_insert_with(HashMap::new);
            m.insert(inside.canonicalize().unwrap(), (Instant::now(), s.clone()));
            m.insert(outside.canonicalize().unwrap(), (Instant::now(), out_s));
        }
        let paths = vec![
            inside.display().to_string(),
            outside.display().to_string(),
            ws.join("app/../app").display().to_string(),
            ws.join("missing").display().to_string(),
        ];
        let got = for_paths(&ws, &paths);
        assert_eq!(got, vec![s]);
        assert!(!for_prompt(&ws).contains("abc1234"));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn prompt_note_lists_failures_from_the_cache() {
        let ws = std::env::temp_dir().join(format!("consilium-ci-{}", std::process::id()));
        let dir = ws.join("app");
        let s = CiStatus {
            project: "app".into(),
            path: dir.display().to_string(),
            branch: "main".into(),
            commit: Some("abc1234".into()),
            state: "fail".into(),
            failed: vec!["CI › Front end".into()],
            runs: 1,
            url: Some("https://github.com/o/r/actions/runs/1".into()),
            detail: None,
            checked_at: now_ms(),
        };
        CACHE.lock().unwrap().get_or_insert_with(HashMap::new).insert(dir, (Instant::now(), s));
        let note = for_prompt(&ws);
        assert!(note.contains("app main @abc1234: FAILING: CI › Front end"));
        assert!(for_prompt(Path::new("/nowhere-consilium")).is_empty());
    }

    #[test]
    fn only_the_current_default_branch_commit_can_be_waited_on() {
        let ws = std::env::temp_dir().join(format!("consilium-ci-wait-{}", uuid::Uuid::new_v4()));
        let dir = ws.join("app");
        let status = CiStatus {
            project: "app".into(),
            path: dir.display().to_string(),
            branch: "main".into(),
            commit: Some("abcdef1234567890".into()),
            state: "running".into(),
            failed: vec![],
            runs: 2,
            url: Some("https://github.com/o/r/actions/runs/1".into()),
            detail: None,
            checked_at: now_ms(),
        };
        CACHE.lock().unwrap().get_or_insert_with(HashMap::new).insert(dir.clone(), (Instant::now(), status));

        assert!(tracks_commit(&ws, "abcdef1"));
        assert!(tracks_commit(&ws, "ABCDEF1234567890"));
        assert!(!tracks_commit(&ws, "7654321"), "a PR head is not the tracked main commit");

        for finished in ["pass", "fail"] {
            {
                let mut cache = CACHE.lock().unwrap();
                let (_, status) = cache.as_mut().unwrap().get_mut(&dir).unwrap();
                status.state = finished.into();
            }
            assert!(!tracks_commit(&ws, "abcdef1"), "a commit whose checks {finished} cannot produce another event");
        }

        {
            let mut cache = CACHE.lock().unwrap();
            let (_, status) = cache.as_mut().unwrap().get_mut(&dir).unwrap();
            status.commit = Some("fedcba9876543210".into());
            status.state = "running".into();
        }
        assert!(!tracks_commit(&ws, "abcdef1"), "a superseded main commit is no longer tracked");
        {
            let mut cache = CACHE.lock().unwrap();
            let (_, status) = cache.as_mut().unwrap().get_mut(&dir).unwrap();
            status.state = "none".into();
        }
        assert!(!tracks_commit(&ws, "fedcba9"), "a commit with no checks cannot produce a terminal event");

        if let Some(cache) = CACHE.lock().unwrap().as_mut() {
            cache.remove(&dir);
        }
    }
}

#[cfg(test)]
mod live {
    /// Reads this repo's real checks. Needs network and a signed-in gh: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn reads_this_repos_checks() {
        let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
        let s = super::fetch(&repo);
        println!("{s:?}");
        assert!(s.state != "error", "{:?}", s.detail);
    }
}

#[cfg(all(test, windows))]
mod quiet_background_tests {
    use super::*;
    use std::ffi::OsString;

    const MODE: &str = "CONSILIUM_QUIET_BACKGROUND_FIXTURE_MODE";
    const FIXTURE: &str = "ci::quiet_background_tests::console_fixture";

    /// A harmless owned console executable: the current test binary, running
    /// only this fixture. The exact child arguments keep the parent test pass
    /// from interpreting the temporary environment flag as an exit request.
    #[test]
    fn console_fixture() {
        let args: Vec<_> = std::env::args().collect();
        if !args.windows(2).any(|pair| pair[0] == "--exact" && pair[1] == FIXTURE) {
            return;
        }
        let Ok(mode) = std::env::var(MODE) else { return };
        let window = unsafe { windows_sys::Win32::System::Console::GetConsoleWindow() };
        println!("fixture-console-window={}", window as usize);
        println!("fixture-output=ready");
        println!("fixture-gcm={}", std::env::var("GCM_INTERACTIVE").unwrap_or_default());
        match mode.as_str() {
            "error" => {
                eprintln!("owned fixture failure");
                std::process::exit(23);
            }
            "timeout" => std::thread::sleep(Duration::from_secs(5)),
            _ => {}
        }
    }

    struct RestoreMode(Option<OsString>);

    impl Drop for RestoreMode {
        fn drop(&mut self) {
            if let Some(previous) = &self.0 {
                std::env::set_var(MODE, previous);
            } else {
                std::env::remove_var(MODE);
            }
        }
    }

    #[test]
    fn background_child_has_no_console_and_preserves_output_errors_and_timeout() {
        let _restore = RestoreMode(std::env::var_os(MODE));
        let program = std::env::current_exe().unwrap();
        let dir = std::env::temp_dir();
        let args = ["--exact", FIXTURE, "--nocapture"];

        std::env::set_var(MODE, "success");
        let output = run(&program, &dir, &args).unwrap();
        assert!(output.lines().any(|line| line.ends_with("fixture-console-window=0")), "{output}");
        assert!(output.contains("fixture-output=ready"));
        assert!(output.contains("fixture-gcm=never"));

        std::env::set_var(MODE, "error");
        assert_eq!(run(&program, &dir, &args).unwrap_err(), "owned fixture failure");

        std::env::set_var(MODE, "timeout");
        let started = Instant::now();
        let result = run_with_timeout(&program, &dir, &args, Duration::from_millis(200));
        assert_eq!(result.unwrap_err(), "GitHub didn't answer in time");
        assert!(started.elapsed() < Duration::from_secs(4), "the owned child was not stopped promptly");
    }
}
