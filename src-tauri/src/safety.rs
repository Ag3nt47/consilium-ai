//! Session Safety: snapshots uncommitted changes across all active workspace repositories
//! before Update Now closes the application, protecting in-progress work across app restarts
//! and updates without modifying the active working tree.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SnapshotReport {
    pub repo: String,
    pub name: String,
    pub commit: Option<String>,
    pub tracked_files: Vec<String>,
    pub untracked_files: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SafetyLedger {
    pub timestamp: u64,
    pub version: String,
    pub snapshots: Vec<SnapshotReport>,
}

fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(dir);
    // Explicit identity and non-interactive environment to ensure stash create never prompts or fails
    cmd.args(["-c", "user.name=Consilium", "-c", "user.email=consilium@local", "-c", "commit.gpgsign=false"]);
    cmd.args(args);
    cmd.env("GIT_TERMINAL_PROMPT", "0").env("GIT_EDITOR", "true");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let out = cmd.output().map_err(|e| format!("couldn't run git in {}: {e}", dir.display()))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// Copies the file or folder `rel` from `from` to `to`, and adds what was really copied to
/// `copied` and what was not, with the reason, to `problems`.
fn copy_all(from: &Path, to: &Path, rel: &str, copied: &mut Vec<String>, problems: &mut Vec<String>) {
    let rel = rel.trim_end_matches('/');
    let (src, dst) = (from.join(rel), to.join(rel));
    let result = std::fs::symlink_metadata(&src).and_then(|meta| {
        if meta.is_dir() {
            std::fs::create_dir_all(&dst)?;
            for entry in std::fs::read_dir(&src)? {
                copy_all(from, to, &format!("{rel}/{}", entry?.file_name().to_string_lossy()), copied, problems);
            }
        } else if src.is_file() {
            if let Some(parent) = dst.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::copy(&src, &dst)?;
            copied.push(rel.to_string());
        } else {
            // Such as a link to a folder, which may lead back here.
            return Err(std::io::Error::other("not a file"));
        }
        Ok(())
    });
    if let Err(error) = result {
        problems.push(format!("{rel} ({error})"));
    }
}

/// The changed tracked files and the new files in `git status --porcelain -z`, whose names come
/// as they are: without `-z` Git quotes a name with a space, quote or accent, and no such file exists.
fn parse_status(out: &str) -> (Vec<String>, Vec<String>) {
    let (mut tracked, mut untracked) = (Vec::new(), Vec::new());
    let mut entries = out.split('\0');
    while let Some(entry) = entries.next() {
        let (Some(code), Some(path)) = (entry.get(..2), entry.get(3..)) else { continue };
        if code == "??" {
            untracked.push(path.to_string());
        } else {
            tracked.push(path.to_string());
            // A moved or copied file is followed by its old name.
            if code.contains(['R', 'C']) {
                entries.next();
            }
        }
    }
    (tracked, untracked)
}

