//! The copy of the project one night-shift job works in.
//!
//! It is a clone on this computer with its links to anywhere else taken off, so a stray
//! `git push` in it has nowhere to go and the person's own files are never open in it. What a
//! job made comes back as one branch, `consilium/night-<job>`, which the person merges or throws
//! away. Changes the person has not committed are not in the copy, because Git has not got them.

use crate::restore::{fingerprint, git};
use crate::worktree::plain;
use std::path::{Path, PathBuf};

const FOLDER: &str = "night";

fn short(job: &str) -> String {
    job.chars().filter(char::is_ascii_alphanumeric).take(8).collect()
}

/// What the work is for and its short name. A night-shift job has a bare id; a trial of another
/// feature has the feature's word before it, as in `evolve:<id>`, and a repair (see `repair_loop`)
/// has an id that begins with `repair-`.
fn named(job: &str) -> (&str, String) {
    match job.split_once(':').or_else(|| job.strip_prefix("repair-").map(|id| ("repair", id))) {
        Some((kind, id)) => (kind, short(id)),
        None => (FOLDER, short(job)),
    }
}

pub fn branch(job: &str) -> String {
    let (kind, name) = named(job);
    format!("consilium/{kind}-{name}")
}

pub(crate) fn root(data: &Path, job: &str) -> PathBuf {
    let (kind, name) = named(job);
    data.join(FOLDER).join(if kind == FOLDER { name } else { format!("{kind}-{name}") })
}

/// Whether a branch holds work of one of these jobs, and not an AI's own.
pub fn is_job_branch(branch: &str) -> bool {
    branch.strip_prefix("consilium/").is_some_and(|name| [FOLDER, "evolve", "update", "repair"].iter().any(|kind| name.strip_prefix(kind).is_some_and(|rest| rest.starts_with('-'))))
}

/// Where all copies are.
pub fn folder(data: &Path) -> PathBuf { data.join(FOLDER) }

/// The one repository of a project folder.
pub fn repo_of(project: &Path) -> Result<PathBuf, String> {
    match crate::worktree::repos(project).as_slice() {
        [one] if one == project => Ok(one.clone()),
        [] => Err("The night shift needs a project folder that is a Git project, so that its work can be kept apart from yours.".into()),
        _ => Err("Choose the folder of one Git project; this one holds several.".into()),
    }
}

/// Makes the job's copy, or finds the one it already has. Returns its folder and the commit it
/// began from.
pub fn make(data: &Path, project: &Path, job: &str) -> Result<(PathBuf, String), String> {
    let repo = repo_of(project)?;
    let name = repo.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| "project".into());
    let (root, base) = (root(data, job), git(&repo, &["rev-parse", "--verify", "HEAD"]).map_err(|_| "This project has no commit yet.".to_string())?);
    let copy = root.join(name);
    if copy.join(".git").is_dir() {
        if let Ok(began) = git(&copy, &["rev-parse", "--verify", "refs/consilium/began"]) {
            return Ok((copy, began));
        }
    }
    // Cut off while it was being made.
    remove_folder(&root)?;
    std::fs::create_dir_all(&root).map_err(|e| format!("couldn't create {}: {e}", root.display()))?;
    let made = (|| {
        git(&repo, &["clone", "--quiet", "--no-tags", "--", &plain(&repo).to_string_lossy(), &plain(&copy).to_string_lossy()])?;
        for remote in git(&copy, &["remote"])?.lines() {
            git(&copy, &["remote", "remove", remote])?;
        }
        git(&copy, &["switch", "--quiet", "-C", &branch(job), &base])?;
        // The AIs commit here: under the person's name where the project has one.
        for (key, otherwise) in [("user.name", "Consilium"), ("user.email", "consilium@localhost")] {
            let value = git(&repo, &["config", "--get", key]).ok().filter(|value| !value.is_empty());
            git(&copy, &["config", key, value.as_deref().unwrap_or(otherwise)])?;
        }
        // Nobody is there to type a passphrase.
        git(&copy, &["config", "commit.gpgsign", "false"])?;
        crate::worktree::share_builds(&repo, &copy, &root);
        // `node_modules/` in a .gitignore means a folder, and here it is a link.
        let exclude = copy.join(".git").join("info").join("exclude");
        let known = std::fs::read_to_string(&exclude).unwrap_or_default();
        std::fs::create_dir_all(copy.join(".git").join("info")).and_then(|_| std::fs::write(&exclude, format!("{known}\n/node_modules\n"))).map_err(|e| e.to_string())?;
        // Last, so that a copy that has it is whole.
        git(&copy, &["update-ref", "refs/consilium/began", &base])
    })();
    if let Err(why) = made {
        let _ = remove_folder(&root);
        return Err(format!("The copy of the project could not be made: {why}"));
    }
    Ok((copy, base))
}

