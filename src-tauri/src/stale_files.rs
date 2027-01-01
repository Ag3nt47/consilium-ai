//! Finds what Consilium's own work left behind and proves, one by one, that nothing is lost with it:
//!
//! - a copy of a project (night shift, code trials, update proposals, repairs) that no job knows any more,
//!   when every commit in it is also in the project, nothing in it is uncommitted, and what Git
//!   ignores in it is only what a build makes again;
//! - a `consilium/` branch whose commits are all in the project's current one.
//!
//! Whatever cannot be proven is shown with the reason and cannot be chosen. Nothing goes without
//! the person's yes to a card that names each piece, and each is proven once more just before it
//! goes. A project's own folders, its other branches and its environments are never looked at.

use crate::engine::Engine;
use crate::feature_approval::Approved;
use crate::night_copy;
use crate::restore::git;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

pub const SWITCH: &str = "stale_files";
const CHANGED: &str = "stale-files/changed";
/// A copy that is just being made has no job yet.
const SETTLED: Duration = Duration::from_secs(60 * 60);
const MOST_PROJECTS: usize = 40;
/// As many as a person reads on one card.
const MOST_AT_ONCE: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind { Copy, Branch }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub kind: Kind,
    /// The folder's name, or the branch.
    pub name: String,
    /// The project of a branch.
    #[serde(default)]
    pub project: String,
    /// What was looked at: the commit it stood on.
    pub at: String,
    /// Why nothing is lost with it.
    pub proof: String,
    #[serde(default)]
    pub bytes: u64,
}

#[derive(Debug, Serialize)]
pub struct Kept { pub name: String, pub why: String }

#[derive(Debug, Default, Serialize)]
pub struct Found { pub stale: Vec<Item>, pub kept: Vec<Kept> }

/// A piece of work some list still speaks of.
pub struct Owner { pub job: String, pub title: String, pub project: PathBuf, pub merged: bool }

/// Every job that is written down anywhere. An unreadable list is an error, never "no jobs".
fn owners(data: &Path) -> Result<Vec<Owner>, String> {
    let mut all = crate::night_shift::owners(data)?;
    all.extend(crate::evolve::owners(data)?);
    all.extend(crate::update_proposal::owners(data)?);
    all.extend(crate::repair_loop::owners(data)?);
    Ok(all)
}

fn projects(engine: &Engine, owners: &[Owner]) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = owners.iter().map(|owner| owner.project.clone()).collect();
    all.extend(engine.store.list().into_iter().filter_map(|meta| meta.workspace).map(PathBuf::from));
    // One project reached by two paths, as macOS has for its temporary folders, is one project.
    let mut seen = BTreeSet::new();
    all.into_iter().filter_map(|folder| night_copy::repo_of(&folder).ok()).filter(|repo| seen.insert(repo.canonicalize().unwrap_or_else(|_| repo.clone()))).take(MOST_PROJECTS).collect()
}

/// Also what Windows calls a junction.
fn is_link(path: &Path) -> bool { path.read_link().is_ok() }

/// Bytes in a folder, without what its links lead to.
fn weigh(folder: &Path) -> u64 {
    let (mut sum, mut left, mut open) = (0, 300_000, vec![folder.to_path_buf()]);
    while let Some(next) = open.pop() {
        for entry in std::fs::read_dir(next).into_iter().flatten().flatten() {
            if left == 0 { return sum; }
            left -= 1;
            let Ok(about) = entry.path().symlink_metadata() else { continue };
            if about.is_dir() && !is_link(&entry.path()) { open.push(entry.path()); } else if about.is_file() { sum += about.len(); }
        }
    }
    sum
}

/// Folders that installing, building or testing fills again.
const MADE_AGAIN: [&str; 22] = [
    "node_modules", "target", "dist", "build", "out", "coverage", "test-artifacts", ".build-tmp", ".next", ".nuxt", ".svelte-kit", ".vite", ".turbo", ".parcel-cache", ".gradle", ".build",
    "__pycache__", ".pytest_cache", ".mypy_cache", ".ruff_cache", ".tox", ".cache",
];

fn check_generated_name(name: &str) -> Result<(), String> {
    let name = name.to_ascii_lowercase();
    if matches!(name.as_str(), ".git" | ".npmrc" | ".netrc" | ".env" | "credentials" | "credentials.json" | "id_rsa" | "id_ed25519")
        || name.starts_with(".env.")
        || [".pem", ".key", ".p12", ".pfx", ".db", ".sqlite", ".sqlite3", ".kdbx"].iter().any(|ext| name.ends_with(ext))
    {
        return Err("A generated folder contains possible private data or repository history. Review it before clearing this copy.".into());
    }
    Ok(())
}

