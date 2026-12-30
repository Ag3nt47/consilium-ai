use super::*;
use crate::change_review::tests::{commit, project, write};
use crate::test_support::played;

const RED: &str = "Here is what I see.\n- **POINT: high | a.py:1 | an empty name deletes the folder itself**\nPOINT: LOW | a.py:2 | the log grows\nPOINT: maybe | a.py:3 | not a risk I know";

#[test]
fn both_answers_are_read_as_lists_and_nothing_else() {
    let mut found = points(RED).unwrap();
    assert_eq!(found.iter().map(|p| (p.risk.as_str(), p.place.as_str())).collect::<Vec<_>>(), [("high", "a.py:1"), ("low", "a.py:2")]);
    assert_eq!(answered(&mut found, "P1: CONFIRMED | refuse an empty name\n* P2: refuted | it is rotated\nP9: CONFIRMED | x\nP0: CONFIRMED | y"), 2);
    assert_eq!((found[0].verdict, found[0].answer.as_str(), found[1].verdict), (Verdict::Confirmed, "refuse an empty name", Verdict::Refuted));
    assert_eq!(points("NO POINTS"), Some(vec![]));
    assert_eq!(points("It looks good to me."), None, "no form is not the same as no weakness");
}

async fn read_with(script: impl Fn(&str) -> String + Send + Sync + 'static) -> (crate::test_support::Bench, Review, String) {
    let repo = project();
    write(&repo.0, "a.py", "import shutil\nshutil.rmtree(base + name)\n");
    let bench = played(r#"{"members":["claude","gpt"]}"#, move |who, _| script(who));
    let home = bench.engine.store.create("Home").unwrap().id;
    bench.engine.store.set_workspace(&home, Some(&repo.0.to_string_lossy())).unwrap();
    crate::change_review::step(&bench.engine, true);
    commit(&repo.0, "Remove a folder");
    crate::change_review::step(&bench.engine, false);
    let review = change_review::reviews(&bench.engine.data).pop().unwrap();
    begin(&bench.engine, &review, Some(&home)).unwrap();
    for _ in 0..600 {
        if running().iter().all(|id| *id != review.id) { break; }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let review = change_review::review(&bench.engine.data, &review.id).unwrap();
    (bench, review, home)
}

#[tokio::test(flavor = "multi_thread")]
async fn two_different_ais_read_a_commit_and_what_both_see_is_said() {
    let (bench, review, home) = read_with(|who| if who == "claude" { RED.into() } else { "P1: CONFIRMED | refuse an empty name\nP2: REFUTED | it is rotated".into() }).await;
    let reading = review.reading.unwrap();
    assert_eq!((reading.state, reading.why.as_deref()), (State::Done, None));
    assert_ne!(reading.red, reading.blue);
    assert_eq!(reading.points.iter().map(|p| p.verdict).collect::<Vec<_>>(), [Verdict::Confirmed, Verdict::Refuted]);
    let said = bench.texts(&home);
    assert!(said.last().unwrap().contains("agree on 1 weakness") && said.last().unwrap().contains("refuse an empty name"), "{said:?}");
    // They read text only: there is no folder to change and nothing runs by itself.
    assert_eq!(bench.engine.store.meta(&reading.conversation).unwrap().workspace, None);
    assert!(!crate::auto_run::is_on(bench.engine.store.dir(), &reading.conversation));
    assert!(bench.texts(&reading.conversation)[0].contains("shutil.rmtree"));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ai_never_judges_its_own_points_and_a_failure_is_shown() {
    let (_bench, review, _) = read_with(|who| if who == "gpt" { crate::test_support::LIMIT.into() } else { RED.into() }).await;
    let reading = review.reading.unwrap();
    assert_eq!(reading.state, State::Failed);
    assert!(reading.points.iter().all(|p| p.verdict == Verdict::Open), "{reading:?}");
}

#[test]
fn one_ai_alone_is_not_two_readers() {
    let bench = crate::test_support::temp_engine(r#"{"members":[]}"#);
    let repo = project();
    write(&repo.0, "a.py", "x\n");
    let id = commit(&repo.0, "One");
    let review: Review = serde_json::from_value(serde_json::json!({ "id": "r", "project": repo.0, "name": "p", "what": "commit", "commit": id, "title": "One", "ts": 1, "files": 1, "added": 1, "removed": 0, "rules": 1, "findings": [] })).unwrap();
    assert!(begin(&bench.engine, &review, None).unwrap_err().contains("Two AIs"));
}
