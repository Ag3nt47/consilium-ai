use super::*;
use crate::test_support::temp;

#[test]
fn each_step_is_kept_once_and_only_after_the_one_before_it() {
    let mut all = Vec::new();
    // It began before anybody measured.
    assert!(!apply(&mut all, "1.0.1", Step::Staged, 5));
    assert!(apply(&mut all, "1.0.1", Step::Began, 10));
    assert!(!apply(&mut all, "1.0.1", Step::Installing, 11), "nothing stands ready yet");
    assert!(apply(&mut all, "1.0.1", Step::Loaded(700), 20) && apply(&mut all, "1.0.1", Step::Staged, 25));
    assert!(!apply(&mut all, "1.0.1", Step::Failed, 26), "it stands ready, so it did not fail");
    assert!(apply(&mut all, "1.0.1", Step::Installing, 30) && apply(&mut all, "1.0.1", Step::Installing, 90));
    assert!(apply(&mut all, "1.0.1", Step::Running, 100) && !apply(&mut all, "1.0.1", Step::Running, 500), "a reload of the page is no new start");
    let one = &all[0];
    assert_eq!((one.began, one.loaded, one.staged, one.installing, one.running, one.bytes), (Some(10), Some(20), Some(25), Some(90), Some(100), Some(700)));
    // Loaded again after a failure, it is counted by itself.
    assert!(apply(&mut all, "1.0.2", Step::Began, 1) && apply(&mut all, "1.0.2", Step::Failed, 2) && apply(&mut all, "1.0.2", Step::Began, 3));
    assert!(apply(&mut all, "1.0.2", Step::Loaded(1), 4));
    assert_eq!((all[1].failed, all[1].loaded, all[2].failed, all[2].loaded), (true, None, false, Some(4)));
}

#[test]
fn nothing_is_written_while_it_is_off() {
    let data = temp("release-times");
    note(&data.0, "v1.0.1", Step::Began);
    assert!(!data.0.join(FILE).exists());
    crate::features::set(&data.0, SWITCH, true).unwrap();
    note(&data.0, "v1.0.1", Step::Began);
    note(&data.0, "1.0.1", Step::Loaded(3));
    let kept: Vec<Update> = crate::saved::read_to_show(&data.0.join(FILE));
    assert_eq!((kept.len(), kept[0].version.as_str(), kept[0].bytes), (1, "1.0.1", Some(3)));
}

#[test]
fn a_time_of_github_is_read_and_a_run_that_built_nothing_is_passed_over() {
    assert_eq!(seconds("1970-01-01T00:00:00Z"), Some(0));
    assert_eq!(seconds("2024-02-29T12:00:01Z"), Some(1_709_208_001));
    assert_eq!((seconds("yesterday"), seconds("2024-02-29T12:00:01+01")), (None, None));
    let run = |ended: &str| json!({ "created": "2026-12-30T05:00:21Z", "ended": ended });
    assert!(took_minutes(&run("2026-12-30T06:38:52Z")) && !took_minutes(&run("2026-12-30T05:00:50Z")) && !took_minutes(&json!({})));
}
