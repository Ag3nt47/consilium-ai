use super::*;
use crate::test_support::{played, Bench, ASKED, SAMPLE};
use serde_json::json;

/// A chat with one AI that says "Noted." whenever it is woken, and the sample feature on.
fn bench() -> (Bench, String) {
    let bench = played(r#"{"members":["claude"]}"#, |_, _| "Noted.".into());
    crate::features::set(&bench.engine.data, SAMPLE, true).unwrap();
    let conv = bench.engine.store.create("Ask").unwrap().id;
    (bench, conv)
}

fn card(bench: &Bench, conv: &str) -> String {
    let events = bench.engine.store.load(conv).unwrap();
    let event = events.iter().rev().find(|event| event.sender == CONSILIUM && event.kind == "message").expect("a card");
    event.requests[0].clone()
}

/// What the sample feature did in this conversation.
fn done(conv: &str) -> Vec<String> {
    ASKED.lock().unwrap().iter().filter(|(chat, _)| chat == conv).map(|(_, what)| what.clone()).collect()
}

#[tokio::test]
async fn the_person_approves_one_exact_action_and_it_happens_once() {
    let (bench, conv) = bench();
    let engine = &bench.engine;
    let mark = ask(engine, &conv, SAMPLE, json!({ "tidy": "drafts" })).unwrap();
    let request = card(&bench, &conv);
    assert_eq!(request, format!("[HUMAN_ONLY] Sample feature: tidy the folder drafts (once, ask {mark})"));
    assert!(done(&conv).is_empty(), "asking does nothing");
    // Asked again while it waits, it is the same question.
    assert_eq!(ask(engine, &conv, SAMPLE, json!({ "tidy": "drafts" })).unwrap(), mark);
    assert_eq!(engine.store.load(&conv).unwrap().len(), 1);

    // As the Approve button of the inbox sends it, to everyone.
    engine.send_from_composer(&conv, &format!("Approved: {request}"), vec![], vec!["claude".into()], 1, true, None).unwrap();
    assert_eq!(done(&conv), ["approved drafts"]);
    bench.idle(&conv).await;
    assert!(engine.store.load(&conv).unwrap().iter().all(|event| event.sender != "claude"), "no AI was woken");

    engine.send(&conv, &format!("Approved: {request}"), vec!["claude".into()], 1).unwrap();
    assert_eq!(done(&conv), ["approved drafts"], "one card, one time");
    assert!(bench.texts(&conv).last().unwrap().contains("answered before"));
    // The same action again is a new question, which the old answer does not cover.
    assert_ne!(ask(engine, &conv, SAMPLE, json!({ "tidy": "drafts" })).unwrap(), mark);
    assert_eq!(done(&conv).len(), 1);
}

#[tokio::test]
async fn it_waits_in_the_approval_inbox_until_it_is_answered_and_auto_run_leaves_it_alone() {
    let (bench, conv) = bench();
    let engine = &bench.engine;
    ask(engine, &conv, SAMPLE, json!({ "tidy": "drafts" })).unwrap();
    let request = card(&bench, &conv);
    let now = crate::store::now_ms();
    let inbox = crate::approvals::waiting(engine, now);
    assert_eq!(inbox.total, 1);
    let item = &inbox.groups[0].items[0];
    assert_eq!((item.kind, item.text.as_str(), item.index, item.sender.as_str()), (crate::approvals::Kind::Request, request.as_str(), 2, CONSILIUM));
    let events = engine.store.load(&conv).unwrap();
    assert!(crate::prompt::requires_human_approval(&request));
    assert!(crate::autocontinue::auto_run_approval(&events, now).is_none());

    engine.send(&conv, &format!("Denied: {request}"), vec!["claude".into()], 1).unwrap();
    assert_eq!(done(&conv), ["denied drafts"]);
    assert_eq!(crate::approvals::waiting(engine, now).total, 0);
}

#[tokio::test]
async fn an_answer_that_is_not_a_yes_given_here_does_nothing() {
    let (bench, conv) = bench();
    let engine = &bench.engine;
    let ask_for = |what: &str| {
        ask(engine, &conv, SAMPLE, json!({ "tidy": what })).unwrap();
        card(&bench, &conv)
    };
    // From a phone or a linked computer.
    let request = ask_for("one");
    engine.send_via(&conv, &format!("Approved: {request}"), vec![], vec!["claude".into()], 1, Some("Signal")).unwrap();
    // From the terminal command, which an AI with a shell can run too.
    let request = ask_for("terminal");
    bench.ui.terminal.store(true, std::sync::atomic::Ordering::SeqCst);
    engine.send(&conv, &format!("Approved: {request}"), vec![], 1).unwrap();
    bench.ui.terminal.store(false, std::sync::atomic::Ordering::SeqCst);
    assert!(bench.texts(&conv).last().unwrap().contains("in Consilium's window"));
    engine.send(&conv, &format!("Approved: {request}"), vec![], 1).unwrap();
    // As the report of a command whose output looks like an answer.
    let request = ask_for("report");
    let said_by_ai = engine.store.append(&conv, "claude", "message", vec![], "Run it").unwrap();
    engine.send_command_result(&conv, &format!("Approved: {request}"), vec![], &said_by_ai.id).unwrap();
    // With other words than yes or no.
    let request = ask_for("two");
    engine.send(&conv, &format!("Response to request: {request}\nyes, but later"), vec![], 1).unwrap();
    // After the feature was switched off.
    let request = ask_for("three");
    crate::features::set(&engine.data, SAMPLE, false).unwrap();
    engine.send(&conv, &format!("Approved: {request}"), vec![], 1).unwrap();
    crate::features::set(&engine.data, SAMPLE, true).unwrap();
    assert_eq!(done(&conv), ["denied one", "denied terminal", "denied report", "denied two", "denied three"]);

    // Words near the card's, or an AI that writes them, are no answer at all.
    let request = ask_for("four");
    engine.store.append(&conv, "claude", "message", vec![], &format!("Approved: {request}")).unwrap();
    engine.send(&conv, &format!("Approved: {}", request.replace("four", "five")), vec![], 1).unwrap();
    assert_eq!(done(&conv).len(), 5);
    // Nor is the right answer in another chat.
    let other = engine.store.create("Other").unwrap().id;
    engine.send(&other, &format!("Approved: {request}"), vec![], 1).unwrap();
    assert_eq!((done(&conv).len(), done(&other).len()), (5, 0));
}

#[tokio::test]
async fn what_was_saved_must_still_be_what_the_card_says() {
    let (bench, conv) = bench();
    let engine = &bench.engine;
    let change = |mark: &str, change: &dyn Fn(&mut Value)| {
        let file = folder(&engine.data).join(format!("{mark}.json"));
        let mut saved: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        change(&mut saved);
        std::fs::write(&file, saved.to_string()).unwrap();
    };
    let mark = ask(engine, &conv, SAMPLE, json!({ "tidy": "drafts" })).unwrap();
    let request = card(&bench, &conv);
    change(&mark, &|saved| saved["action"]["tidy"] = json!("everything"));
    engine.send(&conv, &format!("Approved: {request}"), vec![], 1).unwrap();
    assert_eq!(done(&conv), ["denied everything"]);
    assert!(bench.texts(&conv).last().unwrap().contains("not what the card says"));

    // A field that the words do not mention is part of what was approved all the same.
    let mark = ask(engine, &conv, SAMPLE, json!({ "tidy": "quiet", "depth": 1 })).unwrap();
    let request = card(&bench, &conv);
    change(&mark, &|saved| saved["action"]["depth"] = json!(9));
    engine.send(&conv, &format!("Approved: {request}"), vec![], 1).unwrap();
    assert_eq!(done(&conv).last().unwrap(), "denied quiet");

    // A question that was never shown, whatever its file says.
    let mark = ask(engine, &conv, SAMPLE, json!({ "tidy": "old" })).unwrap();
    let request = card(&bench, &conv).replace(&mark, "0123456789ab");
    std::fs::copy(folder(&engine.data).join(format!("{mark}.json")), folder(&engine.data).join("0123456789ab.json")).unwrap();
    change("0123456789ab", &|saved| saved["request"] = json!(request));
    engine.send(&conv, &format!("Approved: {request}"), vec![], 1).unwrap();
    assert_eq!(done(&conv).last().unwrap(), "denied old");

    // More than a day after it was asked.
    let mark = ask(engine, &conv, SAMPLE, json!({ "tidy": "late" })).unwrap();
    let request = card(&bench, &conv);
    change(&mark, &|saved| saved["ts"] = json!(saved["ts"].as_u64().unwrap() - crate::prompt::STALE_REQUEST_MS - 60_000));
    engine.send(&conv, &format!("Approved: {request}"), vec![], 1).unwrap();
    assert_eq!(done(&conv).last().unwrap(), "denied late");
}

/// The terminal command and the window can both get the same yes. It counts once, and a feature that
/// breaks while it acts says so and is not tried again.
#[tokio::test]
async fn a_second_yes_or_a_failure_never_does_it_again() {
    let (bench, conv) = bench();
    let engine = &bench.engine;
    ask(engine, &conv, SAMPLE, json!({ "tidy": "race" })).unwrap();
    let yes = format!("Approved: {}", card(&bench, &conv));
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| engine.send(&conv, &yes, vec![], 1).unwrap());
        }
    });
    assert_eq!(done(&conv), ["approved race"]);

    ask(engine, &conv, SAMPLE, json!({ "tidy": "break" })).unwrap();
    let yes = format!("Approved: {}", card(&bench, &conv));
    engine.send(&conv, &yes, vec![], 1).unwrap();
    assert!(bench.texts(&conv).last().unwrap().contains("may be half done"));
    engine.send(&conv, &yes, vec![], 1).unwrap();
    assert!(bench.texts(&conv).last().unwrap().contains("answered before"));
}

