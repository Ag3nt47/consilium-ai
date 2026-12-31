use super::*;

pub(crate) struct Folder(pub PathBuf);
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn write(at: &Path, text: &str) {
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(at, text).unwrap();
}

fn read(at: PathBuf) -> Option<String> {
    std::fs::read_to_string(at).ok().map(|text| text.replace("\r\n", "\n"))
}

/// A repository with one commit, one staged change and one unsaved one.
pub(crate) fn project() -> Folder {
    let folder = Folder(std::env::temp_dir().join(format!("consilium-restore-{}", uuid::Uuid::new_v4())));
    let at = &folder.0;
    std::fs::create_dir_all(at).unwrap();
    git(at, &["init", "--quiet", "-b", "main"]).unwrap();
    write(&at.join(".gitignore"), "secret.env\nbuild/\n");
    write(&at.join("src/app.txt"), "one\ntwo\n");
    write(&at.join("old.txt"), "old\n");
    write(&at.join("staged.txt"), "first\n");
    git(at, &["add", "--all"]).unwrap();
    git(at, &["commit", "--quiet", "-m", "Start"]).unwrap();
    write(&at.join("staged.txt"), "staged by the person\n");
    git(at, &["add", "staged.txt"]).unwrap();
    write(&at.join("src/app.txt"), "one\ntwo, not saved to Git\n");
    write(&at.join("notes/new file.txt"), "never added\n");
    write(&at.join("secret.env"), "ignored\n");
    folder
}

#[test]
fn everything_a_job_changed_goes_back_and_the_persons_git_state_is_never_touched() {
    let folder = project();
    let at = &folder.0;
    let state = |at: &Path| (git(at, &["status", "--porcelain=v2", "--branch"]).unwrap(), git(at, &["diff", "--cached"]).unwrap(), git(at, &["stash", "list"]).unwrap());
    let start = state(at);
    let before = take(at, "job-before").unwrap();
    assert_eq!(state(at), start, "taking a point changes nothing the person can see");
    assert_eq!((before[0].branch.as_deref(), before.len()), (Some("main"), 1));

    write(&at.join("src/app.txt"), "rewritten\n");
    std::fs::remove_file(at.join("old.txt")).unwrap();
    std::fs::remove_file(at.join("notes/new file.txt")).unwrap();
    write(&at.join("made/deep/er.txt"), "new\nlines\n");
    write(&at.join("secret.env"), "changed, but ignored\n");
    let after = take(at, "job-after").unwrap();
    let found = changes(at, &before, &after).unwrap();
    assert_eq!(found.iter().map(|c| (c.path.as_str(), c.how, c.added, c.removed)).collect::<Vec<_>>(), [
        ("made/deep/er.txt", How::Added, Some(2), Some(0)),
        ("notes/new file.txt", How::Deleted, Some(0), Some(1)),
        ("old.txt", How::Deleted, Some(0), Some(1)),
        ("src/app.txt", How::Changed, Some(1), Some(2)),
    ]);

    let undone = undo(at, &before, &after, "job-undone").unwrap();
    assert_eq!((undone.restored.len(), undone.kept.len()), (4, 0));
    assert_eq!(read(at.join("src/app.txt")).as_deref(), Some("one\ntwo, not saved to Git\n"));
    assert_eq!(read(at.join("notes/new file.txt")).as_deref(), Some("never added\n"));
    assert_eq!(read(at.join("old.txt")).as_deref(), Some("old\n"));
    assert!(!at.join("made").exists(), "the folders that came with a new file go too");
    assert_eq!(read(at.join("secret.env")).as_deref(), Some("changed, but ignored\n"), "ignored files are never touched");
    assert_eq!(state(at), start);
    assert!(std::fs::read_dir(at.join(".git")).unwrap().flatten().all(|file| !file.file_name().to_string_lossy().starts_with("consilium-")));
}

#[test]
fn a_file_edited_after_the_job_is_kept_and_an_undo_can_itself_be_undone() {
    let folder = project();
    let at = &folder.0;
    let before = take(at, "b").unwrap();
    write(&at.join("src/app.txt"), "by the job\n");
    write(&at.join("old.txt"), "by the job\n");
    let after = take(at, "a").unwrap();
    write(&at.join("old.txt"), "by the person, later\n");
    let undone = undo(at, &before, &after, "u").unwrap();
    assert_eq!((undone.restored, undone.kept), (vec!["src/app.txt".to_string()], vec!["old.txt".to_string()]));
    assert_eq!(read(at.join("old.txt")).as_deref(), Some("by the person, later\n"));
    // What was there a moment before the undo is still in the repository.
    assert_eq!(git(at, &["show", "refs/consilium/u:src/app.txt"]).unwrap(), "by the job");
    forget(&before, "u");
    assert!(git(at, &["rev-parse", "--verify", "refs/consilium/u"]).is_err());
}

