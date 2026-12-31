use super::*;
use crate::test_support::{temp, Folder};

fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A project with a history, an ignored folder and a change that was not committed.
fn project(name: &str) -> Folder {
    let dir = temp(name);
    write(&dir.0, "a.txt", "one\ntwo\nthree\n");
    write(&dir.0, "gone.txt", "to be deleted\n");
    write(&dir.0, "src/deep/b.txt", "b\n");
    write(&dir.0, ".gitignore", "made/\n");
    for args in [&["init", "--quiet", "-b", "main"][..], &["add", "."], &["commit", "--quiet", "-m", "first"], &["remote", "add", "origin", "https://example.invalid/x.git"]] {
        git(&dir.0, args).unwrap();
    }
    write(&dir.0, "a.txt", "one\nTWO\nthree\n");
    write(&dir.0, "made/big.bin", "not copied");
    dir
}

fn block(code: &str) -> Block {
    Block { lang: native().into(), code: code.into(), closed: true }
}

fn asked(project: &Folder, change: Block, check: Option<&str>) -> Prepared {
    Prepared { workspace: project.0.clone(), change, check: check.map(block), everything: false, made: Instant::now() }
}

async fn tried(data: &Path, asked: &Prepared) -> (String, Result<Report, String>) {
    let id = uuid::Uuid::new_v4().to_string();
    let done = rehearse(&home_of(data, &id).unwrap(), &id, asked, &|_| {}, &CancellationToken::new()).await;
    (id, done)
}

#[cfg(unix)]
#[tokio::test]
async fn a_command_changes_the_copy_and_every_difference_is_reported_before_the_project_is_touched() {
    let (data, project) = (temp("rehearsal-data"), project("rehearsal-one"));
    let change = "set -e\ntest \"$(git rev-list --count HEAD)\" = 1\ntest -z \"$(git remote)\"\ntest ! -e made\nprintf 'one\\n2\\nthree\\nfour\\n' > a.txt\nrm gone.txt\nmkdir -p new made\necho hi > new/file.txt\necho out > made/x\ntouch src/deep/b.txt\ncat src/deep/b.txt > t && mv t src/deep/b.txt\necho done";
    // The check leaves a file behind each time and only passes while gone.txt is there.
    let check = "echo x >> left.log; echo x >> a.txt; test -f gone.txt";
    let (id, done) = tried(&data.0, &asked(&project, block(change), Some(check))).await;
    let report = done.unwrap();
    assert_eq!((report.change.ok, report.change.output.trim()), (true, "done"), "{}", report.change.output);
    assert_eq!((report.before.as_ref().unwrap().ok, report.after.as_ref().unwrap().ok), (true, false));
    assert_eq!(report.files.iter().map(|file| (file.path.as_str(), file.kind, file.more, file.less)).collect::<Vec<_>>(),
        [("a.txt", Kind::Changed, 2, 1), ("gone.txt", Kind::Removed, 0, 1), ("new/file.txt", Kind::Added, 1, 0)], "not the check's own files, nor one written again the same");
    assert!(report.files[0].diff.starts_with("@@ ") && report.files[0].diff.contains("\n-TWO\n+2\n"), "{}", report.files[0].diff);
    assert_eq!((report.ignored, report.history, report.outside.len(), report.copied), (1, true, 0, 4));
    assert!(!data.0.join(FOLDER).join(&id).join("copy").exists());

    // The project is as it was, until the person takes the outcome over. That is done once.
    assert_eq!(std::fs::read_to_string(project.0.join("a.txt")).unwrap(), "one\nTWO\nthree\n");
    assert!(project.0.join("gone.txt").exists() && git(&project.0, &["remote"]).unwrap() == "origin");
    assert_eq!(kept(&data.0, &project.0).len(), 1);
    assert!(take_over(&data.0, &id).unwrap().applied);
    assert_eq!(std::fs::read_to_string(project.0.join("a.txt")).unwrap(), "one\n2\nthree\nfour\n");
    assert!(!project.0.join("gone.txt").exists() && project.0.join("new/file.txt").exists());
    assert_eq!(std::fs::read_to_string(data.0.join(FOLDER).join(&id).join("before/gone.txt")).unwrap(), "to be deleted\n", "the old files are kept");
    assert!(take_over(&data.0, &id).unwrap_err().contains("already"));
}

