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