/// Do not treat a build directory as disposable when it has a local database,
/// credentials or repository metadata in it. A failed or too large scan also
/// leaves the job alone. Never follow shared package links to the main project.
fn check_generated(root: &Path) -> Result<(), String> {
    let mut open = vec![root.to_path_buf()];
    let mut left = 60_000;
    let started = std::time::Instant::now();
    let unknown = "The generated files could not all be checked.";
    while let Some(dir) = open.pop() {
        let meta = dir.symlink_metadata().map_err(|_| unknown)?;
        if !meta.is_dir() || is_link(&dir) { continue; }
        for entry in std::fs::read_dir(&dir).map_err(|_| unknown)? {
            if left == 0 || started.elapsed() > Duration::from_secs(2) {
                return Err(unknown.into());
            }
            left -= 1;
            let entry = entry.map_err(|_| unknown)?;
            check_generated_name(&entry.file_name().to_string_lossy())?;
            if entry.file_type().map_err(|_| unknown)?.is_dir() { open.push(entry.path()); }
        }
    }
    Ok(())
}

/// worktree::share_target may place one small build setting beside the copy.
/// Other Cargo files, including credentials, belong to the user.
fn check_cargo(dir: &Path) -> Result<(), String> {
    let keep = "There are extra or changed settings beside the copy in .cargo.";
    if is_link(dir) { return Err(keep.into()); }
    for entry in std::fs::read_dir(dir).map_err(|_| keep)? {
        let entry = entry.map_err(|_| keep)?;
        if entry.file_name() != "config.toml" || !entry.file_type().map_err(|_| keep)?.is_file()
            || entry.metadata().map_err(|_| keep)?.len() > 8192
        {
            return Err(keep.into());
        }
        let config = std::fs::read_to_string(entry.path()).map_err(|_| keep)?;
        let target = config.strip_prefix("[build]\ntarget-dir = \"").and_then(|s| s.strip_suffix("\"\n")).ok_or(keep)?;
        if target.is_empty() || target.chars().any(char::is_control) { return Err(keep.into()); }
    }
    Ok(())
}

/// The first ignored file that no build would make again: a `.env`, a database, notes.
fn precious(copy: &Path) -> Result<Option<String>, String> {
    let ignored = git(copy, &["-c", "core.quotePath=false", "ls-files", "--others", "--ignored", "--exclude-standard", "--directory", "-z"])?;
    for name in ignored.split('\0').filter(|name| !name.is_empty()) {
        let plain = name.trim_end_matches('/');
        if plain.split('/').any(|part| MADE_AGAIN.contains(&part)) {
            // In a partly tracked folder Git lists individual ignored paths.
            for part in plain.split('/') { check_generated_name(part)?; }
            if name.ends_with('/') { check_generated(&copy.join(plain))?; }
        } else if ![".pyc", ".tsbuildinfo", ".DS_Store", "Thumbs.db"].iter().any(|end| plain.ends_with(end)) {
            return Ok(Some(plain.to_owned()));
        }
    }
    Ok(None)
}

/// Why nothing is lost with this copy, or why that cannot be said.
fn prove_copy(root: &Path, projects: &[PathBuf]) -> Result<(String, String), String> {
    let mut contents = Vec::new();
    for entry in std::fs::read_dir(root).map_err(|_| "It cannot be read.")? {
        let entry = entry.map_err(|_| "An entry cannot be read.")?;
        if entry.file_name() == ".cargo" { check_cargo(&entry.path())?; }
        else { contents.push(entry.path()); }
    }
    let mut inside = contents.into_iter();
    let (Some(copy), None) = (inside.next(), inside.next()) else {
        return if std::fs::read_dir(root).is_ok_and(|mut any| any.next().is_none()) { Ok((String::new(), "It is an empty folder.".into())) } else { Err("It holds more than one copy.".into()) };
    };
    if is_link(&copy) || is_link(&copy.join(".git")) || !copy.join(".git").is_dir() { return Err("What is in it is no copy that Consilium made.".into()); }
    // The mark is set last: without it the copy was never whole, and no job began in it.
    let Ok(began) = git(&copy, &["rev-parse", "--verify", "refs/consilium/began"]) else { return Err("It was never finished being made, so what is in it cannot be told.".into()) };
    if !git(&copy, &["status", "--porcelain", "--untracked-files=all"])?.is_empty() { return Err("It holds changes that were never committed.".into()); }
    if let Some(name) = precious(&copy)? { return Err(format!("It holds “{name}”, which Git ignores and no build makes again.")); }
    let head = git(&copy, &["rev-parse", "HEAD"])?;
    let mut commits: BTreeSet<String> = git(&copy, &["for-each-ref", "--format=%(objectname)"])?.lines().map(str::to_owned).collect();
    commits.insert(head.clone());
    commits.remove(&began);
    if commits.is_empty() { return Ok((head, "No work was done in it.".into())); }
    let holds = |project: &&PathBuf| commits.iter().all(|commit| {
        git(project, &["cat-file", "-e", &format!("{commit}^{{commit}}")]).is_ok()
            && git(project, &["for-each-ref", "--contains", commit, "--count=1", "--format=%(refname)", "refs/heads"]).is_ok_and(|found| !found.is_empty())
    });
    match projects.iter().find(holds) {
        Some(project) => Ok((head, format!("Everything in it is on a branch of {}.", project.display()))),
        None => Err("It holds commits that are in no project Consilium knows.".into()),
    }
}

