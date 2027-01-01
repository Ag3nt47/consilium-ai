use super::*;
use crate::candidate::tests::project;
use crate::test_support::{temp, temp_engine};

fn place(folder: &str, conversation: &str) -> Place {
    Place { conversation: conversation.into(), title: format!("Work {conversation}"), folder: folder.into(), project: "/p".into(), base: None, files: None, shared: None }
}
fn files(names: &[&str]) -> Vec<String> { names.iter().map(|name| (*name).to_owned()).collect() }

#[test]
fn the_first_copy_to_change_a_file_has_it_until_it_lets_go() {
    let (one, two) = (place("/a", "one"), place("/b", "two"));
    let mut claims = Claims::new();
    // Alone, a copy shares with nobody.
    assert!(settle(&mut claims, &[("r".into(), &one, files(&["x", "y"]))], 1).is_empty() && claims.is_empty());
    let both = |a: &[&str], b: &[&str]| vec![("r".to_owned(), &one, files(a)), ("r".to_owned(), &two, files(b))];
    assert!(settle(&mut claims, &both(&["x"], &["y"]), 2).is_empty());
    let clashes = settle(&mut claims, &both(&["x", "y"], &["y", "x"]), 3);
    let told: Vec<_> = clashes.iter().map(|clash| (clash.conversation.as_str(), clash.file.as_str(), clash.owner.conversation.as_str())).collect();
    assert_eq!(told, [("one", "y", "two"), ("two", "x", "one")]);
    assert!(settle(&mut claims, &both(&["x", "y"], &["y", "x"]), 4).is_empty(), "each is told once");
    // The owner puts it back, so the other has it now, from now on.
    settle(&mut claims, &both(&["y"], &["y", "x"]), 5);
    let claim = &claims["r"]["x"];
    assert_eq!((claim.conversation.as_str(), claim.since), ("two", 5));
    settle(&mut claims, &[], 6);
    assert!(claims.is_empty());
}

fn claims_in(repository: &str, conversation: &str) -> Claims {
    Claims::from([(repository.into(), BTreeMap::from([("src/lib.rs".into(), Claim {
        folder: "/worktree".into(), title: "First work".into(), conversation: conversation.into(),
        since: 1, told: vec![], lock_issue: None,
    })]))])
}

#[test]
fn a_claim_holds_a_shared_advisory_lock_until_the_file_is_released() {
    const PROBE: &str = "CONSILIUM_TEST_FILE_CLAIM_LOCK";
    if let Some(path) = std::env::var_os(PROBE) {
        let other = std::fs::File::options().read(true).write(true).open(path).unwrap();
        assert!(matches!(other.try_lock(), Err(std::fs::TryLockError::WouldBlock)));
        println!("observed file claim");
        return;
    }
    let root = temp("claim-lock");
    let repository = root.0.join(".git").to_string_lossy().into_owned();
    let path = lock_path(&repository, "src/lib.rs");
    let mut claims = claims_in(&repository, "one");
    assert!(sync_disk_locks(&root.0, &mut claims).is_empty());
    let probe = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "file_claims::tests::a_claim_holds_a_shared_advisory_lock_until_the_file_is_released", "--nocapture"])
        .env(PROBE, &path).output().unwrap();
    assert!(probe.status.success(), "{}", String::from_utf8_lossy(&probe.stderr));
    assert!(String::from_utf8_lossy(&probe.stdout).contains("observed file claim"));
    assert!(sync_disk_locks(&root.0, &mut Claims::new()).is_empty());
    WriteLease::acquire(&path, "claim still held").unwrap();
}