#[cfg(unix)]
#[tokio::test]
async fn a_command_that_got_out_of_the_copy_is_found_out_and_a_newer_project_is_not_overwritten() {
    let (data, project) = (temp("rehearsal-out-data"), project("rehearsal-out"));
    // The way out is put together, so the text itself does not name the folder.
    let name = project.0.file_name().unwrap().to_str().unwrap().to_string();
    let (first, rest) = name.split_at(4);
    let out = format!("A='{}/{first}'; echo changed > \"${{A}}{rest}/src/deep/b.txt\"; echo mine > a.txt", project.0.parent().unwrap().display());
    let (id, done) = tried(&data.0, &asked(&project, block(&out), None)).await;
    let report = done.unwrap();
    assert_eq!(report.outside, ["src/deep/b.txt"]);
    assert_eq!(report.files.iter().map(|file| file.path.as_str()).collect::<Vec<_>>(), ["a.txt"]);
    write(&project.0, "a.txt", "edited since\n");
    assert!(take_over(&data.0, &id).unwrap_err().contains("changed since: a.txt"));
    assert_eq!(std::fs::read_to_string(project.0.join("a.txt")).unwrap(), "edited since\n");
}

/// Another program, or another AI, works in the project while the rehearsal runs. Its edit of a file
/// that the change touches too is in neither version, so taking the outcome over would undo it.
#[cfg(unix)]
#[tokio::test]
async fn an_edit_made_while_the_rehearsal_ran_is_not_overwritten() {
    let (data, project) = (temp("rehearsal-while-data"), project("rehearsal-while"));
    let file = project.0.join("a.txt");
    let id = uuid::Uuid::new_v4().to_string();
    let edit = |step: &str| if step == "change" { std::fs::write(&file, "mine, written meanwhile\n").unwrap() };
    let report = rehearse(&home_of(&data.0, &id).unwrap(), &id, &asked(&project, block("echo from the change > a.txt"), None), &edit, &CancellationToken::new()).await.unwrap();
    assert_eq!((report.files.len(), report.outside.as_slice()), (1, &["a.txt".to_string()][..]));
    assert!(take_over(&data.0, &id).unwrap_err().contains("changed since: a.txt"));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "mine, written meanwhile\n");
}

#[cfg(unix)]
#[tokio::test]
async fn a_link_the_change_made_is_said_and_not_half_taken_over() {
    let (data, project) = (temp("rehearsal-link-data"), project("rehearsal-link"));
    let (id, done) = tried(&data.0, &asked(&project, block("rm a.txt && ln -s /etc/hosts a.txt"), Some("ln -sf gone.txt checked"))).await;
    let report = done.unwrap();
    assert_eq!((report.links_made, report.files.len()), (1, 1), "the check's own link is not counted");
    assert!(take_over(&data.0, &id).unwrap_err().contains("links") && project.0.join("a.txt").is_file());
}

#[cfg(unix)]
#[tokio::test]
async fn a_stopped_rehearsal_leaves_nothing_and_a_slow_command_ends_with_it() {
    let (data, project) = (temp("rehearsal-stop-data"), project("rehearsal-stop"));
    let id = uuid::Uuid::new_v4().to_string();
    let home = home_of(&data.0, &id).unwrap();
    let stop = CancellationToken::new();
    let later = stop.clone();
    tokio::spawn(async move { tokio::time::sleep(Duration::from_millis(500)).await; later.cancel(); });
    let started = Instant::now();
    assert!(rehearse(&home, &id, &asked(&project, block("sleep 60"), None), &|_| {}, &stop).await.is_err());
    assert!(started.elapsed() < Duration::from_secs(30) && !home.exists());
}

