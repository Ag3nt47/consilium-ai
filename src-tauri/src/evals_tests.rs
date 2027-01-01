use super::*;
use crate::test_support::temp_engine;

/// A result as a run would keep it: 100 tokens read, 10 written, a second.
pub(crate) fn outcome(agent: &str, skill: Skill, number: u32, verdict: Verdict) -> Outcome {
    Outcome {
        id: uuid::Uuid::new_v4().to_string(), run: "run".into(), ts: now_ms(), agent: agent.into(), model: None, way: Way::Lean,
        task: format!("{}-1-{number}", skill.name()), skill, edge: String::new(), verdict,
        input_tokens: Some(100), output_tokens: Some(10), cached_tokens: Some(0), sent_chars: 400, ms: 1_000, requests: 1, reply: format!("{agent} {number}"),
    }
}

pub(crate) fn pair(data: &Path) -> Option<Blind> {
    next_pair(data)
}

fn member(id: &str, base_url: String, local: bool) -> &'static Agent {
    let agent = crate::customai::test_member(crate::customai::CustomAi { id: id.into(), name: id.into(), base_url, model: "test-model".into(), local, host: None, launcher: None });
    crate::localpower::test_power(id, true);
    agent
}

async fn over(engine: &Engine) {
    for _ in 0..3_000 {
        if progress(&engine.data).is_none() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the run never ended");
}

/// A whole run against a scripted model server: what was planned is what is sent, the results are
/// judged and counted, and the plan works once.
#[tokio::test]
async fn a_run_sends_what_was_shown_and_judges_the_answers() {
    let tasks = eval_tasks::make(5, &[Skill::Reason], 2);
    let right: &'static str = Box::leak(format!("ANSWER: {}", tasks[0].answer.as_deref().unwrap()).into_boxed_str());
    let (url, sent) = crate::engine::model_server(vec![right, "ANSWER: 99:99"]).await;
    let agent = member("evalrunner", url, true);
    let bench = temp_engine("");
    let engine = &bench.engine;
    let wanted = [agent.id.to_string()];
    assert!(offer(engine, &wanted, &[Skill::Reason], 2, 5, false).is_err(), "off until the person turns it on");
    crate::features::set(&engine.data, SWITCH, true).unwrap();
    let shown = offer(engine, &wanted, &[Skill::Reason], 2, 5, false).unwrap();
    assert_eq!((shown.requests, shown.most_requests, shown.tasks["reason"]), (2, 4, 2));
    assert!(sent.lock().unwrap().is_empty(), "showing a plan sends nothing");
    assert!(start(engine, "another key").is_err());
    start(engine, &shown.key).unwrap();
    over(engine).await;
    assert!(start(engine, &shown.key).is_err(), "a plan starts one run");

    let sent = sent.lock().unwrap().clone();
    assert_eq!(sent.len(), 2);
    assert!(sent[0].to_string().contains("A recording starts at"));
    let results = results(&engine.data, now_ms());
    assert_eq!(results.iter().map(|outcome| outcome.verdict).collect::<Vec<_>>(), [Verdict::Right, Verdict::Wrong]);
    let rows = rows(&results);
    assert_eq!((rows.len(), rows[0].right, rows[0].judged, rows[0].input_tokens, rows[0].output_tokens), (1, 1, 2, Some(200), Some(20)));
    assert!(bench.ui.signals().iter().any(|(topic, now)| topic == CHANGED && now["done"] == 1));
}

// A cloud AI on loopback. Each reply reports 100 tokens read and 10 written.
async fn recall_run(id: &str, limit: u64, second: &'static str, compare: bool) -> (crate::test_support::Bench, usize) {
    const KEY: &str = "CONSILIUM_TEST_EVAL_RECALL_KEY";
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| std::env::set_var(KEY, "test"));
    let (base_url, sent) = crate::engine::model_server(vec!["RECALL: locker code correction", second]).await;
    let agent = crate::customai::test_cloud_member(crate::customai::CustomAi {
        id: id.into(), name: id.into(), base_url, model: "test-model".into(), local: false, host: None, launcher: None,
    }, KEY);
    let bench = temp_engine("");
    let engine = &bench.engine;
    std::fs::write(engine.data.join("limits.json"), serde_json::json!({ "all": limit }).to_string()).unwrap();
    crate::features::set(&engine.data, crate::limits::SWITCH, true).unwrap();
    crate::features::set(&engine.data, SWITCH, true).unwrap();
    let shown = offer(engine, &[agent.id.into()], &[Skill::Recall], 1, 9, compare).unwrap();
    start(engine, &shown.key).unwrap();
    over(engine).await;
    let requests = sent.lock().unwrap().len();
    (bench, requests)
}

