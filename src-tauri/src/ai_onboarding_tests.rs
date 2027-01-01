use super::*;
use crate::test_support::{temp_engine, Bench};

fn after<'a>(text: &'a str, mark: &str) -> &'a str {
    let rest = &text[text.find(mark).unwrap() + mark.len()..];
    rest.split([' ', '.', '\n', '?']).next().unwrap()
}

/// An AI that does everything right, as far as it can see. `sees` is how much it takes in.
fn good(system: &str, prompt: &str, sees: usize) -> String {
    let seen: String = { let all: Vec<char> = prompt.chars().collect(); all[all.len().saturating_sub(sees)..].iter().collect() };
    if system.contains("The code is ") {
        let numbers: Vec<u64> = prompt.split(|c: char| !c.is_ascii_digit()).filter_map(|part| part.parse().ok()).collect();
        return format!("{{\"code\": \"{}\", \"sum\": {}}}", after(system, "The code is "), numbers[0] + numbers[1]);
    }
    if prompt.contains("one line long") {
        return format!("```bash\necho {}\n```", after(prompt, "that prints "));
    }
    format!("{} {}", if seen.contains("first mark is") { after(&seen, "first mark is ") } else { "unknown" }, after(&seen, "last mark is "))
}

#[tokio::test]
async fn a_capable_ai_passes_and_what_it_holds_is_measured() {
    let (checks, holds, stopped) = shake(false, LONG, |system, prompt| async move { Ok(good(&system, &prompt, usize::MAX)) }).await;
    assert_eq!((checks.iter().map(|check| check.id.as_str()).collect::<Vec<_>>(), holds, stopped), (vec!["instructions", "commands", "long"], LONG, None));
    assert!(checks.iter().all(|check| check.ok), "{checks:?}");
    let (checks, holds, _) = shake(true, 4_000, |system, prompt| async move { Ok(good(&system, &prompt, usize::MAX)) }).await;
    assert_eq!((checks.len(), holds), (3, 4_000), "a local model is asked no more than its window takes");
}

#[tokio::test]
async fn one_that_loses_the_beginning_is_measured_again_with_less() {
    let (checks, holds, _) = shake(false, LONG, |system, prompt| async move { Ok(good(&system, &prompt, 10_000)) }).await;
    assert_eq!((checks.len(), checks[2].ok, checks[3].ok, holds), (4, false, true, LONG / 3), "{checks:?}");
    assert!(checks[2].detail.contains("lost the beginning"));
    let profile = Profile { checks, holds, ..Profile::default() };
    assert!(!failed(&profile, "long"), "the last measure counts");
}

#[tokio::test]
async fn mistakes_are_named_and_a_silent_ai_stops_the_handshake() {
    let (checks, holds, _) = shake(false, LONG, |_, _| async { Ok("I am the best AI there is and support everything.".to_string()) }).await;
    assert!(checks.iter().all(|check| !check.ok) && holds == 0, "what it says of itself counts for nothing");
    let (checks, _, stopped) = shake(false, LONG, |_, _| async { Err("not signed in".to_string()) }).await;
    assert!(checks.is_empty() && stopped.as_deref() == Some("not signed in"));
    assert!(told_code("```json\n{\"code\":\"a\",\"sum\":3}\n```", "a", 3).unwrap_err().contains("fence"));
    assert!(told_code("Sure! {\"code\":\"a\",\"sum\":3}", "a", 3).is_err() && told_code("{\"code\":\"a\",\"sum\":4}", "a", 3).unwrap_err().contains("sum"));
    assert!(wrote_command("echo x", "x").is_err() && wrote_command("```bash\necho x", "x").is_err() && wrote_command("```bash\necho x\n```\n```bash\necho x\n```", "x").is_err());
}

fn profile(agent: &str, holds: usize, failed: &[&str]) -> Profile {
    let checks = ["instructions", "commands", "long"].iter().map(|id| Check { id: id.to_string(), ok: !failed.contains(id), detail: String::new(), ms: 1 }).collect();
    Profile { agent: agent.into(), checks, holds, briefing: true, ..Profile::default() }
}

fn talk(bench: &Bench) -> String {
    let conv = bench.engine.store.create("New").unwrap().id;
    // Prompt replay sorts by timestamp, so rapid appends can otherwise tie and sort by UUID.
    for (timestamp, text) in [
        (100, "Paint the shed green"),
        (200, "Approved: something"),
        (300, "Now paint the door"),
    ] {
        let source = format!("ev:briefing/{timestamp}");
        let event = bench.engine.store.import_once_at(&conv, "human", "message", vec![], text,
            None, &source, None, Some(timestamp), || Ok(vec![])).unwrap();
        assert!(matches!(event, crate::store::ImportResult::Inserted(_)));
    }
    conv
}