#[tokio::test]
async fn a_patch_is_tried_without_any_command_and_one_that_does_not_fit_says_so() {
    let (data, project) = (temp("rehearsal-patch-data"), project("rehearsal-patch"));
    let patch = |old: &str| Block { lang: "diff".into(), closed: true, code: format!("--- a/a.txt\n+++ b/a.txt\n@@ -1,3 +1,3 @@\n one\n-{old}\n+second\n three\n") };
    let fits = asked(&project, patch("TWO"), None);
    assert!(review(&fits, &data.0).unwrap().is_empty(), "nothing runs, so nothing is asked");
    let report = tried(&data.0, &fits).await.1.unwrap();
    assert!(report.change.ok && report.files[0].diff.contains("+second"), "{report:?}");
    let report = tried(&data.0, &asked(&project, patch("other"), None)).await.1.unwrap();
    assert!(!report.change.ok && !report.change.output.is_empty() && report.files.is_empty());
    let away = Block { lang: "diff".into(), closed: true, code: "--- /dev/null\n+++ b/../../../out.txt\n@@ -0,0 +1 @@\n+x\n".into() };
    let report = tried(&data.0, &asked(&project, away, None)).await.1.unwrap();
    assert!(!report.change.ok && !data.0.join("out.txt").exists());
    assert!(blocked(&data.0, &report).is_some());
}

#[test]
fn what_would_reach_past_the_copy_is_refused_and_a_command_is_shown_whole() {
    let project = project("rehearsal-refused");
    let real = project.0.to_str().unwrap();
    for (code, why) in [
        ("sudo make install".to_string(), "administrator"), (format!("cd '{real}' && ls"), "real project"), (format!("ls {}/src", real.to_uppercase()), "real project"), (" ".into(), "empty"),
    ] {
        assert!(refused(&block(&code), &project.0).unwrap_err().contains(why), "{code}");
    }
    assert!(refused(&Block { lang: "python".into(), code: "1".into(), closed: true }, &project.0).is_err());
    assert_eq!(refused(&block("ls src"), &project.0), Ok(()));
    let shown = review(&asked(&project, block("echo the-change"), Some("echo the-check")), Path::new("/copy")).unwrap();
    assert_eq!(shown.len(), 2);
    let data = temp("rehearsal-caution");
    let harmful = asked(&project, block("rm -r ~"), Some("ls"));
    assert!(cautions(&data.0, &harmful, Path::new("/copy")).is_empty());
    crate::features::set(&data.0, crate::command_guard::SWITCH, true).unwrap();
    assert_eq!(cautions(&data.0, &harmful, Path::new("/copy")).len(), 1, "the command judge speaks first");
    assert!(shown[0].contains("the-change") && shown[0].contains("/copy") && shown[0].contains("runs as you") && shown[1].contains("the-check"));
}

#[test]
fn getting_ready_counts_the_files_and_needs_the_switch() {
    let (data, project) = (temp("rehearsal-ready-data"), project("rehearsal-ready"));
    assert!(prepare(&data.0, &project.0, block("ls"), "", false).unwrap_err().contains("switched off"));
    crate::features::set(&data.0, SWITCH, true).unwrap();
    let shown = prepare(&data.0, &project.0, block("rm -rf src"), "ls", false).unwrap();
    assert_eq!((shown.files, shown.history, shown.risk.is_some()), (4, true, true));
    assert_eq!(prepare(&data.0, &project.0, block("ls"), "", true).unwrap().files, 5, "everything means what Git ignores too");
    assert!(prepare(&data.0, &project.0, block("ls"), "rm -rf src", false).unwrap().risk.is_some(), "the check runs too");
    assert!(prepare(&data.0, &project.0, block("ls"), "sudo ls", false).unwrap_err().starts_with("The check: "));
    let inside_project = project.0.join("data");
    std::fs::create_dir_all(&inside_project).unwrap();
    crate::features::set(&inside_project, SWITCH, true).unwrap();
    assert!(prepare(&inside_project, &project.0, block("ls"), "", false).unwrap_err().contains("into itself"));
    assert!(home_of(&data.0, "../x").is_err());
    for path in ["../a", "/etc/x", "a/../../b", ""] {
        assert!(!inside(&project.0, path) || path.is_empty(), "{path}");
    }
}
