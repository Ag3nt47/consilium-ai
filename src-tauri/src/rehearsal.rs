//! Tries a change on a copy of the project first, and says what it did.
//!
//! The person picks a command or a patch from the chat, or writes one, and a check that tells
//! whether the project still works. Consilium copies the project into its own folder, runs the
//! check, makes the change, runs the check again, and shows every file that came out different. The
//! project itself is not touched until the person has seen that and says to take it over.
//!
//! A COPY IS NOT A CAGE. The command runs as the person, like one from a command box: it can reach
//! the network and every other folder. So it is shown whole and allowed once, in the system's own
//! dialog; one that names the real project's folder or asks for administrator rights is refused; and
//! the real project is looked at before and after, so a command that got out of the copy is not
//! passed off as harmless. The copy has the project's Git history but none of its remotes, so a push
//! has nowhere to go.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::one_shot::{self, Keep, Limits};
use crate::restore::git;
use crate::runcmd::{self, Block};

pub const SWITCH: &str = "rehearsal";
const FOLDER: &str = "rehearsals";
const TIME: Duration = Duration::from_secs(600);
const MAX_FILES: usize = 150_000;
const MAX_BYTES: u64 = 4 * 1024 * 1024 * 1024;
/// More changed files than this are counted and not kept, so they cannot be taken over either.
const MAX_CHANGED: usize = 1_000;
const MAX_DIFF: usize = 40_000;
const MAX_ALL_DIFFS: usize = 600_000;
const KEPT: usize = 12;
const WAITS: Duration = Duration::from_secs(3600);
/// Folders that hold what others made, left out where Git does not say what belongs to a project.
const MADE: &[&str] = &["node_modules", "target", "dist", "build", ".venv", "venv", "__pycache__", ".gradle", ".next", "Pods"];

#[derive(Clone, Copy, PartialEq, Debug)]
struct Seen {
    len: u64,
    at: Option<SystemTime>,
}

#[derive(Default, Debug)]
struct Listing {
    files: BTreeMap<String, Seen>,
    bytes: u64,
    /// Links are left out: one that leads out of the project would lead out of the copy too.
    links: usize,
}

fn seen(path: &Path) -> Option<Seen> {
    let about = std::fs::symlink_metadata(path).ok().filter(|about| about.is_file())?;
    Some(Seen { len: about.len(), at: about.modified().ok() })
}

/// The files of a project: what Git tracks or would track, or `everything` there is.
fn list(root: &Path, everything: bool) -> Result<Listing, String> {
    let mut found = Listing::default();
    let mut folders = vec![String::new()];
    let add = |found: &mut Listing, folders: &mut Vec<String>, path: String| -> Result<(), String> {
        let Ok(about) = std::fs::symlink_metadata(root.join(&path)) else { return Ok(()) };
        if about.file_type().is_symlink() {
            found.links += 1;
        } else if about.is_dir() {
            folders.push(format!("{}/", path.trim_end_matches('/')));
        } else if about.is_file() {
            found.bytes += about.len();
            found.files.insert(path, Seen { len: about.len(), at: about.modified().ok() });
        }
        if found.files.len() > MAX_FILES || found.bytes > MAX_BYTES {
            return Err("The project is too large to copy: more than 150,000 files or 4 GB.".into());
        }
        Ok(())
    };
    while let Some(folder) = folders.pop() {
        let here = root.join(&folder);
        if !everything && here.join(".git").exists() {
            if let Ok(listed) = git(&here, &["-c", "core.fsmonitor=false", "ls-files", "-z", "--cached", "--others", "--exclude-standard"]) {
                for path in listed.split('\0').filter(|path| !path.is_empty()) {
                    add(&mut found, &mut folders, format!("{folder}{path}"))?;
                }
                continue;
            }
        }
        let read = std::fs::read_dir(&here).map_err(|error| format!("{} could not be read: {error}", here.display()))?;
        for entry in read.flatten() {
            let Ok(name) = entry.file_name().into_string() else { continue };
            if name != ".git" && (everything || !MADE.contains(&name.as_str())) {
                add(&mut found, &mut folders, format!("{folder}{name}"))?;
            }
        }
    }
    Ok(found)
}

