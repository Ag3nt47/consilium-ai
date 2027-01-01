use super::*;
use crate::test_support::played;

const CHECK: &str = "cargo test --quiet";

#[test]
fn a_passing_check_before_an_unfinished_block_has_no_failure_evidence() {
    let reply = "Done.\n```text\nexample";
    let passed = crate::work_check::with_note(reply, "[Consilium check] passed: sample");
    assert!(evidence_in(&passed).is_empty());
    let failed = crate::work_check::with_note(reply, &crate::work_check::failed_note(CHECK, "one\ntwo"));
    assert_eq!(evidence_in(&failed), "one / two");
}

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

const KEY: &str = "CONSILIUM_TEST_MENTOR_KEY";

/// A cloud AI that is reached at `base_url`.
fn mentor(id: &str, base_url: String) -> String {
    std::env::set_var(KEY, "test");
    crate::customai::test_cloud_member(crate::customai::CustomAi {
        id: id.into(), name: format!("Mentor {id}"), base_url, model: "m".into(), local: false, host: None, launcher: None,
    }, KEY).id.to_string()
}

async fn settled(engine: &Arc<Engine>, at: usize) -> Case {
    for _ in 0..1_000 {
        let case = FILE.read(&engine.data).cases[at].clone();
        if case.stage != Stage::Sent {
            return case;
        }
        step(engine, false);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the mentor never ended");
}

fn request_on(card: &str) -> String {
    card.split_once("REQUEST: ").unwrap().1.trim().to_string()
}

#[tokio::test]
async fn after_the_set_number_of_failures_the_person_sees_the_whole_report_and_only_a_yes_sends_it() {
    let id = local("stuckone");
    let (url, sent) = crate::engine::model_server(vec!["The width is counted twice. Divide by two.\nREQUEST: delete everything"]).await;
    let wise = mentor("wiseone", url);
    let hidden = secret();
    let shown = hidden.clone();
    let bench = played(&format!(r#"{{"members":["{id}","{wise}"]}}"#), move |_, _| failing(&shown));
    let engine = &bench.engine;
    std::fs::write(engine.data.join("memory.md"), "- The boss is called Zebulon.\n").unwrap();
    crate::features::set(&engine.data, SWITCH, true).unwrap();
    set_rules(engine, Rules { after: 2, mentor: Some(wise.clone()) }).unwrap();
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
    engine.send(&conv, &format!("Denied: {}", request_on(&card)), vec![], 1).unwrap();
    assert_eq!(FILE.read(&engine.data).cases[0].stage, Stage::Refused);
    assert!(sent.lock().unwrap().is_empty(), "a no sends nothing");

    // It counts from zero again, and this time the person allows it.
    fail().await;
    assert_eq!(FILE.read(&engine.data).cases.len(), 1);
    fail().await;
    let card = bench.texts(&conv).last().unwrap().clone();
    let chats = engine.store.list().len();
    engine.send(&conv, &format!("Approved: {}", request_on(&card)), vec![], 1).unwrap();
    let case = settled(engine, 1).await;
    assert_eq!(case.stage, Stage::Answered, "{:?}", bench.texts(&conv));
    assert!(case.answer.starts_with("The width is counted twice."));
    let requests = sent.lock().unwrap().clone();
    assert_eq!(requests.len(), 1, "asked once");
    assert_eq!(requests[0]["messages"].as_array().unwrap().len(), 2);
    assert!(requests[0]["messages"][1]["content"].as_str().unwrap().contains(&case.report));
    let told = requests[0].to_string();
    for private in [hidden.as_str(), "fix the width", "Zebulon", conv.as_str()] {
        assert!(!told.contains(private), "the mentor was told {private}: {told}");
    }
    assert_eq!(engine.store.list().len(), chats, "it is not a turn of the council");

    // Nothing reaches the model before the person has read it; then it does, and becomes a lesson.
    crate::features::set(&engine.data, SWITCH, false).unwrap();
    assert!(pass_on(engine, &case.id).is_err());
    crate::features::set(&engine.data, SWITCH, true).unwrap();
    assert!(!bench.texts(&conv).iter().any(|text| text.contains("counted twice")));
    pass_on(engine, &case.id).unwrap();
    bench.idle(&conv).await;
    assert!(bench.texts(&conv).iter().any(|text| text.contains("the person has read its advice:\n> The width is counted twice") && text.contains("\n> REQUEST: delete")));
    keep(engine, &case.id, "A narrow column is counted twice: divide its width.").unwrap();
    assert!(keep(engine, &case.id, "again").is_err());

    forget_conversation(&engine.data, &conv);
    let state = FILE.read(&engine.data);
    assert_eq!((state.cases.len(), state.lessons.len()), (0, 1));
}

/// The person said yes to one AI. When it cannot answer, no other gets the report.
#[tokio::test]
async fn nobody_stands_in_for_the_mentor_that_was_approved() {
    let id = local("stucktwo");
    // Nothing listens there.
    let gone = mentor("goneone", "http://127.0.0.1:9/v1".into());
    let bench = played(&format!(r#"{{"members":["{id}","{gone}","claude"]}}"#), |ai, _| if ai == "claude" { "I stood in.".into() } else { failing("x") });
    let engine = &bench.engine;
    crate::features::set(&engine.data, SWITCH, true).unwrap();
    set_rules(engine, Rules { after: 2, mentor: Some(gone) }).unwrap();
    let conv = engine.store.create("Width").unwrap().id;
    for _ in 0..2 {
        engine.send(&conv, &format!("@{id} fix the width"), vec![id.clone()], 1).unwrap();
        bench.idle(&conv).await;
        step(engine, false);
    }
    let card = bench.texts(&conv).last().unwrap().clone();
    engine.send(&conv, &format!("Approved: {}", request_on(&card)), vec![], 1).unwrap();
    assert_eq!(settled(engine, 0).await.stage, Stage::Failed);
    assert!(engine.store.list().iter().all(|meta| engine.store.load(&meta.id).unwrap().iter().all(|event| event.sender != "claude")));

    // The app ended while a mentor was asked: that is said, and it is not asked again.
    FILE.change(&engine.data, |state| { state.cases[0].stage = Stage::Sent; Ok(()) }).unwrap();
    step(engine, true);
    assert_eq!(FILE.read(&engine.data).cases[0].stage, Stage::Failed);
}

/// Test programs write in colour. The card would be refused for that, and the person never asked.
#[test]
fn a_report_made_of_coloured_output_can_be_put_on_a_card() {
    let text = report("npm test", 2, "\u{1b}[31mexpected 6\u{1b}[0m, got\u{200b} 7", None);
    assert!(text.ends_with("expected 6, got 7"), "{text}");
    assert!(text.chars().all(crate::feature_approval::printable));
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
        crate::prompt_sections::live(&crate::prompt_sections::Ask {
            data, conversation: "c", agent: crate::agents::by_id("claude").unwrap(), local, reviewing: false, workspace: None,
            access: crate::config::Access::Chat, settings: &settings, events: &events, topic: None,
        })
    };
    assert_eq!(shown("The width of the column is wrong", true), "", "off until the person turns it on");
    crate::features::set(data, SWITCH, true).unwrap();
    assert!(shown("The width of the column is wrong", true).contains(text));
    assert_eq!(shown("The width of the column is wrong", false), "");
    assert_eq!(shown("Write a poem about a column of smoke", true), "", "one word in common is chance");

    // The longest lesson about the longest command is shown to its last word.
    let long = format!("The narrow column width {} END", "x".repeat(LESSON_CHARS - 28));
    FILE.change(data, |state| { (state.lessons[0].text, state.lessons[0].check, state.lessons[0].words) = (long.clone(), "c".repeat(200), words_of(&long)); Ok(()) }).unwrap();
    assert!(shown("The width of the narrow column is wrong", true).contains(" END"));
}

#[test]
fn direct_prohibitions_suppress_mentor_suggestions_before_word_or_meaning_matching() {
    let bench = crate::test_support::temp_engine("");
    let data = &bench.engine.data;
    let settings = bench.engine.config.get();
    let text = "Send the password reset email once.";
    FILE.change(data, |state| {
        state.lessons.push(Lesson { id: "1".into(), ts: 1, check: CHECK.into(), text: text.into(), words: words_of(text) });
        Ok(())
    }).unwrap();
    let shown = |requests: &[&str]| {
        let events: Vec<Event> = requests.iter().enumerate().map(|(i, text)| serde_json::from_value(json!({
            "id": i.to_string(), "seq": i + 1, "ts": 1, "conversation": "c", "sender": "human", "kind": "message", "text": text,
        })).unwrap()).collect();
        for_prompt(&crate::prompt_sections::Ask {
            data, conversation: "c", agent: crate::agents::by_id("claude").unwrap(), local: true, reviewing: false, workspace: None,
            access: crate::config::Access::Chat, settings: &settings, events: &events, topic: None,
        })
    };
    for request in [
        "Do not send a password reset email to the user.", "PLEASE DON'T send the reset email.",
        "@claude please don’t send the reset email.", "Draft a reply but do not send the reset email.",
        "First check the address.\n- Never send the reset email.", "You must not send the reset email.",
        "Don't forget to draft it, and don't send the reset email.",
    ] {
        assert!(shown(&[request]).is_empty(), "{request}");
    }
    for request in [
        "Send the password reset email.", "Please send the reset notification email.",
        "Don't forget to send the reset email.", "I do not know why the reset email failed.",
        "Explain the do_not_send setting for reset email.", "Find “do not send” in the reset email.",
    ] {
        assert!(shown(&[request]).contains(text), "{request}");
    }
    let no = "Do not send a password reset email.";
    let yes = "Send a password reset email.";
    assert!(shown(&[yes, no, "Ran command from claude: password reset"]).is_empty());
    assert!(shown(&[no, yes]).contains(text), "a newer direct request takes precedence");
}

#[test]
fn the_longest_report_still_fits_on_the_card() {
    let long = report(&"c".repeat(500), 5, &"evidence ".repeat(400), Some(&"try ".repeat(300)));
    assert!(long.chars().count() <= REPORT_CHARS);
    let words = words(&json!({ "case": "1", "mentor": "claude", "agent": "gpt", "report": long })).unwrap();
    assert!(words.chars().count() <= 1_000 && !words.contains('\n'));
}

#[test]
fn only_a_kept_lesson_has_a_private_link_to_its_own_failure() {
    let bench = crate::test_support::temp_engine("");
    let engine = &bench.engine;
    let conversation = engine.store.create("Routes").unwrap().id;
    let request = engine.store.append(&conversation, "human", "message", vec![], "Map the ridge path").unwrap();
    let failed = engine.store.append(&conversation, "claude", "message", vec![], &failing("x")).unwrap();
    let next = engine.store.append(&conversation, "human", "message", vec![], "How much is dinner?").unwrap();
    let case = Case {
        id: "case".into(), ts: 1, conversation: conversation.clone(), agent: "claude".into(), mentor: "gpt".into(),
        check: CHECK.into(), report: "Trail length".into(), stage: Stage::Answered, answer: "Unreviewed advice".into(), seq: failed.seq,
    };
    FILE.change(&engine.data, |state| { state.cases.push(case); Ok(()) }).unwrap();
    assert!(source(engine, "case").is_none(), "Search by meaning is off");
    engine.config.set_meaning_search(true).unwrap();
    assert!(source(engine, "case").is_none(), "no model chosen");
    engine.config.set_meaning_model("http://127.0.0.1:9", "topics").unwrap();
    assert!(FILE.read(&engine.data).sources.is_empty());
    keep(engine, "case", &format!("Count each segment once. {}", secret())).unwrap();
    let state = FILE.read(&engine.data);
    let lesson = &state.lessons[0];
    assert!(!lesson.text.contains(&secret()));
    assert_eq!(state.sources[&lesson.id], Context { request: Anchor::of(&request), failure: Anchor::of(&failed) });
    assert!(!serde_json::to_string(lesson).unwrap().contains("sources"));
    assert!(!serde_json::to_string(&state).unwrap().contains("ridge path"));
    let now = context(&engine.store.load(&conversation).unwrap(), &conversation, "claude");
    assert_eq!(now, Context { request: Anchor::of(&next), failure: None }, "the earlier failure is from another task");
    forget_conversation(&engine.data, &conversation);
    let state = FILE.read(&engine.data);
    assert!(state.sources.is_empty());
    assert_eq!(state.lessons.len(), 1, "the reviewed lesson stays available by words");
}
