use super::*;
use crate::test_support::played;
use std::sync::atomic::{AtomicUsize, Ordering};

fn write(project: &Path, text: &str) {
    std::fs::write(project.join("old.txt"), text).unwrap();
}

fn said(store: &Store, conversation: &str, sender: &str, text: &str) -> Event {
    store.append(conversation, sender, "message", vec![], text).unwrap()
}

#[test]
fn files_that_come_back_a_third_time_trip_it_and_can_go_back() {
    let (bench, project) = (crate::test_support::temp_engine(""), crate::restore::tests::project());
    let (data, store) = (&bench.engine.data, &bench.engine.store);
    let id = store.create("Circles").unwrap().id;
    said(store, &id, "human", "Fix it");
    let look = |text: &str| { write(&project.0, text); check(data, store, &id, Some(&project.0), "claude").unwrap() };
    assert!(look("tabs").is_none());
    assert!(look("tabs").is_none() && look("tabs").is_none(), "an unchanged project is no circle");
    assert!(look("spaces").is_none() && look("tabs").is_none() && look("spaces").is_none());
    let note = look("tabs").expect("the third time");
    assert!(note.contains("`old.txt`") && note.contains("in circles"), "{note}");
    let shown = view(data, &id).unwrap();
    assert_eq!(shown.tripped.unwrap().files, ["old.txt"]);
    assert_eq!(shown.states.iter().map(|state| state.same).collect::<Vec<_>>(), [3, 2, 3, 2, 3]);

    // Going back changes the files, and what was there can be fetched again.
    write(&project.0, "mine");
    let undone = go_back(data, &id, shown.states[1].id).unwrap();
    assert_eq!(undone.restored, ["old.txt"]);
    assert_eq!(std::fs::read_to_string(project.0.join("old.txt")).unwrap(), "spaces");
    let mine = view(data, &id).unwrap().states.pop().unwrap();
    assert_eq!(mine.by, "you");
    go_back(data, &id, mine.id).unwrap();
    assert_eq!(std::fs::read_to_string(project.0.join("old.txt")).unwrap(), "mine");
    assert!(go_back(data, &id, 999).is_err());

    // What the person writes starts the count again.
    said(store, &id, "human", "Go on");
    let look = |text: &str| { write(&project.0, text); check(data, store, &id, Some(&project.0), "claude").unwrap() };
    assert!(look("tabs").is_none() && look("spaces").is_none() && look("tabs").is_none() && look("spaces").is_none());
    assert!(look("tabs").is_some());

    // A deleted conversation leaves nothing in the project's Git folder.
    let kept = || restore::git(&project.0, &["for-each-ref", "refs/consilium"]).unwrap();
    assert!(!kept().is_empty());
    forget(data, &id);
    assert_eq!(kept(), "");
    assert!(view(data, &id).unwrap().states.is_empty());
}

/// Results as they are really written, by `runcmd::report`.
#[test]
fn a_command_that_keeps_failing_alike_trips_it() {
    let bench = crate::test_support::temp_engine("");
    let (data, store) = (&bench.engine.data, &bench.engine.store);
    let id = store.create("Failing").unwrap().id;
    said(store, &id, "human", "Build it");
    let run = |code: &str, exit: i32, output: &str| {
        let words = store.load(&id).unwrap().len();
        let block = said(store, &id, "claude", &format!("Attempt {} differs in its words.\n```bash\n{code}\n```", "x".repeat(words)));
        let outcome = runcmd::Outcome { code: Some(exit), output: output.into(), elapsed: std::time::Duration::from_millis(1234), timed_out: false };
        said(store, &id, "human", &runcmd::report("Claude", &block.id, 0, &outcome, false));
        check(data, store, &id, None, "claude").unwrap()
    };
    assert!(run("make", 2, "error 17 in line 3").is_none() && run("make", 2, "error 18 in line 3").is_none());
    assert!(run("make", 2, "another error").is_none(), "a different error is progress");
    assert!(run("make", 0, "fine").is_none());
    assert!(run("make", 2, "error 1").is_none() && run("make", 2, "error 2").is_none(), "a success starts the count again");
    let note = run("make", 2, "error 3").expect("the third time alike");
    assert!(note.contains("`make`"), "{note}");
    assert!(run("make", 2, "error 4").is_none(), "after a stop it counts anew");
}

/// Through real turns with made-up AIs: two AIs hand the same words back and forth until the
/// breaker ends the turn. Without the switch they go on to the end of their rounds.
#[tokio::test(flavor = "multi_thread")]
async fn the_chat_is_stopped_as_by_the_stop_button_only_when_switched_on() {
    for on in [false, true] {
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        let bench = played(r#"{"members":["claude","gpt"]}"#, move |who, _| {
            count.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(60));
            let other = if who == "claude" { "gpt" } else { "claude" };
            format!("@{other} I changed it back to the way it was before, please check it once more.")
        });
        crate::features::set(&bench.engine.data, SWITCH, on).unwrap();
        let id = bench.engine.store.create("Ping").unwrap().id;
        bench.engine.send(&id, "@claude Go", vec!["claude".into()], 8).unwrap();
        bench.until(|events| events.iter().filter(|event| event.sender == "claude").count() >= 3).await;
        bench.idle(&id).await;
        if on {
            bench.until(|events| events.iter().any(|event| event.text.contains("the same answer 3 times"))).await;
        }
        let stopped = bench.texts(&id).iter().any(|text| text.contains("in circles"));
        assert_eq!((stopped, bench.engine.held(&id)), (on, on), "{:?}", bench.texts(&id));
    }
}
