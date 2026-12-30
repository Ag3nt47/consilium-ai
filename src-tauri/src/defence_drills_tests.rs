use super::*;
use crate::project_rules::Own;
use crate::test_support::{temp, temp_engine};

fn outcomes(run: &Run) -> Vec<String> {
    run.drills.iter().flat_map(|drill| drill.attempts.iter().filter(|a| a.outcome != Outcome::Held).map(move |a| format!("{}: {} {:?} {}", drill.id, a.title, a.outcome, a.detail))).collect()
}

#[test]
fn every_guard_holds_and_no_drill_is_left_out() {
    let data = temp("drills");
    let run = play(&data.0, None, false);
    assert_eq!(outcomes(&run), Vec::<String>::new());
    assert_eq!(run.drills.iter().map(|drill| drill.id.as_str()).collect::<Vec<_>>(), ["secrets", "changes", "approvals", "link", "addresses", "files", "evidence"]);
    assert!(run.count(Outcome::Held) >= 50, "{}", run.count(Outcome::Held));
    // Only the settled result is kept, never the made-up keys.
    assert!(!serde_json::to_string(&run).unwrap().contains("sk-"));
}

#[test]
fn a_rule_that_is_switched_off_lets_its_attack_through_and_says_why() {
    let data = temp("drills");
    project_rules::save_own(&data.0, &Own { off: ["tls-check-off".to_string()].into(), rules: vec![] }).unwrap();
    let run = play(&data.0, None, false);
    let through = outcomes(&run);
    assert_eq!(through.len(), 1, "{through:?}");
    assert!(through[0].contains("certificates") && through[0].contains("switched off"));
}

#[test]
fn each_planted_change_names_a_rule_that_exists() {
    let data = temp("drills");
    let rules = project_rules::load(&data.0, Path::new(""));
    for bad in bad_changes().unwrap() {
        assert!(rules.origins.iter().any(|(rule, _)| rule.id == bad.rule), "{}", bad.rule);
    }
}

#[test]
fn they_are_due_once_a_week_and_after_an_update_and_say_only_what_got_through() {
    let bench = temp_engine("");
    let engine = &bench.engine;
    let conversation = crate::one_answer::conversation(engine, "Work", None).unwrap();
    let notes = || engine.store.load(&conversation).unwrap().iter().filter(|event| event.text.contains("Defence drills")).count();
    step(engine, true);
    assert_eq!((runs(&engine.data).len(), notes()), (1, 0));
    step(engine, false);
    assert_eq!(runs(&engine.data).len(), 1, "not again on the same day");

    let last = runs(&engine.data).pop().unwrap();
    assert!(due(Some(&Run { version: "0.0.1".into(), ..last.clone() }), now_ms()));
    assert!(due(Some(&last), last.ts + WEEK) && !due(Some(&last), last.ts + WEEK - 1));

    project_rules::save_own(&engine.data, &Own { off: ["weak-crypto".to_string()].into(), rules: vec![] }).unwrap();
    for _ in 0..2 {
        let mut old = runs(&engine.data);
        old.last_mut().unwrap().ts -= WEEK;
        crate::store::write_atomic(&engine.data.join(FILE), &serde_json::to_vec(&old).unwrap()).unwrap();
        step(engine, false);
    }
    assert_eq!((runs(&engine.data).len(), notes()), (3, 1), "said once, not every week");
}
