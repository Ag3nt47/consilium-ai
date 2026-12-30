use super::*;
use crate::test_support::{temp, temp_engine, Bench};

/// A Git project with one commit.
pub(crate) fn project() -> crate::test_support::Folder {
    let folder = temp("review-project");
    run(&folder.0, &["init", "--quiet", "--initial-branch=main"]);
    write(&folder.0, "README.md", "hello\n");
    commit(&folder.0, "Begin");
    folder
}

pub(crate) fn run(repo: &Path, args: &[&str]) -> String {
    git(repo, &[&["-c", "user.name=Test", "-c", "user.email=test@localhost", "-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"][..], args].concat()).unwrap()
}

pub(crate) fn write(repo: &Path, path: &str, text: &str) {
    let file = repo.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

pub(crate) fn commit(repo: &Path, title: &str) -> String {
    run(repo, &["add", "--all"]);
    run(repo, &["commit", "--quiet", "-m", title]);
    head(repo).unwrap()
}

fn bench_on(repo: &Path) -> (Bench, String) {
    let bench = temp_engine("");
    let conversation = bench.engine.store.create("Work").unwrap().id;
    bench.engine.store.set_workspace(&conversation, Some(&repo.to_string_lossy())).unwrap();
    (bench, conversation)
}

const BAD: &str = "import requests\nrequests.get(url, verify=False)\n";

#[test]
fn a_diff_is_read_with_its_paths_lines_and_awkward_lines() {
    let repo = project();
    write(&repo.0, "a b/ü.txt", "one\ntwo\nthree\n");
    write(&repo.0, "gone.txt", "-- old\n");
    commit(&repo.0, "Two files");
    // Lines that look like the headers of a diff.
    write(&repo.0, "a b/ü.txt", "one\n++ b/evil.txt\ntwo\nthree\nlast");
    std::fs::remove_file(repo.0.join("gone.txt")).unwrap();
    std::fs::write(repo.0.join("bin.dat"), [0u8, 1, 2]).unwrap();
    let after = commit(&repo.0, "Change");
    let files = parse_diff(&git(&repo.0, &diff_args("show", &["--format=", &after, "--"])).unwrap());
    let names: Vec<&str> = files.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(names, ["a b/ü.txt", "bin.dat", "gone.txt"]);
    assert_eq!(files[0].added, [(2, "++ b/evil.txt".to_string()), (5, "last".to_string())]);
    assert_eq!(files[2].removed, ["-- old"]);
}

#[test]
fn a_new_commit_is_reviewed_once_and_said_once() {
    let repo = project();
    write(&repo.0, "old.py", BAD);
    commit(&repo.0, "Before the switch");
    let (bench, conversation) = bench_on(&repo.0);
    step(&bench.engine, true);
    assert!(reviews(&bench.engine.data).is_empty() && bench.texts(&conversation).is_empty(), "what was there before is not announced");

    write(&repo.0, "src/new.py", BAD);
    let bad = commit(&repo.0, "Fetch the page");
    step(&bench.engine, false);
    let kept = reviews(&bench.engine.data);
    assert_eq!((kept.len(), kept[0].what, kept[0].commit.as_str(), kept[0].findings.iter().map(|finding| finding.severity).max()), (1, What::Commit, bad.as_str(), Some(Severity::Serious)));
    assert_eq!((kept[0].findings[0].path.as_str(), kept[0].findings[0].line), ("src/new.py", 2));
    let texts = bench.texts(&conversation);
    assert_eq!(texts.len(), 1);
    assert!(texts[0].contains("Certificates are not checked") && texts[0].contains("src/new.py:2") && texts[0].contains(&bad[..8]), "{}", texts[0]);
    assert!(bench.ui.signals().iter().any(|(topic, _)| topic == CHANGED));

    for _ in 0..3 { step(&bench.engine, false); }
    assert_eq!((reviews(&bench.engine.data).len(), bench.texts(&conversation).len()), (1, 1));

    // A clean commit is kept as reviewed and needs no word.
    write(&repo.0, "src/fine.py", "x = 1\n");
    commit(&repo.0, "Fine");
    step(&bench.engine, false);
    assert_eq!((reviews(&bench.engine.data).len(), bench.texts(&conversation).len()), (2, 1));
}

#[test]
fn open_work_is_reviewed_when_it_stops_changing() {
    let repo = project();
    let (bench, conversation) = bench_on(&repo.0);
    step(&bench.engine, true);
    write(&repo.0, "new.py", BAD);
    step(&bench.engine, false);
    assert!(bench.texts(&conversation).is_empty(), "it may still be written");
    step(&bench.engine, false);
    let kept = reviews(&bench.engine.data);
    assert_eq!((kept.len(), kept[0].what, kept[0].findings.len()), (1, What::Open, 1));
    assert_eq!(bench.texts(&conversation).len(), 1);
    // Another change beside it: the old finding is known, and only the newest review is kept.
    write(&repo.0, "other.txt", "x\n");
    for _ in 0..3 { step(&bench.engine, false); }
    assert_eq!((reviews(&bench.engine.data).len(), bench.texts(&conversation).len()), (1, 1));
}

#[test]
fn a_new_branch_goes_on_from_the_known_one_and_an_old_branch_is_not_new() {
    let repo = project();
    run(&repo.0, &["branch", "old"]);
    write(&repo.0, "a.txt", "a\n");
    commit(&repo.0, "Main goes on");
    let (bench, _) = bench_on(&repo.0);
    step(&bench.engine, true);
    run(&repo.0, &["checkout", "--quiet", "-b", "topic"]);
    write(&repo.0, "b.txt", "b\n");
    commit(&repo.0, "On the topic");
    step(&bench.engine, false);
    assert_eq!(reviews(&bench.engine.data).iter().map(|r| r.title.as_str()).collect::<Vec<_>>(), ["On the topic"]);
    run(&repo.0, &["checkout", "--quiet", "old"]);
    step(&bench.engine, false);
    assert_eq!(reviews(&bench.engine.data).len(), 1);
}

#[test]
fn stopped_and_unrecent_conversations_are_left_alone() {
    let repo = project();
    let (bench, conversation) = bench_on(&repo.0);
    assert_eq!(recent(&bench.engine, now_ms()).len(), 1);
    assert!(recent(&bench.engine, now_ms() + RECENT + 1).is_empty());
    crate::held::hold(bench.engine.store.dir(), &conversation, false).unwrap();
    assert!(recent(&bench.engine, now_ms()).is_empty());
}

#[test]
fn a_person_can_ask_for_the_open_work_and_the_whole_project() {
    let repo = project();
    write(&repo.0, "old.py", BAD);
    write(&repo.0, ".github/workflows/ci.yml", "on: push\n");
    commit(&repo.0, "Old");
    let (bench, conversation) = bench_on(&repo.0);
    let whole = review_now(&bench.engine, &conversation, What::Whole).unwrap();
    assert_eq!(whole[0].findings.iter().map(|f| f.rule.as_str()).collect::<Vec<_>>(), ["tls-check-off"], "a file that only exists was not touched");
    assert!(review_now(&bench.engine, &conversation, What::Open).unwrap()[0].findings.is_empty());
    review_now(&bench.engine, &conversation, What::Open).unwrap();
    assert_eq!(reviews(&bench.engine.data).len(), 2, "the newest answer to a question replaces the older one");
    let empty = bench.engine.store.create("No project").unwrap().id;
    assert!(review_now(&bench.engine, &empty, What::Open).unwrap_err().contains("no project folder"));
    let shown = view(&bench.engine, Some(&conversation));
    assert!(shown.projects.len() == 1 && shown.rules.iter().all(|row| row.on) && shown.reviews[0].what == What::Open);
}

#[test]
fn what_could_not_be_read_is_said() {
    let repo = project();
    write(&repo.0, "huge.txt", &"x".repeat(NEW_FILE as usize + 1));
    std::fs::create_dir_all(repo.0.join(".consilium")).unwrap();
    write(&repo.0, ".consilium/rules.json", "{");
    let (bench, _) = bench_on(&repo.0);
    let review = review_open(&bench.engine.data, &repo.0).unwrap();
    assert!(review.problems.iter().any(|p| p.contains("huge.txt")) && review.problems.iter().any(|p| p.contains("rules.json")), "{:?}", review.problems);
}
