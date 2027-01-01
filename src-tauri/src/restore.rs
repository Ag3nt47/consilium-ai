//! Restore points: what a project's files looked like at one moment, and a way back.
//!
//! A point is a Git commit that nothing but a private ref (`refs/consilium/…`) names. It is made
//! with an index of its own, so the person's branch, staged changes and stash are never touched.
//! It holds every file Git would track, saved or not, except ignored ones. Only Git repositories
//! have one; for any other folder the caller is told so, and offers no undo.
//!
//! Going back restores only the files that changed between two points, and leaves alone every one
//! of those that was edited again since. What it is about to replace is saved as a point first.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// New files are copied into the repository's store, so a folder of videos is not taken along.
const MAX_NEW_BYTES: u64 = 500 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Point {
    pub repo: PathBuf,
    /// The commit that holds the files.
    pub commit: String,
    /// The person's own commit and branch at that moment.
    pub head: Option<String>,
    pub branch: Option<String>,
    /// How the text files ended their lines, where Git converts them. None where it does not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endings: Option<Endings>,
}

/// Git keeps converted text with LF, so what a file had on disk is noted beside the point: most
/// files of a project agree, and only the others are named.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Endings {
    pub crlf: bool,
    pub others: BTreeSet<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum How {
    Added,
    Changed,
    Deleted,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Change {
    /// Relative to the project folder, with `/`.
    pub path: String,
    pub how: How,
    /// Lines; none for a file that is not text.
    pub added: Option<u64>,
    pub removed: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Undone {
    pub restored: Vec<String>,
    /// Edited again since, and so left as they are.
    pub kept: Vec<String>,
}

fn git_with(repo: &Path, index: Option<&Path>, input: Option<&[u8]>, args: &[&str]) -> Result<Vec<u8>, String> {
    let mut command = Command::new("git");
    // `core.hooksPath`: a repository's own hooks are programs, and nothing here asks for one.
    command.arg("-C").arg(repo).args(["--literal-pathspecs", "-c", "core.quotePath=false", "-c", "core.hooksPath=/dev/null", "-c", "gc.auto=0"]).args(args);
    command.env("GIT_TERMINAL_PROMPT", "0").env("GIT_OPTIONAL_LOCKS", "0");
    for role in ["AUTHOR", "COMMITTER"] {
        command.env(format!("GIT_{role}_NAME"), "Consilium").env(format!("GIT_{role}_EMAIL"), "consilium@localhost");
    }
    match index {
        Some(index) => command.env("GIT_INDEX_FILE", index),
        None => command.env_remove("GIT_INDEX_FILE"),
    };
    command.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = command.spawn().map_err(|e| format!("couldn't run git: {e}"))?;
    let writer = child.stdin.take().zip(input.map(<[u8]>::to_vec)).map(|(mut pipe, input)| std::thread::spawn(move || pipe.write_all(&input)));
    let out = child.wait_with_output().map_err(|e| format!("couldn't run git: {e}"))?;
    if let Some(writer) = writer {
        let _ = writer.join();
    }
    if out.status.success() {
        Ok(out.stdout)
    } else {
        Err(format!("git {}: {}", args.first().unwrap_or(&""), String::from_utf8_lossy(&out.stderr).trim()))
    }
}

pub(crate) fn git(repo: &Path, args: &[&str]) -> Result<String, String> {
    git_with(repo, None, None, args).map(|out| String::from_utf8_lossy(&out).trim().to_string())
}

/// Only this fixed listing needs attribute matching. All caller-supplied paths
/// elsewhere stay literal. Keep NUL separators and leading whitespace intact.
pub(crate) fn index_paths(repo: &Path) -> Result<Vec<u8>, String> {
    let mut args = vec![
        "--no-literal-pathspecs", "-c", "core.fsmonitor=false", "ls-files", "-z",
        "--cached", "--others", "--exclude-standard", "--", ".",
    ];
    args.extend(crate::project_ignore::GENERATED_EXCLUSIONS);
    git_with(repo, None, None, &args)
}

/// An index file of our own beside the repository's, removed again when it is dropped.
struct Index(PathBuf);

impl Index {
    fn new(repo: &Path) -> Result<Self, String> {
        let folder = PathBuf::from(git(repo, &["rev-parse", "--absolute-git-dir"])?);
        let ours = folder.join(format!("consilium-{}.index", uuid::Uuid::new_v4()));
        // The person's index as a start: Git then reads only the files that changed.
        let theirs = folder.join("index");
        if theirs.exists() {
            std::fs::copy(&theirs, &ours).map_err(|e| format!("couldn't prepare a restore point: {e}"))?;
            // Git reads a file again when it is as new as the index. A copy made now would look newer
            // than a change of a moment ago, and that change would be missed.
            let time = std::fs::metadata(&theirs).and_then(|about| about.modified());
            time.and_then(|time| std::fs::File::options().write(true).open(&ours)?.set_modified(time)).map_err(|e| format!("couldn't prepare a restore point: {e}"))?;
        }
        Ok(Self(ours))
    }
}

impl Drop for Index {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        let _ = std::fs::remove_file(self.0.with_extension("index.lock"));
    }
}

fn paths(raw: &[u8]) -> Vec<String> {
    raw.split(|byte| *byte == 0).filter(|path| !path.is_empty()).map(|path| String::from_utf8_lossy(path).into_owned()).collect()
}

fn ref_name(name: &str) -> String {
    let safe: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '-' }).collect();
    format!("refs/consilium/{safe}")
}

