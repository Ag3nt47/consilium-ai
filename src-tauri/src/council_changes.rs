//! What the council changed, for the person to read side by side before it is merged or kept.
//!
//! Four places work can be: the project folder with what is not committed, a branch (an AI's own
//! copy or any other that is not merged), a mission between its two restore points, and one
//! command box. The first three are read from Git when they are asked for. What a command box
//! changed can only be known by looking before and after, so that is done while the switch
//! `command_changes` is on, and the difference is kept with the conversation's files: it goes
//! when the conversation does.
//!
//! Nothing here changes the project. A path or a branch name that comes from the window is only
//! ever compared with what Git lists.

use crate::engine::Engine;
use crate::restore::{fits, git};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const SWITCH: &str = "command_changes";
const FOLDER: &str = "command-changes";
/// The most a person can read, and more than a window should be given.
const MOST_TEXT: usize = 600_000;
const MOST_BRANCHES: usize = 40;
/// The records of command boxes kept for one conversation.
const MOST_COMMANDS: usize = 60;
/// What Git compares when a repository has no commit yet.
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind { Uncommitted, Branch, Mission, Command }

/// One set of changes. `kind`, `repo` and `name` together say which.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Source {
    pub kind: Kind,
    /// The repository's folder inside the project; empty when the project is the repository.
    pub repo: String,
    pub name: String,
    pub title: String,
    pub detail: String,
    /// The AI whose work it is, where that is known.
    pub agent: Option<String>,
    pub ts: u64,
    pub files: u64,
    pub added: u64,
    pub removed: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Listed {
    pub sources: Vec<Source>,
    /// Why there is less than there might be, in a sentence. Empty when nothing is missing.
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Patch { pub patch: String, pub cut: bool }

/// What one command box changed, as it is kept.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Record {
    ts: u64,
    agent: String,
    /// The first line of the command.
    command: String,
    files: u64,
    added: u64,
    removed: u64,
    patch: String,
    cut: bool,
}

/// The files of a project before a command ran.
pub struct Before { folder: PathBuf, trees: Vec<(PathBuf, String)> }

fn inside(workspace: &Path, repo: &Path) -> String {
    repo.strip_prefix(workspace).map(|path| path.to_string_lossy().replace('\\', "/")).unwrap_or_default()
}

fn compare(folder: &str, extra: &[&str]) -> Vec<String> {
    let place = if folder.is_empty() { String::new() } else { format!("{folder}/") };
    // The prefixes are given because the person's own settings may leave them out, and the window
    // reads file names by them.
    let mut args: Vec<String> = ["diff", "--no-ext-diff", "--no-textconv", "--no-color", "--find-renames"].map(String::from).to_vec();
    args.extend([format!("--src-prefix=a/{place}"), format!("--dst-prefix=b/{place}")]);
    args.extend(extra.iter().map(|arg| arg.to_string()));
    args
}

fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    git(repo, &args.iter().map(String::as_str).collect::<Vec<_>>())
}

/// Files, lines added and lines removed.
fn size(repo: &Path, from: &str, to: &str) -> (u64, u64, u64) {
    let text = run(repo, &compare("", &["--shortstat", from, to, "--"])).unwrap_or_default();
    let count = |word: &str| text.split(',').find(|part| part.contains(word))
        .and_then(|part| part.split_whitespace().next()?.parse().ok()).unwrap_or(0);
    (count("file"), count("insertion"), count("deletion"))
}

fn shorten(text: String) -> (String, bool) {
    // Kept and shown text has its secrets masked, like everything else an AI wrote.
    let text = crate::redact::scrub(&text);
    if text.len() <= MOST_TEXT { return (text, false) }
    let end = text[..text.floor_char_boundary(MOST_TEXT)].rfind('\n').unwrap_or(0);
    (text[..end].to_owned(), true)
}

fn between(workspace: &Path, pairs: &[(PathBuf, String, String)]) -> Result<(String, bool), String> {
    let mut all = String::new();
    for (repo, from, to) in pairs {
        let text = run(repo, &compare(&inside(workspace, repo), &["--unified=3", from, to, "--"]))?;
        if !text.is_empty() { all.push_str(&text); all.push('\n'); }
    }
    Ok(shorten(all))
}