#[test]
fn commits_are_listed_and_stay_while_the_files_go_back() {
    let folder = project();
    let at = &folder.0;
    let before = take(at, "b").unwrap();
    write(&at.join("made.txt"), "x\n");
    git(at, &["add", "made.txt"]).unwrap();
    git(at, &["commit", "--quiet", "-m", "Make a file"]).unwrap();
    let after = take(at, "a").unwrap();
    let made = commits(&before, &after).unwrap();
    assert!(made.len() == 1 && made[0].ends_with(" Make a file"), "{made:?}");
    undo(at, &before, &after, "u").unwrap();
    assert!(!at.join("made.txt").exists());
    assert_eq!(git(at, &["log", "-1", "--format=%s"]).unwrap(), "Make a file");
    // A rewritten branch has no list, rather than a wrong one.
    git(at, &["commit", "--quiet", "--amend", "-m", "Rewritten"]).unwrap();
    let later = take(at, "l").unwrap();
    assert!(commits(&after, &later).is_none());
}

#[test]
fn a_repository_with_no_commit_works_and_a_plain_folder_says_why_not() {
    let folder = Folder(std::env::temp_dir().join(format!("consilium-restore-{}", uuid::Uuid::new_v4())));
    std::fs::create_dir_all(&folder.0).unwrap();
    assert!(take(&folder.0, "b").unwrap_err().contains("not a Git repository"));
    let inner = folder.0.join("site");
    std::fs::create_dir_all(&inner).unwrap();
    git(&inner, &["init", "--quiet"]).unwrap();
    write(&inner.join("page [1].txt"), "a\n");
    let before = take(&folder.0, "b").unwrap();
    assert_eq!(before[0].head, None);
    write(&inner.join("page [1].txt"), "b\n");
    write(&inner.join("page 1.txt"), "another\n");
    let after = take(&folder.0, "a").unwrap();
    let undone = undo(&folder.0, &before, &after, "u").unwrap();
    assert_eq!(undone.restored, ["site/page 1.txt", "site/page [1].txt"]);
    assert_eq!(read(inner.join("page [1].txt")).as_deref(), Some("a\n"));
}

#[test]
fn a_file_that_became_a_folder_goes_back_to_a_file() {
    let folder = project();
    let at = &folder.0;
    let before = take(at, "b").unwrap();
    std::fs::remove_file(at.join("old.txt")).unwrap();
    write(&at.join("old.txt/inside.txt"), "x\n");
    let after = take(at, "a").unwrap();
    undo(at, &before, &after, "u").unwrap();
    assert_eq!(read(at.join("old.txt")).as_deref(), Some("old\n"));
}

/// Windows checks text out with CRLF (`core.autocrlf`), while editors and AIs often write LF.
#[test]
fn line_endings_come_back_as_they_were_where_git_converts_them() {
    let folder = project();
    let at = &folder.0;
    git(at, &["config", "core.autocrlf", "true"]).unwrap();
    let raw = |path: &str| std::fs::read_to_string(at.join(path)).unwrap();
    write(&at.join("windows.txt"), "one\r\ntwo\r\n");
    let before = take(at, "b").unwrap();
    for path in ["old.txt", "windows.txt", "src/app.txt"] {
        write(&at.join(path), "by the job\r\n");
    }
    std::fs::remove_file(at.join("notes/new file.txt")).unwrap();
    let after = take(at, "a").unwrap();
    undo(at, &before, &after, "u").unwrap();
    assert_eq!((raw("old.txt"), raw("windows.txt")), ("old\n".into(), "one\r\ntwo\r\n".into()));
    assert_eq!((raw("src/app.txt"), raw("notes/new file.txt")), ("one\ntwo, not saved to Git\n".into(), "never added\n".into()));
}

/// An edit in the same moment as the last `git add`, of the same length: only the times tell it.
#[test]
fn an_edit_made_right_after_staging_is_not_missed() {
    let folder = project();
    let file = folder.0.join("old.txt");
    for round in 0..40 {
        write(&file, &format!("a{round:02}"));
        git(&folder.0, &["add", "old.txt"]).unwrap();
        write(&file, &format!("b{round:02}"));
        let points = take(&folder.0, "race").unwrap();
        assert_eq!(git(&folder.0, &["show", &format!("{}:old.txt", points[0].commit)]).unwrap(), format!("b{round:02}"));
    }
}