fn prove_branch(project: &Path, branch: &str) -> Result<(String, String), String> {
    let at = git(project, &["rev-parse", "--verify", &format!("refs/heads/{branch}")]).map_err(|_| "It is gone already.")?;
    // With no branch checked out, nothing would hold those commits for good.
    let Ok(into) = git(project, &["symbolic-ref", "--quiet", "--short", "HEAD"]) else { return Err("The project has no branch checked out, so nothing says that its work is kept.".into()) };
    let used = git(project, &["worktree", "list", "--porcelain"])?;
    if used.lines().any(|line| line == format!("branch refs/heads/{branch}")) { return Err("It is open in a folder right now.".into()); }
    if git(project, &["merge-base", "--is-ancestor", &at, "HEAD"]).is_err() { return Err("It has commits that are not merged.".into()); }
    Ok((at, format!("All its commits are in “{into}”.")))
}

pub fn look(engine: &Engine) -> Result<Found, String> {
    let owners = owners(&engine.data)?;
    let projects = projects(engine, &owners);
    let mut found = Found::default();
    let known: BTreeMap<PathBuf, &Owner> = owners.iter().map(|owner| (night_copy::root(&engine.data, &owner.job), owner)).collect();
    let folder = night_copy::folder(&engine.data);
    let mut copies: Vec<PathBuf> = std::fs::read_dir(&folder).into_iter().flatten().flatten().map(|entry| entry.path()).collect();
    copies.sort();
    for root in copies {
        let name = root.file_name().unwrap_or_default().to_string_lossy().into_owned();
        // A link is not a folder of ours, wherever it leads.
        if !root.symlink_metadata().is_ok_and(|about| about.is_dir()) || is_link(&root) { continue; }
        if let Some(owner) = known.get(&root).filter(|owner| !owner.merged) {
            found.kept.push(Kept { name, why: format!("It belongs to “{}”.", owner.title) });
            continue;
        }
        let age = root.metadata().and_then(|about| about.modified()).ok().and_then(|at| SystemTime::now().duration_since(at).ok());
        if age.is_none_or(|age| age < SETTLED) { found.kept.push(Kept { name, why: "It is less than an hour old.".into() }); continue; }
        match prove_copy(&root, &projects) {
            Ok((at, proof)) => found.stale.push(Item { kind: Kind::Copy, bytes: weigh(&root), name, project: String::new(), at, proof }),
            Err(why) => found.kept.push(Kept { name, why }),
        }
    }
    let waiting: BTreeMap<String, &Owner> = owners.iter().filter(|owner| !owner.merged).map(|owner| (night_copy::branch(&owner.job), owner)).collect();
    for project in &projects {
        for branch in git(project, &["for-each-ref", "--format=%(refname:short)", "refs/heads/consilium/"]).unwrap_or_default().lines() {
            if let Some(owner) = waiting.get(branch) { found.kept.push(Kept { name: branch.into(), why: format!("It belongs to “{}”.", owner.title) }); continue; }
            match prove_branch(project, branch) {
                Ok((at, proof)) => found.stale.push(Item { kind: Kind::Branch, name: branch.into(), project: project.to_string_lossy().into_owned(), at, proof, bytes: 0 }),
                Err(why) => found.kept.push(Kept { name: branch.into(), why }),
            }
        }
    }
    Ok(found)
}

