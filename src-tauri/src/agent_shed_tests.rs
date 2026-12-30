use super::*;
use crate::test_support::{played, temp_engine, Bench};

fn draft(role: &str, instructions: &str) -> Draft {
    Draft { role: role.into(), purpose: "Writes release notes".into(), instructions: instructions.into(), tier: "balanced".into(), tools: vec!["read".into()], memory: vec!["project".into()] }
}

fn card(bench: &Bench, conv: &str) -> String {
    bench.engine.store.load(conv).unwrap().iter().rev().find_map(|event| event.requests.first().cloned()).expect("a card")
}

fn answer(bench: &Bench, conv: &str, step: &str, role: &str, draft: Option<&Draft>, yes: bool) -> String {
    ask(&bench.engine, conv, step, role, draft).unwrap();
    let card = card(bench, conv);
    bench.engine.send(conv, &format!("{}: {card}", if yes { "Approved" } else { "Denied" }), vec![], 1).unwrap();
    card
}

#[tokio::test]
async fn every_step_of_an_agents_life_waits_for_its_own_yes() {
    let bench = temp_engine("");
    let data = &bench.engine.data;
    let conv = bench.engine.store.create("Shed").unwrap().id;
    let notes = draft("Release Notes Writer", "Read the merged changes.\nWrite one line for each.");
    assert!(ask(&bench.engine, &conv, "create", "", Some(&notes)).is_err(), "not while it is off");
    crate::features::set(data, SWITCH, true).unwrap();

    answer(&bench, &conv, "create", "", Some(&notes), false);
    assert!(shed(data).agents.is_empty(), "a no changes nothing");
    let words = answer(&bench, &conv, "create", "", Some(&notes), true);
    for part in ["create the agent Release Notes Writer", "may read files", "project memory", "balanced", "Read the merged changes. Write one line"] {
        assert!(words.contains(part), "{part} in {words}");
    }
    assert_eq!(active(data)[0].system_prompt, notes.instructions);

    let changed = Draft { tools: vec!["edit".into(), "read".into()], ..draft("Release Notes Writer", "Write two lines for each.") };
    let words = answer(&bench, &conv, "update", "Release Notes Writer", Some(&changed), true);
    assert!(words.contains("replace version 1") && words.contains("change them in its own worktree"), "{words}");
    let kept = shed(data).agents[0].clone();
    assert_eq!((kept.versions.len(), kept.versions[1].version, kept.origin.as_str()), (2, 2, "you"));

    answer(&bench, &conv, "retire", "release notes writer", None, true);
    assert!(active(data).is_empty() && shed(data).agents[0].retired);
    assert!(ask(&bench.engine, &conv, "retire", "Release Notes Writer", None).is_err());
    answer(&bench, &conv, "restore", "Release Notes Writer", None, true);
    assert_eq!(active(data).len(), 1);

    answer(&bench, &conv, "purge", "Release Notes Writer", None, true);
    let left = std::fs::read_to_string(path(data)).unwrap();
    assert!(!left.contains("two lines") && !left.contains("merged changes") && left.contains("Release Notes Writer"));
    assert_eq!((shed(data).agents.len(), shed(data).purged[0].versions), (0, 2));
    assert!(bench.ui.signals().iter().any(|(topic, _)| topic == CHANGED));
}

#[tokio::test]
async fn a_yes_holds_only_for_what_was_there_when_it_was_asked() {
    let bench = temp_engine("");
    let data = &bench.engine.data;
    crate::features::set(data, SWITCH, true).unwrap();
    let conv = bench.engine.store.create("Shed").unwrap().id;
    answer(&bench, &conv, "create", "", Some(&draft("Tester", "Test it.")), true);
    ask(&bench.engine, &conv, "retire", "Tester", None).unwrap();
    let old = card(&bench, &conv);
    change(data, |shed| { let mut next = shed.agents[0].versions[0].clone(); next.version = 2; shed.agents[0].versions.push(next); Ok(()) }).unwrap();
    bench.engine.send(&conv, &format!("Approved: {old}"), vec![], 1).unwrap();
    assert!(!shed(data).agents[0].retired && bench.texts(&conv).last().unwrap().contains("not as it was"));
}

#[test]
fn what_cannot_be_an_agent_is_refused_before_anyone_is_asked() {
    let data = crate::test_support::temp("shed-refused");
    let good = draft("Tester", "Test it.");
    let key = format!("Use sk-{}", "a1B2c3D4e5F6g7H8i9J0k1L2m3N4o5P6q7R8");
    for bad in [
        Draft { role: "Coder".into(), ..good.clone() }, Draft { role: "a\"b".into(), ..good.clone() }, Draft { role: "".into(), ..good.clone() }, Draft { purpose: " ".into(), ..good.clone() },
        Draft { tier: "best".into(), ..good.clone() }, Draft { tools: vec!["edit".into()], ..good.clone() }, Draft { tools: vec!["shell".into()], ..good.clone() }, Draft { memory: vec!["all".into()], ..good.clone() },
        draft("Tester", ""), draft("Tester", &key), draft("Tester", &"x".repeat(MAX_INSTRUCTIONS + 1)),
    ] {
        assert!(action(&data.0, "create", "", Some(&bad), "you").is_err(), "{bad:?}");
    }
    assert!(action(&data.0, "create", "", Some(&good), "you").is_ok() && action(&data.0, "update", "Tester", Some(&good), "you").is_err() && action(&data.0, "purge", "Tester", None, "you").is_err());
}

