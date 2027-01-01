//! Which piece of work has a file, when several work on one project at once, each in a copy of its
//! own: Git worktrees and the copies of the night shift.
//!
//! Nobody has to claim anything. A file belongs to the copy that Consilium first saw change it, for
//! as long as it stays changed there. Every AI that works on the same project elsewhere is told
//! which files those are. When a second copy changes one of them, the conversation there is told
//! once, with whose it is; and a night-shift job is not accepted as finished while it holds a file
//! of another.
//!
//! Two conversations in the same folder cannot be told apart by looking at files, so they are one
//! here. Nothing is locked on the disk: the person and every other program may do as they like.

use crate::engine::Engine;
use crate::night_copy;
use crate::prompt_sections::Ask;
use crate::restore::git;
use crate::store::{self, now_ms};
use sha2::{Digest, Sha256};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, HashMap};
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub const SWITCH: &str = "file_claims";
const FILE: &str = "file-claims.json";
const RECENT: u64 = 24 * 60 * 60 * 1000;
/// Folders looked at in one pass, the last used first.
const MOST: usize = 12;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Claim {
    /// The folder of the copy, which is what tells two of them apart.
    pub folder: String,
    pub title: String,
    pub conversation: String,
    pub since: u64,
    /// Copies that changed it too, and whose conversation was told.
    #[serde(default)]
    pub told: Vec<String>,
}

/// By the project's own repository, then by file.
type Claims = BTreeMap<String, BTreeMap<String, Claim>>;

/// A place where work goes on.
pub struct Place {
    pub conversation: String,
    pub title: String,
    pub folder: PathBuf,
    /// The project it is a copy of; its own folder when it is none.
    pub project: PathBuf,
    /// What its changes are counted from.
    pub base: Option<String>,
    /// What it changed, when that is known and the copy is gone.
    pub files: Option<Vec<String>>,
    /// The list that every job brings up to date in its own entry: shared on purpose.
    pub shared: Option<String>,
}

static FILES: Mutex<()> = Mutex::new(());
static CACHE: crate::file_cache::FileCache<Claims> = crate::file_cache::FileCache::new();
/// Handles stay open for the lifetime of each active claim. The lock files live
/// in the repository's common Git directory, shared by all worktrees/processes.
static DISK_LOCKS: Mutex<BTreeMap<String, File>> = Mutex::new(BTreeMap::new());

fn known(data: &Path) -> Claims {
    CACHE.get(&data.join(FILE), crate::saved::read_to_show)
}

fn lock_name(repository: &str, file: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(b"consilium-file-claim-v1\0");
    hash.update(repository.as_bytes());
    hash.update([0]);
    hash.update(file.as_bytes());
    crate::watchdog::hex_encode(&hash.finalize()[..16])
}

fn lock_path(repository: &str, file: &str) -> PathBuf {
    Path::new(repository).join("consilium-file-locks").join(lock_name(repository, file))
}

fn open_lock(path: &Path) -> Result<File, String> {
    let file = OpenOptions::new().create(true).read(true).write(true).truncate(false).open(path).map_err(|error| error.to_string())?;
    lock_handle(&file).map(|()| file)
}

#[cfg(unix)]
fn lock_handle(file: &File) -> Result<(), String> {
    let result = unsafe { libc::flock(std::os::fd::AsRawFd::as_raw_fd(file), libc::LOCK_EX | libc::LOCK_NB) };
    (result == 0).then_some(()).ok_or_else(|| std::io::Error::last_os_error().to_string())
}

#[cfg(windows)]
fn lock_handle(file: &File) -> Result<(), String> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{LockFileEx, LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY};
    use windows_sys::Win32::System::IO::OVERLAPPED;
    let mut overlapped = unsafe { std::mem::zeroed::<OVERLAPPED>() };
    let result = unsafe { LockFileEx(file.as_raw_handle() as _, LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY, 0, 1, 0, &mut overlapped) };
    (result != 0).then_some(()).ok_or_else(|| std::io::Error::last_os_error().to_string())
}

