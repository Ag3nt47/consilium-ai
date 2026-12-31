#![cfg_attr(windows, allow(dead_code))]
//! Keeps linked computers on the same build of Consilium.
//!
//! Every linked computer reports the build it runs in its heartbeat (see `build_id`, `link`). Once
//! a minute this computer looks for a linked computer running a later reproducible build. Windows
//! downloads the matching published installer, macOS waits for the release check in the window to
//! download its DMG, and Linux rebuilds the exact commit in `<data>/update/source` (never the
//! human's checkout). Installing then goes the usual way (Update Now, or the automatic install),
//! and turns cut short resume after the restart.
//!
//! So every computer ends up on the newest build any of them runs, never an older one: a build is
//! only staged when it is later than both the running and the staged build, and the staging script
//! itself refuses to replace a newer staged build. A note in the newest conversation tells the
//! human and the AIs what is happening.

use crate::build_id::Build;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(windows)]
use std::time::SystemTime;

#[cfg(windows)]
static LAST_RELEASE_POLL_MS: AtomicU64 = AtomicU64::new(0);
#[cfg(windows)]
const RELEASE_POLL_COOLDOWN_MS: u64 = 10 * 60_000;

#[cfg(windows)]
fn current_time_ms() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Pure helper: extracts (browser_download_url, digest) for the Windows setup executable.
#[cfg(any(windows, test))]
pub fn pick_windows_asset(release: &serde_json::Value) -> Option<(&str, &str)> {
    let assets = release.get("assets")?.as_array()?;
    let asset = assets.iter().find(|a| {
        let name = a.get("name").and_then(|n| n.as_str()).unwrap_or("");
        name.to_ascii_lowercase().ends_with("-setup.exe")
    })?;
    let url = asset.get("browser_download_url")?.as_str()?;
    let digest = asset.get("digest")?.as_str()?;
    if url.is_empty() || digest.is_empty() {
        return None;
    }
    Some((url, digest))
}

/// Pure helper: matches commit SHA against peer build commit.
/// Rejects empty, dirty, short (< 7 chars), or non-40-char API SHAs.
#[cfg(any(windows, test))]
pub fn tag_commit_matches(commit_sha: &str, peer_build: &Build) -> bool {
    let sha = commit_sha.trim();
    if sha.len() != 40 || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
        return false;
    }
    if peer_build.commit.is_empty() || peer_build.commit.contains("+dirty") {
        return false;
    }
    let want = peer_build.commit.trim();
    if want.len() < 7 {
        return false;
    }
    sha.starts_with(want)
}

/// Pure helper: checks if a staged build satisfies the peer build, matching on commit
/// when versions match even if shallow checkout build numbers differ.
#[cfg(any(target_os = "linux", test))]
pub fn staged_matches_peer(staged: &Build, peer: &Build) -> bool {
    if staged.version != peer.version {
        return false;
    }
    if staged.commit.contains("+dirty") || peer.commit.contains("+dirty") {
        return false;
    }
    if staged.commit.is_empty() || peer.commit.is_empty() {
        if staged.commit.is_empty() && peer.commit.is_empty() {
            return staged.number == peer.number;
        }
        return false;
    }
    let s = staged.commit.trim();
    let p = peer.commit.trim();
    if s.len() < 7 || p.len() < 7 {
        return false;
    }
    s.starts_with(p) || p.starts_with(s)
}

/// Asks GitHub about a release, for at most `limit` a question. The installer itself is fetched by
/// `update::stage_from_url`.
#[cfg(any(windows, test))]
fn github_client(limit: Duration) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent("Consilium-AutoFollow")
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(limit.min(Duration::from_secs(15)))
        .timeout(limit)
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))
}

#[cfg(windows)]
async fn prepare_release_windows(data: &Path, repository: &str, build: &Build, from: &str, log: &Path) -> Result<bool, String> {
    let now = current_time_ms();
    let last = LAST_RELEASE_POLL_MS.load(Ordering::Relaxed);
    if now.saturating_sub(last) < RELEASE_POLL_COOLDOWN_MS {
        set("waiting", build, from, "Waiting for release to be published on GitHub (cooldown active)");
        append(log, "Release poll cooldown active; skipping query\n");
        return Ok(false);
    }
    LAST_RELEASE_POLL_MS.store(now, Ordering::Relaxed);

    if build.commit.is_empty() || build.commit.contains("+dirty") {
        append(log, &format!("Skip auto-follow: peer build {} has uncommitted or empty commit\n", build.label()));
        return Ok(false);
    }

    let tag = format!("v{}", crate::update::release_version(&build.version).ok_or("Invalid peer release version")?);
    let api = format!("https://api.github.com/repos/{repository}");
    let client = github_client(Duration::from_secs(30))?;

    let ref_url = format!("{api}/git/ref/tags/{tag}");
    let ref_resp = client.get(&ref_url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("tag query failed: {e}"))?;

    if ref_resp.status() == reqwest::StatusCode::NOT_FOUND {
        set("waiting", build, from, "Waiting for tag to be pushed to GitHub");
        append(log, &format!("Tag {tag} not on GitHub yet; waiting for release\n"));
        return Ok(false);
    }
    if !ref_resp.status().is_success() {
        return Err(format!("GitHub tag query returned HTTP {}", ref_resp.status()));
    }

    let ref_json: serde_json::Value = crate::web_answer::json(ref_resp).await.map_err(|e| format!("parse ref: {e}"))?;
    let obj = ref_json.get("object").ok_or("missing object in ref response")?;
    let obj_type = obj.get("type").and_then(|t| t.as_str()).unwrap_or("");
    let obj_sha = obj.get("sha").and_then(|s| s.as_str()).unwrap_or("");

    let commit_sha = if obj_type == "tag" {
        if obj_sha.len() != 40 || !obj_sha.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err("GitHub returned an invalid annotated tag object.".into());
        }
        crate::update_source::ensure_current(data, repository)?;
        let tag_url = format!("{api}/git/tags/{obj_sha}");
        let tag_resp = client.get(&tag_url)
            .header("Accept", "application/vnd.github+json")
            .send()
            .await
            .map_err(|e| format!("tag deref query failed: {e}"))?;
        if !tag_resp.status().is_success() {
            return Err(format!("dereference returned HTTP {}", tag_resp.status()));
        }
        let tag_json: serde_json::Value = crate::web_answer::json(tag_resp).await.map_err(|e| format!("parse annotated tag: {e}"))?;
        tag_json.get("object").and_then(|o| o.get("sha")).and_then(|s| s.as_str()).unwrap_or("").to_string()
    } else {
        obj_sha.to_string()
    };

    if !tag_commit_matches(&commit_sha, build) {
        append(log, &format!("Tag {tag} commit {commit_sha} does not match peer commit {}; waiting\n", build.commit));
        return Ok(false);
    }

    crate::update_source::ensure_current(data, repository)?;
    let rel_url = format!("{api}/releases/tags/{tag}");
    let rel_resp = client.get(&rel_url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("release query failed: {e}"))?;

    if rel_resp.status() == reqwest::StatusCode::NOT_FOUND {
        set("waiting", build, from, "Waiting for release assets to be uploaded to GitHub");
        append(log, &format!("Release {tag} not published yet; waiting\n"));
        return Ok(false);
    }
    if !rel_resp.status().is_success() {
        return Err(format!("release fetch returned HTTP {}", rel_resp.status()));
    }

    let rel_json: serde_json::Value = crate::web_answer::json(rel_resp).await.map_err(|e| format!("parse release: {e}"))?;
    let (url, digest) = pick_windows_asset(&rel_json)
        .ok_or_else(|| format!("release {tag} missing Windows -setup.exe asset or digest"))?;

    set("preparing", build, from, "Downloading published release installer");
    crate::update_source::ensure_current(data, repository)?;
    crate::update::stage_build_from_url(data, build, url, digest).await?;

    Ok(true)
}
const CHECK_EVERY: Duration = Duration::from_secs(60);
/// After a failed attempt, the same build isn't tried again for this long.
const RETRY_AFTER_MS: u64 = 30 * 60_000;
/// Longest a fetch or install step may take, and the build itself.
#[cfg(target_os = "linux")]
const STEP_LIMIT: Duration = Duration::from_secs(15 * 60);
#[cfg(target_os = "linux")]
const BUILD_LIMIT: Duration = Duration::from_secs(90 * 60);