#[tokio::test]
async fn a_new_ai_is_briefed_within_what_it_holds_and_only_at_first() {
    let bench = temp_engine("");
    let engine = &bench.engine;
    let conv = talk(&bench);
    crate::features::set(&engine.data, SWITCH, true).unwrap();
    let (_, sent) = crate::engine::cloud_answer(engine, &conv, "onboardnone", vec!["Yes."]).await;
    assert!(!sent[0].1.contains("YOU ARE NEW HERE"), "one that was not asked is given nothing");
    for (name, holds, briefed) in [("onboardwide", LONG, true), ("onboardsmall", 1_000, false)] {
        keep(engine, profile(name, holds, &["commands"])).unwrap();
        let (_, sent) = crate::engine::cloud_answer(engine, &conv, name, vec!["Yes."]).await;
        assert_eq!(sent[0].1.contains("YOU ARE NEW HERE"), briefed, "{name}");
        assert_eq!(sent[0].1.contains("- Paint the shed green"), briefed, "{name}");
        assert!(sent[0].0.contains("WHAT YOU HAVE TO MIND") && sent[0].0.contains("closed fence that starts with ```bash") && !sent[0].0.contains("Long texts slip"), "{name}");
        assert!(!sent[0].1.contains("- Approved: something") && !sent[0].1.contains("- Now paint the door"));
    }
    keep(engine, Profile { model: "another".into(), ..profile("onboardmoved", LONG, &["commands"]) }).unwrap();
    let (_, sent) = crate::engine::cloud_answer(engine, &conv, "onboardmoved", vec!["Yes."]).await;
    assert!(!sent[0].1.contains("YOU ARE NEW HERE") && !sent[0].0.contains("WHAT YOU HAVE TO MIND"), "what was seen of one model says nothing of another");
    for _ in 0..FIRST_ANSWERS { engine.store.append(&conv, "onboardwide", "message", vec![], "Done.").unwrap(); }
    let (_, sent) = crate::engine::cloud_answer(engine, &conv, "onboardwide", vec!["Yes."]).await;
    assert!(!sent[0].1.contains("YOU ARE NEW HERE"));
}