/// What the files of a repository hold now. Git is given a copy of them for that, so a folder with
/// gigabytes that Git does not know is refused first.
fn fingerprint(repo: &Path) -> Result<String, String> {
    fits(repo)?;
    crate::restore::fingerprint(repo)
}

fn head(repo: &Path) -> String {
    git(repo, &["rev-parse", "--verify", "--quiet", "HEAD"]).ok().filter(|head| !head.is_empty()).unwrap_or_else(|| EMPTY_TREE.into())
}

/// A branch with work that is not merged: its name, the time of its last commit, and its subject.
fn branches(repo: &Path) -> Vec<(String, u64, String)> {
    let count = format!("--count={MOST_BRANCHES}");
    git(repo, &["for-each-ref", "--no-merged=HEAD", "--sort=-committerdate", &count, "--format=%(refname:lstrip=2)%09%(committerdate:unix)%09%(contents:subject)", "refs/heads"])
        .unwrap_or_default().lines().filter_map(|line| {
            let mut parts = line.splitn(3, '\t');
            Some((parts.next()?.to_owned(), parts.next()?.parse::<u64>().ok()? * 1000, parts.next().unwrap_or_default().to_owned()))
        }).collect()
}

/// The AI a branch belongs to, and its own copy of the project while there is one.
fn copy_of(data: &Path, workspace: &Path, repo: &Path, branch: &str) -> (Option<String>, Option<PathBuf>) {
    let Some(agent) = branch.strip_prefix("consilium/").filter(|name| !crate::night_copy::is_job_branch(branch) && !name.contains('/')) else { return (None, None) };
    let name = repo.file_name().unwrap_or_default();
    let copy = crate::worktree::agent_root(data, workspace, agent).join(name);
    (Some(agent.to_owned()), copy.join(".git").exists().then_some(copy))
}

/// Where a branch left the person's own, and what it holds now with what its AI has not committed.
fn branch_ends(repo: &Path, branch: &str, copy: Option<&Path>) -> Result<(String, String), String> {
    let branch = format!("refs/heads/{branch}");
    let from = git(repo, &["merge-base", "HEAD", &branch]).unwrap_or_else(|_| EMPTY_TREE.into());
    let to = match copy { Some(copy) => fingerprint(copy)?, None => branch };
    Ok((from, to))
}

/// The branches with changes to read: those not merged, and an AI's copy with nothing committed yet.
fn open_branches(data: &Path, workspace: &Path, repo: &Path) -> Vec<(String, u64, String)> {
    let mut all = branches(repo);
    for copy in crate::worktree::list(data, workspace).into_iter().filter(|copy| copy.uncommitted > 0) {
        if repo.file_name().is_some_and(|name| name.to_string_lossy() == copy.repo) && !all.iter().any(|(name, ..)| *name == copy.branch) {
            all.push((copy.branch, crate::store::now_ms(), "Nothing committed yet".into()));
        }
    }
    all
}

fn uncommitted(repo: &Path) -> Result<Option<(String, String)>, String> {
    if git(repo, &["status", "--porcelain"])?.is_empty() { return Ok(None) }
    Ok(Some((head(repo), fingerprint(repo)?)))
}

fn records(files: &Path) -> Vec<(String, Record)> {
    let mut all: Vec<(String, Record)> = std::fs::read_dir(files.join(FOLDER)).into_iter().flatten().flatten().filter_map(|entry| {
        let path = entry.path();
        let name = path.file_stem()?.to_str()?.to_owned();
        Some((name, serde_json::from_slice(&std::fs::read(&path).ok()?).ok()?))
    }).collect();
    all.sort_by_key(|(_, record)| std::cmp::Reverse(record.ts));
    all
}