#[tokio::test]
async fn reaching_the_limit_blocks_recall_without_grading_the_request_for_history() {
    let (bench, requests) = recall_run("evalcapped", 110, "ANSWER: 1234", false).await;
    let engine = &bench.engine;
    assert_eq!(requests, 1);
    let result = view(&engine.data);
    assert!(result.newest.is_empty());
    assert!(result.left_out.unwrap().left_out["evalcapped"].contains("limit for all is 110"));
    let used = crate::limits::since(&engine.store, &engine.data, 0)["evalcapped"];
    assert_eq!((used.read, used.written), (100, 10));
    assert!(bench.ui.signals().iter().any(|(topic, now)| topic == CHANGED && now["done"] == 1));
}

#[tokio::test]
async fn an_allowed_recall_counts_both_replies_once_and_grades_one_task() {
    // One token remains before recall. After it, even the planned full comparison must sit out.
    let (bench, requests) = recall_run("evalallowed", 111, "ANSWER: 1234", true).await;
    let engine = &bench.engine;
    assert_eq!(requests, 2);
    let results = results(&engine.data, now_ms());
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].way, Way::Lean);
    assert_eq!((results[0].requests, results[0].input_tokens, results[0].output_tokens), (2, Some(200), Some(20)));
    let used = crate::limits::since(&engine.store, &engine.data, 0)["evalallowed"];
    assert_eq!((used.read, used.written), (200, 20));
}

#[tokio::test]
async fn a_failed_recall_still_counts_the_first_reply() {
    let (bench, requests) = recall_run("evalfailed", 111, "", false).await;
    let engine = &bench.engine;
    assert_eq!(requests, 2);
    assert!(results(&engine.data, now_ms()).is_empty());
    let used = crate::limits::since(&engine.store, &engine.data, 0)["evalfailed"];
    assert_eq!((used.read, used.written), (100, 10));
}

#[tokio::test]
async fn an_ai_that_keeps_failing_is_left_out_with_the_reason() {
    // Nothing listens there.
    let agent = member("evalsilent", "http://127.0.0.1:9/v1".into(), true);
    let bench = temp_engine("");
    let engine = &bench.engine;
    crate::features::set(&engine.data, SWITCH, true).unwrap();
    let shown = offer(engine, &[agent.id.to_string()], &[Skill::Reason, Skill::Data], 3, 5, false).unwrap();
    start(engine, &shown.key).unwrap();
    over(engine).await;
    assert!(results(&engine.data, now_ms()).is_empty());
    let left_out = view(&engine.data).left_out.unwrap().left_out;
    assert!(!left_out[agent.id].is_empty());

    // The next run went well, so nobody was left out of the last one.
    let (url, _) = crate::engine::model_server(vec!["ANSWER: 1"]).await;
    let fine = member("evalfine", url, true);
    let shown = offer(engine, &[fine.id.to_string()], &[Skill::Reason], 1, 5, false).unwrap();
    start(engine, &shown.key).unwrap();
    over(engine).await;
    assert!(view(&engine.data).left_out.is_none_or(|last| last.left_out.is_empty()));
}

#[test]
fn the_shorter_way_really_sends_less_and_drops_the_old_fact_that_can_be_asked_for() {
    let agent = agents::by_id("claude").unwrap();
    let task = eval_tasks::make(9, &[Skill::Recall], 1).remove(0);
    let events = events(&task, agent.id);
    let size = |(system, transcript): &(String, String)| system.chars().count() + transcript.chars().count();
    let (lean, full) = (prompt_for(agent, &events, Way::Lean, None, true), prompt_for(agent, &events, Way::Full, None, true));
    assert!(size(&lean) * 10 < size(&full) * 8, "{} against {}", size(&lean), size(&full));
    let fact = &task.said[2].text;
    assert!(full.1.contains(fact.as_str()));
    let recalled = crate::prompt::recalled(&events, agent.id, &lean.1, "RECALL: locker code correction");
    assert!(recalled.contains(task.answer.as_deref().unwrap()), "{recalled}");
}

#[test]
fn a_missing_count_is_not_added_up_as_nothing() {
    let known = outcome("claude", Skill::Code, 0, Verdict::Right);
    let unknown = Outcome { input_tokens: None, output_tokens: None, ..outcome("claude", Skill::Code, 1, Verdict::Right) };
    let row = &rows(&[known, unknown])[0];
    assert_eq!((row.right, row.input_tokens, row.median_ms), (2, None, Some(1_000)));
}

#[test]
fn the_two_ways_are_compared_on_the_same_tasks_only() {
    let lean = |number, verdict| outcome("claude", Skill::Data, number, verdict);
    let full = |number, verdict| Outcome { way: Way::Full, input_tokens: Some(400), ..outcome("claude", Skill::Data, number, verdict) };
    let all = compared(&[lean(0, Verdict::Right), lean(1, Verdict::Wrong), lean(2, Verdict::Right), full(0, Verdict::Right), full(1, Verdict::Right)]);
    assert_eq!(all, [Compared { agent: "claude".into(), tasks: 2, lean_right: 1, full_right: 2, lean_tokens: Some(220), full_tokens: Some(820), lean_ms: 2_000, full_ms: 2_000 }]);
}