/// What this computer is doing to keep up with the others, shown with the linked computers.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Status {
    /// "idle", "waiting" (the commit isn't on GitHub yet), "preparing", "staged" or "failed".
    pub state: String,
    /// The build being prepared or staged, e.g. "0.3.37 #812 (76debf3a1b2c)".
    pub target: Option<String>,
    /// The linked computer running it.
    pub from: Option<String>,
    pub detail: Option<String>,
}

#[derive(Clone, PartialEq)]
struct TrackedStatus {
    status: Status,
    target: Build,
}

static STATUS: Mutex<Option<TrackedStatus>> = Mutex::new(None);
/// Serializes append/retirement ordering without holding the UI's status mutex during I/O.
static LOG_APPEND: Mutex<()> = Mutex::new(());
/// Builds other computers said they are installing (see `announced`), as (computer, build).
static ANNOUNCED: Mutex<Vec<(String, Build)>> = Mutex::new(Vec::new());
/// Wakes the check at once instead of at the next minute.
static WAKE: tokio::sync::Notify = tokio::sync::Notify::const_new();
/// Set when another computer announced an update: the window checks GitHub for it at once.
static CHECK_RELEASE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Another computer is installing `build` and restarting: this one moves to it too, right away,
/// without waiting for that computer to come back and report it.
pub fn announced(computer: &str, build: Build) {
    {
        let mut a = ANNOUNCED.lock().unwrap();
        a.retain(|(c, _)| c != computer);
        a.push((computer.to_string(), build));
    }
    CHECK_RELEASE.store(true, std::sync::atomic::Ordering::SeqCst);
    WAKE.notify_one();
}

/// When a linked computer's human last pressed Request Update (see `peer_sync::request_update`),
/// in ms; 0 when nobody has. While it lasts, this computer installs a newer staged build even with
/// automatic install turned off, the same as if its own Request Update had been pressed.
static INSTALL_REQUESTED: InstallRequest = InstallRequest(AtomicU64::new(0));
/// How long a request from another computer stays good, so a release still downloading counts.
const REQUEST_LASTS_MS: u64 = 30 * 60_000;

struct InstallRequest(AtomicU64);

impl InstallRequest {
    fn pending(&self, now_ms: u64) -> Option<u64> {
        let at = self.0.load(Ordering::SeqCst);
        (at != 0 && now_ms < at.saturating_add(REQUEST_LASTS_MS)).then_some(at)
    }

    fn consume(&self, at: u64) {
        let _ = self.0.compare_exchange(at, 0, Ordering::SeqCst, Ordering::SeqCst);
    }
}

/// A linked computer asked every computer to update: check GitHub at once and install what comes.
pub fn install_requested(now_ms: u64) {
    INSTALL_REQUESTED.0.store(now_ms, Ordering::SeqCst);
    CHECK_RELEASE.store(true, std::sync::atomic::Ordering::SeqCst);
    WAKE.notify_one();
}

/// Identify the pending request so a completed attempt can consume only that request.
pub fn pending_install_request(now_ms: u64) -> Option<u64> {
    INSTALL_REQUESTED.pending(now_ms)
}

/// The requested install has been started (or tried), so the request is used up.
pub fn consume_install_request(at: u64) {
    INSTALL_REQUESTED.consume(at);
}

/// When the macOS follow pass last asked the window for a release check, in ms (0 = never).
#[cfg(target_os = "macos")]
static FOLLOW_CHECK_AT: AtomicU64 = AtomicU64::new(0);
/// The follow pass runs every minute; it asks for a GitHub release check at most this often.
const FOLLOW_CHECK_EVERY_MS: u64 = 5 * 60_000;