/// Asks the person about the chosen pieces. Each must be proven now.
pub fn ask(engine: &Arc<Engine>, conversation: &str, chosen: &[String]) -> Result<String, String> {
    let items: Vec<Item> = look(engine)?.stale.into_iter().filter(|item| chosen.contains(&mark(item))).collect();
    if items.is_empty() || items.len() != chosen.len() {
        return Err("The selection changed. Look again and choose the current items.".into());
    }
    if items.len() > MOST_AT_ONCE { return Err(format!("Choose at most {MOST_AT_ONCE} at a time, so that the card can name each of them.")); }
    let items: Vec<Value> = items.into_iter().map(|item| json!({ "kind": item.kind, "name": item.name, "project": item.project, "at": item.at })).collect();
    crate::feature_approval::ask(engine, conversation, SWITCH, json!({ "items": items }))
}

// Keep the displayed revision as part of the selection, even before the approval card.
fn mark(item: &Item) -> String { json!([item.kind, item.project, item.name, item.at]).to_string() }

fn chosen(action: &Value) -> Result<Vec<Item>, String> {
    let items: Vec<Item> = action["items"].as_array().ok_or("no items")?.iter().map(|one| {
        let mut one = one.clone();
        one["proof"] = json!("");
        serde_json::from_value(one).map_err(|_| "This list cannot be read.".to_owned())
    }).collect::<Result<_, _>>()?;
    if items.is_empty() || items.len() > MOST_AT_ONCE { return Err("This list cannot be read.".into()); }
    Ok(items)
}

pub fn words(action: &Value) -> Result<String, String> {
    let named: Vec<String> = chosen(action)?.iter().map(|item| match item.kind {
        Kind::Copy => format!("the copy {}", item.name),
        Kind::Branch => format!("the merged branch {} in {}", item.name, item.project),
    }).collect();
    Ok(format!("delete for good what finished work left behind: {}. Nothing in them is missing from your projects; each is checked again first", named.join(", ")))
}

/// Proving and deleting can take a while, so the answer does not wait for it.
pub fn approved(engine: &Arc<Engine>, ok: Approved) {
    let owner = engine.clone();
    engine.background(async move { let _ = tokio::task::spawn_blocking(move || finish(&owner, &ok)).await; });
}

fn finish(engine: &Arc<Engine>, ok: &Approved) {
    let (gone, stayed) = match clear(engine, ok.action()) { Ok(done) => done, Err(why) => { let _ = engine.note(ok.conversation(), &format!("Nothing was deleted: {why}")); return; } };
    let mut said = format!("Deleted {gone} {}.", if gone == 1 { "piece" } else { "pieces" });
    for (name, why) in stayed { said.push_str(&format!("\n- {name} stays: {why}")); }
    let _ = engine.note(ok.conversation(), &said);
}

type Stayed = Vec<(String, String)>;
/// Called by `finish` alone, and by the tests. Returns how many went, and what stayed and why.
fn clear(engine: &Arc<Engine>, action: &Value) -> Result<(usize, Stayed), String> {
    let (items, now) = (chosen(action)?, look(engine)?);
    let (mut gone, mut stayed) = (0, Vec::new());
    for item in items {
        // The same thing at the same commit, proven again a moment ago.
        let still = now.stale.iter().any(|one| one.kind == item.kind && one.project == item.project && one.name == item.name && one.at == item.at);
        let done = if !still { Err("it has changed since you were asked".to_owned()) } else { match item.kind {
            Kind::Copy => night_copy::remove_folder(&night_copy::folder(&engine.data).join(&item.name)),
            // Only while it still stands on that commit.
            Kind::Branch => git(Path::new(&item.project), &["update-ref", "-d", &format!("refs/heads/{}", item.name), &item.at]).map(|_| ()),
        } };
        match done { Ok(()) => gone += 1, Err(why) => stayed.push((item.name, why)) }
    }
    engine.ui.signal(CHANGED, &json!({ "gone": gone }));
    Ok((gone, stayed))
}

#[tauri::command]
pub async fn stale_files_look(state: tauri::State<'_, crate::AppState>) -> Result<Found, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || if crate::features::is_on(&engine.data, SWITCH) { look(&engine) } else { Ok(Found::default()) }).await
}

#[tauri::command]
pub async fn stale_files_ask(state: tauri::State<'_, crate::AppState>, conversation: String, chosen: Vec<String>) -> Result<String, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || ask(&engine, &conversation, &chosen)).await
}

#[cfg(test)]
#[path = "stale_files_tests.rs"]
mod tests;
