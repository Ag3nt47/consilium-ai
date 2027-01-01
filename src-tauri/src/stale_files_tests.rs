use super::*;
use crate::candidate::tests::project;
use crate::test_support::{temp_engine, Bench, Folder};

fn setup() -> (Bench, Folder) {
    let (project, bench) = (project(&[("a.txt", "one\n")]), temp_engine(r#"{"members":["claude"]}"#));
    let talk = bench.engine.store.create("Work").unwrap().id;
    bench.engine.store.set_workspace(&talk, Some(&project.0.to_string_lossy())).unwrap();
    crate::features::set(&bench.engine.data, SWITCH, true).unwrap();
    (bench, project)
}

fn copy(bench: &Bench, project: &Folder, job: &str) -> PathBuf {
    night_copy::make(&bench.engine.data, &project.0, job).unwrap().0
}
fn age(bench: &Bench) {
    let old = SystemTime::now() - Duration::from_secs(7200);
    for root in std::fs::read_dir(night_copy::folder(&bench.engine.data)).unwrap().flatten() {
        // Windows opens no folder this way; there the test below that needs it is left out.
        if let Ok(folder) = std::fs::File::open(root.path()) { let _ = folder.set_modified(old); }
    }
}
fn write_and_commit(copy: &Path, name: &str) -> String {
    std::fs::write(copy.join(name), "new\n").unwrap();
    night_copy::commit(copy, "Work").unwrap()
}
fn why(found: &Found, name: &str) -> String { found.kept.iter().find(|kept| kept.name == name).unwrap_or_else(|| panic!("{name} is not among {found:?}")).why.clone() }
fn stale(found: &Found) -> Vec<&str> { found.stale.iter().map(|item| item.name.as_str()).collect() }

#[test]
fn only_a_copy_whose_every_commit_is_in_the_project_is_left_over() {
    if cfg!(windows) { return; }
    let (bench, project) = setup();
    let delivered = copy(&bench, &project, "evolve:delivered");
    let commit = write_and_commit(&delivered, "new.txt");
    night_copy::deliver(&project.0, &delivered, "evolve:delivered", &commit).unwrap();
    copy(&bench, &project, "fresh");
    write_and_commit(&copy(&bench, &project, "lostwork"), "only-here.txt");
    std::fs::write(copy(&bench, &project, "openwork").join("loose.txt"), "x").unwrap();
    let stashed = copy(&bench, &project, "stashed1");
    std::fs::write(stashed.join("a.txt"), "put away\n").unwrap();
    git(&stashed, &["stash"]).unwrap();
    assert!(stale(&look(&bench.engine).unwrap()).is_empty(), "too young to tell");
    age(&bench);
    let found = look(&bench.engine).unwrap();
    assert_eq!(stale(&found), ["evolve-delivere", "fresh"], "{found:?}");
    assert!(found.stale[0].proof.contains("Everything in it is on a branch") && found.stale[0].bytes > 0);
    assert!(why(&found, "lostwork").contains("in no project") && why(&found, "openwork").contains("never committed") && why(&found, "stashed1").contains("in no project"));
    assert!(why(&found, "consilium/evolve-delivere").contains("not merged"));

    let action = json!({ "items": found.stale.iter().map(|item| json!({ "kind": item.kind, "name": item.name, "project": "", "at": item.at })).collect::<Vec<_>>() });
    // Something is written into one of them after the person was asked.
    std::fs::write(night_copy::folder(&bench.engine.data).join("fresh").read_dir().unwrap().next().unwrap().unwrap().path().join("late.txt"), "x").unwrap();
    let (gone, stayed) = clear(&bench.engine, &action).unwrap();
    assert_eq!((gone, stayed.len(), stayed[0].0.as_str()), (1, 1, "fresh"));
    assert!(!delivered.exists() && project.0.join("a.txt").exists());
}

#[test]
fn a_branch_goes_only_when_merged_unused_and_unchanged() {
    let (bench, project) = setup();
    let at = &project.0;
    let run = |args: &[&str]| git(at, args).unwrap();
    for name in ["consilium/night-merged", "consilium/night-moved", "mine/merged"] { run(&["branch", name]); }
    run(&["branch", "consilium/night-open"]);
    let side = bench.engine.data.join("side");
    run(&["worktree", "add", "--quiet", &side.to_string_lossy(), "consilium/night-open"]);
    let copy = copy(&bench, &project, "ahead");
    let commit = write_and_commit(&copy, "b.txt");
    night_copy::deliver(at, &copy, "ahead", &commit).unwrap();
    let found = look(&bench.engine).unwrap();
    assert_eq!(stale(&found), ["consilium/night-merged", "consilium/night-moved"], "{found:?}");
    assert!(why(&found, "consilium/night-open").contains("open in a folder") && why(&found, "consilium/night-ahead").contains("not merged"));

    let action = json!({ "items": found.stale.iter().map(|item| json!({ "kind": item.kind, "name": item.name, "project": item.project, "at": item.at })).collect::<Vec<_>>() });
    run(&["update-ref", "refs/heads/consilium/night-moved", &commit]);
    let (gone, stayed) = clear(&bench.engine, &action).unwrap();
    assert_eq!((gone, stayed[0].0.as_str()), (1, "consilium/night-moved"));
    let left = run(&["for-each-ref", "--format=%(refname:short)", "refs/heads"]);
    assert_eq!(left.lines().collect::<Vec<_>>(), ["consilium/night-ahead", "consilium/night-moved", "consilium/night-open", "main", "mine/merged"]);
}

#[test]
fn a_file_only_git_ignores_keeps_its_copy_and_a_loose_head_keeps_every_branch() {
    if cfg!(windows) { return; }
    let (bench, project) = setup();
    std::fs::write(project.0.join(".gitignore"), ".env\ntarget/\n").unwrap();
    git(&project.0, &["add", ".gitignore"]).unwrap();
    git(&project.0, &["commit", "--quiet", "-m", "Ignore"]).unwrap();
    let (built, secret) = (copy(&bench, &project, "built"), copy(&bench, &project, "secret"));
    for copy in [&built, &secret] { std::fs::create_dir_all(copy.join("target")).unwrap(); std::fs::write(copy.join("target/app"), "x").unwrap(); }
    std::fs::create_dir_all(secret.join("server")).unwrap();
    std::fs::write(secret.join("server/.env"), "A=1\n").unwrap();
    git(&project.0, &["branch", "consilium/night-merged"]).unwrap();
    age(&bench);
    let found = look(&bench.engine).unwrap();
    assert_eq!(stale(&found), ["built", "consilium/night-merged"], "{found:?}");
    assert!(why(&found, "secret").contains("“server”"));
    git(&project.0, &["switch", "--quiet", "--detach"]).unwrap();
    assert!(why(&look(&bench.engine).unwrap(), "consilium/night-merged").contains("no branch checked out"));
}

/// Repairs work in the same folder of copies, under names of their own.
#[test]
fn a_repair_at_work_keeps_its_copy_and_its_branch() {
    if cfg!(windows) { return; }
    let (bench, project) = setup();
    let id = "repair-11111111";
    assert!(copy(&bench, &project, id).ends_with(project.0.file_name().unwrap()) && night_copy::folder(&bench.engine.data).join(id).is_dir());
    git(&project.0, &["branch", &night_copy::branch(id)]).unwrap();
    let write = |state: &str| std::fs::write(bench.engine.data.join("repairs.json"), json!([{
        "id": id, "project": project.0, "fault": "The sum is wrong", "command": "x", "tries": 1, "state": state, "home": "h", "started": 1, "branch": "b", "steps": [],
    }]).to_string()).unwrap();
    write("fix");
    age(&bench);
    let found = look(&bench.engine).unwrap();
    assert!(found.stale.is_empty() && why(&found, id).contains("The sum is wrong") && why(&found, "consilium/repair-11111111").contains("The sum is wrong"), "{found:?}");
    write("merged");
    assert_eq!(stale(&look(&bench.engine).unwrap()), [id, "consilium/repair-11111111"]);
}

#[cfg(unix)]
#[test]
fn a_project_reached_by_two_paths_is_listed_once() {
    let (bench, project) = setup();
    git(&project.0, &["branch", "consilium/night-merged"]).unwrap();
    let links = crate::test_support::temp("two-paths");
    std::os::unix::fs::symlink(&project.0, links.0.join("same")).unwrap();
    let owner = |project: PathBuf| Owner { job: "night".into(), title: "t".into(), project, merged: true };
    assert_eq!(projects(&bench.engine, &[owner(project.0.clone()), owner(links.0.join("same"))]).len(), 1);
}

/// The whole way: the card, the person's yes, and the note of what went.
#[tokio::test]
async fn nothing_goes_before_the_yes_and_the_answer_says_what_went() {
    let (bench, project) = setup();
    git(&project.0, &["branch", "consilium/night-merged"]).unwrap();
    let talk = bench.engine.store.list()[0].id.clone();
    let there = || git(&project.0, &["rev-parse", "--verify", "refs/heads/consilium/night-merged"]).is_ok();
    let mark = mark(&look(&bench.engine).unwrap().stale[0]);
    ask(&bench.engine, &talk, &[mark]).unwrap();
    assert!(there());
    let request = bench.engine.store.load(&talk).unwrap().last().unwrap().requests[0].clone();
    bench.engine.send(&talk, &format!("Approved: {request}"), vec![], 1).unwrap();
    bench.until(|_| bench.texts(&talk).iter().any(|text| text.contains("Deleted 1 piece"))).await;
    assert!(!there());
}

#[test]
fn a_list_that_cannot_be_read_never_counts_as_no_jobs() {
    let (bench, _project) = setup();
    std::fs::write(bench.engine.data.join("evolve.json"), "{ not a list").unwrap();
    assert!(look(&bench.engine).is_err());
}

#[test]
fn the_card_names_each_piece() {
    let action = json!({ "items": [{ "kind": "copy", "name": "abc", "project": "", "at": "1" }, { "kind": "branch", "name": "consilium/night-x", "project": "/work/site", "at": "2" }] });
    let said = words(&action).unwrap();
    assert!(said.contains("the copy abc") && said.contains("the merged branch consilium/night-x in /work/site") && said.starts_with("delete for good"));
    assert!(words(&json!({ "items": [] })).is_err() && words(&json!({ "items": vec![action["items"][0].clone(); 9] })).is_err());
}

#[test]
fn keep_private_build_output_and_extra_cargo_files_before_and_after_review() {
    let parent = std::env::temp_dir().join(format!("consilium-review-{}", uuid::Uuid::new_v4()));
    let project = parent.join("project");
    std::fs::create_dir_all(&project).unwrap();
    git(&project, &["init", "--quiet"]).unwrap();
    std::fs::write(project.join(".gitignore"), "target/\n").unwrap();
    git(&project, &["add", ".gitignore"]).unwrap();
    git(&project, &["commit", "--quiet", "-m", "Initial"]).unwrap();
    git(&project, &["update-ref", "refs/consilium/began", "HEAD"]).unwrap();
    let build = project.join("target/debug");
    std::fs::create_dir_all(&build).unwrap();
    std::fs::write(build.join("application"), "generated").unwrap();
    assert!(prove_copy(&parent, &[]).is_ok());
    for name in [".env.local", "history.sqlite3", "private.key"] {
        std::fs::write(build.join(name), "private").unwrap();
        assert!(prove_copy(&parent, &[]).unwrap_err().contains("private data"));
        std::fs::remove_file(build.join(name)).unwrap();
    }
    let cargo = parent.join(".cargo");
    std::fs::create_dir(&cargo).unwrap();
    std::fs::write(cargo.join("config.toml"), "[build]\ntarget-dir = \"shared/target\"\n").unwrap();
    assert!(prove_copy(&parent, &[]).is_ok());
    std::fs::write(cargo.join("credentials.toml"), "private").unwrap();
    assert!(prove_copy(&parent, &[]).unwrap_err().contains(".cargo"));
    std::fs::remove_file(cargo.join("credentials.toml")).unwrap();
    std::fs::write(cargo.join("config.toml"), "[alias]\ncustom = \"run\"\n").unwrap();
    assert!(prove_copy(&parent, &[]).is_err());
    std::fs::remove_dir_all(parent).unwrap();
}

#[test]
fn an_ignored_file_beside_a_tracked_build_artifact_keeps_its_copy() {
    let project = std::env::temp_dir().join(format!("consilium-mixed-{}", uuid::Uuid::new_v4()));
    let dist = project.join("dist");
    std::fs::create_dir_all(&dist).unwrap();
    git(&project, &["init", "--quiet"]).unwrap();
    std::fs::write(project.join(".gitignore"), "dist/*\n").unwrap();
    std::fs::write(dist.join("index.html"), "tracked").unwrap();
    git(&project, &["add", "--force", "dist/index.html", ".gitignore"]).unwrap();
    std::fs::write(dist.join("generated.css"), "output").unwrap();
    assert!(precious(&project).unwrap().is_none());
    std::fs::write(dist.join("private.key"), "fixture").unwrap();
    let result = precious(&project);
    std::fs::remove_dir_all(project).unwrap();
    assert!(result.unwrap_err().contains("private data"));
}

#[test]
fn selection_names_the_kind_project_and_exact_commit_even_with_vertical_bars() {
    let mut item = Item { kind: Kind::Branch, name: "consilium/a|consilium/b".into(), project: "/work".into(), at: "old".into(), proof: String::new(), bytes: 0 };
    let selected = mark(&item);
    assert_eq!(selected, r#"["branch","/work","consilium/a|consilium/b","old"]"#);
    item.at = "new".into();
    assert_ne!(selected, mark(&item));
    item.at = "old".into();
    item.project = "/work|consilium/a".into();
    item.name = "consilium/b".into();
    assert_ne!(selected, mark(&item));
}

#[test]
fn do_not_request_an_approval_for_a_partial_or_changed_selection() {
    let (bench, project) = setup();
    git(&project.0, &["branch", "consilium/review"]).unwrap();
    let current = look(&bench.engine).unwrap().stale.remove(0);
    let mut moved = current.clone();
    moved.at = "different".into();
    let talk = bench.engine.store.list()[0].id.clone();
    assert!(ask(&bench.engine, &talk, &[mark(&current), mark(&moved)]).unwrap_err().contains("selection changed"));
    assert!(ask(&bench.engine, &talk, &[mark(&moved)]).is_err());
    git(&project.0, &["rev-parse", "--verify", "refs/heads/consilium/review"]).unwrap();
}