/// True (and records `now_ms`) when the first request, or the first after `FOLLOW_CHECK_EVERY_MS`
/// or after the clock moved backwards. Peer announcements and update requests bypass this.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn follow_check_due(last: &AtomicU64, now_ms: u64) -> bool {
    let prev = last.load(Ordering::SeqCst);
    if prev != 0 && now_ms >= prev && now_ms - prev < FOLLOW_CHECK_EVERY_MS {
        return false;
    }
    last.compare_exchange(prev, now_ms, Ordering::SeqCst, Ordering::SeqCst).is_ok()
}

/// Whether the window should check GitHub for a release now (once per announcement).
pub fn take_release_check() -> bool {
    CHECK_RELEASE.swap(false, std::sync::atomic::Ordering::SeqCst)
}
/// The build that last failed, and when.
static FAILED: Mutex<Option<(Build, u64)>> = Mutex::new(None);

pub fn status() -> Status {
    STATUS.lock().unwrap().as_ref().map(|s| s.status.clone()).unwrap_or_else(|| Status { state: "idle".into(), ..Default::default() })
}

fn set(state: &str, target: &Build, from: &str, detail: impl Into<String>) {
    *STATUS.lock().unwrap() = Some(TrackedStatus {
        status: Status { state: state.into(), target: Some(target.label()), from: Some(from.into()), detail: Some(detail.into()) },
        target: target.clone(),
    });
}

/// Equal build numbers on separate branches do not prove that the target was installed.
fn completion(this: &Build, target: &Build) -> Option<&'static str> {
    let same_commit = this.version == target.version
        && this.commit.len() >= 7
        && target.commit.len() >= 7
        && this.commit.chars().all(|c| c.is_ascii_hexdigit())
        && target.commit.chars().all(|c| c.is_ascii_hexdigit())
        && (this.commit.starts_with(&target.commit) || target.commit.starts_with(&this.commit));
    if same_commit {
        Some("completed")
    } else if this.newer_than(target) {
        Some("superseded")
    } else {
        None
    }
}

/// Outer None ignores unrelated output. Inner None stops at a terminal or damaged attempt,
/// so a damaged newer preparing record can never expose an older target as the current one.
fn log_record(line: &str) -> Option<Option<Build>> {
    let record = line.strip_prefix("== ")?;
    let (at, record) = record.split_once(' ')?;
    let (state, record) = record.split_once(' ').unwrap_or((record, ""));
    if state == "completed" || state == "superseded" {
        return Some(None);
    }
    if state != "preparing" {
        return None;
    }
    Some((|| {
        at.parse::<u64>().ok()?;
        let (label, _) = record.split_once(" to match ")?;
        let mut fields = label.split_whitespace();
        let version = fields.next()?;
        let number = fields.next()?.strip_prefix('#')?.parse().ok()?;
        let commit = match fields.next() {
            Some(c) => c.strip_prefix('(')?.strip_suffix(')')?,
            None => "",
        };
        if fields.next().is_some()
            || !version.starts_with(|c: char| c.is_ascii_digit())
            || !version.chars().all(|c| c.is_ascii_alphanumeric() || ".-+".contains(c))
            || !commit.chars().all(|c| c.is_ascii_hexdigit())
        {
            return None;
        }
        Some(Build { version: version.into(), number, commit: commit.into() })
    })())
}

#[cfg(test)]
fn logged_target(text: &str) -> Option<Build> {
    text.lines().rev().find_map(log_record).flatten()
}

#[derive(Clone, Debug, PartialEq)]
struct LogStamp {
    len: u64,
    modified: Option<std::time::SystemTime>,
}

fn log_stamp(log: &Path) -> Option<LogStamp> {
    let metadata = std::fs::metadata(log).ok()?;
    Some(LogStamp { len: metadata.len(), modified: metadata.modified().ok() })
}

/// Search backwards through legacy Cargo output with a 64 KiB buffer and a bounded line.
/// This runs on a blocking worker: the target need not be within the final buffer of the log.
fn recover_log_target(log: &Path) -> Option<(LogStamp, Option<Build>)> {
    use std::collections::VecDeque;
    use std::io::{Read, Seek, SeekFrom};
    const CHUNK: usize = 64 * 1024;
    const MAX_RECORD: usize = 1024;

    fn record(line: &mut VecDeque<u8>, too_long: bool) -> Option<Option<Build>> {
        let text = String::from_utf8_lossy(line.make_contiguous());
        log_record(text.trim_end_matches('\r')).map(|target| if too_long { None } else { target })
    }

    let mut file = std::fs::File::open(log).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() { return None }
    let stamp = LogStamp { len: metadata.len(), modified: metadata.modified().ok() };
    let mut position = stamp.len;
    let mut chunk = vec![0; CHUNK];
    let mut line = VecDeque::with_capacity(MAX_RECORD);
    let mut too_long = false;
    while position != 0 {
        let count = position.min(CHUNK as u64) as usize;
        position -= count as u64;
        file.seek(SeekFrom::Start(position)).ok()?;
        file.read_exact(&mut chunk[..count]).ok()?;
        for byte in chunk[..count].iter().rev() {
            if *byte == b'\n' {
                if let Some(target) = record(&mut line, too_long) {
                    return Some((stamp, target));
                }
                line.clear();
                too_long = false;
            } else {
                if line.len() == MAX_RECORD {
                    let _ = line.pop_back();
                    too_long = true;
                }
                line.push_front(*byte);
            }
        }
    }
    Some((stamp, record(&mut line, too_long).flatten()))
}

struct Reconciliation {
    status: Option<TrackedStatus>,
    target: Build,
    log: Option<LogStamp>,
    append_terminal: bool,
}

fn retire_if_unchanged(log: &Path, this: &Build, status: &Mutex<Option<TrackedStatus>>, snapshot: Reconciliation) {
    let Some(state) = completion(this, &snapshot.target) else { return };
    let _append = LOG_APPEND.lock().unwrap();
    // A newer preparation can have appended output while recovery scanned an old large log.
    if log_stamp(log) != snapshot.log { return }
    let mut current = status.lock().unwrap();
    if *current != snapshot.status { return }
    *current = None;
    drop(current);
    // New prepare() records use the same append lock and will follow this terminal record.
    if snapshot.append_terminal {
        append_unlocked(log, &format!("\n== {} {state} {}; running {}\n", crate::store::now_ms(), snapshot.target.label(), this.label()));
    }
}