#[cfg(not(any(unix, windows)))]
fn lock_handle(_: &File) -> Result<(), String> { Ok(()) }

#[cfg(unix)]
fn unlock_handle(file: &File) {
    unsafe { libc::flock(std::os::fd::AsRawFd::as_raw_fd(file), libc::LOCK_UN); }
}

#[cfg(windows)]
fn unlock_handle(file: &File) {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::UnlockFileEx;
    use windows_sys::Win32::System::IO::OVERLAPPED;
    let mut overlapped = unsafe { std::mem::zeroed::<OVERLAPPED>() };
    unsafe { UnlockFileEx(file.as_raw_handle() as _, 0, 1, 0, &mut overlapped); }
}

#[cfg(not(any(unix, windows)))]
fn unlock_handle(_: &File) {}

fn sync_disk_locks(claims: &Claims) -> Vec<String> {
    let wanted: BTreeMap<String, (String, String)> = claims.iter().flat_map(|(repository, files)| files.keys().map(|file| {
        let key = format!("{repository}\0{file}");
        (key, (repository.clone(), file.clone()))
    })).collect();
    let mut held = DISK_LOCKS.lock().unwrap_or_else(|e| e.into_inner());
    held.retain(|key, file| {
        if wanted.contains_key(key) { true } else { unlock_handle(file); false }
    });
    let mut blocked = Vec::new();
    for (key, (repository, file)) in wanted {
        if held.contains_key(&key) { continue; }
        let path = lock_path(&repository, &file);
        if let Some(parent) = path.parent() {
            if std::fs::create_dir_all(parent).is_err() { blocked.push(file); continue; }
        }
        match open_lock(&path) {
            Ok(handle) => { held.insert(key, handle); }
            Err(_) => blocked.push(file),
        }
    }
    blocked.sort();
    blocked.dedup();
    blocked
}

/// The repository a folder belongs to: the same for a project and all its worktrees.
fn repo(folder: &Path) -> Option<PathBuf> {
    let common = git(folder, &["rev-parse", "--path-format=absolute", "--git-common-dir"]).ok()?;
    std::fs::canonicalize(common).ok()
}

/// The checkout a folder is in, a worktree as well as the project itself. Its name is left as the
/// conversation has it, so that the two are the same to the letter.
fn top_of(folder: &Path) -> Option<PathBuf> {
    if folder.join(".git").exists() { return Some(folder.to_path_buf()); }
    std::fs::canonicalize(git(folder, &["rev-parse", "--show-toplevel"]).ok()?).ok()
}

/// Every changed file of one place.
fn changed(place: &Place) -> Vec<String> {
    let mut files = place.files.clone().unwrap_or_else(|| touched(place));
    files.retain(|file| Some(file) != place.shared.as_ref());
    files
}

fn touched(place: &Place) -> Vec<String> {
    let base = place.base.clone().or_else(|| {
        // A worktree's own commits count too: from where it left the project's branch.
        let main = git(&place.project, &["rev-parse", "HEAD"]).ok()?;
        git(&place.folder, &["merge-base", "HEAD", &main]).ok()
    });
    night_copy::touched(&place.folder, base.as_deref().unwrap_or("HEAD")).unwrap_or_default()
}

/// What is told to whom: the conversation, the file, and who had it first.
#[derive(Debug, PartialEq)]
struct Clash { conversation: String, file: String, owner: Claim }

/// Brings the claims up to date with what the places hold now.
fn settle(claims: &mut Claims, seen: &[(String, &Place, Vec<String>)], now: u64) -> Vec<Clash> {
    let mut clashes = Vec::new();
    // A file nobody changes any more, or whose copy is gone, is free again.
    for (repo, files) in claims.iter_mut() {
        files.retain(|file, claim| seen.iter().any(|(at, place, changed)| at == repo && place.folder.to_string_lossy() == claim.folder && changed.contains(file)));
    }
    claims.retain(|_, files| !files.is_empty());
    for (repo, place, changed) in seen {
        // One copy alone has nobody to share with.
        if !seen.iter().any(|(at, other, _)| at == repo && other.folder != place.folder) { continue; }
        let folder = place.folder.to_string_lossy().into_owned();
        for file in changed {
            let claim = claims.entry(repo.clone()).or_default().entry(file.clone())
                .or_insert_with(|| Claim { folder: folder.clone(), title: place.title.clone(), conversation: place.conversation.clone(), since: now, told: vec![] });
            if claim.folder != folder && !claim.told.contains(&folder) {
                claim.told.push(folder.clone());
                clashes.push(Clash { conversation: place.conversation.clone(), file: file.clone(), owner: claim.clone() });
            }
        }
    }
    clashes
}