/// Snapshots one repository's uncommitted tracked changes into a commit object (`git stash create`)
/// and preserves untracked files in `backup_dir` without touching the active working tree. The
/// report names only the new files that were copied; what could not be saved goes to `problems`.
pub fn snapshot_repo(repo: &Path, backup_dir: &Path, version: &str, problems: &mut Vec<String>) -> Option<SnapshotReport> {
    let mut name = repo
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "repo".into());

    let (tracked, new_files) = match git(repo, &["status", "--porcelain=v1", "-z", "--untracked-files=all"]) {
        Ok(out) => parse_status(&out),
        Err(error) => {
            problems.push(format!("{} ({error})", repo.display()));
            return None;
        }
    };
    if tracked.is_empty() && new_files.is_empty() {
        return None;
    }

    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let mut commit = None;

    // Tracked changes: create stash commit without modifying working tree or index
    if !tracked.is_empty() {
        let msg = format!("consilium-session-safety-{version}-{ts}");
        match git(repo, &["stash", "create", &msg]) {
            Ok(hash) if hash.len() >= 40 => {
                // Pin branch consilium/session-safety so commit is preserved and never garbage-collected
                if let Err(error) = git(repo, &["branch", "-f", "consilium/session-safety", &hash]) {
                    problems.push(format!("{name}: the branch for commit {hash} ({error})"));
                }
                commit = Some(hash);
            }
            Ok(_) => {}
            Err(error) => problems.push(format!("{name}: the changed files ({error})")),
        }
    }

    // Untracked files: backup to safety directory
    let mut untracked = Vec::new();
    if !new_files.is_empty() {
        // Two projects can have the same folder name.
        let folder = name.clone();
        for number in 2.. {
            if !backup_dir.join(&name).exists() {
                break;
            }
            name = format!("{folder}-{number}");
        }
        let repo_backup = backup_dir.join(&name).join("untracked");
        let mut failed = Vec::new();
        for rel in &new_files {
            copy_all(repo, &repo_backup, rel, &mut untracked, &mut failed);
        }
        problems.extend(failed.into_iter().map(|problem| format!("{name}: {problem}")));
    }

    if tracked.is_empty() && untracked.is_empty() {
        return None;
    }
    Some(SnapshotReport {
        repo: repo.to_string_lossy().into_owned(),
        name,
        commit,
        tracked_files: tracked,
        untracked_files: untracked,
    })
}

/// Discovers all git repositories across default workspace, conversation workspaces, and current folder.
pub fn find_all_repos(engine: &crate::engine::Engine) -> Vec<PathBuf> {
    let mut workspaces = Vec::new();
    if let Some(ws) = engine.config.get().default_workspace {
        if !ws.trim().is_empty() {
            workspaces.push(PathBuf::from(ws));
        }
    }
    for conv in engine.store.list() {
        if let Some(ws) = conv.workspace {
            if !ws.trim().is_empty() {
                let p = PathBuf::from(ws);
                if !workspaces.contains(&p) {
                    workspaces.push(p);
                }
            }
        }
    }

    let mut repos = Vec::new();
    for ws in workspaces {
        if ws.is_dir() {
            for r in crate::worktree::repos(&ws) {
                if !repos.contains(&r) {
                    repos.push(r);
                }
            }
        }
    }

    if repos.is_empty() {
        if let Ok(cwd) = std::env::current_dir() {
            for r in crate::worktree::repos(&cwd) {
                if !repos.contains(&r) {
                    repos.push(r);
                }
            }
        }
    }

    if repos.is_empty() {
        if let Some(proj) = dirs::home_dir().map(|h| h.join("Projects")) {
            if proj.is_dir() {
                for r in crate::worktree::repos(&proj) {
                    if !repos.contains(&r) {
                        repos.push(r);
                    }
                }
            }
        }
    }

    repos.sort();
    repos.dedup();
    repos
}

/// Saves a snapshot of every active project repository's uncommitted work before Update Now
/// closes the app. Records snapshot metadata in `<data>/safety/latest.json`. Returns what was
/// saved where, and what could not be, in words; nothing when there was no uncommitted work. The
/// update goes on either way: it does not touch the projects themselves.
pub fn snapshot_all(data: &Path, engine: &crate::engine::Engine, version: &str) -> String {
    snapshot_repos(data, find_all_repos(engine), version)
}

fn snapshot_repos(data: &Path, repos: Vec<PathBuf>, version: &str) -> String {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let safety_dir = data.join("safety");
    let session_dir = safety_dir.join(format!("session-{ts}"));
    let mut problems = Vec::new();
    let snapshots: Vec<SnapshotReport> =
        repos.iter().filter_map(|repo| snapshot_repo(repo, &session_dir, version, &mut problems)).collect();
    if snapshots.is_empty() && problems.is_empty() {
        return String::new();
    }

    let ledger = SafetyLedger { timestamp: ts, version: version.to_string(), snapshots };
    let save = || -> Result<(), String> {
        std::fs::create_dir_all(&session_dir).map_err(|e| e.to_string())?;
        if !problems.is_empty() {
            std::fs::write(session_dir.join(NOT_SAVED), problems.join("\n")).map_err(|e| e.to_string())?;
        }
        let json = serde_json::to_string_pretty(&ledger).map_err(|e| e.to_string())?;
        std::fs::write(safety_dir.join("latest.json"), json).map_err(|e| e.to_string())
    };
    if let Err(error) = save() {
        problems.push(format!("the list of what was saved ({error})"));
    }
    for problem in &problems {
        eprintln!("session safety: not saved: {problem}");
    }
    in_words(data, &ledger, &problems)
}