/// Copies one file with its times, so a build in the copy does not start over for nothing.
fn copy_file(from: &Path, to: &Path) -> Result<(), String> {
    let wrong = |error: std::io::Error| format!("{} could not be copied: {error}", from.display());
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir).map_err(wrong)?;
    }
    std::fs::copy(from, to).map_err(wrong)?;
    if let Some(at) = std::fs::metadata(from).ok().and_then(|about| about.modified().ok()) {
        // A read-only file keeps today's time, which only costs a tool some work.
        let _ = std::fs::File::options().write(true).open(to).and_then(|file| file.set_modified(at));
    }
    Ok(())
}

/// Makes the copy. True when it has the project's Git history.
fn copy_project(root: &Path, listing: &Listing, copy: &Path) -> Result<bool, String> {
    std::fs::create_dir_all(copy).map_err(|error| format!("no folder for the copy could be made: {error}"))?;
    let history = root.join(".git").exists() && git(root, &["rev-parse", "HEAD"]).is_ok() && {
        let to = crate::worktree::plain(copy).to_string_lossy().into_owned();
        git(root, &["clone", "--quiet", "--local", "--no-hardlinks", "--no-checkout", ".", &to]).is_ok()
    };
    if history {
        // Without a remote a push has nowhere to go, and the real project is a remote of the copy.
        git(copy, &["remote", "remove", "origin"])?;
    } else if copy.join(".git").exists() {
        std::fs::remove_dir_all(copy.join(".git")).map_err(|error| format!("the copy could not be made: {error}"))?;
    }
    for path in listing.files.keys() {
        copy_file(&root.join(path), &copy.join(path))?;
    }
    if history {
        git(copy, &["reset", "--quiet"])?;
    }
    Ok(history)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Added,
    Changed,
    Removed,
}

/// One file that came out different.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Changed {
    path: String,
    kind: Kind,
    more: usize,
    less: usize,
    /// The difference in Git's own form. Empty for what is no text, or is too long to show.
    diff: String,
}

/// What a command said and how it ended.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Ran {
    ok: bool,
    /// None when it was ended for taking too long.
    code: Option<i32>,
    output: String,
    took_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Report {
    id: String,
    at_ms: u64,
    workspace: PathBuf,
    lang: String,
    code: String,
    check: String,
    change: Ran,
    before: Option<Ran>,
    after: Option<Ran>,
    files: Vec<Changed>,
    /// Files that Git leaves out, such as builds, that were made too. Only counted.
    ignored: usize,
    /// How many more files changed than are listed.
    beyond: usize,
    /// Files of the REAL project that changed while the rehearsal ran: all that the change touched
    /// too, and the first of the others.
    outside: Vec<String>,
    /// Links the change made. They are not looked into, so such an outcome is not taken over.
    #[serde(default)]
    links_made: usize,
    history: bool,
    links: usize,
    copied: usize,
    applied: bool,
}

/// How the files under `now` differ from those under `was`.
fn differences(was: &Listing, copy: &Path, now: &Listing) -> Vec<(String, Kind)> {
    let mut found: Vec<(String, Kind)> = now.files.iter().filter_map(|(path, seen)| match was.files.get(path) {
        None => Some((path.clone(), Kind::Added)),
        Some(before) if before != seen => Some((path.clone(), Kind::Changed)),
        Some(_) => None,
    }).collect();
    // One that Git has been told to ignore since is still there.
    found.extend(was.files.keys().filter(|path| !now.files.contains_key(*path) && seen(&copy.join(path)).is_none()).map(|path| (path.clone(), Kind::Removed)));
    found.sort();
    found
}

impl PartialOrd for Kind {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> { Some(self.cmp(other)) }
}
impl Ord for Kind {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering { (*self as u8).cmp(&(*other as u8)) }
}

fn same_bytes(a: &Path, b: &Path) -> bool {
    matches!((std::fs::read(a), std::fs::read(b)), (Ok(a), Ok(b)) if a == b)
}

