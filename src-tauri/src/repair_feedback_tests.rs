use super::*;
use crate::candidate::tests::project;
use crate::test_support::temp_engine;

#[tokio::test]
async fn faults_go_back_to_their_author_twice_at_most_and_then_to_the_person() {
    let folder = project(&[("data.json", "{}\n"), ("old.json", "{ broken\n")]);
    let bench = temp_engine(r#"{"members":["claude"],"default_access":"edit"}"#);
    let engine = &bench.engine;
    let conv = engine.store.create("Work").unwrap().id;
    engine.store.set_workspace(&conv, Some(&folder.0.to_string_lossy())).unwrap();
    // A fault that was there before the person asked is none of this answer's.
    std::fs::write(folder.0.join("mine.json"), "{ not mine\n").unwrap();
    let old = std::time::SystemTime::now() - Duration::from_secs(600);
    std::fs::File::options().write(true).open(folder.0.join("mine.json")).unwrap().set_modified(old).unwrap();
    engine.store.append(&conv, "human", "message", vec![], "Change the data").unwrap();
    let look = Look { agent: "claude".into(), workspace: folder.0.to_string_lossy().into_owned() };
    let said = || bench.texts(&conv).into_iter().filter(|text| text.contains("data.json") || text.contains("mine.json")).collect::<Vec<_>>();

    one(engine, &conv, &look).unwrap();
    assert!(said().is_empty(), "nothing was written since the message");

    let write = |text: &str| {
        // A system stamps files by a clock that lags a few milliseconds behind the message's.
        std::thread::sleep(Duration::from_millis(50));
        std::fs::write(folder.0.join("data.json"), text).unwrap();
    };
    write("{ \"a\": \n");
    one(engine, &conv, &look).unwrap();
    assert_eq!(said().len(), 1);
    let last = engine.store.load(&conv).unwrap().into_iter().rev().find(|event| event.text.contains("found faults")).unwrap();
    assert_eq!(last.to, ["claude"], "to the one that wrote it");
    assert!(!last.text.contains("mine.json") && !last.text.contains("old.json"), "{}", last.text);
    engine.stop_by_person(&conv).unwrap();
    engine.store.append(&conv, "human", "message", vec![], "Go on").unwrap();
    crate::held::let_go(engine.store.dir(), &conv).unwrap();

    // A new message of the person begins the count anew: the same fault twice, and it stops asking.
    write("{ \"b\": \n");
    one(engine, &conv, &look).unwrap();
    one(engine, &conv, &look).unwrap();
    one(engine, &conv, &look).unwrap();
    // What a command printed comes in the person's name, and is no new message of theirs.
    engine.store.append(&conv, "human", "message", vec![], &format!("{} `git status`: clean", crate::autocontinue::RAN)).unwrap();
    one(engine, &conv, &look).unwrap();
    let after: Vec<String> = said().split_off(1);
    assert_eq!(after.len(), 2, "{after:#?}");
    assert!(after[0].contains("found faults") && after[1].contains("No AI is asked about them again"));

    // Mended: nothing is said, and the next fault would be a first one.
    write("{}\n");
    one(engine, &conv, &look).unwrap();
    assert_eq!(said().len(), 3);
}

/// An AI that may only read here did not write it and could not mend it.
#[tokio::test]
async fn a_fault_is_not_handed_to_an_ai_that_may_not_change_files() {
    let folder = project(&[("data.json", "{}\n")]);
    let bench = temp_engine(r#"{"members":["claude"],"default_access":"read"}"#);
    let conv = bench.engine.store.create("Work").unwrap().id;
    bench.engine.store.append(&conv, "human", "message", vec![], "Look at the data").unwrap();
    std::fs::write(folder.0.join("data.json"), "{ \"a\": \n").unwrap();
    one(&bench.engine, &conv, &Look { agent: "claude".into(), workspace: folder.0.to_string_lossy().into_owned() }).unwrap();
    assert_eq!(bench.engine.store.load(&conv).unwrap().len(), 1);
}

/// "Check a cloud AI's work" reads the same files, so only one of the two sends a fault back.
#[tokio::test]
async fn a_fault_that_the_checks_will_find_is_not_handed_back_twice() {
    let folder = project(&[("data.json", "{}\n")]);
    let bench = crate::test_support::played(r#"{"members":["claude"],"default_access":"edit"}"#, |_, _| "Done.".into());
    let engine = &bench.engine;
    let conv = engine.store.create("Work").unwrap().id;
    engine.store.set_workspace(&conv, Some(&folder.0.to_string_lossy())).unwrap();
    crate::features::set(&engine.data, crate::preflight::SWITCH, true).unwrap();
    crate::auto_run::set(engine.store.dir(), &conv, true).unwrap();
    engine.send(&conv, "Change the data", vec!["claude".into()], 1).unwrap();
    bench.until(|events| events.iter().any(|event| event.sender == "claude" && event.kind == "message")).await;
    bench.idle(&conv).await;
    std::thread::sleep(Duration::from_millis(50));
    std::fs::write(folder.0.join("data.json"), "{ \"a\": \n").unwrap();
    let look = Look { agent: "claude".into(), workspace: folder.0.to_string_lossy().into_owned() };
    one(engine, &conv, &look).unwrap();
    assert!(!bench.texts(&conv).iter().any(|text| text.contains("found faults")), "the checks have it");
    crate::features::set(&engine.data, crate::preflight::SWITCH, false).unwrap();
    one(engine, &conv, &look).unwrap();
    assert!(bench.texts(&conv).iter().any(|text| text.contains("found faults")), "without them it goes back from here");
}