/// Commits what the AIs left uncommitted. Returns the newest commit.
pub fn commit(copy: &Path, title: &str) -> Result<String, String> {
    if !git(copy, &["status", "--porcelain"])?.is_empty() {
        git(copy, &["add", "--all", "--", "."])?;
        git(copy, &["commit", "--quiet", "--no-verify", "--no-gpg-sign", "-m", title])?;
    }
    git(copy, &["rev-parse", "HEAD"])
}

/// Puts the copy back to `commit`, throwing away everything since.
pub fn back_to(copy: &Path, commit: &str) -> Result<(), String> {
    git(copy, &["reset", "--quiet", "--hard", commit])?;
    git(copy, &["clean", "--quiet", "-fd"]).map(|_| ())
}

/// `back_to`, and without the files Git ignores as well: the copy is what a fresh clone would be. The
/// link to the project's packages stays.
pub fn only_committed(copy: &Path, commit: &str) -> Result<(), String> {
    git(copy, &["reset", "--quiet", "--hard", commit])?;
    git(copy, &["clean", "--quiet", "-ffdx", "-e", "/node_modules"]).map(|_| ())
}

/// The files that differ from `base` right now, with what is not committed.
pub fn touched(copy: &Path, base: &str) -> Result<Vec<String>, String> {
    let changed = git(copy, &["-c", "core.quotePath=false", "diff", "--name-only", "--no-renames", base])?;
    let new = git(copy, &["-c", "core.quotePath=false", "ls-files", "--others", "--exclude-standard"])?;
    let mut all: Vec<String> = changed.lines().chain(new.lines()).map(str::to_owned).collect();
    all.sort();
    all.dedup();
    Ok(all)
}

/// The most a person can read before merging, and more than a window should be given.
const PATCH: usize = 600_000;

/// What a job changed, as a patch: from its branch once it is delivered, and until then from its
/// copy with what is not committed. Whether some was left out goes with it.
pub fn patch(project: &Path, copy: Option<&Path>, job: &str, base: &str) -> Result<(String, bool), String> {
    patch_at(project, copy, job, base, None)
}