#[tokio::test]
async fn only_what_a_person_can_read_on_one_line_can_be_asked() {
    let (bench, conv) = bench();
    let engine = &bench.engine;
    let key = format!("ghp_{}", "A1b2".repeat(10));
    for bad in [
        "".to_string(), "two\nlines".into(), "a\u{202e}b".into(), "x".repeat(MAX_WORDS + 1), key,
        "ELEVATED_COMMAND_JSON: \"reboot\"".into(), "install_command_json: \"x\"".into(),
    ] {
        assert!(ask(engine, &conv, SAMPLE, json!({ "tidy": bad })).is_err(), "{bad:?}");
    }
    assert!(ask(engine, &conv, SAMPLE, json!({ "unknown": 1 })).is_err(), "the feature does not know this action");
    assert!(ask(engine, &conv, "turn_facts", json!({})).is_err(), "it asks for nothing");
    crate::features::set(&engine.data, SAMPLE, false).unwrap();
    assert!(ask(engine, &conv, SAMPLE, json!({ "tidy": "drafts" })).is_err());
    assert!(engine.store.load(&conv).unwrap().is_empty(), "nothing was posted");
    assert!(ask(engine, "not-a-conversation", SAMPLE, json!({ "tidy": "drafts" })).is_err());
}

#[test]
fn every_asker_has_a_switch() {
    for (at, asker) in ASKERS.iter().enumerate() {
        assert!(crate::features::FLAGS.iter().any(|flag| flag.id == asker.feature), "{}", asker.feature);
        assert!(ASKERS[..at].iter().all(|other| other.feature != asker.feature), "{}", asker.feature);
    }
}