/// The difference of two files as Git writes it, from the folder that holds both.
fn diff(home: &Path, path: &str) -> (String, usize, usize) {
    let (before, after) = (format!("before/{path}"), format!("after/{path}"));
    // An empty file stands for one that is not there.
    let _ = std::fs::write(home.join("nothing"), "");
    let side = |file: &str| if home.join(file).is_file() { file.to_string() } else { "nothing".into() };
    let mut cmd = std::process::Command::new("git");
    cmd.current_dir(home).args(["-c", "core.quotePath=false", "-c", "core.autocrlf=false", "-c", "core.safecrlf=false", "-c", "diff.external=", "diff", "--no-index", "--no-ext-diff", "--no-textconv", "--no-color", "--"])
        .args([side(&before), side(&after)]).env("GIT_OPTIONAL_LOCKS", "0");
    let Ok(done) = one_shot::run_blocking(cmd, Limits { time: Duration::from_secs(20), keep: Keep::Ends(4 * 1024 * 1024), stop: None }) else { return Default::default() };
    let text = done.stdout.text();
    // The names stand on the row already; what is left starts with the first changed part.
    let body = text.find("\n@@").map(|at| &text[at + 1..]).unwrap_or_default();
    let count = |sign: char| body.lines().filter(|line| line.starts_with(sign)).count();
    let (more, less) = (count('+'), count('-'));
    (if body.len() > MAX_DIFF { String::new() } else { body.to_string() }, more, less)
}

/// A rehearsal that was shown to the person and may be run once.
#[derive(Clone)]
struct Prepared {
    workspace: PathBuf,
    change: Block,
    check: Option<Block>,
    everything: bool,
    made: Instant,
}

fn is_patch(block: &Block) -> bool {
    matches!(block.lang.as_str(), "diff" | "patch" | "udiff")
}

/// Why this may not be rehearsed at all.
fn refused(block: &Block, workspace: &Path) -> Result<(), String> {
    if is_patch(block) {
        return if block.code.trim().is_empty() { Err("The patch is empty.".into()) } else { Ok(()) };
    }
    runcmd::check(block)?;
    let lower = block.code.to_lowercase();
    if ["sudo", "pkexec", "doas", "runas"].iter().any(|word| lower.split(|c: char| !c.is_alphanumeric()).any(|part| part == *word)) {
        return Err("A rehearsal does not ask for administrator rights: they reach the whole computer, not only the copy.".into());
    }
    let names = [Some(workspace.to_path_buf()), workspace.canonicalize().ok()].into_iter().flatten().map(|path| crate::worktree::plain(&path).to_string_lossy().to_lowercase());
    if names.into_iter().any(|real| real.len() > 3 && (lower.contains(&real) || lower.replace('\\', "/").contains(&real.replace('\\', "/")))) {
        return Err("The command names the real project's folder, so it would change that and not the copy. Use paths inside the project.".into());
    }
    Ok(())
}

async fn ran(block: &Block, copy: &Path, home: &Path, stop: &CancellationToken) -> Result<Ran, String> {
    if is_patch(block) {
        let file = home.join("change.patch");
        std::fs::write(&file, format!("{}\n", block.code.trim_end_matches('\n'))).map_err(|error| format!("the patch could not be written: {error}"))?;
        let (file, copy, started) = (crate::worktree::plain(&file).to_string_lossy().into_owned(), copy.to_path_buf(), Instant::now());
        let done = tokio::task::spawn_blocking(move || {
            let apply = |strip: &str| git(&copy, &["apply", "--whitespace=nowarn", "--recount", strip, &file]);
            apply("-p1").or_else(|first| apply("-p0").map_err(|_| first))
        }).await.map_err(|error| error.to_string())?;
        return Ok(Ran { ok: done.is_ok(), code: Some(i32::from(done.is_err())), output: done.err().map(|error| crate::redact::scrub(&error)).unwrap_or_default(), took_ms: started.elapsed().as_millis() as u64 });
    }
    let done = runcmd::run_bounded(block, copy, &home.join("run"), TIME, stop).await?;
    let code = done.code.filter(|_| !done.timed_out);
    Ok(Ran { ok: code == Some(0), code, output: crate::redact::scrub(&done.output), took_ms: done.elapsed.as_millis() as u64 })
}

