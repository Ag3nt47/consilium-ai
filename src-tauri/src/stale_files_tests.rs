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
fn a_list_that_cannot_be_read_never_counts_as_no_jobs() {
    let (bench, _project) = setup();
    std::fs::write(bench.engine.data.join("evolve.json"), "{ not a list").unwrap();
    assert!(look(&bench.engine).is_err());
}

#[test]
fn the_card_names_each_piece() {
    let action = json!({ "items": [{ "kind": "copy", "name": "abc", "project": "", "at": "1" }, { "kind": "branch", "name": "consilium/night-x", "project": "/work/site", "at": "2" }] });
    let said = words(&action).unwrap();
    assert!(said.contains("the copy abc") && said.contains("the merged branch consilium/night-x in site") && said.starts_with("delete for good"));
    assert!(words(&json!({ "items": [] })).is_err() && words(&json!({ "items": vec![action["items"][0].clone(); 9] })).is_err());
}
