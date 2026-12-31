//! The sample feature (see `test_support`) through the app's real prompt path: what an AI is told
//! while a feature is on, and that it hears nothing of it while it is off.

use crate::engine::{cloud_answer, local_answer, Signal, SIGNAL};
use crate::test_support::{temp_engine, SAMPLE};

const CONVERSATION_END: &str = "END OF CONVERSATION";

#[tokio::test]
async fn an_ai_hears_of_a_feature_only_while_it_is_on() {
    let bench = temp_engine("");
    let engine = &bench.engine;
    let project = crate::test_support::temp("seams-project");
    let conv = engine.store.create("Seams").unwrap().id;
    engine.store.set_workspace(&conv, Some(project.0.to_str().unwrap())).unwrap();
    engine.store.append(&conv, "human", "message", vec![], "Which build was the slowest?").unwrap();

    let (_, sent) = cloud_answer(engine, &conv, "seama", vec!["Build 41."]).await;
    assert!(!sent[0].0.to_lowercase().contains("sample feature") && !sent[0].0.contains("- sample: ") && !sent[0].1.contains("SAMPLE STATUS"));

    crate::features::set(&engine.data, SAMPLE, true).unwrap();
    let (_, first) = cloud_answer(engine, &conv, "seamb", vec!["Build 41."]).await;
    assert!(first[0].0.contains("SAMPLE FEATURE\nIt is on for seamb (0 messages).") && first[0].0.contains("\n- sample: "));
    let (live, end) = (first[0].1.find("SAMPLE STATUS\n1 message(s) so far.").unwrap(), first[0].1.find(CONVERSATION_END).unwrap());
    let said = first[0].1.find("Which build was the slowest?").unwrap();
    assert!(said < live && live < end, "what changes comes after the conversation");

    // The conversation goes on, and the instructions are the same to the letter: that part of a
    // request is what a provider charges less for.
    engine.store.append(&conv, "seamb", "message", vec![], "Build 41.").unwrap();
    engine.store.append(&conv, "human", "message", vec![], "And the fastest?").unwrap();
    let (_, second) = cloud_answer(engine, &conv, "seamb", vec!["Build 7."]).await;
    assert_eq!(first[0].0, second[0].0);
    assert!(second[0].1.contains("SAMPLE STATUS\n3 message(s) so far."));
}

#[tokio::test]
async fn an_ai_can_ask_for_the_guide_of_a_feature_and_answers_with_it_in_the_same_turn() {
    let bench = temp_engine("");
    let engine = &bench.engine;
    let project = crate::test_support::temp("seams-guide");
    let conv = engine.store.create("Guide").unwrap().id;
    engine.store.set_workspace(&conv, Some(project.0.to_str().unwrap())).unwrap();
    engine.store.append(&conv, "human", "message", vec![], "Which build was the slowest?").unwrap();
    crate::features::set(&engine.data, SAMPLE, true).unwrap();

    let (text, sent) = cloud_answer(engine, &conv, "seamc", vec!["GUIDE: sample", "Build 41."]).await;
    assert_eq!((text.as_str(), sent.len()), ("Build 41.", 2));
    assert!(!sent[0].0.contains("one closed `sample` fence") && sent[1].0.contains("one closed `sample` fence"));
    assert!(sent[1].0.starts_with(&sent[0].0));

    engine.store.append(&conv, "human", "message", vec![], "Now draw a samovar.").unwrap();
    let (_, sent) = cloud_answer(engine, &conv, "seamd", vec!["Here."]).await;
    assert!(sent[0].0.contains("one closed `sample` fence") && !sent[0].0.contains("\n- sample: "));
}

/// A local model on the short instructions gets the feature's few words and no guide.
#[tokio::test]
async fn a_local_model_gets_only_the_short_words_of_a_feature() {
    let bench = temp_engine("");
    let engine = &bench.engine;
    let conv = engine.store.create("Local").unwrap().id;
    engine.store.append(&conv, "human", "message", vec![], "Name three kinds of samovar.").unwrap();
    crate::features::set(&engine.data, SAMPLE, true).unwrap();
    let (_, sent) = local_answer(engine, &conv, "SeamLocal", vec!["Brass, copper and steel."]).await;
    assert!(sent[0].0.contains("SAMPLE FEATURE") && sent[0].1.contains("SAMPLE STATUS"));
    assert!(!sent[0].0.contains("one closed `sample` fence"));
}

/// What the window listens for. Its half of the agreement is written against these names.
#[test]
fn a_signal_carries_its_topic_and_its_payload() {
    let payload = serde_json::json!({ "id": "turn_facts", "on": true });
    assert_eq!(SIGNAL, "consilium://signal");
    assert_eq!(serde_json::to_value(Signal { topic: "features", payload: &payload }).unwrap(),
        serde_json::json!({ "topic": "features", "payload": { "id": "turn_facts", "on": true } }));
}