/// The whole rehearsal. What it changed is kept under `home`; the copy itself is deleted.
async fn rehearse(home: &Path, id: &str, asked: &Prepared, step: &(dyn Fn(&str) + Send + Sync), stop: &CancellationToken) -> Result<Report, String> {
    let copy = home.join("copy");
    let done = rehearse_in(home, &copy, id, asked, step, stop).await;
    let gone = copy.clone();
    let _ = tokio::task::spawn_blocking(move || std::fs::remove_dir_all(gone)).await;
    if done.is_err() {
        let _ = std::fs::remove_dir_all(home);
    }
    done
}

async fn rehearse_in(home: &Path, copy: &Path, id: &str, asked: &Prepared, step: &(dyn Fn(&str) + Send + Sync), stop: &CancellationToken) -> Result<Report, String> {
    let blocking = |what: &'static str| move |error: tokio::task::JoinError| format!("{what}: {error}");
    step("copy");
    let (root, to, everything) = (asked.workspace.clone(), copy.to_path_buf(), asked.everything);
    let (real, was, history) = tokio::task::spawn_blocking(move || {
        let real = list(&root, everything)?;
        let history = copy_project(&root, &real, &to)?;
        let was = Listing { links: 0, files: real.files.keys().filter_map(|path| Some((path.clone(), seen(&to.join(path))?))).collect(), ..Listing::default() };
        Ok::<_, String>((real, was, history))
    }).await.map_err(blocking("the copy could not be made"))??;
    let stopped = || if stop.is_cancelled() { Err("stopped".to_string()) } else { Ok(()) };
    stopped()?;

    let mut before = None;
    let mut was = was;
    if let Some(check) = &asked.check {
        step("before");
        before = Some(ran(check, copy, home, stop).await?);
        // What the check itself left behind is not the change's doing.
        let (root, copy) = (asked.workspace.clone(), copy.to_path_buf());
        was = tokio::task::spawn_blocking(move || {
            let mut was = was;
            let now = list(&copy, everything)?;
            was.links = now.links;
            for (path, kind) in differences(&was, &copy, &now) {
                if kind == Kind::Added {
                    let _ = std::fs::remove_file(copy.join(&path));
                } else {
                    copy_file(&root.join(&path), &copy.join(&path))?;
                    was.files.extend(seen(&copy.join(&path)).map(|seen| (path, seen)));
                }
            }
            Ok::<_, String>(was)
        }).await.map_err(blocking("the copy could not be put back"))??;
    }
    stopped()?;
    step("change");
    let change = ran(&asked.change, copy, home, stop).await?;
    stopped()?;
    step("compare");
    let (root, from, at) = (asked.workspace.clone(), copy.to_path_buf(), home.to_path_buf());
    let (files, beyond, ignored, links_made) = tokio::task::spawn_blocking(move || {
        let now = list(&from, everything)?;
        let links_made = now.links.saturating_sub(was.links);
        let mut found = differences(&was, &from, &now);
        // Written again with the same content is not a change.
        found.retain(|(path, kind)| *kind != Kind::Changed || !same_bytes(&root.join(path), &from.join(path)));
        let beyond = found.len().saturating_sub(MAX_CHANGED);
        found.truncate(MAX_CHANGED);
        let (mut files, mut room) = (Vec::new(), MAX_ALL_DIFFS);
        for (path, kind) in found {
            if kind != Kind::Added { copy_file(&root.join(&path), &at.join("before").join(&path))?; }
            if kind != Kind::Removed { copy_file(&from.join(&path), &at.join("after").join(&path))?; }
            let (text, more, less) = if room > 0 { diff(&at, &path) } else { Default::default() };
            room = room.saturating_sub(text.len());
            files.push(Changed { path, kind, more, less, diff: text });
        }
        let ignored = if history && !everything {
            git(&from, &["status", "--porcelain", "-z", "--ignored"]).map(|out| out.split('\0').filter(|line| line.starts_with("!! ")).count()).unwrap_or(0)
        } else { 0 };
        Ok::<_, String>((files, beyond, ignored, links_made))
    }).await.map_err(blocking("the copy could not be compared"))??;
    let mut after = None;
    if let Some(check) = &asked.check {
        step("after");
        after = Some(ran(check, copy, home, stop).await?);
    }
    stopped()?;
    let root = asked.workspace.clone();
    let links = real.links;
    let copied = real.files.len();
    let touched: HashSet<String> = files.iter().map(|file| file.path.clone()).collect();
    let outside = tokio::task::spawn_blocking(move || {
        let now = list(&root, everything).unwrap_or_default();
        let (both, others): (Vec<_>, Vec<_>) = differences(&real, &root, &now).into_iter().map(|(path, _)| path).partition(|path| touched.contains(path));
        both.into_iter().chain(others.into_iter().take(50)).collect::<Vec<_>>()
    }).await.map_err(blocking("the project could not be looked at again"))?;
    let report = Report {
        id: id.into(), at_ms: crate::store::now_ms(), workspace: asked.workspace.clone(), lang: asked.change.lang.clone(), code: asked.change.code.clone(),
        check: asked.check.as_ref().map(|check| check.code.clone()).unwrap_or_default(), change, before, after, files, ignored, beyond, outside, links_made, history, links, copied, applied: false,
    };
    save(home, &report)?;
    Ok(report)
}

