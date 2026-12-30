use super::*;
use crate::test_support::{played, Bench};

fn on(bench: &Bench) {
    for switch in [IDEAS, PRESETS] {
        crate::features::set(&bench.engine.data, switch, true).unwrap();
    }
}

/// Looks again and again, as the watcher does, until the round is over.
async fn to_the_end(bench: &Bench, conversation: &str) -> Round {
    for _ in 0..600 {
        step(&bench.engine, false);
        let state = FILE.read(&bench.engine.data);
        if let (None, Some(round)) = (state.rounds.get(conversation), state.over.last()) {
            return round.clone();
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("the round never ended: {:?}", bench.texts(conversation));
}

fn asked_to_vote(events: &[Event]) -> bool {
    events.iter().any(|event| event.text.contains("step 2 of 2"))
}

/// The number that `text` has in the list of the voting note.
fn number_of(events: &[Event], text: &str) -> u32 {
    let list = &events.iter().find(|event| event.text.contains("step 2 of 2")).unwrap().text;
    list.lines().find(|line| line.contains(text)).unwrap().split('.').next().unwrap().parse().unwrap()
}

#[tokio::test]
async fn ideas_are_gathered_voted_on_and_counted_by_consilium() {
    let bench = played(r#"{"members":["claude","gpt","gemini"]}"#, |ai, events| {
        if !asked_to_vote(events) {
            return match ai {
                "claude" => "IDEA: Solar roof\n- **IDEA:** Night bus".into(),
                "gpt" => "Here you go:\n1. IDEA: Tool library".into(),
                _ => "idea: solar roof!\nIDEA: Repair day".into(),
            };
        }
        let of = |text| number_of(events, text);
        match ai {
            // Its own first, which is not counted.
            "claude" => format!("VOTE: {}, {}, {}", of("Solar roof"), of("Tool library"), of("Repair day")),
            "gpt" => format!("VOTE: {}", of("Repair day")),
            _ => format!("I like it.\nVOTE: {}, 99", of("Tool library")),
        }
    });
    let engine = &bench.engine;
    let conv = engine.store.create("Ideas").unwrap().id;
    let all = ["claude".to_string(), "gpt".into(), "gemini".into()];
    assert!(start(engine, &conv, "a greener street", &all).is_err(), "off until it is switched on");
    on(&bench);
    assert!(start(engine, &conv, "a greener street", &all[..1]).is_err());
    start(engine, &conv, "a greener street", &all).unwrap();
    assert!(start(engine, &conv, "another", &all).is_err(), "one at a time");
    let round = to_the_end(&bench, &conv).await;
    let mut order: Vec<_> = round.items.iter().map(|item| (item.text.as_str(), item.by.as_str(), item.points)).collect();
    // The two without a point come in the order of the list, which is by chance.
    order[2..].sort();
    assert_eq!(order, [("Tool library", "gpt", 6), ("Repair day", "gemini", 5), ("Night bus", "claude", 0), ("Solar roof", "claude", 0)]);
    bench.idle(&conv).await;
    let texts = bench.texts(&conv);
    assert!(texts.last().unwrap().contains("1. Tool library") && texts.last().unwrap().contains("3 of 3 voted"), "{texts:?}");
    assert_eq!(engine.store.load(&conv).unwrap().iter().filter(|event| event.kind == "message" && event.sender != "human").count(), 6, "two answers each, no more");
}

#[tokio::test]
async fn consensus_needs_more_than_half() {
    let vote = |split: bool| played(r#"{"members":["claude","gpt","gemini"]}"#, move |ai, events| {
        if !asked_to_vote(events) {
            return format!("{ai} says 4");
        }
        let own = || number_of(events, crate::agents::by_id(ai).unwrap().name);
        let first = events.iter().find(|event| event.kind == "message" && event.sender == "claude").map(|_| number_of(events, crate::agents::by_id("claude").unwrap().name)).unwrap();
        format!("VOTE: {}\nWHY: it is right", if split || ai == "gemini" { own() } else { first })
    });
    for (split, agreed) in [(false, true), (true, false)] {
        let bench = vote(split);
        on(&bench);
        let engine = &bench.engine;
        let conv = engine.store.create("Vote").unwrap().id;
        set_preset(engine, &conv, Some(Preset::Consensus)).unwrap();
        engine.send(&conv, "What is two and two?", vec!["claude".into(), "gpt".into(), "gemini".into()], 1).unwrap();
        let round = to_the_end(&bench, &conv).await;
        assert_eq!(round.agreed, Some(agreed), "{}", round.ended);
        assert!(bench.texts(&conv).last().unwrap().contains(if agreed { "2 of 3 name" } else { "No consensus" }), "{:?}", bench.texts(&conv));
    }
}