/// Retire obsolete status without deleting its diagnostic history or a newer active target.
fn reconcile_status(data: &Path, this: &Build, status: &Mutex<Option<TrackedStatus>>) {
    let current = status.lock().unwrap().clone();
    let log = data.join("update").join("follow.log");
    let (stamp, target, append_terminal) = match current.as_ref() {
        Some(tracked) => {
            if completion(this, &tracked.target).is_none() { return }
            match recover_log_target(&log) {
                // A new prepare() header may precede its first platform-specific status update.
                Some((_, Some(target))) if target != tracked.target => return,
                Some((stamp, target)) => (Some(stamp), tracked.target.clone(), target.is_some()),
                None => {
                    if log.try_exists().unwrap_or(true) { return }
                    (None, tracked.target.clone(), true)
                }
            }
        }
        None => match recover_log_target(&log) {
            Some((stamp, Some(target))) => (Some(stamp), target, true),
            _ => return,
        },
    };
    retire_if_unchanged(&log, this, status, Reconciliation { status: current, target, log: stamp, append_terminal });
}

async fn reconcile(data: &Path) {
    let data = data.to_path_buf();
    let _ = tokio::task::spawn_blocking(move || reconcile_status(&data, &Build::this(), &STATUS)).await;
}

/// The build to move to: the latest one a linked computer runs that anyone can rebuild, if it is
/// later than this build and than anything already staged here. Returns (computer, build).
pub fn target(this: &Build, staged: Option<&Build>, peers: &[(String, Build)]) -> Option<(String, Build)> {
    let mut best: Option<&(String, Build)> = None;
    for p in peers {
        if !p.1.reproducible() || !p.1.newer_than(this) || staged.is_some_and(|s| !p.1.newer_than(s)) {
            continue;
        }
        if best.is_none_or(|b| p.1.newer_than(&b.1)) {
            best = Some(p);
        }
    }
    best.cloned()
}

/// Starts the once-a-minute check. Call once, after the link has opened.
pub fn start(engine: Arc<crate::engine::Engine>, data: PathBuf) {
    let e = engine.clone();
    engine.spawn_task(Box::pin(async move {
        reconcile(&data).await;
        loop {
            tokio::select! {
                _ = tokio::time::sleep(CHECK_EVERY) => {}
                _ = WAKE.notified() => {}
            }
            check(&e, &data).await;
        }
    }));
}

static TOLD_PREPARING: std::sync::Mutex<Option<Build>> = std::sync::Mutex::new(None);

/// Pure helper: returns true if a preparing notification should be posted for `target`,
/// recording `target` into `told`. Returns false if `told` already matches `target`.
pub fn should_notify_preparing(told: &mut Option<Build>, target: &Build) -> bool {
    if told.as_ref() == Some(target) {
        false
    } else {
        *told = Some(target.clone());
        true
    }
}

async fn check(engine: &Arc<crate::engine::Engine>, data: &Path) {
    let this = Build::this();
    reconcile(data).await;
    if crate::update_source::require(data).is_err() {
        return;
    }
    let Some(link) = crate::link_handle() else { return };
    if !link.enabled() {
        return;
    }
    let mut peers: Vec<(String, Build)> =
        link.status().peers.into_iter().filter(|p| p.connected).filter_map(|p| Some((p.name, p.build?))).collect();
    // Builds announced by computers that are installing them (and may be restarting right now).
    ANNOUNCED.lock().unwrap().retain(|(_, b)| b.newer_than(&this));
    peers.extend(ANNOUNCED.lock().unwrap().iter().cloned());
    let staged = crate::update::staged_build(data).filter(|s| s.newer_than(&this));
    let Some((from, build)) = target(&this, staged.as_ref(), &peers) else {
        // Nothing to do, but keep showing a staged build until it is installed.
        if staged.is_none() && status().state == "staged" {
            *STATUS.lock().unwrap() = None;
        }
        return;
    };
    if FAILED.lock().unwrap().as_ref().is_some_and(|(b, at)| *b == build && crate::store::now_ms() < at + RETRY_AFTER_MS) {
        return;
    }
    if should_notify_preparing(&mut TOLD_PREPARING.lock().unwrap(), &build) {
        #[cfg(target_os = "macos")]
        tell(engine, &format!("{from} runs Consilium {}, newer than this computer's {}. Waiting for its published GitHub release instead of rebuilding it here; it installs like any update, and the AIs carry on after the restart.", build.label(), this.label()));
        #[cfg(not(target_os = "macos"))]
        tell(engine, &format!("{from} runs Consilium {}, newer than this computer's {}. Preparing the same build here so the computers stay in step; it installs like any update, and the AIs carry on after the restart.", build.label(), this.label()));
        #[cfg(target_os = "linux")]
        set("preparing", &build, &from, "Getting the code");
        #[cfg(target_os = "macos")]
        set("waiting", &build, &from, "Waiting for the published GitHub release");
    }
    match prepare(data, &build, &from).await {
        Ok(true) => {
            *TOLD_PREPARING.lock().unwrap() = None;
            set("staged", &build, &from, "Ready to install");
            tell(engine, &format!("Consilium {} is ready to install on this computer, matching {from}.", build.label()));
        }
        #[cfg(windows)]
        Ok(false) => {}
        #[cfg(target_os = "macos")]
        Ok(false) => set("waiting", &build, &from, "Waiting for the published GitHub release; checking again soon"),
        #[cfg(target_os = "linux")]
        Ok(false) => set("waiting", &build, &from, "That commit isn't on GitHub yet; trying again in a minute"),
        Err(why) => {
            *TOLD_PREPARING.lock().unwrap() = None;
            *FAILED.lock().unwrap() = Some((build.clone(), crate::store::now_ms()));
            set("failed", &build, &from, why.clone());
            tell(engine, &format!("Couldn't prepare Consilium {} to match {from}: {why}. Trying again in 30 minutes; see update/follow.log in Consilium's data folder.", build.label()));
        }
    }
}