fn save(home: &Path, report: &Report) -> Result<(), String> {
    let bytes = serde_json::to_vec(report).map_err(|error| error.to_string())?;
    crate::store::write_atomic(&home.join("report.json"), &bytes).map_err(|error| format!("the result could not be saved: {error}"))
}

fn home_of(data: &Path, id: &str) -> Result<PathBuf, String> {
    uuid::Uuid::parse_str(id).map_err(|_| "there is no such rehearsal")?;
    Ok(data.join(FOLDER).join(id))
}

fn read(data: &Path, id: &str) -> Result<Report, String> {
    let bytes = std::fs::read(home_of(data, id)?.join("report.json")).map_err(|_| "That rehearsal is not kept any more.")?;
    serde_json::from_slice(&bytes).map_err(|_| "That rehearsal cannot be read.".into())
}

/// The kept rehearsals of one project, newest first. Older ones than the last few are deleted, and
/// so are folders without a result, which an ended app leaves behind.
fn kept(data: &Path, workspace: &Path) -> Vec<Report> {
    let running = with(&RUNNING, |all| all.keys().cloned().collect::<Vec<_>>());
    let mut all: Vec<Report> = Vec::new();
    for entry in std::fs::read_dir(data.join(FOLDER)).into_iter().flatten().flatten() {
        let id = entry.file_name().to_string_lossy().into_owned();
        match read(data, &id) {
            Ok(report) => {
                // A copy that something still held open could not be deleted at the end.
                if !running.contains(&id) && entry.path().join("copy").exists() {
                    let _ = std::fs::remove_dir_all(entry.path().join("copy"));
                }
                all.push(report);
            }
            Err(_) if uuid::Uuid::parse_str(&id).is_ok() && !running.contains(&id) => { let _ = std::fs::remove_dir_all(entry.path()); }
            Err(_) => {}
        }
    }
    all.sort_by_key(|report| std::cmp::Reverse(report.at_ms));
    for old in all.split_off(all.len().min(KEPT)) {
        let _ = std::fs::remove_dir_all(data.join(FOLDER).join(old.id));
    }
    all.retain(|report| report.workspace == workspace);
    all
}

/// Whether `path` stays inside `root`, also where a folder on the way is a link.
fn inside(root: &Path, path: &str) -> bool {
    let path = Path::new(path);
    if !path.components().all(|part| matches!(part, Component::Normal(_))) {
        return false;
    }
    let Ok(real) = root.canonicalize() else { return false };
    let mut there = root.join(path);
    while there.pop() {
        if let Ok(found) = there.canonicalize() {
            return found.starts_with(&real);
        }
    }
    false
}

/// Why the outcome can no longer be taken over as it was seen.
fn blocked(home: &Path, report: &Report) -> Option<String> {
    if report.applied || home.join("applied").exists() {
        return Some("This was taken over already.".into());
    }
    if report.files.is_empty() {
        return Some("Nothing came out different, so there is nothing to take over.".into());
    }
    if report.beyond > 0 {
        return Some("Too many files changed to take them over from here.".into());
    }
    if report.links_made > 0 {
        return Some("The change made links, and those cannot be taken over from here. Run it in the project itself.".into());
    }
    let moved: Vec<&str> = report.files.iter().filter(|file| {
        let real = report.workspace.join(&file.path);
        // What was edited while the rehearsal ran is not in its outcome, and would be lost.
        report.outside.contains(&file.path) || !inside(&report.workspace, &file.path) || match file.kind {
            Kind::Added => real.symlink_metadata().is_ok(),
            _ => !same_bytes(&real, &home.join("before").join(&file.path)),
        }
    }).map(|file| file.path.as_str()).collect();
    (!moved.is_empty()).then(|| format!("The project has changed since: {}. Rehearse it again.", moved.iter().take(5).copied().collect::<Vec<_>>().join(", ")))
}