/// Each is good at one thing. Routing by what was measured must beat either of them alone and cost
/// less than asking both.
#[test]
fn routing_is_compared_with_one_ai_and_with_everyone() {
    let mut results = Vec::new();
    for number in 0..4 {
        for (agent, good_at) in [("claude", Skill::Code), ("gpt", Skill::Data)] {
            for skill in [Skill::Code, Skill::Data] {
                results.push(outcome(agent, skill, number, if skill == good_at { Verdict::Right } else { Verdict::Wrong }));
            }
        }
    }
    let of = |name: &str, agent: Option<&str>| policies(&results).into_iter().find(|policy| policy.name == name && policy.agent.as_deref() == agent).unwrap();
    assert_eq!((of("always", Some("claude")).right, of("always", Some("claude")).tokens), (4, Some(880)));
    assert_eq!((of("everyone", None).right, of("everyone", None).tokens), (8, Some(1_760)));
    assert_eq!((of("routed", None).right, of("routed", None).tokens), (8, Some(880)));
    assert!(policies(&results.iter().filter(|outcome| outcome.agent == "gpt").cloned().collect::<Vec<_>>()).is_empty());
}

/// One right answer among wrong ones is no reason to be sent that very task again.
#[test]
fn a_task_does_not_vote_for_who_gets_it() {
    let results = [
        outcome("claude", Skill::Code, 0, Verdict::Right), outcome("claude", Skill::Code, 1, Verdict::Wrong), outcome("claude", Skill::Code, 2, Verdict::Wrong), outcome("claude", Skill::Code, 3, Verdict::Wrong),
        outcome("gpt", Skill::Code, 0, Verdict::Wrong), outcome("gpt", Skill::Code, 1, Verdict::Right), outcome("gpt", Skill::Code, 2, Verdict::Right), outcome("gpt", Skill::Code, 3, Verdict::Right),
    ];
    let routed = policies(&results).into_iter().find(|policy| policy.name == "routed").unwrap();
    assert_eq!(routed.right, 3, "task 0 goes to the one that did better at the others, and is wrong there");
}

/// The suite against real models, by hand:
///
/// ```text
/// CONSILIUM_EVAL="small=http://127.0.0.1:8091/v1,large=http://127.0.0.1:8092/v1" CONSILIUM_EVAL_EACH=6 \
///   cargo test --lib real_models_do_the_evaluation_suite -- --ignored --nocapture
/// ```
#[tokio::test]
#[ignore = "needs model servers on this computer"]
async fn real_models_do_the_evaluation_suite() {
    let Ok(servers) = std::env::var("CONSILIUM_EVAL") else { return };
    let ids: Vec<String> = servers.split(',').filter_map(|entry| entry.split_once('='))
        .map(|(id, url)| member(id, url.into(), true).id.to_string()).collect();
    let each = std::env::var("CONSILIUM_EVAL_EACH").ok().and_then(|each| each.parse().ok()).unwrap_or(4);
    let bench = temp_engine("");
    let engine = &bench.engine;
    crate::features::set(&engine.data, SWITCH, true).unwrap();
    let shown = offer(engine, &ids, &SKILLS, each, 1, std::env::var("CONSILIUM_EVAL_BOTH").is_ok()).unwrap();
    println!("{}", serde_json::to_string_pretty(&shown).unwrap());
    start(engine, &shown.key).unwrap();
    while let Some(now) = progress(&engine.data) {
        eprintln!("{} of {}: {} {}", now.done, now.total, now.agent, now.skill);
        tokio::time::sleep(std::time::Duration::from_secs(10)).await;
    }
    let view = view(&engine.data);
    for row in &view.rows {
        println!("{:8} {:?} {:8} {}/{} right, read {:?}, wrote {:?}, median {:?} ms", row.agent, row.way, row.skill.name(), row.right, row.judged, row.input_tokens, row.output_tokens, row.median_ms);
    }
    println!("{}", serde_json::to_string_pretty(&view.compared).unwrap());
    println!("{}", serde_json::to_string_pretty(&view.policies).unwrap());
    for kind in [crate::request_kind::Kind::Code, crate::request_kind::Kind::Data, crate::request_kind::Kind::Reason, crate::request_kind::Kind::General] {
        let election = crate::ballot::elect(kind, crate::request_kind::Weight::Light, &crate::ballot::known(engine, kind, &ids));
        println!("{}: {:?} decided {} — {}", kind.name(), election.chosen, election.decided, election.why);
    }
    for outcome in view.newest.iter().filter(|outcome| outcome.verdict != Verdict::Right).take(8) {
        println!("--- {} {} {:?}\n{}", outcome.agent, outcome.task, outcome.verdict, outcome.reply);
    }
    assert!(!view.rows.is_empty(), "{:?}", view.left_out);
}