/// A note in the newest conversation of this computer's, for the human and the AIs.
fn tell(engine: &Arc<crate::engine::Engine>, text: &str) {
    if let Some(c) = engine.store.list().into_iter().find(|c| !crate::peer_sync::is_mirror(&c.id)) {
        let _ = engine.note(&c.id, text);
    }
}

/// Prepares `build` for this platform. Ok(false) while its release or commit isn't ready yet.
async fn prepare(data: &Path, build: &Build, from: &str) -> Result<bool, String> {
    let repository = crate::update_source::require(data)?;
    if !build.reproducible() || crate::update::release_version(&build.version).is_none() {
        return Err("A linked update needs a valid release version and commit.".into());
    }
    let log = data.join("update").join("follow.log");
    let _ = std::fs::create_dir_all(data.join("update"));
    append(&log, &format!("\n== {} preparing {} to match {from}\n", crate::store::now_ms(), build.label()));

    #[cfg(windows)]
    {
        crate::update_source::verify(data, &repository).await?;
        crate::update_source::ensure_current(data, &repository)?;
        prepare_release_windows(data, &repository, build, from, &log).await
    }

    // The window's forced release check downloads, verifies and stages the DMG. Do not race it
    // with a slow local source build just because the linked PC announced its update first.
    #[cfg(target_os = "macos")]
    {
        crate::update_source::ensure_current(data, &repository)?;
        // Keep retrying even when automatic updates were turned off locally: a peer's explicit
        // update request still has to notice the release when its assets finish publishing.
        // Throttled to the 5-minute expected-update cadence so a pass every minute doesn't poll
        // GitHub every minute.
        if follow_check_due(&FOLLOW_CHECK_AT, crate::store::now_ms()) {
            CHECK_RELEASE.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        append(&log, "Waiting for the published macOS release; no source build started\n");
        Ok(false)
    }

    #[cfg(target_os = "linux")]
    {
        use sha2::{Digest, Sha256};
        crate::update_source::verify(data, &repository).await?;
        crate::update_source::ensure_current(data, &repository)?;
        // Reusable checkout objects must never cross the user's repository boundary.
        let key = crate::watchdog::hex_encode(&Sha256::digest(repository.to_ascii_lowercase().as_bytes()));
        let src = data.join("update").join(format!("source-{key}"));
        let remote = format!("https://github.com/{repository}.git");
        if !src.join(".git").exists() {
            let _ = std::fs::remove_dir_all(&src);
            let dest = src.to_string_lossy().to_string();
            run(&log, None, "git", &["-c", "http.followRedirects=false", "clone", "--no-checkout", "--quiet", &remote, &dest], STEP_LIMIT).await?;
        }
        crate::update_source::ensure_current(data, &repository)?;
        run(&log, Some(&src), "git", &["-c", "http.followRedirects=false", "fetch", "--quiet", "--force", &remote, "+refs/heads/*:refs/remotes/origin/*"], STEP_LIMIT).await?;
        let wanted = format!("{}^{{commit}}", build.commit);
        if run(&log, Some(&src), "git", &["cat-file", "-e", &wanted], STEP_LIMIT).await.is_err() {
            return Ok(false);
        }
        run(&log, Some(&src), "git", &["checkout", "--quiet", "--force", "--detach", &build.commit], STEP_LIMIT).await?;
        set("preparing", build, from, "Installing build tools' packages");
        run(&log, Some(&src), "npm", &["ci", "--no-audit", "--no-fund"], STEP_LIMIT).await?;
        set("preparing", build, from, "Building (this takes several minutes)");
        crate::update_source::ensure_current(data, &repository)?;
        // A source build may take an hour. Keep it invisible until the source, commit
        // and output have all been checked, even if the user disconnects mid-build.
        let scratch = data.join("update").join(format!("peer-{}", uuid::Uuid::new_v4()));
        let result = async {
            run_in(&log, Some(&src), "node", &["scripts/stage-update.mjs"], BUILD_LIMIT, Some(&scratch)).await?;
            let staged = crate::update::staged_build(&scratch).ok_or("the build finished but nothing was staged")?;
            if !staged_matches_peer(&staged, build) {
                return Err(format!("the staged build is {}, not {}", staged.label(), build.label()));
            }
            crate::update::promote_peer_source(data, &scratch, &repository, staged)?;
            Ok(true)
        }.await;
        let _ = std::fs::remove_dir_all(&scratch);
        result
    }
}

fn append(log: &Path, text: &str) {
    let _append = LOG_APPEND.lock().unwrap();
    append_unlocked(log, text);
}

fn append_unlocked(log: &Path, text: &str) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(log) {
        let _ = f.write_all(text.as_bytes());
    }
}

#[cfg(test)]
mod completion_tests {
    use super::*;

    fn build(version: &str, number: u64, commit: &str) -> Build {
        Build { version: version.into(), number, commit: commit.into() }
    }