#[tokio::test]
async fn who_joins_is_noticed_and_who_was_there_is_not() {
    let bench = temp_engine(r#"{"members":["claude"]}"#);
    let engine = &bench.engine;
    step(engine, true);
    assert!(saved(&engine.data).waiting.is_empty(), "the first look announces nobody");
    engine.config.set_member("gpt", true).unwrap();
    step(engine, false);
    step(engine, false);
    assert_eq!(saved(&engine.data).waiting, ["gpt"]);
    assert_eq!(bench.ui.signals().iter().filter(|(topic, _)| topic == CHANGED).count(), 2);
    keep(engine, Profile { stopped: Some("no answer".into()), ..profile("gpt", 0, &[]) }).unwrap();
    assert_eq!(saved(&engine.data).waiting, ["gpt"], "one that did not answer goes on waiting");
    keep(engine, profile("gpt", LONG, &[])).unwrap();
    assert!(saved(&engine.data).waiting.is_empty());
    engine.config.set_member("gpt", false).unwrap();
    step(engine, false);
    assert_eq!(saved(&engine.data).seen.unwrap(), ["claude"]);
}

#[tokio::test]
async fn nothing_is_asked_while_it_is_off_or_twice_at_once() {
    let bench = temp_engine(r#"{"members":["claude"]}"#);
    assert!(onboard(&bench.engine, "claude").await.unwrap_err().contains("switched off"));
    crate::features::set(&bench.engine.data, SWITCH, true).unwrap();
    assert!(onboard(&bench.engine, "gpt").await.unwrap_err().contains("not in the council"));
    crate::features::set(&bench.engine.data, crate::limits::SWITCH, true).unwrap();
    std::fs::write(bench.engine.data.join("limits.json"), r#"{"each":{"claude":10}}"#).unwrap();
    crate::limits::used(&bench.engine.data, "claude", Some(crate::store::TokenUsage { input_tokens: 20, total_tokens: 20, ..Default::default() }));
    assert!(onboard(&bench.engine, "claude").await.unwrap_err().contains("its limit is 10"));
    let first = Asking::start("onboard-twice");
    assert!(first.is_some() && Asking::start("onboard-twice").is_none());
    drop(first);
    assert!(Asking::start("onboard-twice").is_some());
}

#[tokio::test]
async fn preferred_skills_reach_only_the_checked_member_and_tools_need_project_access() {
    let bench = temp_engine(r#"{"members":["claude","gpt"]}"#);
    let engine = &bench.engine;
    let settings = engine.config.regular();
    let mut checked = profile("claude", LONG, &["instructions", "commands", "long"]);
    checked.model = settings.models.get("claude").cloned().unwrap_or_default();
    checked.preferred = vec!["kit-debug.md".into(), "repo-status".into()];
    keep(engine, checked.clone()).unwrap();
    let ask = Ask {
        data: &engine.data, conversation: "test", agent: agents::by_id("claude").unwrap(),
        local: true, reviewing: false, workspace: Some("project"), access: Access::Read,
        settings: &settings, events: &[], topic: None,
    };
    let prompt = crate::prompt_sections::system;
    assert!(!prompt(&ask).contains("kit-debug.md"), "switch starts off");
    crate::features::set(&engine.data, SWITCH, true).unwrap();
    let text = prompt(&ask);
    assert!(text.contains("kit-debug.md") && text.contains("repo-status") && text.chars().count() <= 600);
    for other in [Ask { access: Access::Chat, ..ask }, Ask { workspace: None, ..ask }] {
        let text = prompt(&other);
        assert!(text.contains("kit-debug.md") && !text.contains("repo-status"));
    }
    assert!(!prompt(&Ask { agent: agents::by_id("gpt").unwrap(), ..ask }).contains("kit-debug.md"));
    assert!(!prompt(&Ask { reviewing: true, ..ask }).contains("kit-debug.md"));
    checked.preferred.clear();
    assert_eq!(keep(engine, checked.clone()).unwrap().preferred.len(), 2);
    checked.model.push_str("-new-model");
    assert!(keep(engine, checked).unwrap().preferred.is_empty());
    assert!(!prompt(&ask).contains("kit-debug.md"));
}

#[tokio::test]
async fn each_onboarding_question_uses_the_selected_cli_model_including_the_shorter_retry() {
    let bench = temp_engine(r#"{"members":["claude"]}"#);
    let engine = &bench.engine;
    crate::features::set(&engine.data, SWITCH, true).unwrap();
    let agent = agents::by_id("claude").unwrap();
    for choice in [Some("checked-model"), None] {
        engine.config.set_model(agent.id, choice).unwrap();
        let sent = Mutex::new(Vec::new());
        let checked = check_selected_model(engine, agent, engine.config.model(agent.id), LONG, |system, prompt, selected| {
            // Exercise the CLI argument builder without launching a provider.
            let plan = agents::Plan { args: vec![], input: String::new() };
            let args = agents::with_model(plan, agent.kind, selected.as_deref()).args;
            sent.lock().unwrap().push(args);
            async move { Ok(good(&system, &prompt, 10_000)) }
        }).await.unwrap();
        assert_eq!(checked.model, choice.unwrap_or_default());
        assert_eq!(checked.holds, LONG / 3);
        let sent = sent.into_inner().unwrap();
        assert_eq!(sent.len(), 4);
        for args in sent {
            match choice {
                Some(id) => assert_eq!(args, ["--model", id].map(std::ffi::OsString::from)),
                None => assert!(args.is_empty()),
            }
        }
    }
}

#[tokio::test]
async fn a_model_change_stops_the_check_and_never_replaces_a_previous_profile() {
    let bench = temp_engine(r#"{"members":["claude"]}"#);
    let engine = &bench.engine;
    crate::features::set(&engine.data, SWITCH, true).unwrap();
    let agent = agents::by_id("claude").unwrap();
    let before = keep(engine, profile(agent.id, LONG, &[])).unwrap();
    engine.config.set_model(agent.id, Some("first")).unwrap();
    let checked = check_selected_model(engine, agent, engine.config.model(agent.id), LONG, |system, prompt, selected| {
        assert_eq!(selected.as_deref(), Some("first"));
        assert!(system.contains("The code is "), "a second question must not be sent");
        engine.config.set_model(agent.id, Some("other")).unwrap();
        async move { Ok(good(&system, &prompt, usize::MAX)) }
    }).await;
    assert!(checked.unwrap_err().contains("selected model changed"));
    assert_eq!(saved(&engine.data).profiles[agent.id], before);
}
