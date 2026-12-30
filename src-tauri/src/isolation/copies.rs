//! The weakest rung: a command runs in a throwaway copy of the project, a Git worktree of its own
//! that starts with every change the person has not committed yet. What it changed there is kept as
//! a commit nobody sees, and comes into the project only when the person says so.

use crate::restore;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// What one command changed in its copy, waiting for the person.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Copy {
    pub id: String,
    pub ts: u64,
    pub conversation: String,
    pub agent: String,
    pub project: PathBuf,
    from: String,
    to: String,
    /// `A src/new.rs`: added, `M` changed, `D` deleted.
    pub files: Vec<String>,
}

fn folder(data: &Path) -> PathBuf {
    data.join("isolation").join("copies")
}

fn safe(id: &str) -> Result<&str, String> {
    if !id.is_empty() && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-') { Ok(id) } else { Err("there is no such copy".into()) }
}

fn before(id: &str) -> String { format!("copy-{id}-before") }
fn after(id: &str) -> String { format!("copy-{id}-after") }

/// Whether `project` can be copied this way: it is one Git repository.
pub fn possible(project: &Path) -> bool {
    let repos = crate::worktree::repos(project);
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    repos.len() == 1 && real(&repos[0]) == real(project)
}

/// A copy a command is running in.
pub struct Open {
    pub id: String,
    pub dir: PathBuf,
    project: PathBuf,
    from: String,
}

impl Open {
    pub fn new(data: &Path, project: &Path) -> Result<Self, String> {
        let id = uuid::Uuid::new_v4().to_string();
        let point = restore::take(project, &before(&id))?.into_iter().next().ok_or("the project could not be copied")?;
        let dir = folder(data).join(&id);
        std::fs::create_dir_all(folder(data)).map_err(|error| format!("couldn't make room for a copy: {error}"))?;
        let open = Open { id, dir: dir.clone(), project: point.repo.clone(), from: point.commit.clone() };
        restore::git(&point.repo, &["worktree", "add", "--quiet", "--detach", &dir.to_string_lossy(), &point.commit]).map_err(|error| format!("couldn't copy the project: {error}"))?;
        Ok(open)
    }

    /// Notes what changed and takes the folder away. None when nothing did.
    pub fn close(self, data: &Path, conversation: &str, agent: &str) -> Result<Option<Copy>, String> {
        let point = restore::take_one(&self.dir, &after(&self.id))?;
        let list = restore::git(&self.project, &["-c", "core.quotepath=off", "diff-tree", "-r", "--no-renames", "--name-status", &self.from, &point.commit])?;
        let files: Vec<String> = list.lines().map(|line| line.replace('\t', " ")).filter(|line| !line.is_empty()).collect();
        if files.is_empty() { return Ok(None); }
        let copy = Copy { id: self.id.clone(), ts: crate::store::now_ms(), conversation: conversation.into(), agent: agent.into(), project: self.project.clone(), from: self.from.clone(), to: point.commit, files };
        let text = serde_json::to_vec_pretty(&copy).map_err(|error| error.to_string())?;
        crate::store::write_atomic(&folder(data).join(format!("{}.json", self.id)), &text).map_err(|error| format!("couldn't note the changes: {error}"))?;
        // Kept: the two commits hold the changes until the person decides.
        Ok(Some(copy))
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // The folder goes either way. The commits stay only for a copy that was noted.
        let _ = restore::git(&self.project, &["worktree", "remove", "--force", &self.dir.to_string_lossy()]);
        let _ = std::fs::remove_dir_all(&self.dir);
        let _ = restore::git(&self.project, &["worktree", "prune"]);
        if !self.dir.with_extension("json").is_file() { forget(&self.project, &self.id); }
    }
}

fn forget(project: &Path, id: &str) {
    for name in [before(id), after(id)] { let _ = restore::git(project, &["update-ref", "-d", &format!("refs/consilium/{name}")]); }
}

pub fn list(data: &Path) -> Vec<Copy> {
    let mut out: Vec<Copy> = std::fs::read_dir(folder(data)).into_iter().flatten().flatten()
        .filter(|entry| entry.path().extension().is_some_and(|kind| kind == "json"))
        .filter_map(|entry| serde_json::from_slice(&std::fs::read(entry.path()).ok()?).ok())
        .collect();
    out.sort_by_key(|copy| std::cmp::Reverse(copy.ts));
    out
}

fn find(data: &Path, id: &str) -> Result<Copy, String> {
    let text = std::fs::read(folder(data).join(format!("{}.json", safe(id)?))).map_err(|_| "there is no such copy; it may have been brought in or thrown away already")?;
    serde_json::from_slice(&text).map_err(|error| error.to_string())
}

/// The changes as a patch, for the person to read.
pub fn patch(data: &Path, id: &str) -> Result<String, String> {
    let copy = find(data, id)?;
    let text = restore::git(&copy.project, &["diff", "--no-ext-diff", "--no-textconv", "--no-color", &copy.from, &copy.to])?;
    let text = crate::redact::scrub(&text);
    Ok(if text.len() > 200_000 { format!("{}\n[the rest is not shown]", &text[..text.floor_char_boundary(200_000)]) } else { text })
}

/// Puts the changes into the project, all of them or none.
pub fn bring_in(data: &Path, id: &str) -> Result<Copy, String> {
    let copy = find(data, id)?;
    let file = folder(data).join(format!("{id}.patch"));
    let path = file.to_string_lossy().into_owned();
    let result = restore::git(&copy.project, &["diff", "--binary", "--full-index", "--no-ext-diff", "--no-textconv", "--no-color", &format!("--output={path}"), &copy.from, &copy.to])
        .and_then(|_| restore::git(&copy.project, &["apply", "--binary", "--whitespace=nowarn", &path])
            .map_err(|error| format!("The project has changed since, so nothing was brought in: {error}")));
    let _ = std::fs::remove_file(&file);
    result?;
    discard(data, id)?;
    Ok(copy)
}

pub fn discard(data: &Path, id: &str) -> Result<(), String> {
    let copy = find(data, id)?;
    std::fs::remove_file(folder(data).join(format!("{id}.json"))).map_err(|error| error.to_string())?;
    forget(&copy.project, id);
    Ok(())
}