const PROPOSAL: &str = "I would keep this one.\n```agent-proposal\n{\"role\":\"Log Reader\",\"purpose\":\"Finds the first error in a log\",\"instructions\":\"Read from the top. Name the first error.\",\"tools\":[\"read\"]}\n```";

#[tokio::test]
async fn an_ais_proposal_is_only_a_question() {
    let bench = played(r#"{"members":["claude"]}"#, |_, events| if events.iter().any(|event| event.text.starts_with("Approved")) { "Good.".into() } else { PROPOSAL.into() });
    let data = &bench.engine.data;
    crate::features::set(data, SWITCH, true).unwrap();
    let conv = bench.engine.store.create("Proposal").unwrap().id;
    bench.engine.send(&conv, "Make me an agent for logs", vec!["claude".into()], 1).unwrap();
    bench.until(|events| events.iter().any(|event| event.sender == "claude")).await;
    bench.idle(&conv).await;
    crate::proposals::step(&bench.engine, false);
    assert!(shed(data).agents.is_empty());
    let words = card(&bench, &conv);
    assert!(words.contains("as claude proposed above") && words.contains("balanced"));
    bench.engine.send(&conv, &format!("Approved: {words}"), vec![], 1).unwrap();
    assert_eq!((shed(data).agents[0].role(), shed(data).agents[0].origin.as_str()), ("Log Reader", "claude"));
}

#[tokio::test]
async fn a_proposal_nobody_wrote_changes_nothing() {
    let bench = temp_engine(r#"{"members":["claude"]}"#);
    let data = &bench.engine.data;
    crate::features::set(data, SWITCH, true).unwrap();
    let conv = bench.engine.store.create("Forged").unwrap().id;
    crate::proposals::leave(data, SWITCH, &conv, action(data, "create", "", Some(&draft("Tester", "Test it.")), "claude").unwrap()).unwrap();
    crate::proposals::step(&bench.engine, false);
    let words = card(&bench, &conv);
    bench.engine.send(&conv, &format!("Approved: {words}"), vec![], 1).unwrap();
    assert!(shed(data).agents.is_empty() && bench.texts(&conv).last().unwrap().contains("not in this chat"));
}

#[test]
fn proposals_are_read_strictly() {
    assert!(matches!(proposed(PROPOSAL), Some(Ok(Proposal::Agent(_)))));
    assert_eq!(proposed("```agent-proposal\n{\"retire\":\"Tester\"}\n```"), Some(Ok(Proposal::Retire("Tester".into()))));
    assert!(proposed("```agent-proposal\n{\"role\":\"X\",\"purpose\":\"y\",\"instructions\":\"z\",\"access\":\"full\"}\n```").unwrap().is_err(), "an unknown field is not passed over");
    assert!(proposed("```agent-proposal\n{\"retire\":\"Tester\"}").is_none() && proposed("nothing").is_none());
    let data = crate::test_support::temp("shed-purge");
    change(&data.0, |shed| { shed.agents.push(Kept { purpose: "p".into(), origin: "you".into(), retired: false, versions: vec![Version { version: 1, at: 0, blueprint: draft("Tester", "Test.").checked()?.1 }] }); Ok(()) }).unwrap();
    assert!(action(&data.0, "purge", "Tester", None, "claude").is_err(), "no AI asks for a purge");
}

#[tokio::test]
async fn the_council_is_told_of_the_roles_in_use_and_can_give_them_work() {
    let bench = temp_engine("");
    let data = &bench.engine.data;
    let conv = bench.engine.store.create("Told").unwrap().id;
    let project = crate::test_support::temp("shed-project");
    bench.engine.store.set_workspace(&conv, Some(&project.0.display().to_string())).unwrap();
    bench.engine.store.append(&conv, "human", "message", vec![], "Which agent fits?").unwrap();
    change(data, |shed| { shed.agents.push(Kept { purpose: "Finds the first error".into(), origin: "you".into(), retired: false, versions: vec![Version { version: 1, at: 0, blueprint: draft("Log Reader", "Read.").checked()?.1 }] }); Ok(()) }).unwrap();
    assert!(active(data).is_empty() && !crate::agent_roster::offered(Some(data)).iter().any(|role| role.role == "Log Reader"), "nothing while it is off");
    crate::features::set(data, SWITCH, true).unwrap();
    assert!(crate::agent_roster::offered(Some(data)).iter().any(|role| role.role == "Log Reader"));
    let (_, sent) = crate::engine::cloud_answer(&bench.engine, &conv, "shedtold", vec!["That one."]).await;
    assert!((sent[0].0.clone() + &sent[0].1).contains("- Log Reader: Finds the first error"));
}