/// A model on this computer that the council knows, and nothing is sent to.
fn local(id: &str) -> String {
    crate::localpower::test_power(id, true);
    crate::customai::test_member(crate::customai::CustomAi {
        id: id.into(), name: format!("Local {id}"), base_url: "http://127.0.0.1:9/v1".into(), model: "m".into(), local: true, host: None, launcher: None,
    }).id.to_string()
}

#[tokio::test]
async fn offline_only_never_asks_a_cloud_ai_even_when_it_is_named() {
    let id = local("offlineone");
    let bench = played(&format!(r#"{{"members":["claude","{id}"]}}"#), |ai, _| if ai == "claude" { "cloud".into() } else { "@claude what do you think?".into() });
    on(&bench);
    let engine = &bench.engine;
    let conv = engine.store.create("Offline").unwrap().id;
    set_preset(engine, &conv, Some(Preset::OfflineOnly)).unwrap();
    for text in ["Hello", "@claude hello"] {
        let sent = engine.send(&conv, text, vec!["claude".into()], 1).unwrap();
        assert_eq!(sent.to, std::slice::from_ref(&id), "{text}");
        bench.idle(&conv).await;
    }
    let texts = bench.texts(&conv);
    assert!(!texts.iter().any(|text| text == "cloud"), "{texts:?}");
    assert!(texts.iter().any(|text| text.contains("set to offline only, so")), "the local AI's own mention is held back too: {texts:?}");
    // Without a model on this computer nothing is sent, and the person is told.
    let alone = played(r#"{"members":["claude"]}"#, |_, _| "cloud".into());
    on(&alone);
    let conv = alone.engine.store.create("Alone").unwrap().id;
    set_preset(&alone.engine, &conv, Some(Preset::OfflineOnly)).unwrap();
    assert!(alone.engine.send(&conv, "Hello", vec!["claude".into()], 1).unwrap_err().contains("offline only"));
    assert!(alone.texts(&conv).is_empty());
    // A command that has run already is another matter: its result is kept, and nobody is asked.
    alone.engine.send_command_result(&conv, "Ran command from Claude's message (exit 0, succeeded, 0.1 s)", vec!["claude".into()], "asked").unwrap();
    alone.idle(&conv).await;
    assert_eq!(alone.texts(&conv).len(), 1, "{:?}", alone.texts(&conv));

    forget_conversation(&engine.data, &conv);
    assert_eq!(preset(&engine.data, &conv), None);
}

#[test]
fn the_copy_of_a_linked_chat_can_be_kept_offline_but_runs_no_rounds() {
    assert!(settable(true, Some(Preset::OfflineOnly)).is_ok() && settable(true, None).is_ok());
    assert!(settable(true, Some(Preset::Consensus)).is_err() && settable(true, Some(Preset::DraftAudit)).is_err());
    assert!(settable(false, Some(Preset::Consensus)).is_ok());
}

/// One AI cannot vote with itself. The message goes out, and the list of decisions says why.
#[tokio::test]
async fn a_vote_with_one_ai_is_an_ordinary_question_and_says_so() {
    let bench = played(r#"{"members":["claude"]}"#, |_, _| "Four.".into());
    on(&bench);
    let conv = bench.engine.store.create("Alone").unwrap().id;
    set_preset(&bench.engine, &conv, Some(Preset::Consensus)).unwrap();
    bench.engine.send(&conv, "What is two and two?", vec!["claude".into()], 1).unwrap();
    bench.idle(&conv).await;
    assert!(FILE.read(&bench.engine.data).rounds.is_empty());
    assert!(crate::decisions::all(&bench.engine.data).last().unwrap().why.contains("two AIs that answer"));
}

#[tokio::test]
async fn a_local_draft_is_checked_by_one_cloud_ai() {
    let id = local("drafter");
    let bench = played(&format!(r#"{{"members":["claude","gpt","{id}"]}}"#), |ai, events| match ai {
        "claude" | "gpt" if events.iter().any(|event| event.text.starts_with("Audit.")) => "AUDIT: CORRECTED\nIt is five.".into(),
        "claude" | "gpt" => "asked without an audit".into(),
        _ => "It is four.".into(),
    });
    on(&bench);
    let engine = &bench.engine;
    let conv = engine.store.create("Draft").unwrap().id;
    set_preset(engine, &conv, Some(Preset::DraftAudit)).unwrap();
    let sent = engine.send(&conv, "What is two and three?", vec!["claude".into(), "gpt".into()], 1).unwrap();
    assert_eq!(sent.to, std::slice::from_ref(&id), "the draft comes from this computer");
    let round = to_the_end(&bench, &conv).await;
    assert_eq!((round.agreed, round.auditor.as_deref()), (Some(false), Some("claude")));
    bench.idle(&conv).await;
    let said: Vec<String> = engine.store.load(&conv).unwrap().into_iter().filter(|event| event.kind == "message" && event.sender != "human").map(|event| event.sender).collect();
    assert_eq!(said, [id, "claude".to_string()], "one cloud answer, not two");
    assert_eq!((view(engine, Some(&conv)).audited, view(engine, Some(&conv)).passed), (1, 0));
}

/// What a crash between the two steps leaves behind is a round that waits for votes. It must end
/// by itself and not ask again.
#[test]
fn a_round_nobody_answers_ends_without_asking_twice() {
    let items = vec![Item { number: 1, by: "claude".into(), text: "One".into(), points: 0 }, Item { number: 2, by: "gpt".into(), text: "Two".into(), points: 0 }];
    let mut round = Round {
        id: "r".into(), what: What::Ideas, conversation: "c".into(), topic: "t".into(), agents: vec!["claude".into(), "gpt".into()], phase: Phase::Second,
        after: 5, since: 1_000, items, auditor: None, ended: String::new(), agreed: None,
    };
    assert_eq!(advance(&mut round, &[], 1_000 + NOBODY_MS - 1), Next::Wait);
    let Next::End(Some(note)) = advance(&mut round, &[], 1_000 + NOBODY_MS) else { panic!("it should end") };
    assert!(note.contains("Nobody gave a vote"), "{note}");
}

#[test]
fn a_ballot_is_read_however_a_model_writes_it() {
    for (text, expected) in [
        ("VOTE: 4, 1, 7", vec![4, 1, 7]), ("**Vote:** #2 and #2, 3", vec![2, 3]), ("- vote: 5", vec![5]),
        ("VOTE: 1\nI changed my mind\nVOTE: 2", vec![2]), ("I would VOTE: 3", vec![]), ("", vec![]),
    ] {
        assert_eq!(votes(text), expected, "{text}");
    }
}

/// A provider that turns every request away because the allowance is used up.
async fn used_up() -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut some = [0u8; 65_536];
                let _ = socket.read(&mut some).await;
                let body = r#"{"error":{"message":"You have hit your usage limit","code":"insufficient_quota"}}"#;
                let _ = socket.write_all(format!("HTTP/1.1 429 Too Many Requests\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    url
}

const KEY: &str = "CONSILIUM_TEST_HANDOFF_KEY";

fn made(id: &str, base_url: String, local: bool) -> String {
    std::env::set_var(KEY, "test");
    crate::localpower::test_power(id, true);
    let ai = crate::customai::CustomAi { id: id.into(), name: format!("The {id}"), base_url, model: "test-model".into(), local, host: None, launcher: None };
    if local { crate::customai::test_member(ai).id.to_string() } else { crate::customai::test_cloud_member(ai, KEY).id.to_string() }
}

/// A provider says over HTTP that the plan is used up, and the model on this computer takes the
/// turn. It must be told to answer the new request, not the last one it was asked itself.
#[tokio::test]
async fn a_local_model_that_takes_over_answers_the_request_it_took_over() {
    let (url, sent) = crate::engine::model_server(vec!["OK.", "Green."]).await;
    let (near, tired) = (made("handnear", url, true), made("handtired", used_up().await, false));
    let bench = crate::test_support::temp_engine(&format!(r#"{{"members":["{tired}","{near}"]}}"#));
    let conv = bench.engine.store.create("Handoff").unwrap().id;
    bench.engine.send(&conv, "The workshop lamp is green. Answer with OK.", vec![near.clone()], 1).unwrap();
    bench.idle(&conv).await;
    bench.engine.send(&conv, "What colour is the lamp?", vec![tired], 1).unwrap();
    bench.idle(&conv).await;
    assert_eq!(bench.texts(&conv).last().unwrap(), "Green.", "{:?}", bench.texts(&conv));
    let sent = sent.lock().unwrap();
    let last = sent.last().unwrap()["messages"][1]["content"].as_str().unwrap();
    let job = last.split("FOCUS (from Consilium").nth(1).expect("a local model gets its focus");
    assert!(job.contains("What colour is the lamp?") && !job.contains("Answer with OK"), "{job}");
    assert!(last.contains("The workshop lamp is green"), "and it knows the conversation");
}

/// The real thing, over HTTP and with a real model: a cloud AI that has used up its plan hands the
/// request to the model on this computer, which knows the conversation; a chat that is offline only
/// asks nobody else; and a draft is checked by the second model.
///
/// ```text
/// CONSILIUM_EVAL="small=http://127.0.0.1:8091/v1,large=http://127.0.0.1:8092/v1" \
///   cargo test --lib real_models_take_over_and_check -- --ignored --nocapture
/// ```
#[tokio::test]
#[ignore = "needs model servers on this computer"]
async fn real_models_take_over_and_check() {
    let Ok(servers) = std::env::var("CONSILIUM_EVAL") else { return };
    let url = |id: &str| servers.split(',').filter_map(|entry| entry.split_once('=')).find(|(name, _)| *name == id).unwrap().1.to_string();
    let (near, tired, checker) = (made("nearby", url("large"), true), made("tiredcloud", used_up().await, false), made("checkercloud", url("large"), false));
    let settle = async |bench: &Bench, conv: &str| {
        for _ in 0..3_000 {
            if !bench.engine.busy(conv) { return }
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        }
        panic!("it never ended: {:?}", bench.texts(conv));
    };
    let answers = |bench: &Bench, conv: &str| bench.engine.store.load(conv).unwrap().into_iter()
        .filter(|event| event.kind == "message" && event.sender != "human").map(|event| (event.sender, event.text)).collect::<Vec<_>>();

    let bench = crate::test_support::temp_engine(&format!(r#"{{"members":["{tired}","{near}"]}}"#));
    let conv = bench.engine.store.create("Handoff").unwrap().id;
    bench.engine.send(&conv, "Remember this: the workshop lamp is green. Answer with OK.", vec![near.clone()], 1).unwrap();
    settle(&bench, &conv).await;
    bench.engine.send(&conv, "What colour is the workshop lamp? Answer with one word.", vec![tired.clone()], 1).unwrap();
    settle(&bench, &conv).await;
    println!("HANDOFF {:#?}", bench.texts(&conv));
    let last = answers(&bench, &conv).pop().unwrap();
    assert!(last.0 == near && last.1.to_lowercase().contains("green"), "{last:?}");

    let bench = crate::test_support::temp_engine(&format!(r#"{{"members":["{checker}","{near}"]}}"#));
    on(&bench);
    let conv = bench.engine.store.create("Offline").unwrap().id;
    set_preset(&bench.engine, &conv, Some(Preset::OfflineOnly)).unwrap();
    bench.engine.send(&conv, "What is 17 + 25? Answer with the number.", vec![checker.clone()], 1).unwrap();
    settle(&bench, &conv).await;
    println!("OFFLINE {:#?}", answers(&bench, &conv));
    assert!(answers(&bench, &conv).iter().all(|(who, _)| *who == near) && !answers(&bench, &conv).is_empty());

    set_preset(&bench.engine, &conv, Some(Preset::DraftAudit)).unwrap();
    bench.engine.send(&conv, "What is 30 - 12? Answer with the number.", vec![checker.clone()], 1).unwrap();
    settle(&bench, &conv).await;
    for _ in 0..3_000 {
        step(&bench.engine, false);
        if !FILE.read(&bench.engine.data).rounds.contains_key(&conv) { break }
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
    println!("AUDIT {:#?}\n{:#?}", answers(&bench, &conv), FILE.read(&bench.engine.data).over);
    assert_eq!(answers(&bench, &conv).pop().unwrap().0, checker);
}