fn places(engine: &Engine) -> Vec<Place> {
    let mut all = crate::night_shift::places(&engine.data);
    let mut metas = engine.store.list();
    metas.sort_by_key(|meta| std::cmp::Reverse(meta.updated));
    let since = now_ms().saturating_sub(RECENT);
    for meta in metas.into_iter().filter(|meta| meta.updated >= since && meta.mirrored_at.is_none()) {
        let Some(folder) = meta.workspace.map(PathBuf::from) else { continue };
        if all.len() >= MOST { break; }
        if all.iter().any(|place| place.folder == folder) { continue; }
        let Some(top) = top_of(&folder) else { continue };
        // The project itself, when this folder is one of its worktrees.
        let project = repo(&top).and_then(|common| common.parent().map(crate::worktree::plain)).filter(|main| main.join(".git").is_dir()).unwrap_or_else(|| top.clone());
        if all.iter().any(|place| place.folder == top) { continue; }
        all.push(Place { conversation: meta.id, title: meta.title, folder: top, project, base: None, files: None, shared: None });
    }
    all
}

fn look(engine: &Engine) -> Result<Vec<Clash>, String> {
    let places = places(engine);
    let mut repos: HashMap<PathBuf, Option<PathBuf>> = HashMap::new();
    let seen: Vec<(String, &Place, Vec<String>)> = places.iter().filter_map(|place| {
        let repo = repos.entry(place.project.clone()).or_insert_with(|| repo(&place.project)).clone()?;
        Some((repo.to_string_lossy().into_owned(), place, changed(place)))
    }).collect();
    let _guard = FILES.lock().unwrap_or_else(|e| e.into_inner());
    let path = engine.data.join(FILE);
    let mut claims: Claims = crate::saved::read_to_change(&path)?;
    let before = claims.clone();
    let clashes = settle(&mut claims, &seen, now_ms());
    let blocked = sync_disk_locks(&claims);
    if claims != before {
        store::write_atomic(&path, &serde_json::to_vec_pretty(&claims).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        CACHE.forget(&path);
        engine.ui.signal("file-claims/changed", &json!({}));
    }
    if blocked.is_empty() { return Ok(clashes); }
    let blocked_names: std::collections::HashSet<_> = blocked.iter().map(String::as_str).collect();
    let mut clashes = clashes;
    if let Some((_, place, _)) = seen.iter().find(|(_, _, files)| files.iter().any(|file| blocked_names.contains(file.as_str()))) {
        clashes.push(Clash { conversation: place.conversation.clone(), file: blocked.join(", "), owner: Claim { folder: String::new(), title: "another Consilium process".into(), conversation: String::new(), since: now_ms(), told: vec![] } });
    }
    Ok(clashes)
}

pub fn step(engine: &Arc<Engine>, _first: bool) {
    let clashes = match look(engine) { Ok(clashes) => clashes, Err(why) => return eprintln!("file claims: {why}") };
    // One note for each conversation, however many files it is about.
    let mut notes: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for clash in clashes {
        notes.entry(clash.conversation).or_default().push(format!("\n- {}, which “{}” changed first", clash.file, clash.owner.title));
    }
    for (conversation, lines) in notes {
        if engine.held(&conversation) || crate::peer_sync::is_mirror(&conversation) { continue; }
        let more = if lines.len() > 12 { format!("\n- and {} more", lines.len() - 12) } else { String::new() };
        let _ = engine.note(&conversation, &format!("This copy of the project now also changes files that other work has:{}{more}\nUnless this work cannot be done without them, put them back as they were. If it cannot, change as little of them as you can and say so.", lines[..lines.len().min(12)].concat()));
    }
}

/// The files of `changed` that other work had first. For a job that says it is finished.
pub fn of_others(engine: &Engine, folder: &Path, changed: &[String]) -> Vec<String> {
    if !crate::features::is_on(&engine.data, SWITCH) { return vec![]; }
    let _ = look(engine);
    let folder = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
    let own = |claim: &Claim| std::fs::canonicalize(&claim.folder).unwrap_or_else(|_| PathBuf::from(&claim.folder)) == folder;
    let Some(home) = crate::night_shift::places(&engine.data).into_iter().find(|place| std::fs::canonicalize(&place.folder).is_ok_and(|at| at == folder)).and_then(|place| repo(&place.project)) else { return vec![] };
    let claims = known(&engine.data);
    let Some(files) = claims.get(home.to_string_lossy().as_ref()) else { return vec![] };
    changed.iter().filter_map(|file| files.get(file).filter(|claim| !own(claim)).map(|claim| format!("{file} (“{}” has it)", claim.title))).collect()
}

/// For an AI at work in one copy: the files that belong to the others.
pub fn for_prompt(ask: &Ask) -> String {
    let Some(folder) = ask.workspace else { return String::new() };
    let claims = known(ask.data);
    // The copy is known by its files; one that has none yet is found by the conversation's project.
    let mine = |claim: &Claim| claim.conversation == ask.conversation || Path::new(folder).starts_with(&claim.folder);
    let Some(home) = home_of(ask.data, ask.conversation, folder, &claims) else { return String::new() };
    let mut lines: Vec<String> = claims[&home].iter().filter(|(_, claim)| !mine(claim)).map(|(file, claim)| format!("\n- {file} (“{}”)", claim.title.chars().take(60).collect::<String>())).collect();
    if lines.is_empty() { return String::new(); }
    let more = lines.len().saturating_sub(20);
    lines.truncate(20);
    if more > 0 { lines.push(format!("\n- and {more} more")); }
    format!("\n\nFILES OF OTHER WORK\nThese files are being changed in other copies of this project and are not finished there. Leave them alone here unless this work cannot be done without one:{}", lines.concat())
}

/// Which project the conversation works on, from what is written down already: no program is run
/// while an AI waits for its instructions.
fn home_of(data: &Path, conversation: &str, folder: &str, claims: &Claims) -> Option<String> {
    let project = crate::night_shift::project_of(data, conversation).unwrap_or_else(|| folder.to_owned());
    claims.iter().find(|(repo, files)| {
        let root = Path::new(repo.as_str()).parent();
        root.is_some_and(|root| Path::new(&project).starts_with(root) || std::fs::canonicalize(&project).is_ok_and(|at| at.starts_with(root)))
            || files.values().any(|claim| claim.conversation == conversation || Path::new(folder).starts_with(&claim.folder))
            // A worktree names its repository in a one-line file.
            || std::fs::read_to_string(Path::new(folder).join(".git")).is_ok_and(|text| text.trim().strip_prefix("gitdir: ").and_then(|at| std::fs::canonicalize(at).ok()).is_some_and(|at| at.starts_with(repo.as_str())))
    }).map(|(repo, _)| repo.clone())
}

#[derive(Debug, Serialize)]
pub struct Row { pub project: String, pub file: String, #[serde(flatten)] pub claim: Claim }

#[tauri::command]
pub async fn file_claims_view(state: tauri::State<'_, crate::AppState>) -> Result<Vec<Row>, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || Ok(known(&engine.data).into_iter().flat_map(|(repo, files)| {
        let project = Path::new(&repo).parent().unwrap_or(Path::new(&repo)).to_string_lossy().into_owned();
        files.into_iter().map(move |(file, claim)| Row { project: project.clone(), file, claim })
    }).collect())).await
}

#[cfg(test)]
#[path = "file_claims_tests.rs"]
mod tests;