/// Puts the files that were seen into the project. The old ones stay under the rehearsal's own
/// folder. Once: the mark is written before the first file.
fn take_over(data: &Path, id: &str) -> Result<Report, String> {
    let home = home_of(data, id)?;
    let mut report = read(data, id)?;
    if let Some(why) = blocked(&home, &report) {
        return Err(why);
    }
    std::fs::File::options().write(true).create_new(true).open(home.join("applied")).map_err(|_| "This was taken over already.")?;
    let mut missed = Vec::new();
    for file in &report.files {
        let real = report.workspace.join(&file.path);
        let done = if file.kind == Kind::Removed { std::fs::remove_file(&real).map_err(|error| error.to_string()) } else { copy_now(&home.join("after").join(&file.path), &real) };
        if let Err(error) = done {
            missed.push(format!("{} ({error})", file.path));
        }
    }
    report.applied = true;
    save(&home, &report)?;
    if missed.is_empty() { Ok(report) } else { Err(format!("These files could not be written, the others were: {}. The old files are in {}.", missed.join(", "), home.join("before").display())) }
}

/// Unlike `copy_file`, with today's time, so a build notices the new file.
fn copy_now(from: &Path, to: &Path) -> Result<(), String> {
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
    }
    std::fs::copy(from, to).map_err(|error| error.to_string())?;
    let _ = std::fs::File::options().write(true).open(to).and_then(|file| file.set_modified(SystemTime::now()));
    Ok(())
}

static PREPARED: Mutex<Option<HashMap<String, Prepared>>> = Mutex::new(None);
static RUNNING: Mutex<Option<HashMap<String, CancellationToken>>> = Mutex::new(None);

fn with<T, R>(map: &Mutex<Option<HashMap<String, T>>>, work: impl FnOnce(&mut HashMap<String, T>) -> R) -> R {
    work(map.lock().unwrap_or_else(|error| error.into_inner()).get_or_insert_with(HashMap::new))
}

/// A command or patch in the conversation.
#[derive(Serialize)]
pub struct Offered {
    id: String,
    who: String,
    lang: String,
    code: String,
}

#[derive(Serialize)]
pub struct View {
    /// None when the conversation has no project.
    workspace: Option<PathBuf>,
    /// The language a command box has on this computer.
    shell: &'static str,
    offered: Vec<Offered>,
    kept: Vec<Report>,
}

/// What the person sees before a rehearsal.
#[derive(Serialize, Debug)]
pub struct Shown {
    ticket: String,
    files: usize,
    bytes: u64,
    links: usize,
    history: bool,
    /// What the command could do lasting damage with, in a few words.
    risk: Option<&'static str>,
}

fn prepare(data: &Path, workspace: &Path, change: Block, check: &str, everything: bool) -> Result<Shown, String> {
    if !crate::features::is_on(data, SWITCH) {
        return Err("Rehearsing on a copy is switched off.".into());
    }
    if data.canonicalize().is_ok_and(|data| workspace.canonicalize().is_ok_and(|workspace| data.starts_with(workspace))) {
        return Err("Consilium's own data is inside this project, so it cannot be copied into itself.".into());
    }
    let check = (!check.trim().is_empty()).then(|| Block { lang: native().into(), code: check.trim().into(), closed: true });
    refused(&change, workspace)?;
    if let Some(check) = &check {
        refused(check, workspace).map_err(|why| format!("The check: {why}"))?;
    }
    let listing = list(workspace, everything)?;
    let risk = (!is_patch(&change)).then(|| runcmd::risky(&change.code)).flatten().or_else(|| check.as_ref().and_then(|check| runcmd::risky(&check.code)));
    let ticket = uuid::Uuid::new_v4().to_string();
    with(&PREPARED, |all| {
        all.retain(|_, one| one.made.elapsed() < WAITS);
        all.insert(ticket.clone(), Prepared { workspace: workspace.into(), change, check, everything, made: Instant::now() });
    });
    Ok(Shown { ticket, files: listing.files.len(), bytes: listing.bytes, links: listing.links, history: workspace.join(".git").exists(), risk })
}