/// Which files Git keeps with LF have CRLF on disk and which LF. Reading them all takes time, so
/// it is done only where the settings make Git convert.
fn endings(repo: &Path, index: &Path) -> Result<Option<Endings>, String> {
    let converts = git(repo, &["config", "--get", "core.autocrlf"]).is_ok_and(|value| !matches!(value.to_ascii_lowercase().as_str(), "" | "false" | "no" | "off" | "0"));
    if !converts && !repo.join(".gitattributes").exists() {
        return Ok(None);
    }
    let raw = git_with(repo, Some(index), None, &["ls-files", "--eol", "-z"])?;
    let (mut crlf, mut lf) = (BTreeSet::new(), BTreeSet::new());
    for line in paths(&raw) {
        let Some((about, path)) = line.split_once('\t') else { continue };
        match about.split_whitespace().take(2).collect::<Vec<_>>()[..] {
            ["i/lf", "w/crlf"] => crlf.insert(path.to_owned()),
            ["i/lf", "w/lf"] => lf.insert(path.to_owned()),
            _ => false,
        };
    }
    let mostly = crlf.len() > lf.len();
    Ok(Some(Endings { crlf: mostly, others: if mostly { lf } else { crlf } }))
}

/// Gives a file that Git just wrote the line endings it had. A file with both kinds, which Git
/// does not remember, keeps the ones Git gave it.
fn restore_endings(repo: &Path, index: &Path, endings: &Endings, restored: &BTreeSet<&str>) -> Result<(), String> {
    let raw = git_with(repo, Some(index), None, &["ls-files", "--eol", "-z"])?;
    for line in paths(&raw) {
        let Some((about, path)) = line.split_once('\t') else { continue };
        if !restored.contains(path) {
            continue;
        }
        let had_crlf = endings.crlf != endings.others.contains(path);
        let has_crlf = match about.split_whitespace().take(2).collect::<Vec<_>>()[..] {
            ["i/lf", "w/crlf"] => true,
            ["i/lf", "w/lf"] => false,
            _ => continue,
        };
        if had_crlf == has_crlf {
            continue;
        }
        let file = repo.join(path);
        let now = std::fs::read(&file).map_err(|e| format!("couldn't read {}: {e}", file.display()))?;
        let mut then = Vec::with_capacity(now.len());
        for (at, byte) in now.iter().enumerate() {
            match byte {
                b'\r' if !had_crlf && now.get(at + 1) == Some(&b'\n') => {}
                b'\n' if had_crlf => then.extend(b"\r\n"),
                _ => then.push(*byte),
            }
        }
        std::fs::write(&file, then).map_err(|e| format!("couldn't write {}: {e}", file.display()))?;
    }
    Ok(())
}

fn written(repo: &Path) -> Result<(Index, String), String> {
    let index = Index::new(repo)?;
    git_with(repo, Some(&index.0), None, &["add", "--all", "--", "."])?;
    let tree = String::from_utf8_lossy(&git_with(repo, Some(&index.0), None, &["write-tree"])?).trim().to_string();
    Ok((index, tree))
}

