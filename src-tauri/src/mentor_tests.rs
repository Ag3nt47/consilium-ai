use super::*;
use crate::test_support::played;

const CHECK: &str = "cargo test --quiet";

fn local(id: &str) -> String {
    crate::localpower::test_power(id, true);
    crate::customai::test_member(crate::customai::CustomAi {
        id: id.into(), name: format!("Local {id}"), base_url: "http://127.0.0.1:9/v1".into(), model: "m".into(), local: true, host: None, launcher: None,
    }).id.to_string()
}

/// A secret put together here, so that no secret stands in the source.
fn secret() -> String {
    format!("sk-{}", "Ab3dE6gH9jK2mN5pQ8sT1vW4yZ7".repeat(2))
}

fn failing(secret: &str) -> String {
    format!("I changed it.\n```bash\nsed -i s/a/b/ src/width.rs\n```\n\n{}", crate::work_check::failed_note(CHECK, &format!("error: assertion failed: width of the narrow column\nleft: 3 token={secret}")))
}

#[tokio::test]
async fn after_the_set_number_of_failures_the_person_sees_the_whole_report_and_only_a_yes_sends_it() {
    let id = local("stuckone");
    let hidden = secret();
    let shown = hidden.clone();
    let bench = played(&format!(r#"{{"members":["{id}","claude"]}}"#), move |ai, _| if ai == "claude" { "The width is counted twice. Divide by two.".into() } else { failing(&shown) });
    let engine = &bench.engine;
    crate::features::set(&engine.data, SWITCH, true).unwrap();
    set_rules(engine, Rules { after: 2, mentor: Some("claude".into()) }).unwrap();
    let conv = engine.store.create("Width").unwrap().id;
    let fail = async || {
        engine.send(&conv, &format!("@{id} fix the width"), vec![id.clone()], 1).unwrap();
        bench.idle(&conv).await;
        step(engine, false);
    };
    fail().await;
    assert!(FILE.read(&engine.data).cases.is_empty(), "one failure is not being stuck");
    fail().await;
    let case = FILE.read(&engine.data).cases[0].clone();
    assert_eq!(case.stage, Stage::Asked);
    assert!(case.report.contains("failed 2 times") && case.report.contains("narrow column") && case.report.contains("sed -i"), "{}", case.report);
    assert!(!serde_json::to_string(&case).unwrap().contains(&hidden), "a secret never gets into a report");
    let card = bench.texts(&conv).last().unwrap().clone();
    assert!(card.contains(&case.report), "the card shows every word: {card}");
    let chats = engine.store.list().len();
    let request = card.split_once("REQUEST: ").unwrap().1.trim().to_string();
    engine.send(&conv, &format!("Denied: {request}"), vec![], 1).unwrap();
    assert_eq!((FILE.read(&engine.data).cases[0].stage, engine.store.list().len()), (Stage::Refused, chats), "a no sends nothing");

    // It counts from zero again, and this time the person allows it.
    fail().await;
    assert_eq!(FILE.read(&engine.data).cases.len(), 1);
    fail().await;
    let card = bench.texts(&conv).last().unwrap().clone();
    let request = card.split_once("REQUEST: ").unwrap().1.trim().to_string();
    engine.send(&conv, &format!("Approved: {request}"), vec![], 1).unwrap();
    let case = FILE.read(&engine.data).cases[1].clone();
    let chat = case.mentor_conversation.clone().unwrap();
    bench.until(|events| events.iter().any(|event| event.sender == "claude")).await;
    bench.idle(&chat).await;
    step(engine, false);
    let case = FILE.read(&engine.data).cases[1].clone();
    assert_eq!((case.stage, case.answer.as_str()), (Stage::Answered, "The width is counted twice. Divide by two."));
    let told: String = bench.texts(&chat).join("\n");
    assert!(told.contains(&case.report) && !told.contains(&hidden) && !told.contains("fix the width"), "{told}");
    assert!(!engine.store.load(&conv).unwrap().iter().any(|event| event.sender == "claude"), "the mentor never saw the chat");

    // Nothing reaches the model before the person has read it; then it does, and becomes a lesson.
    pass_on(engine, &case.id).unwrap();
    bench.idle(&conv).await;
    assert!(bench.texts(&conv).iter().any(|text| text.contains("the person has read its advice:\nThe width is counted twice")));
    keep(engine, &case.id, "A narrow column is counted twice: divide its width.").unwrap();
    assert!(keep(engine, &case.id, "again").is_err());
}

#[test]
fn without_a_chosen_mentor_nothing_is_put_together() {
    assert_eq!(Rules::default().mentor, None);
}

#[test]
fn only_the_same_check_failing_in_a_row_counts() {
    let said = |seq: u64, text: String| -> Event {
        serde_json::from_value(json!({ "id": seq.to_string(), "seq": seq, "ts": seq, "conversation": "c", "sender": "qwen", "kind": "message", "text": text })).unwrap()
    };
    let failed = |check: &str| crate::work_check::failed_note(check, "error: no");
    let passed = crate::work_check::passed_note(&crate::work_check::Verdict::Passed { ran: vec!["x".into()], skipped: vec![], took: Default::default() }).unwrap();
    let times = |events: &[Event], from| failures(events, "qwen", from).map(|(check, times, _)| (check, times));
    let events = [said(1, failed("a")), said(2, failed("a")), said(3, failed("b")), said(4, failed("b"))];
    assert_eq!(times(&events, 0), Some(("b".into(), 2)));
    assert_eq!(times(&events, 3), Some(("b".into(), 1)), "what led to a report does not count again");
    assert_eq!(times(&[said(1, failed("a")), said(2, passed)], 0), None);
}

#[test]
fn a_lesson_is_found_by_its_words_and_only_a_local_model_is_shown_it() {
    let bench = crate::test_support::temp_engine("");
    let data = &bench.engine.data;
    let text = "A narrow column is counted twice: divide its width.";
    FILE.change(data, |state| {
        state.lessons.push(Lesson { id: "1".into(), ts: 1, check: CHECK.into(), text: text.into(), words: words_of(text) });
        Ok(())
    }).unwrap();
    let settings = bench.engine.config.get();
    let shown = |request: &str, local: bool| {
        let events: Vec<Event> = vec![serde_json::from_value(json!({ "id": "1", "seq": 1, "ts": 1, "conversation": "c", "sender": "human", "kind": "message", "text": request })).unwrap()];
        for_prompt(&crate::prompt_sections::Ask {
            data, conversation: "c", agent: crate::agents::by_id("claude").unwrap(), local, reviewing: false, workspace: None,
            access: crate::config::Access::Chat, settings: &settings, events: &events, topic: None,
        })
    };
    assert!(shown("The width of the column is wrong", true).contains(text));
    assert_eq!(shown("The width of the column is wrong", false), "");
    assert_eq!(shown("Write a poem about a column of smoke", true), "", "one word in common is chance");
}

#[test]
fn the_longest_report_still_fits_on_the_card() {
    let long = report(&"c".repeat(500), 5, &"evidence ".repeat(400), Some(&"try ".repeat(300)));
    assert!(long.chars().count() <= REPORT_CHARS);
    let words = words(&json!({ "case": "1", "mentor": "claude", "agent": "gpt", "report": long })).unwrap();
    assert!(words.chars().count() <= 1_000 && !words.contains('\n'));
}