    fn fixture() -> (PathBuf, PathBuf) {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let data = std::env::temp_dir().join(format!("follow-completion-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(data.join("update")).unwrap();
        let log = data.join("update/follow.log");
        (data, log)
    }

    fn tracked(state: &str, target: Build) -> Mutex<Option<TrackedStatus>> {
        Mutex::new(Some(TrackedStatus {
            status: Status { state: state.into(), target: Some(target.label()), ..Default::default() },
            target,
        }))
    }

    #[test]
    fn a_newer_running_version_retires_the_historical_log_once_without_erasing_it() {
        let (data, log) = fixture();
        let history = "== 100 preparing 0.3.59 #678 (abcdef012345) to match Mac\nWaiting for the published release\n";
        std::fs::write(&log, history).unwrap();
        let status = Mutex::new(None);
        let this = build("0.3.60", 1, "123456789abc");
        reconcile_status(&data, &this, &status);
        let completed = std::fs::read_to_string(&log).unwrap();
        assert!(completed.starts_with(history));
        assert!(completed.contains("superseded 0.3.59 #678 (abcdef012345); running 0.3.60 #1"));
        reconcile_status(&data, &this, &status);
        assert_eq!(std::fs::read_to_string(&log).unwrap(), completed);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn matching_commits_clear_waiting_status_even_with_shallow_build_numbers() {
        let (data, log) = fixture();
        let status = tracked("waiting", build("0.3.60", 678, "abcdef012345"));
        reconcile_status(&data, &build("0.3.60", 1, "abcdef0"), &status);
        assert!(status.lock().unwrap().is_none());
        assert!(std::fs::read_to_string(log).unwrap().contains("completed 0.3.60 #678"));
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_later_build_of_the_same_version_supersedes_a_waiting_target() {
        let (data, log) = fixture();
        let status = tracked("preparing", build("0.3.60", 678, "abcdef012345"));
        reconcile_status(&data, &build("0.3.60", 679, "123456789abc"), &status);
        assert!(status.lock().unwrap().is_none());
        assert!(std::fs::read_to_string(log).unwrap().contains("superseded 0.3.60 #678"));
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_future_active_target_is_preserved_in_every_state_despite_an_older_log() {
        let (data, log) = fixture();
        let history = "== 100 preparing 0.3.59 #678 (abcdef012345) to match Mac\n";
        std::fs::write(&log, history).unwrap();
        for state in ["waiting", "preparing", "staged", "failed"] {
            let status = tracked(state, build("0.3.61", 1, "123456789abc"));
            reconcile_status(&data, &build("0.3.60", 999, "abcdef012345"), &status);
            assert_eq!(status.lock().unwrap().as_ref().unwrap().status.state, state);
            assert_eq!(std::fs::read_to_string(&log).unwrap(), history);
        }
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn equal_numbers_on_different_commits_and_unknown_builds_do_not_claim_completion() {
        assert_eq!(completion(&build("0.3.60", 678, "1234567"), &build("0.3.60", 678, "abcdef0")), None);
        assert_eq!(completion(&build("0.3.60", 0, ""), &build("0.3.60", 0, "")), None);
        assert_eq!(completion(&build("0.3.60", 678, "abcdef0+dirty"), &build("0.3.60", 678, "abcdef0")), None);
        assert_eq!(completion(&build("0.3.9", 999, "1234567"), &build("0.3.10", 1, "abcdef0")), None);
    }

    #[test]
    fn only_the_newest_log_attempt_can_be_reconciled() {
        let old = "== 100 preparing 0.3.59 #678 (abcdef012345) to match Mac\n";
        assert!(logged_target(&format!("{old}== 200 superseded old; running new\n")).is_none());
        let latest = format!("{old}== 200 completed old; running new\n== 300 preparing 0.3.61 #1 (1234567) to match PC\n");
        assert_eq!(logged_target(&latest), Some(build("0.3.61", 1, "1234567")));
        assert!(logged_target("== 100 preparing unknown to match Mac\n").is_none());
    }

    #[test]
    fn legacy_build_output_larger_than_the_read_buffer_does_not_hide_its_target() {
        let (data, log) = fixture();
        let history = format!("== 100 preparing 0.3.59 #678 (abcdef012345) to match Mac\n{}", "Compiling a dependency\r\n".repeat(12_000));
        assert!(history.len() > 4 * 64 * 1024);
        std::fs::write(&log, &history).unwrap();
        let status = Mutex::new(None);
        reconcile_status(&data, &build("0.3.60", 1, "1234567"), &status);
        let completed = std::fs::read_to_string(&log).unwrap();
        assert!(completed.starts_with(&history));
        assert!(completed.contains("superseded 0.3.59 #678"));
        reconcile_status(&data, &build("0.3.60", 1, "1234567"), &status);
        assert_eq!(std::fs::read_to_string(&log).unwrap(), completed);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_newer_attempt_beyond_the_tail_is_not_replaced_by_an_older_completed_target() {
        let (data, log) = fixture();
        let history = format!("== 100 preparing 0.3.59 #678 (abcdef012345) to match Mac\n== 200 preparing 0.3.61 #1 (1234567) to match PC\n{}", "compiler output\n".repeat(12_000));
        std::fs::write(&log, &history).unwrap();
        reconcile_status(&data, &build("0.3.60", 999, "abcdef0"), &Mutex::new(None));
        assert_eq!(std::fs::read_to_string(&log).unwrap(), history);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn unrelated_malformed_lines_are_skipped_but_a_damaged_newer_attempt_is_a_boundary() {
        let old = "== 100 preparing 0.3.59 #678 (abcdef012345) to match Mac\n";
        let unrelated = "== noise\n== not-a-time unknown output\n";
        assert_eq!(logged_target(&format!("{old}{unrelated}")), Some(build("0.3.59", 678, "abcdef012345")));
        assert!(logged_target(&format!("{old}== broken preparing unknown\n{unrelated}")).is_none());
        assert!(logged_target(&format!("{old}== 200 preparing\n{unrelated}")).is_none());

        let (data, log) = fixture();
        let huge_output = format!("{old}{}\n", "compiler output".repeat(20_000));
        std::fs::write(&log, huge_output).unwrap();
        assert_eq!(recover_log_target(&log).unwrap().1, Some(build("0.3.59", 678, "abcdef012345")));
        let oversized_attempt = format!("{old}== 200 preparing 0.3.61 #1 (1234567) to match {}\n", "x".repeat(100_000));
        std::fs::write(&log, oversized_attempt).unwrap();
        assert!(recover_log_target(&log).unwrap().1.is_none());
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_record_split_across_reverse_read_chunks_is_recovered() {
        let (data, log) = fixture();
        let header = "== 100 preparing 0.3.59 #678 (abcdef012345) to match Mac\n";
        let mut history = format!("{}\n{header}", "x".repeat(64 * 1024 - 8));
        history.push_str(&"\n".repeat(3 * 64 * 1024 - history.len()));
        std::fs::write(&log, history).unwrap();
        assert_eq!(recover_log_target(&log).unwrap().1, Some(build("0.3.59", 678, "abcdef012345")));
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_concurrent_future_status_or_log_record_survives_recovery_of_an_old_target() {
        let (data, log) = fixture();
        let old = build("0.3.59", 678, "abcdef012345");
        let future = build("0.3.61", 1, "1234567");
        let history = "== 100 preparing 0.3.59 #678 (abcdef012345) to match Mac\n";
        std::fs::write(&log, history).unwrap();
        let status = tracked("waiting", old.clone());
        let snapshot = Reconciliation { status: status.lock().unwrap().clone(), target: old.clone(), log: log_stamp(&log), append_terminal: true };
        *status.lock().unwrap() = tracked("preparing", future.clone()).into_inner().unwrap();
        retire_if_unchanged(&log, &build("0.3.60", 999, "abcdef0"), &status, snapshot);
        assert_eq!(status.lock().unwrap().as_ref().unwrap().target, future);
        assert_eq!(std::fs::read_to_string(&log).unwrap(), history);

        let status = Mutex::new(None);
        let snapshot = Reconciliation { status: None, target: old.clone(), log: log_stamp(&log), append_terminal: true };
        append(&log, "== 200 preparing 0.3.61 #1 (1234567) to match PC\n");
        let latest = std::fs::read_to_string(&log).unwrap();
        retire_if_unchanged(&log, &build("0.3.60", 999, "abcdef0"), &status, snapshot);
        assert_eq!(std::fs::read_to_string(&log).unwrap(), latest);
        assert_eq!(recover_log_target(&log).unwrap().1, Some(future));
        // The log can already contain a future header before that platform updates STATUS.
        let stale_status = tracked("waiting", old);
        reconcile_status(&data, &build("0.3.60", 999, "abcdef0"), &stale_status);
        assert!(stale_status.lock().unwrap().is_some());
        assert_eq!(std::fs::read_to_string(&log).unwrap(), latest);
        std::fs::remove_dir_all(data).unwrap();
    }
}

/// Runs `program args` in `dir`, with its output added to `log`. Builds go into the app's own
/// folder, and the human's usual tool folders are on the PATH.
#[cfg(target_os = "linux")]
async fn run(log: &Path, dir: Option<&Path>, program: &str, args: &[&str], limit: Duration) -> Result<(), String> {
    run_in(log, dir, program, args, limit, None).await
}

#[cfg(target_os = "linux")]
async fn run_in(log: &Path, dir: Option<&Path>, program: &str, args: &[&str], limit: Duration, profile: Option<&Path>) -> Result<(), String> {
    let data = log.parent().and_then(Path::parent).map(Path::to_path_buf).unwrap_or_default();
    let mut cmd = if cfg!(windows) && program == "npm" {
        // npm is a batch file on Windows.
        let mut c = tokio::process::Command::new("cmd");
        c.arg("/C").arg("npm");
        c
    } else {
        tokio::process::Command::new(program)
    };
    cmd.args(args);
    if let Some(d) = dir {
        cmd.current_dir(d);
    }
    if let Some(home) = dirs::home_dir() {
        let mut path = vec![home.join(".cargo").join("bin"), home.join(".local").join("node").join("bin")];
        path.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
        if let Ok(p) = std::env::join_paths(path) {
            cmd.env("PATH", p);
        }
    }
    cmd.env("CONSILIUM_DATA", profile.unwrap_or(&data)).env("CARGO_TARGET_DIR", data.join("update").join("target"));
    use crate::one_shot;
    /// Of each of the step's two outputs: a build prints a lot, and the log needs its start and end.
    const LOG_KEPT: usize = 4 * 1024 * 1024;
    let limits = one_shot::Limits { time: limit, keep: one_shot::Keep::Ends(LOG_KEPT), stop: None };
    let out = one_shot::run(cmd, None, limits)
        .await
        .map_err(|e| format!("couldn't run {program} ({e}); it's needed to build updates on this computer"))?;
    let stderr = out.stderr.text();
    append(log, &out.stdout.text());
    append(log, &stderr);
    if out.success() {
        Ok(())
    } else if !matches!(out.end, one_shot::End::Exited(_)) {
        Err(format!("`{program} {}` took too long", args.join(" ")))
    } else {
        let last = stderr.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim().chars().take(200).collect::<String>();
        Err(format!("`{program} {}` failed{}", args.first().unwrap_or(&""), if last.is_empty() { String::new() } else { format!(": {last}") }))
    }
}

#[cfg(test)]
mod tests {
    use crate::build_id::Build;

    #[tokio::test]
    async fn a_silent_github_is_given_up() {
        let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/git/ref/tags/v1", silent.local_addr().unwrap());
        let ask = super::github_client(std::time::Duration::from_millis(300)).unwrap().get(url).send();
        let answer = tokio::time::timeout(std::time::Duration::from_secs(60), ask).await.expect("it ends by itself");
        assert!(answer.unwrap_err().is_timeout());
    }

    #[test]
    fn repeated_follow_passes_request_release_checks_at_most_every_five_minutes() {
        use super::{follow_check_due, AtomicU64, FOLLOW_CHECK_EVERY_MS};
        let last = AtomicU64::new(0);
        let t = 1_800_000_000_000;
        assert!(follow_check_due(&last, t), "the first pass checks at once");
        for minute in 1..5 {
            assert!(!follow_check_due(&last, t + minute * 60_000), "minute {minute} is throttled");
        }
        assert!(follow_check_due(&last, t + FOLLOW_CHECK_EVERY_MS));
        assert!(!follow_check_due(&last, t + FOLLOW_CHECK_EVERY_MS + 60_000));
        assert!(follow_check_due(&last, t), "a clock moved backwards checks again");
    }

    #[test]
    fn an_install_attempt_does_not_clear_a_newer_request() {
        use super::{InstallRequest, AtomicU64, Ordering, REQUEST_LASTS_MS};
        let requests = InstallRequest(AtomicU64::new(75));
        assert_eq!(requests.pending(80), Some(75));
        requests.0.store(100, Ordering::SeqCst);
        requests.consume(75);
        assert_eq!(requests.pending(100 + REQUEST_LASTS_MS - 1), Some(100));
        assert_eq!(requests.pending(100 + REQUEST_LASTS_MS), None);
        requests.consume(100);
        assert_eq!(requests.pending(100), None);
    }

    #[tokio::test]
    async fn a_peer_cannot_select_an_update_repository() {
        let data = std::env::temp_dir().join(format!("follow-no-source-{}", uuid::Uuid::new_v4()));
        let build = Build { version: "999.1.0".into(), number: 1, commit: "0123456789ab".into() };
        assert!(prepare(&data, &build, "Peer").await.unwrap_err().contains("Settings"));
        assert!(!data.exists());
    }

    #[tokio::test]
    #[cfg(target_os = "macos")]
    async fn mac_waits_for_the_published_release_without_starting_a_source_build() {
        let data = std::env::temp_dir().join(format!("follow-release-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("update-source.json"), r#"{"repository":"alice/app"}"#).unwrap();
        let build = Build { version: "999.1.0".into(), number: 1, commit: "0123456789ab".into() };

        let _ = take_release_check();
        assert!(!prepare(&data, &build, "Windows PC").await.unwrap());
        assert!(!data.join("update/source").exists(), "the Mac must not clone or build the peer commit");
        assert!(take_release_check(), "the window retries until the release assets are published");
        let log = std::fs::read_to_string(data.join("update/follow.log")).unwrap();
        assert!(log.contains("no source build started"), "{log}");
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn test_tag_commit_matches_validation() {
        let sha = "0123456789abcdef0123456789abcdef01234567";
        let valid = Build { version: "0.3.46".into(), number: 1, commit: "0123456".into() };
        assert!(tag_commit_matches(sha, &valid));

        // Rejects < 7 chars
        let short = Build { version: "0.3.46".into(), number: 1, commit: "0".into() };
        assert!(!tag_commit_matches(sha, &short));

        // Rejects non-40-char API SHA
        assert!(!tag_commit_matches("0123456", &valid));

        // Rejects dirty commit
        let dirty = Build { version: "0.3.46".into(), number: 1, commit: "0123456+dirty".into() };
        assert!(!tag_commit_matches(sha, &dirty));
    }

    #[test]
    fn test_staged_matches_peer_resolution() {
        {
            let long = Build { version: "0.3.47".into(), number: 240, commit: "15c8ec2039f0".into() };
            let short7 = Build { version: "0.3.47".into(), number: 240, commit: "15c8ec2".into() };
            let tiny = Build { version: "0.3.47".into(), number: 240, commit: "1".into() };
            assert!(staged_matches_peer(&short7, &long), "short and full hash of the same commit match");
            assert!(staged_matches_peer(&long, &short7));
            assert!(!staged_matches_peer(&tiny, &long), "hashes under 7 characters never match");
            assert!(!staged_matches_peer(&long, &tiny));
        }
        let peer = Build { version: "0.3.46".into(), number: 225, commit: "5986cae12345".into() };
        let shallow = Build { version: "0.3.46".into(), number: 1, commit: "5986cae".into() };
        assert!(staged_matches_peer(&shallow, &peer));

        let dirty = Build { version: "0.3.46".into(), number: 1, commit: "5986cae+dirty".into() };
        assert!(!staged_matches_peer(&dirty, &peer));

        let diff_ver = Build { version: "0.3.47".into(), number: 225, commit: "5986cae".into() };
        assert!(!staged_matches_peer(&diff_ver, &peer));

        let num_diff = Build { version: "0.3.46".into(), number: 1, commit: "5986cae12345".into() };
        assert!(staged_matches_peer(&num_diff, &peer));
    }

    #[test]
    fn test_pick_windows_asset_extraction() {
        let rel = serde_json::json!({
            "assets": [
                { "name": "Consilium-Linux.AppImage", "browser_download_url": "https://example.com/app", "digest": "sha256:1" },
                { "name": "Consilium-Windows-Setup.exe", "browser_download_url": "https://example.com/setup.exe", "digest": "sha256:2" }
            ]
        });
        assert_eq!(pick_windows_asset(&rel), Some(("https://example.com/setup.exe", "sha256:2")));
    }

    #[test]
    fn test_should_notify_preparing_once_per_build() {
        let b1 = Build { version: "0.3.47".into(), number: 1, commit: "abcdef0".into() };
        let b2 = Build { version: "0.3.48".into(), number: 2, commit: "1234567".into() };
        let mut told = None;

        assert!(should_notify_preparing(&mut told, &b1));
        assert_eq!(told.as_ref(), Some(&b1));

        assert!(!should_notify_preparing(&mut told, &b1));
        assert_eq!(told.as_ref(), Some(&b1));

        assert!(should_notify_preparing(&mut told, &b2));
        assert_eq!(told.as_ref(), Some(&b2));

        told = None;
        assert!(should_notify_preparing(&mut told, &b2));
    }
    use super::*;

    fn b(number: u64, commit: &str) -> Build {
        Build { version: "0.3.37".into(), number, commit: commit.into() }
    }

    #[test]
    fn follows_only_the_newest_rebuildable_build_and_never_goes_back() {
        let this = b(790, "aaaaaaaaaaaa");
        let peers = vec![
            ("MacBook".to_string(), b(812, "bbbbbbbbbbbb")),
            ("Laptop".to_string(), b(820, "cccccccccccc+dirty")),
            ("Old PC".to_string(), b(700, "dddddddddddd")),
        ];
        assert_eq!(target(&this, None, &peers), Some(("MacBook".to_string(), b(812, "bbbbbbbbbbbb"))), "uncommitted builds aren't followed");
        assert_eq!(target(&b(812, "bbbbbbbbbbbb"), None, &peers), None, "already there");
        assert_eq!(target(&b(900, "eeeeeeeeeeee"), None, &peers), None, "never back to an older build");
        assert_eq!(target(&this, Some(&b(812, "bbbbbbbbbbbb")), &peers), None, "already staged");
        assert_eq!(target(&this, Some(&b(800, "ffffffffffff")), &peers).map(|t| t.1.number), Some(812), "a newer one replaces an older staged build");
        let two = vec![("A".to_string(), b(812, "bbbbbbbbbbbb")), ("B".to_string(), b(830, "cccccccccccc"))];
        assert_eq!(target(&this, None, &two).map(|t| t.0), Some("B".to_string()), "the newest of several");
    }

    #[test]
    fn status_starts_idle() {
        assert_eq!(status().state, "idle");
    }
}