/// Beside a session's copies: what could not be saved, one per line.
const NOT_SAVED: &str = "not-saved.txt";

/// Says where each project's snapshot went, for the update notes. Only tracked changes are pinned
/// on branch consilium/session-safety; untracked files are copied to the session folder, and a
/// project with only untracked files gets no branch at all.
pub fn describe(data: &Path, ledger: &SafetyLedger) -> String {
    let list = data.join("safety").join(format!("session-{}", ledger.timestamp)).join(NOT_SAVED);
    let problems: Vec<String> = std::fs::read_to_string(list).unwrap_or_default().lines().map(String::from).collect();
    in_words(data, ledger, &problems)
}

fn in_words(data: &Path, ledger: &SafetyLedger, problems: &[String]) -> String {
    let session = data.join("safety").join(format!("session-{}", ledger.timestamp));
    let total: usize = ledger.snapshots.iter().map(|s| s.tracked_files.len() + s.untracked_files.len()).sum();
    let projects: Vec<String> = ledger
        .snapshots
        .iter()
        .map(|s| {
            let mut parts = Vec::new();
            let tracked = s.tracked_files.len();
            if tracked > 0 {
                parts.push(match s.commit {
                    Some(_) => format!("{tracked} changed file(s) on branch consilium/session-safety"),
                    None => format!("{tracked} changed file(s) not saved (git couldn't snapshot them)"),
                });
            }
            if !s.untracked_files.is_empty() {
                parts.push(format!(
                    "{} new file(s) copied to {}",
                    s.untracked_files.len(),
                    session.join(&s.name).join("untracked").display()
                ));
            }
            format!("{} ({})", s.name, parts.join("; "))
        })
        .collect();
    let mut text = Vec::new();
    if !projects.is_empty() {
        text.push(format!("{total} uncommitted file(s) across {} project(s): {}.", ledger.snapshots.len(), projects.join(", ")));
    }
    if !problems.is_empty() {
        let more = if problems.len() > 3 { format!("; all of them are in {}", session.join(NOT_SAVED).display()) } else { String::new() };
        text.push(format!(
            "NOT saved: {} item(s), still only in the project itself: {}{more}.",
            problems.len(),
            problems.iter().take(3).map(String::as_str).collect::<Vec<_>>().join(", ")
        ));
    }
    text.join(" ")
}

/// Reads the most recent safety snapshot ledger from `<data>/safety/latest.json`.
pub fn read_latest_ledger(data: &Path) -> Option<SafetyLedger> {
    let path = data.join("safety").join("latest.json");
    let content = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&content).ok()
}