fn native() -> &'static str {
    let shell = |lang: &'static str| runcmd::check(&Block { lang: lang.into(), code: "exit".into(), closed: true }).is_ok();
    if shell("bash") { "bash" } else { "powershell" }
}

/// The commands of a rehearsal, whole, for the system's own dialog. None when it runs none.
fn review(asked: &Prepared, copy: &Path) -> Result<Vec<String>, String> {
    let mut pages = Vec::new();
    for (what, block) in [("the change", Some(&asked.change).filter(|block| !is_patch(block))), ("the check, run before and after the change", asked.check.as_ref())] {
        let Some(block) = block else { continue };
        let mut of = runcmd::edited_command_review(block, copy)?;
        if let Some(first) = of.first_mut() {
            *first = format!("This is {what}. It starts in a copy of the project, but it runs as you and can reach the rest of the computer.\n\n{first}");
        }
        pages.extend(of);
    }
    Ok(pages)
}

/// What the command judge has against the commands of a rehearsal, while it is switched on.
fn cautions(data: &Path, asked: &Prepared, copy: &Path) -> Vec<String> {
    [Some(&asked.change).filter(|block| !is_patch(block)), asked.check.as_ref()].into_iter().flatten()
        .filter_map(|block| crate::command_guard::caution(data, block, copy)).collect()
}

type State<'a> = tauri::State<'a, crate::AppState>;

fn project(engine: &crate::engine::Engine, conversation: &str) -> Option<PathBuf> {
    engine.store.meta(conversation).ok()?.workspace.map(PathBuf::from).filter(|dir| dir.is_dir())
}

#[tauri::command]
pub async fn rehearsal_view(state: State<'_>, conversation: Option<String>) -> Result<View, String> {
    let engine: Arc<crate::engine::Engine> = state.engine.clone();
    crate::ui_request::blocking(move || {
        let workspace = conversation.as_deref().and_then(|id| project(&engine, id));
        let events = conversation.as_deref().map(|id| engine.store.load(id)).transpose().map_err(|error| error.to_string())?.unwrap_or_default();
        let mut offered: Vec<Offered> = events.iter().filter(|event| event.kind == "message" && event.sender != "human").flat_map(|event| {
            runcmd::fenced_blocks(&event.text).into_iter().enumerate().filter(|(_, block)| (is_patch(block) && block.closed) || runcmd::closed_native_shell_box(block))
                .map(|(at, block)| Offered { id: format!("{}#{at}", event.id), who: event.sender.clone(), lang: block.lang, code: block.code }).collect::<Vec<_>>()
        }).collect();
        offered.reverse();
        offered.truncate(30);
        Ok(View { shell: native(), offered, kept: workspace.as_deref().map(|dir| kept(&engine.data, dir)).unwrap_or_default(), workspace })
    }).await
}

/// Counts what would be copied and refuses what must not be tried. Nothing runs yet.
#[tauri::command]
pub async fn rehearsal_prepare(state: State<'_>, conversation: String, lang: String, code: String, check: String, everything: bool) -> Result<Shown, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        let workspace = project(&engine, &conversation).ok_or("This conversation has no project to copy.")?;
        prepare(&engine.data, &workspace, Block { lang, code, closed: true }, &check, everything)
    }).await
}