/// A name for exactly what the files of a repository hold now: the same files give the same name.
pub(crate) fn fingerprint(repo: &Path) -> Result<String, String> {
    written(repo).map(|(_, tree)| tree)
}

/// Refuses a repository with more files Git does not know yet than Git should be given a copy of.
pub(crate) fn fits(repo: &Path) -> Result<(), String> {
    let new = paths(&git_with(repo, None, None, &["ls-files", "--others", "--exclude-standard", "-z"])?);
    let size: u64 = new.iter().filter_map(|path| std::fs::symlink_metadata(repo.join(path)).ok()).map(|file| file.len()).sum();
    if size > MAX_NEW_BYTES {
        return Err(format!("{} holds {} MB of files Git does not know yet, too much to keep a copy of", repo.display(), size / 1024 / 1024));
    }
    Ok(())
}

pub(crate) fn take_one(repo: &Path, name: &str) -> Result<Point, String> {
    fits(repo)?;
    let (index, tree) = written(repo)?;
    let endings = endings(repo, &index.0)?;
    let head = git(repo, &["rev-parse", "--verify", "--quiet", "HEAD"]).ok().filter(|head| !head.is_empty());
    let mut args = vec!["commit-tree", &tree, "-m", "Consilium restore point"];
    if let Some(head) = &head {
        args.extend(["-p", head]);
    }
    let commit = git(repo, &args)?;
    git(repo, &["update-ref", &ref_name(name), &commit])?;
    let branch = git(repo, &["symbolic-ref", "--short", "--quiet", "HEAD"]).ok().filter(|branch| !branch.is_empty());
    Ok(Point { repo: repo.to_path_buf(), commit, head, branch, endings })
}

/// Saves what every repository of the project holds now, under `name`.
pub fn take(workspace: &Path, name: &str) -> Result<Vec<Point>, String> {
    let repos = crate::worktree::repos(workspace);
    if repos.is_empty() {
        return Err("the project folder is not a Git repository and holds none".into());
    }
    repos.iter().map(|repo| take_one(repo, name)).collect()
}

/// Forgets the points saved under `name`. Git removes what they alone held when it next tidies up.
pub fn forget(points: &[Point], name: &str) {
    for point in points {
        let _ = git(&point.repo, &["update-ref", "-d", &ref_name(name)]);
    }
}

fn changed_paths(repo: &Path, from: &str, to: &str) -> Result<BTreeMap<String, How>, String> {
    let raw = git_with(repo, None, None, &["diff-tree", "-r", "-z", "--no-renames", "--name-status", from, to])?;
    let mut fields = paths(&raw).into_iter();
    let mut out = BTreeMap::new();
    while let (Some(status), Some(path)) = (fields.next(), fields.next()) {
        out.insert(path, match status.as_str() { "A" => How::Added, "D" => How::Deleted, _ => How::Changed });
    }
    Ok(out)
}

fn shown(workspace: &Path, repo: &Path, path: &str) -> String {
    match repo.strip_prefix(workspace) {
        Ok(inside) if !inside.as_os_str().is_empty() => format!("{}/{path}", inside.to_string_lossy().replace('\\', "/")),
        _ => path.to_owned(),
    }
}

fn pairs<'a>(before: &'a [Point], after: &'a [Point]) -> impl Iterator<Item = (&'a Point, &'a Point)> {
    before.iter().filter_map(|from| after.iter().find(|to| to.repo == from.repo).map(|to| (from, to)))
}

/// Every file that differs between two points, by path.
pub fn changes(workspace: &Path, before: &[Point], after: &[Point]) -> Result<Vec<Change>, String> {
    let mut out = Vec::new();
    for (from, to) in pairs(before, after) {
        let raw = git_with(&from.repo, None, None, &["diff-tree", "-r", "-z", "--no-renames", "--no-ext-diff", "--no-textconv", "--numstat", &from.commit, &to.commit])?;
        let counts: BTreeMap<String, (Option<u64>, Option<u64>)> = paths(&raw).iter().filter_map(|line| {
            let mut parts = line.splitn(3, '\t');
            let (added, removed, path) = (parts.next()?, parts.next()?, parts.next()?);
            Some((path.to_owned(), (added.parse().ok(), removed.parse().ok())))
        }).collect();
        for (path, how) in changed_paths(&from.repo, &from.commit, &to.commit)? {
            let (added, removed) = counts.get(&path).copied().unwrap_or_default();
            out.push(Change { path: shown(workspace, &from.repo, &path), how, added, removed });
        }
    }
    Ok(out)
}