/// Restores a repository's snapshot: copies untracked files back into the working tree
/// and applies tracked changes with standard 3-way merge (`git stash apply`).
pub fn restore_repo(repo: &Path, data: &Path) -> Result<String, String> {
    let ledger = read_latest_ledger(data).ok_or("no session safety ledger found")?;
    let repo_s = repo.to_string_lossy();
    let snapshot = ledger
        .snapshots
        .iter()
        .find(|s| s.repo == repo_s || Path::new(&s.repo) == repo)
        .ok_or_else(|| format!("no snapshot found for {}", repo.display()))?;

    let session_dir = data.join("safety").join(format!("session-{}", ledger.timestamp));
    let untracked_dir = session_dir.join(&snapshot.name).join("untracked");

    // 1. Restore untracked files if missing
    let (mut restored, mut problems) = (Vec::new(), Vec::new());
    for rel in &snapshot.untracked_files {
        if !repo.join(rel).exists() {
            copy_all(&untracked_dir, repo, rel, &mut restored, &mut problems);
        }
    }

    // 2. Apply tracked changes via 3-way merge
    let done = if let Some(commit) = &snapshot.commit {
        match git(repo, &["stash", "apply", commit]) {
            Ok(out) => format!("Restored snapshot {commit}: {out}"),
            Err(error) => {
                problems.push(format!("the changed files ({error})"));
                String::from("Restored untracked files")
            }
        }
    } else {
        "Restored untracked files; no tracked changes were snapshotted".into()
    };
    if problems.is_empty() {
        Ok(done)
    } else {
        Err(format!("{done}. Not restored: {}. The copies are in {}", problems.join(", "), untracked_dir.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_dir(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("consilium-safety-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn init_repo(dir: &Path) {
        let _ = git(dir, &["init", "-b", "main"]);
        let _ = git(dir, &["config", "core.autocrlf", "false"]);
        std::fs::write(dir.join("tracked.txt"), "initial content\n").unwrap();
        let _ = git(dir, &["add", "tracked.txt"]);
        let _ = git(dir, &["commit", "-m", "initial commit"]);
    }

    #[test]
    fn clean_repo_yields_no_snapshot() {
        let repo = tmp_dir("clean");
        init_repo(&repo);
        let backup = tmp_dir("clean-backup");

        let snap = snapshot_repo(&repo, &backup, "0.3.37", &mut vec![]);
        assert_eq!(snap, None);

        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&backup);
    }

    #[test]
    fn tracked_changes_are_snapshotted_without_touching_worktree() {
        let repo = tmp_dir("tracked");
        init_repo(&repo);
        let backup = tmp_dir("tracked-backup");

        // Modify tracked file
        std::fs::write(repo.join("tracked.txt"), "modified in session\n").unwrap();

        let snap = snapshot_repo(&repo, &backup, "0.3.37", &mut vec![]).expect("should create snapshot");
        assert!(snap.commit.is_some());
        assert_eq!(snap.tracked_files, vec!["tracked.txt"]);
        assert!(snap.untracked_files.is_empty());

        // Working tree must remain modified and untouched
        let status = git(&repo, &["status", "--porcelain"]).unwrap();
        assert!(status.contains("tracked.txt"));
        let content = std::fs::read_to_string(repo.join("tracked.txt")).unwrap();
        assert_eq!(content, "modified in session\n");

        // Branch consilium/session-safety points to the snapshot commit
        let branch_commit = git(&repo, &["rev-parse", "consilium/session-safety"]).unwrap();
        assert_eq!(branch_commit, snap.commit.unwrap());

        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&backup);
    }

    #[test]
    fn untracked_files_are_backed_up_without_touching_worktree() {
        let repo = tmp_dir("untracked");
        init_repo(&repo);
        let backup = tmp_dir("untracked-backup");

        // Create untracked file
        std::fs::write(repo.join("new_script.py"), "print('hello')\n").unwrap();

        let snap = snapshot_repo(&repo, &backup, "0.3.37", &mut vec![]).expect("should create snapshot");
        assert_eq!(snap.untracked_files, vec!["new_script.py"]);
        assert!(snap.tracked_files.is_empty());

        // File must still exist in repo
        assert!(repo.join("new_script.py").is_file());

        // File must be backed up
        let repo_name = repo.file_name().unwrap().to_string_lossy();
        let backed_up = backup.join(repo_name.as_ref()).join("untracked").join("new_script.py");
        assert!(backed_up.is_file());
        assert_eq!(std::fs::read_to_string(backed_up).unwrap(), "print('hello')\n");

        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&backup);
    }

    #[test]
    fn new_files_with_unusual_names_and_in_new_folders_are_copied_and_come_back() {
        let repo = tmp_dir("names");
        init_repo(&repo);
        let data = tmp_dir("names-data");
        let mut names = vec!["with space.txt", "caf\u{e9}.txt", "folder/deep/inside.txt", "it's -> here.txt", "quo\"te.txt"];
        std::fs::create_dir_all(repo.join("folder/deep")).unwrap();
        // Not every system takes all of these names.
        names.retain(|name| std::fs::write(repo.join(name), name).is_ok());
        assert!(names.len() >= 3);
        // A tracked file under a new name takes two entries in Git's list.
        git(&repo, &["mv", "tracked.txt", "moved file.txt"]).unwrap();

        let text = snapshot_repos(&data, vec![repo.clone()], "0.4.2");
        let ledger = read_latest_ledger(&data).unwrap();
        let mut saved = ledger.snapshots[0].untracked_files.clone();
        saved.sort();
        names.sort();
        assert_eq!(saved, names);
        assert_eq!(ledger.snapshots[0].tracked_files, ["moved file.txt"]);
        assert!(text.contains(&format!("{} new file(s) copied", names.len())) && !text.contains("NOT saved"), "{text}");

        git(&repo, &["reset", "--hard"]).unwrap();
        for name in &names {
            std::fs::remove_file(repo.join(name)).unwrap();
        }
        restore_repo(&repo, &data).unwrap();
        for name in &names {
            assert_eq!(std::fs::read_to_string(repo.join(name)).unwrap(), *name);
        }
        assert!(repo.join("moved file.txt").is_file());
        // Again, over a missing copy: the rest is kept and the missing one is named.
        std::fs::remove_file(repo.join("with space.txt")).unwrap();
        git(&repo, &["reset", "--hard"]).unwrap();
        let copies = data.join("safety").join(format!("session-{}", ledger.timestamp)).join(&ledger.snapshots[0].name).join("untracked");
        std::fs::remove_file(copies.join("with space.txt")).unwrap();
        let error = restore_repo(&repo, &data).unwrap_err();
        assert!(error.contains("Not restored: with space.txt"), "{error}");
        assert!(repo.join("moved file.txt").is_file(), "the tracked change still came back");

        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_new_file_that_could_not_be_copied_is_not_counted_and_is_named() {
        let repo = tmp_dir("uncopied");
        init_repo(&repo);
        let data = tmp_dir("uncopied-data");
        std::fs::write(repo.join("good.txt"), "good").unwrap();
        std::fs::write(repo.join("lost.txt"), "lost").unwrap();
        // Something else already has the place where one copy goes.
        let backup = data.join("session");
        std::fs::create_dir_all(backup.join("other")).unwrap();
        let (mut copied, mut problems) = (Vec::new(), Vec::new());
        std::fs::create_dir_all(backup.join("lost.txt")).unwrap();
        for name in ["good.txt", "lost.txt", "gone.txt"] {
            copy_all(&repo, &backup, name, &mut copied, &mut problems);
        }
        assert_eq!(copied, ["good.txt"]);
        assert_eq!(problems.len(), 2);
        assert!(problems[0].starts_with("lost.txt (") && problems[1].starts_with("gone.txt ("), "{problems:?}");

        // The whole folder for the copies can't be made: nothing is said to be saved.
        std::fs::write(data.join("safety"), "a file").unwrap();
        let text = snapshot_repos(&data, vec![repo.clone()], "0.4.2");
        assert!(text.starts_with("NOT saved: 3 item(s)") && text.contains("lost.txt") && !text.contains("copied to"), "{text}");

        // A folder that is no repository is named too, and the note after the restart says the same.
        std::fs::remove_file(data.join("safety")).unwrap();
        let text = snapshot_repos(&data, vec![repo.clone(), data.join("missing")], "0.4.2");
        assert!(text.contains("2 new file(s) copied to") && text.contains("NOT saved: 1 item(s)") && text.contains("missing"), "{text}");
        assert_eq!(describe(&data, &read_latest_ledger(&data).unwrap()), text);

        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn two_projects_with_one_name_keep_their_own_copies() {
        let top = tmp_dir("same-name");
        let data = tmp_dir("same-name-data");
        let repos: Vec<PathBuf> = ["one", "two"].iter().map(|side| top.join(side).join("app")).collect();
        for repo in &repos {
            std::fs::create_dir_all(repo).unwrap();
            init_repo(repo);
            std::fs::write(repo.join("notes.txt"), repo.display().to_string()).unwrap();
        }
        snapshot_repos(&data, repos.clone(), "0.4.2");
        for repo in &repos {
            std::fs::remove_file(repo.join("notes.txt")).unwrap();
            restore_repo(repo, &data).unwrap();
            assert_eq!(std::fs::read_to_string(repo.join("notes.txt")).unwrap(), repo.display().to_string());
        }
        let _ = std::fs::remove_dir_all(&top);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn describe_names_a_branch_only_when_one_was_made() {
        let snap = |name: &str, commit: Option<&str>, tracked: usize, untracked: usize| SnapshotReport {
            repo: format!("/p/{name}"),
            name: name.into(),
            commit: commit.map(String::from),
            tracked_files: (0..tracked).map(|i| format!("t{i}")).collect(),
            untracked_files: (0..untracked).map(|i| format!("u{i}")).collect(),
        };
        let data = Path::new("/d");
        let only_new = SafetyLedger { timestamp: 7, version: "0.3.60".into(), snapshots: vec![snap("a", None, 0, 1)] };
        let text = describe(data, &only_new);
        assert!(!text.contains("branch"), "{text}");
        assert!(text.contains(&Path::new("/d").join("safety").join("session-7").join("a").join("untracked").display().to_string()), "{text}");
        assert!(text.starts_with("1 uncommitted file(s) across 1 project(s): a (1 new file(s) copied to "), "{text}");

        let mixed = SafetyLedger {
            timestamp: 7,
            version: "0.3.60".into(),
            snapshots: vec![snap("b", Some("abc"), 2, 0), snap("c", None, 1, 0)],
        };
        let text = describe(data, &mixed);
        assert!(text.contains("b (2 changed file(s) on branch consilium/session-safety)"), "{text}");
        assert!(text.contains("c (1 changed file(s) not saved"), "{text}");
        assert!(text.starts_with("3 uncommitted file(s) across 2 project(s)"), "{text}");

        // One project with both kinds names the branch and the copy folder.
        let both = SafetyLedger { timestamp: 7, version: "0.3.60".into(), snapshots: vec![snap("d", Some("def"), 1, 2)] };
        let text = describe(data, &both);
        let folder = Path::new("/d").join("safety").join("session-7").join("d").join("untracked");
        assert!(
            text.contains(&format!("d (1 changed file(s) on branch consilium/session-safety; 2 new file(s) copied to {})", folder.display())),
            "{text}"
        );
    }

    #[test]
    fn restore_applies_tracked_changes_and_untracked_files() {
        let repo = tmp_dir("restore");
        init_repo(&repo);
        let data = tmp_dir("restore-data");

        // 1. Make tracked edit and untracked file
        std::fs::write(repo.join("tracked.txt"), "modified before update\n").unwrap();
        std::fs::write(repo.join("created.txt"), "untracked file\n").unwrap();

        // 2. Snapshot
        let snap = snapshot_repo(&repo, &data.join("safety").join("session-100"), "0.3.37", &mut vec![]).unwrap();
        let ledger = SafetyLedger {
            timestamp: 100,
            version: "0.3.37".into(),
            snapshots: vec![snap],
        };
        std::fs::create_dir_all(data.join("safety")).unwrap();
        std::fs::write(data.join("safety").join("latest.json"), serde_json::to_string(&ledger).unwrap()).unwrap();

        // 3. Simulate an update: revert tracked.txt to initial, delete created.txt
        let _ = git(&repo, &["checkout", "tracked.txt"]);
        let _ = std::fs::remove_file(repo.join("created.txt"));
        assert_eq!(std::fs::read_to_string(repo.join("tracked.txt")).unwrap(), "initial content\n");
        assert!(!repo.join("created.txt").exists());

        // 4. Restore
        let res = restore_repo(&repo, &data).unwrap();
        assert!(res.contains("Restored snapshot"));

        // 5. Verify restored state
        assert_eq!(std::fs::read_to_string(repo.join("tracked.txt")).unwrap(), "modified before update\n");
        assert_eq!(std::fs::read_to_string(repo.join("created.txt")).unwrap(), "untracked file\n");

        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&data);
    }
}