#[test]
fn lock_conflicts_follow_the_profile_repository_and_conversation_until_recovery() {
    let first = temp("first-profile");
    let second = temp("second-profile");
    let a = first.0.join(".git").to_string_lossy().into_owned();
    let b = second.0.join(".git").to_string_lossy().into_owned();
    let mut one = claims_in(&a, "owner");
    let mut two = claims_in(&b, "unrelated");
    two.extend(claims_in(&a, "blocked"));
    assert!(sync_disk_locks(&first.0, &mut one).is_empty());
    let notices = sync_disk_locks(&second.0, &mut two);
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].0, "blocked");
    assert!(notices[0].1.contains("src/lib.rs"));
    assert_eq!(two[&b]["src/lib.rs"].lock_issue, None);
    assert_eq!(two[&a]["src/lib.rs"].lock_issue, Some(LockIssue::Busy));
    // Reload as the next periodic scan would.
    two = serde_json::from_slice(&serde_json::to_vec(&two).unwrap()).unwrap();
    assert!(sync_disk_locks(&second.0, &mut two).is_empty());
    release(&second.0);
    assert_eq!(sync_disk_locks(&second.0, &mut two), [], "a second profile cannot drop the first profile's lease");
    assert_eq!(two[&a]["src/lib.rs"].lock_issue, Some(LockIssue::Busy));
    release(&first.0);
    assert!(sync_disk_locks(&second.0, &mut two).is_empty());
    assert_eq!(two[&a]["src/lib.rs"].lock_issue, None);
    release(&second.0);
    assert!(sync_disk_locks(&first.0, &mut one).is_empty());
    assert_eq!(sync_disk_locks(&second.0, &mut two), notices, "a new conflict is reported");
    release(&first.0);
    release(&second.0);
}

#[test]
fn an_unavailable_lock_directory_is_not_reported_as_another_worker() {
    let root = temp("unavailable-lock");
    let repository = root.0.to_string_lossy();
    let marker = root.0.join("consilium-file-locks");
    std::fs::write(&marker, "leave alone").unwrap();
    let mut claims = claims_in(&repository, "blocked");
    let notices = sync_disk_locks(&root.0, &mut claims);
    assert_eq!(notices.len(), 1);
    assert!(notices[0].1.contains("could not check"));
    assert_eq!(claims[repository.as_ref()]["src/lib.rs"].lock_issue, Some(LockIssue::Unavailable));
    assert!(sync_disk_locks(&root.0, &mut claims).is_empty());
    assert_eq!(std::fs::read_to_string(marker).unwrap(), "leave alone");
    release(&root.0);
}

/// With real worktrees: found, told, and shown to the AIs of the other copy.
#[test]
fn worktrees_of_one_project_are_told_apart_and_the_second_is_told_once() {
    let (project, data) = (project(&[("a.txt", "one\n"), ("b.txt", "one\n")]), temp("claims"));
    let main = std::fs::canonicalize(&project.0).unwrap();
    let side = data.0.join("side");
    git(&main, &["worktree", "add", "--quiet", "-b", "side", &side.to_string_lossy()]).unwrap();
    let side = std::fs::canonicalize(side).unwrap();
    let bench = temp_engine(r#"{"members":["claude"]}"#);
    let talk = |title: &str, folder: &Path| {
        let id = bench.engine.store.create(title).unwrap().id;
        bench.engine.store.set_workspace(&id, Some(&folder.to_string_lossy())).unwrap();
        id
    };
    let (first, second) = (talk("Main work", &main), talk("Side work", &side));
    crate::features::set(&bench.engine.data, SWITCH, true).unwrap();
    // The side committed its change already; it is still a change against the project.
    std::fs::write(side.join("a.txt"), "two\n").unwrap();
    git(&side, &["commit", "--quiet", "--all", "-m", "Side"]).unwrap();
    step(&bench.engine, true);
    let prompt = |conversation: &str, folder: &Path| {
        let (settings, events) = (crate::config::Council::default(), vec![]);
        for_prompt(&Ask { data: &bench.engine.data, conversation, agent: crate::agents::by_id("claude").unwrap(), local: false, reviewing: false, workspace: Some(&folder.to_string_lossy()), access: crate::config::Access::Edit, settings: &settings, events: &events, topic: None })
    };
    assert!(prompt(&first, &main).contains("- a.txt (“Side work”)"), "{}", prompt(&first, &main));
    assert_eq!(prompt(&second, &side), "", "its own files are no news to it");
    assert!(bench.texts(&first).is_empty());

    std::fs::write(main.join("a.txt"), "three\n").unwrap();
    step(&bench.engine, false);
    step(&bench.engine, false);
    let notes = bench.texts(&first);
    assert_eq!(notes.len(), 1);
    assert!(notes[0].contains("a.txt, which “Side work” changed first"));
    assert!(bench.texts(&second).is_empty(), "the one that had it first is left in peace");
    assert!(bench.ui.signals().iter().any(|(topic, _)| topic == "file-claims/changed"));
}