/// Shows the commands in the system's own dialog and, after the person's yes there, rehearses.
/// None when they said no.
#[tauri::command]
pub async fn rehearsal_run(window: tauri::Webview, state: State<'_>, ticket: String) -> Result<Option<Report>, String> {
    if window.label() != "main" {
        return Err("A rehearsal is allowed in Consilium's main window.".into());
    }
    let engine = state.engine.clone();
    let home = home_of(&engine.data, &ticket)?;
    let asked = with(&PREPARED, |all| all.remove(&ticket)).filter(|one| one.made.elapsed() < WAITS).ok_or("That rehearsal ran already, or has waited too long. Get it ready again.")?;
    let mut pages = review(&asked, &home.join("copy"))?;
    pages.splice(0..0, cautions(&engine.data, &asked, &home.join("copy")));
    if !pages.is_empty() && !crate::confirm_pages(&window, "Rehearse this on a copy?", "Run on the copy", pages).await {
        return Ok(None);
    }
    if !crate::features::is_on(&engine.data, SWITCH) {
        return Err("Rehearsing on a copy is switched off.".into());
    }
    let stop = CancellationToken::new();
    with(&RUNNING, |all| all.insert(ticket.clone(), stop.clone()));
    let ui = engine.ui.clone();
    let id = ticket.clone();
    let step = move |what: &str| ui.signal("rehearsal/step", &serde_json::json!({ "id": id, "step": what }));
    let report = rehearse(&home, &ticket, &asked, &step, &stop).await;
    with(&RUNNING, |all| all.remove(&ticket));
    engine.ui.signal("rehearsal/changed", &serde_json::json!({}));
    report.map(Some)
}

#[tauri::command]
pub async fn rehearsal_stop(ticket: String) -> Result<(), String> {
    with(&RUNNING, |all| if let Some(stop) = all.get(&ticket) { stop.cancel() });
    Ok(())
}

/// Puts the outcome into the real project, after the person confirmed the files in the system's
/// own dialog. False when they said no.
#[tauri::command]
pub async fn rehearsal_take_over(window: tauri::Webview, state: State<'_>, id: String) -> Result<bool, String> {
    if window.label() != "main" {
        return Err("This is allowed in Consilium's main window.".into());
    }
    let engine = state.engine.clone();
    if !crate::features::is_on(&engine.data, SWITCH) {
        return Err("Rehearsing on a copy is switched off.".into());
    }
    let report = read(&engine.data, &id)?;
    if let Some(why) = blocked(&home_of(&engine.data, &id)?, &report) {
        return Err(why);
    }
    let names: Vec<String> = report.files.iter().map(|file| format!("{} {}", match file.kind { Kind::Added => "New:", Kind::Changed => "Changed:", Kind::Removed => "Deleted:" }, file.path.escape_debug())).collect();
    let total = names.len().div_ceil(14);
    let pages = names.chunks(14).enumerate().map(|(at, part)| format!("Folder: {}\nPage {} of {total}\n\n{}", report.workspace.display(), at + 1, part.join("\n"))).collect();
    if !crate::confirm_pages(&window, "Put these files into the project?", "Put them in", pages).await {
        return Ok(false);
    }
    let data = engine.data.clone();
    let done = crate::ui_request::blocking(move || take_over(&data, &id)).await;
    engine.ui.signal("rehearsal/changed", &serde_json::json!({}));
    done.map(|_| true)
}

#[tauri::command]
pub async fn rehearsal_forget(state: State<'_>, id: String) -> Result<(), String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        if with(&RUNNING, |all| all.contains_key(&id)) {
            return Err("It is still running.".into());
        }
        std::fs::remove_dir_all(home_of(&engine.data, &id)?).map_err(|error| format!("it could not be deleted: {error}"))?;
        engine.ui.signal("rehearsal/changed", &serde_json::json!({}));
        Ok(())
    }).await
}

pub fn guide() -> String {
    "\n\nREHEARSALS. The human can try a command box or a ```diff of yours on a copy of the project before it touches the real one, and gets back which files changed and whether a check passed before and after. \
Suggest it for a change that is hard to undo or reaches many files: a rewrite by script, a dependency upgrade, a formatter, a migration, a merge. \
Write the change as one command box or one ```diff in Git's form with a/ and b/ paths, using only paths inside the project, and name the shortest command that tells whether the project still works. \
The copy has the project's Git history without its remotes, and not the packages or builds that Git ignores unless the human copies those too. \
It is a copy, not a sandbox: a command can still reach the network and other folders, so say so when yours does. You cannot start a rehearsal yourself.".into()
}

#[cfg(test)]
#[path = "rehearsal_tests.rs"]
mod tests;