pub fn list(engine: &Engine, conversation: &str, workspace: &Path) -> Result<Listed, String> {
    let (mut sources, mut missing) = (Vec::new(), Vec::new());
    let repos = crate::worktree::repos(workspace);
    for repo in &repos {
        let place = inside(workspace, repo);
        let at = |title: String| if place.is_empty() { title } else { format!("{title} in {place}") };
        if let Some((from, to)) = uncommitted(repo).unwrap_or_else(|why| { missing.push(format!("What is not committed could not be read: {why}.")); None }) {
            let (files, added, removed) = size(repo, &from, &to);
            sources.push(Source {
                kind: Kind::Uncommitted, repo: place.clone(), name: String::new(), title: at("Not committed yet".into()),
                detail: "Everything in the project folder since the last commit".into(), agent: None, ts: crate::store::now_ms(), files, added, removed,
            });
        }
        for (branch, ts, subject) in open_branches(&engine.data, workspace, repo) {
            let (agent, copy) = copy_of(&engine.data, workspace, repo, &branch);
            let Ok((from, to)) = branch_ends(repo, &branch, copy.as_deref()) else { continue };
            let (files, added, removed) = size(repo, &from, &to);
            if files == 0 { continue }
            sources.push(Source {
                kind: Kind::Branch, repo: place.clone(), title: at(branch.clone()), name: branch,
                detail: crate::redact::scrub(&subject), agent, ts, files, added, removed,
            });
        }
    }
    for mission in crate::mission::list(&engine.data, conversation).unwrap_or_default() {
        let Some(report) = mission.report.as_ref().filter(|report| report.files > 0) else { continue };
        sources.push(Source {
            kind: Kind::Mission, repo: String::new(), name: mission.id.clone(), title: format!("Mission: {}", first_line(&mission.goal, 90)),
            detail: "Between its start and its end".into(), agent: None, ts: mission.ended.unwrap_or(mission.started),
            files: report.files as u64, added: report.added, removed: report.removed,
        });
    }
    let kept = records(&engine.store.files_dir(conversation));
    for (name, record) in kept {
        sources.push(Source {
            kind: Kind::Command, repo: String::new(), name, title: record.command, detail: "Changed while this command ran".into(),
            agent: Some(record.agent), ts: record.ts, files: record.files, added: record.added, removed: record.removed,
        });
    }
    if repos.is_empty() { missing.push("This project folder is not a Git project, so there is nothing to compare its files with.".into()); }
    Ok(Listed { sources, note: missing.join(" ") })
}

pub fn patch(engine: &Engine, conversation: &str, workspace: &Path, kind: Kind, repo: &str, name: &str) -> Result<Patch, String> {
    let gone = || "These changes are no longer there. Read the list again.".to_string();
    let find = || crate::worktree::repos(workspace).into_iter().find(|path| inside(workspace, path) == repo).ok_or_else(gone);
    let (patch, cut) = match kind {
        Kind::Uncommitted => {
            let repo = find()?;
            let (from, to) = uncommitted(&repo)?.ok_or_else(gone)?;
            between(workspace, &[(repo, from, to)])?
        }
        Kind::Branch => {
            let repo = find()?;
            // Only a name that Git itself listed is ever handed back to it.
            let (branch, ..) = open_branches(&engine.data, workspace, &repo).into_iter().find(|(branch, ..)| branch == name).ok_or_else(gone)?;
            let (_, copy) = copy_of(&engine.data, workspace, &repo, &branch);
            let (from, to) = branch_ends(&repo, &branch, copy.as_deref())?;
            between(workspace, &[(repo, from, to)])?
        }
        Kind::Mission => {
            let (before, after) = crate::mission::points(&engine.data, conversation, name).ok_or_else(gone)?;
            let pairs: Vec<_> = before.into_iter().filter_map(|from| {
                let to = after.iter().find(|to| to.repo == from.repo)?;
                Some((from.repo, from.commit, to.commit.clone()))
            }).collect();
            between(workspace, &pairs)?
        }
        Kind::Command => {
            let (_, record) = records(&engine.store.files_dir(conversation)).into_iter().find(|(kept, _)| kept == name).ok_or_else(gone)?;
            (record.patch, record.cut)
        }
    };
    Ok(Patch { patch, cut })
}