/// For a finished job, compare the delivered tip with the saved commit. Use the object ID
/// returned by Git for both diff and merge so a later branch move cannot substitute other work.
fn checked_tip(repo: &Path, branch: &str, commit: &str) -> Result<String, String> {
    let tip = git(repo, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")])?;
    if tip != commit {
        return Err(format!("{branch} has changed since the job finished. Check the branch in Git before merging."));
    }
    Ok(tip)
}

pub fn patch_at(project: &Path, copy: Option<&Path>, job: &str, base: &str, expected: Option<&str>) -> Result<(String, bool), String> {
    let plain = ["diff", "--no-ext-diff", "--no-textconv", "--no-color", "--find-renames", "--unified=3"];
    let branch = branch(job);
    let repo = repo_of(project)?;
    let delivered = match expected {
        Some(commit) => Some(checked_tip(&repo, &branch, commit)?),
        None => git(&repo, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")]).ok(),
    };
    let text = if let Some(tip) = delivered {
        git(&repo, &[&plain[..], &[base, tip.as_str()]].concat())?
    } else if let Some(copy) = copy.filter(|copy| copy.join(".git").exists()) {
        git(copy, &[&plain[..], &[base]].concat())?
    } else {
        return Err("This job's work is no longer kept.".into());
    };
    if text.len() <= PATCH {
        return Ok((text, false));
    }
    let end = text[..text.floor_char_boundary(PATCH)].rfind('\n').unwrap_or(0);
    Ok((text[..end].to_owned(), true))
}

pub fn state(copy: &Path) -> Result<String, String> {
    fingerprint(copy)
}

/// Brings the job's commits into the project as its own branch. Nothing the person has open changes.
pub fn deliver(project: &Path, copy: &Path, job: &str, commit: &str) -> Result<(), String> {
    let branch = branch(job);
    git(&repo_of(project)?, &["fetch", "--quiet", "--no-tags", "--no-write-fetch-head", &plain(copy).to_string_lossy(), &format!("+{commit}:refs/heads/{branch}")])
        .map(|_| ())
        .map_err(|why| format!("The finished work could not be brought back as the branch {branch}: {why}"))
}

/// Merges a delivered branch into what the person has checked out. With `only_onto`, only while
/// that is still the commit the work was checked on. A conflict is backed out.
#[cfg(test)]
pub fn merge(project: &Path, job: &str, title: &str, only_onto: Option<&str>) -> Result<(), String> {
    let message = if named(job).0 == FOLDER { format!("Night shift: {title}") } else { title.to_owned() };
    merge_as(project, job, &message, only_onto)
}

/// `merge` with the whole message of the merge.
pub fn merge_as(project: &Path, job: &str, message: &str, only_onto: Option<&str>) -> Result<(), String> {
    merge_at(project, job, message, only_onto, None)
}

pub fn merge_at(project: &Path, job: &str, message: &str, only_onto: Option<&str>, expected: Option<&str>) -> Result<(), String> {
    let repo = repo_of(project)?;
    if git(&repo, &["symbolic-ref", "--quiet", "HEAD"]).is_err() {
        return Err("The project has no branch checked out.".into());
    }
    if only_onto.is_some_and(|base| git(&repo, &["rev-parse", "HEAD"]).as_deref() != Ok(base)) {
        return Err("The project has moved on since this was checked.".into());
    }
    if !git(&repo, &["status", "--porcelain", "--untracked-files=no"])?.is_empty() {
        return Err("The project has changes that are not committed. Commit them first.".into());
    }
    let branch = branch(job);
    let tip = expected.map(|commit| checked_tip(&repo, &branch, commit)).transpose()?;
    git(&repo, &["merge", "--quiet", "--no-ff", "--no-gpg-sign", "-m", message, tip.as_deref().unwrap_or(&branch)]).map(|_| ()).map_err(|why| {
        let _ = git(&repo, &["merge", "--abort"]);
        format!("{branch} could not be merged, and nothing was changed. {why}")
    })
}

/// Whether the person already has the job's work, however they merged it.
pub fn merged(project: &Path, job: &str) -> bool {
    repo_of(project).is_ok_and(|repo| git(&repo, &["merge-base", "--is-ancestor", &branch(job), "HEAD"]).is_ok())
}

/// A finished job's branch can be moved or deleted. Only the saved object ID proves inclusion.
pub fn merged_commit(project: &Path, commit: &str) -> bool {
    matches!(commit.len(), 40 | 64) && commit.bytes().all(|byte| byte.is_ascii_hexdigit())
        && repo_of(project).is_ok_and(|repo| git(&repo, &["merge-base", "--is-ancestor", commit, "HEAD"]).is_ok())
}

/// Removes the copy, and with `branch_too` the job's branch in the project.
pub fn remove(data: &Path, project: &Path, job: &str, branch_too: bool) -> Result<(), String> {
    remove_folder(&root(data, job))?;
    if branch_too {
        if let Ok(repo) = repo_of(project) {
            let branch = branch(job);
            if git(&repo, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")]).is_ok() {
                git(&repo, &["branch", "--quiet", "-D", &branch])?;
            }
        }
    }
    Ok(())
}

pub(crate) fn remove_folder(root: &Path) -> Result<(), String> {
    if !root.exists() {
        return Ok(());
    }
    // The packages are the project's own, linked: the link goes, never what it points to.
    for copy in std::fs::read_dir(root).into_iter().flatten().flatten() {
        crate::worktree::unlink_packages(&copy.path())?;
    }
    std::fs::remove_dir_all(root).map_err(|e| format!("couldn't remove {}: {e}", root.display()))
}

#[cfg(test)]
#[path = "night_copy_tests.rs"]
mod tests;
