use super::*;
use crate::agents::AgentReply;
use crate::candidate::tests::{edit_text, project};
use crate::candidate::Reply;
use crate::test_support::{temp_engine, Bench, Folder};

/// Made-up AIs: who is asked, what they were told, and what they answer.
struct Said<F>(F);
impl<F: Fn(&str, &str) -> Result<String, String> + Send + Sync> Mind for Said<F> {
    fn ask(&self, agent: &str, _system: String, prompt: String, _stop: CancellationToken) -> Reply {
        let text = (self.0)(agent, &prompt);
        Box::pin(async move { text.map(|text| AgentReply { text, usage: None, model: None }) })
    }
}

const FILLER: &str = "a\nb\nc\nd\ne\nf\ng\nh\n";
/// Counts the lines that say “slow”. Git is there on every system the tests run on.
const MEASURE: &str = "git grep -h -c slow -- work.txt";

fn setup() -> (Bench, Folder, String) {
    let project = project(&[("work.txt", &format!("slow one\n{FILLER}slow two\n{FILLER}slow always\n")), ("other.txt", "x\n")]);
    let bench = temp_engine(r#"{"members":["claude","gpt"]}"#);
    let conv = bench.engine.store.create("Faster").unwrap().id;
    bench.engine.store.set_workspace(&conv, Some(&project.0.to_string_lossy())).unwrap();
    crate::features::set(&bench.engine.data, SWITCH, true).unwrap();
    (bench, project, conv)
}

fn plan(rounds: u32, children: u32) -> Plan {
    Plan { goal: "Fewer slow lines".into(), files: vec!["work.txt".into()], measure: MEASURE.into(), reading: Reading::Score, better: Better::Lower, rounds, children, agents: vec!["claude".into(), "gpt".into()] }
}

fn action(project: &Folder, plan: Plan) -> Value {
    json!({ "do": "run", "project": project.0.to_string_lossy(), "base": git(&project.0, &["rev-parse", "HEAD"]).unwrap(), "checks": ["git --version"], "plan": plan })
}

/// Only one run may be at work in this process, and the tests run side by side.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn ended(bench: &Bench) -> Run {
    for _ in 0..12_000 {
        let run = load(&bench.engine.data).unwrap().pop().unwrap();
        if run.state != State::Running && ACTIVE.lock().unwrap().is_none() { return run; }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the run never ended: {:?}", load(&bench.engine.data).unwrap());
}

/// Two AIs each find one half. Git puts the halves together, and that is what comes back.
#[tokio::test]
async fn the_best_changes_are_combined_measured_again_and_delivered_as_one_commit() {
    let _turn = TURN.lock().await;
    let (bench, project, conv) = setup();
    let before = git(&project.0, &["rev-parse", "HEAD"]).unwrap();
    let mind = Said(|who: &str, _: &str| Ok(match who {
        "claude" => format!("IDEA: the first is quick now\n{}", edit_text("work.txt", "slow one", "quick one")),
        _ => format!("IDEA: the second is quick now\n{}", edit_text("work.txt", "slow two", "quick two")),
    }));
    begin(&bench.engine, &conv, &action(&project, plan(2, 2)), Arc::new(mind)).unwrap();
    let run = ended(&bench).await;
    assert_eq!(run.state, State::Ready, "{run:#?}");
    let made: Vec<_> = run.candidates.iter().map(|one| (one.made, one.by.as_str(), one.parents.clone(), one.score.map(|score| score.value))).collect();
    assert_eq!(made[..4], [
        (Made::Start, "", vec![], Some(3.0)),
        (Made::Changed, "claude", vec![0], Some(2.0)),
        (Made::Changed, "gpt", vec![0], Some(2.0)),
        (Made::Combined, "", vec![1, 2], Some(1.0)),
    ]);
    assert_eq!((run.best, run.proof.map(|(old, new)| (old.value, new.value))), (Some(3), Some((3.0, 1.0))));

    // One commit on a branch of its own. What the person has open is as it was.
    let branch = night_copy::branch(&run.job());
    assert!(branch.starts_with("consilium/evolve-"));
    assert_eq!(git(&project.0, &["rev-list", "--count", &format!("{before}..{branch}")]).unwrap(), "1");
    assert_eq!(git(&project.0, &["rev-parse", "HEAD"]).unwrap(), before);
    assert!(std::fs::read_to_string(project.0.join("work.txt")).unwrap().contains("slow one"));
    assert!(!night_copy::root(&bench.engine.data, &run.job()).exists(), "the copy is gone");
    assert!(bench.texts(&conv).last().unwrap().contains("measured 1 where the start measured 3"));

    // Merging takes a second yes, to a card with the exact commits.
    ask_merge(&bench.engine, &run.id).unwrap();
    let request = bench.engine.store.load(&conv).unwrap().last().unwrap().requests[0].clone();
    assert!(request.contains(&branch) && request.contains("work.txt") && request.contains("into the branch main"), "{request}");
    assert_eq!(git(&project.0, &["rev-parse", "HEAD"]).unwrap(), before, "asking changes nothing");
    bench.engine.send(&conv, &format!("Approved: {request}"), vec![], 1).unwrap();
    assert_eq!(load(&bench.engine.data).unwrap()[0].state, State::Merged, "{:?}", bench.texts(&conv));
    assert!(std::fs::read_to_string(project.0.join("work.txt")).unwrap().starts_with("quick one\n"));
}

#[tokio::test]
async fn an_approved_merge_does_nothing_once_the_project_has_moved_on() {
    let _turn = TURN.lock().await;
    let (bench, project, conv) = setup();
    let mind = Said(|_: &str, _: &str| Ok(format!("IDEA: quick\n{}", edit_text("work.txt", "slow one", "quick one"))));
    begin(&bench.engine, &conv, &action(&project, plan(1, 1)), Arc::new(mind)).unwrap();
    let run = ended(&bench).await;
    ask_merge(&bench.engine, &run.id).unwrap();
    let request = bench.engine.store.load(&conv).unwrap().last().unwrap().requests[0].clone();
    git(&project.0, &["commit", "--quiet", "--allow-empty", "-m", "Somebody else"]).unwrap();
    let head = git(&project.0, &["rev-parse", "HEAD"]).unwrap();
    bench.engine.send(&conv, &format!("Approved: {request}"), vec![], 1).unwrap();
    assert_eq!((git(&project.0, &["rev-parse", "HEAD"]).unwrap(), load(&bench.engine.data).unwrap()[0].state), (head, State::Ready));
    assert!(bench.texts(&conv).last().unwrap().contains("has moved on"));
}

/// A change to another file, one that breaks a check, one that measures the same: none is kept,
/// and the AI is told once what was wrong with its own.
#[tokio::test]
async fn what_breaks_the_rules_or_gains_nothing_is_dropped_with_its_reason() {
    let _turn = TURN.lock().await;
    let (bench, project, conv) = setup();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let seen = asked.clone();
    let mind = Said(move |_: &str, prompt: &str| {
        let mut asked = seen.lock().unwrap();
        asked.push(prompt.to_owned());
        Ok(match asked.len() {
            1 => format!("IDEA: elsewhere\n{}", edit_text("other.txt", "x", "y")),
            2 => format!("IDEA: a merge left half done\n{}", edit_text("work.txt", "slow one", "<<<<<<< a\nslow one\n=======\nquick\n>>>>>>> b")),
            _ => format!("IDEA: no gain\n{}", edit_text("work.txt", "a\nb\nc\nd\ne\nf\ng\nh\nslow two", "a\nb\nslow two")),
        })
    });
    begin(&bench.engine, &conv, &action(&project, plan(1, 2)), Arc::new(mind)).unwrap();
    let run = ended(&bench).await;
    assert_eq!((run.state, run.best, run.commit.clone()), (State::NoGain, Some(0), None), "{run:#?}");
    let why = |at: usize| run.candidates[at].why.clone().unwrap_or_default();
    assert!(!why(1).is_empty() && run.candidates[1].score.is_none(), "{}", why(1));
    assert_eq!(run.candidates[2].score.map(|score| score.value), Some(3.0));
    assert!(asked.lock().unwrap()[1].contains("not one of the files it was given"));
    assert!(git(&project.0, &["branch", "--list", "consilium/*"]).unwrap().is_empty());
}

#[tokio::test]
async fn stop_all_and_the_switch_end_a_run_in_the_middle_of_a_question() {
    let _turn = TURN.lock().await;
    struct Never;
    impl Mind for Never {
        fn ask(&self, _: &str, _: String, _: String, stop: CancellationToken) -> Reply {
            Box::pin(async move { stop.cancelled().await; Err("stopped".into()) })
        }
    }
    let (bench, project, conv) = setup();
    begin(&bench.engine, &conv, &action(&project, plan(1, 1)), Arc::new(Never)).unwrap();
    assert!(begin(&bench.engine, &conv, &action(&project, plan(1, 1)), Arc::new(Never)).unwrap_err().contains("Another run"));
    while !load(&bench.engine.data).unwrap()[0].doing.starts_with("Round") { tokio::time::sleep(Duration::from_millis(20)).await; }
    crate::features::set(&bench.engine.data, SWITCH, false).unwrap();
    let run = ended(&bench).await;
    assert_eq!((run.state, run.why.as_deref()), (State::Stopped, Some("The feature was switched off.")));
    assert!(!night_copy::root(&bench.engine.data, &run.job()).exists());
}

#[test]
fn a_run_the_app_left_behind_is_shown_as_stopped() {
    let (bench, project, conv) = setup();
    let mut run: Run = serde_json::from_value(json!({
        "id": "abcdef12", "conversation": conv, "project": project.0.to_string_lossy(), "base": "x", "plan": plan(1, 1), "checks": [], "state": "running",
        "started": 1, "ended": null, "doing": "Round 1", "why": null, "candidates": [], "best": null, "proof": null, "commit": null, "tokens": 0 })).unwrap();
    edit(&bench.engine.data, |all| { all.push(run.clone()); Ok(()) }).unwrap();
    let (copy, _) = night_copy::make(&bench.engine.data, &project.0, &run.job()).unwrap();
    let seen = view(&bench.engine, Some(&conv)).unwrap();
    run = seen.runs[0].clone();
    assert_eq!((run.state, run.why.as_deref()), (State::Stopped, Some("Consilium was closed while it ran.")));
    assert!(!copy.exists() && seen.problem.is_none());
    assert_eq!(seen.checks, ["git --version"]);
}

#[test]
fn the_card_says_everything_and_asks_for_nothing_that_was_not_meant() {
    let (bench, project, conv) = setup();
    let mut asked = plan(2, 3);
    asked.agents = vec![];
    assert!(ask(&bench.engine, &conv, asked.clone()).is_err());
    let words = words(&action(&project, plan(2, 3))).unwrap();
    for part in ["up to 6 changes of work.txt", "“Fewer slow lines”", MEASURE, "git --version", "lower is better", "with your rights", &project.0.to_string_lossy()] {
        assert!(words.contains(part), "{part} is not in: {words}");
    }
    let mut bad = plan(1, 1);
    bad.measure = "rm -rf target".into();
    assert!(super::words(&action(&project, bad)).is_err());
}

#[test]
fn a_difference_smaller_than_the_measurements_waver_is_no_gain() {
    let score = |value, spread| Score { value, spread };
    assert!(beats(score(99.0, 0.0), score(100.0, 0.0), Better::Lower), "nothing wavers, so one less is less");
    assert!(!beats(score(95.0, 4.0), score(100.0, 12.0), Better::Lower));
    assert!(beats(score(80.0, 4.0), score(100.0, 12.0), Better::Lower));
    assert!(!beats(score(80.0, 0.0), score(100.0, 0.0), Better::Higher));
    assert!(!beats(score(100.5, 0.1), score(100.0, 0.1), Better::Higher), "under one in a hundred");
    assert_eq!(printed_score("warm up 3\nscore: 12.5 ms\ndone"), Some(12.5));
    assert_eq!(printed_score("lines\n42\n"), Some(42.0));
    assert_eq!((printed_score("SCORE: NaN"), printed_score("no number")), (None, None));
    assert_eq!(middle(vec![5.0, 1.0, 3.0]), Some(score(3.0, 4.0)));
}

/// A check that fails already would let every change pass unseen, so nothing is tried.
#[tokio::test]
async fn a_project_whose_checks_fail_already_is_not_varied() {
    let _turn = TURN.lock().await;
    let (bench, project, conv) = setup();
    std::fs::write(project.0.join(".consilium/checks.txt"), "git grep -q nowhere -- work.txt\n").unwrap();
    git(&project.0, &["commit", "--quiet", "--all", "-m", "A check that fails"]).unwrap();
    let mut action = action(&project, plan(1, 1));
    action["checks"] = json!(["git grep -q nowhere -- work.txt"]);
    begin(&bench.engine, &conv, &action, Arc::new(Said(|_: &str, _: &str| -> Result<String, String> { panic!("nobody is asked") }))).unwrap();
    let run = ended(&bench).await;
    assert_eq!((run.state, run.candidates.len()), (State::Failed, 0));
    assert!(run.why.unwrap().contains("fails on the project as it is"));
}

#[test]
fn invalid_final_measurements_cannot_reuse_a_warmup_or_produce_infinite_spread() {
    for output in ["SCORE: 4\nscore: NaN", "SCORE: 7\nSCORE: ???\n3", "score: 1\nSCORE:", "SCORE: 1e500"] {
        assert_eq!(printed_score(output), None, "{output}");
    }
    assert_eq!(printed_score("SCORE: 7\nscore: 8.25 ms\nlog ended"), Some(8.25));
    assert_eq!(printed_score("first\n-4\n"), Some(-4.0));
    assert!(middle(vec![-f64::MAX, 1.0, f64::MAX]).is_none());
    assert!(middle(vec![f64::NAN]).is_none());
    assert!(middle(vec![]).is_none());
}