/// The commits made on the person's branch between two points, newest first: `abc1234 Subject`.
/// None where the branch was rewritten or switched, so its history does not run from one to the other.
pub fn commits(before: &[Point], after: &[Point]) -> Option<Vec<String>> {
    let mut out = Vec::new();
    for (from, to) in pairs(before, after) {
        let (Some(old), Some(new)) = (&from.head, &to.head) else { continue };
        if old == new {
            continue;
        }
        git(&from.repo, &["merge-base", "--is-ancestor", old, new]).ok()?;
        out.extend(git(&from.repo, &["log", "--format=%h %s", "--max-count=50", &format!("{old}..{new}")]).ok()?.lines().map(str::to_owned));
    }
    Some(out)
}

/// Whether any folder on the way to `path` is a link, which could lead out of the project.
fn through_link(repo: &Path, path: &str) -> bool {
    let mut at = repo.to_path_buf();
    let parts: Vec<&str> = path.split('/').collect();
    parts[..parts.len() - 1].iter().any(|part| {
        at.push(part);
        std::fs::symlink_metadata(&at).is_ok_and(|file| file.file_type().is_symlink())
    })
}

fn put_back(repo: &Path, from: &Point, to: &Point, now: &Point) -> Result<(Vec<String>, Vec<String>), String> {
    let edited: BTreeSet<String> = changed_paths(repo, &to.commit, &now.commit)?.into_keys().collect();
    let (kept, go): (Vec<_>, Vec<_>) = changed_paths(repo, &from.commit, &to.commit)?.into_iter()
        .partition(|(path, _)| edited.contains(path) || through_link(repo, path));
    // New files go first: an old file may belong where a new folder now stands.
    for (path, _) in go.iter().filter(|(_, how)| *how == How::Added) {
        let file = repo.join(path);
        match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("couldn't remove {}: {e}", file.display())),
            _ => {}
        }
        // Folders that are empty now came with it; `remove_dir` refuses any other.
        let mut folder = file.parent();
        while let Some(at) = folder.filter(|at| *at != repo && at.starts_with(repo)) {
            if std::fs::remove_dir(at).is_err() {
                break;
            }
            folder = at.parent();
        }
    }
    let old: Vec<&str> = go.iter().filter(|(_, how)| *how != How::Added).map(|(path, _)| path.as_str()).collect();
    if !old.is_empty() {
        let index = Index::new(repo)?;
        git_with(repo, Some(&index.0), None, &["read-tree", &from.commit])?;
        let mut list = old.join("\0").into_bytes();
        list.push(0);
        git_with(repo, Some(&index.0), Some(&list), &["checkout-index", "--force", "-z", "--stdin"])?;
        if let Some(endings) = &from.endings {
            restore_endings(repo, &index.0, endings, &old.iter().copied().collect())?;
        }
    }
    Ok((go.into_iter().map(|(path, _)| path).collect(), kept.into_iter().map(|(path, _)| path).collect()))
}

/// Puts back every file that changed between `before` and `after`, except those edited since.
/// The files as they are now are saved under `name` first, and nothing is touched if that fails.
pub fn undo(workspace: &Path, before: &[Point], after: &[Point], name: &str) -> Result<Undone, String> {
    let now: Vec<Point> = before.iter().map(|point| take_one(&point.repo, name)).collect::<Result<_, _>>()?;
    let mut out = Undone::default();
    for (from, to) in pairs(before, after) {
        let Some(now) = now.iter().find(|now| now.repo == from.repo) else { continue };
        let (restored, kept) = put_back(&from.repo, from, to, now)?;
        out.restored.extend(restored.iter().map(|path| shown(workspace, &from.repo, path)));
        out.kept.extend(kept.iter().map(|path| shown(workspace, &from.repo, path)));
    }
    Ok(out)
}

#[cfg(test)]
#[path = "restore_tests.rs"]
pub(crate) mod tests;