fn first_line(text: &str, most: usize) -> String {
    let line = text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("(empty)");
    if line.chars().count() <= most { line.to_owned() } else { line.chars().take(most - 1).chain(['…']).collect() }
}

fn look(folder: &Path) -> Option<Before> {
    let trees: Vec<(PathBuf, String)> = crate::worktree::repos(folder).into_iter()
        .filter_map(|repo| match fingerprint(&repo) {
            Ok(tree) => Some((repo, tree)),
            Err(why) => { eprintln!("what a command changes is not kept: {why}"); None }
        }).collect();
    (!trees.is_empty()).then(|| Before { folder: folder.to_owned(), trees })
}

/// Looks at the project before a command box runs, while the switch is on.
pub async fn before(engine: &Arc<Engine>, folder: &Path) -> Option<Before> {
    if !crate::features::is_on(&engine.data, SWITCH) { return None }
    let folder = folder.to_owned();
    tokio::task::spawn_blocking(move || look(&folder)).await.ok().flatten()
}

/// Keeps what is different after it. A command that changed nothing leaves nothing. A failure here
/// is only reported: the command itself has run, and its result matters more.
pub async fn after(engine: &Arc<Engine>, conversation: &str, event: &str, index: usize, agent: &str, code: &str, before: Option<Before>) {
    let Some(before) = before else { return };
    let (engine, conversation, name, agent, command) = (engine.clone(), conversation.to_owned(), format!("{event}-{index}"), agent.to_owned(), first_line(&crate::redact::scrub(code), 120));
    let kept = tokio::task::spawn_blocking(move || {
        let made = keep(&engine.store.files_dir(&conversation), &name, &agent, command, &before)?;
        if made { engine.ui.signal("command_changes/changed", &serde_json::json!({ "conversation": conversation })); }
        Ok::<_, String>(())
    }).await;
    if let Ok(Err(why)) = kept { eprintln!("what a command changed could not be kept: {why}"); }
}

fn keep(files: &Path, name: &str, agent: &str, command: String, before: &Before) -> Result<bool, String> {
    let mut pairs = Vec::new();
    let (mut count, mut added, mut removed) = (0, 0, 0);
    for (repo, from) in &before.trees {
        let to = fingerprint(repo)?;
        if to == *from { continue }
        let more = size(repo, from, &to);
        (count, added, removed) = (count + more.0, added + more.1, removed + more.2);
        pairs.push((repo.clone(), from.clone(), to));
    }
    if pairs.is_empty() { return Ok(false) }
    let (patch, cut) = between(&before.folder, &pairs)?;
    let dir = files.join(FOLDER);
    let fail = |e: std::io::Error| e.to_string();
    std::fs::create_dir_all(&dir).map_err(fail)?;
    let record = Record { ts: crate::store::now_ms(), agent: agent.into(), command, files: count, added, removed, patch, cut };
    let safe: String = name.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
    crate::store::write_atomic(&dir.join(format!("{safe}.json")), &serde_json::to_vec(&record).map_err(|e| e.to_string())?).map_err(fail)?;
    for (old, _) in records(files).into_iter().skip(MOST_COMMANDS) {
        let _ = std::fs::remove_file(dir.join(format!("{old}.json")));
    }
    Ok(true)
}

#[tauri::command]
pub async fn council_changes_list(state: tauri::State<'_, crate::AppState>, conversation: String) -> Result<Listed, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        let folder = crate::command_workspace(&engine, &conversation)?;
        list(&engine, &conversation, &folder)
    }).await
}

#[tauri::command]
pub async fn council_changes_patch(state: tauri::State<'_, crate::AppState>, conversation: String, kind: Kind, repo: String, name: String) -> Result<Patch, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        let folder = crate::command_workspace(&engine, &conversation)?;
        patch(&engine, &conversation, &folder, kind, &repo, &name)
    }).await
}

#[cfg(test)]
#[path = "council_changes_tests.rs"]
mod tests;
