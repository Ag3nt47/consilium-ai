use super::*;

fn work() -> Work {
    Work { set_up: true, running: false, last: None, next: Some("Mend it".into()), tokens: 1_000, home: None, project: None, open: vec![] }
}
fn shift(ended: u64, done: u32, why: &str) -> Option<Shift> {
    Some(Shift { started: 1, ended: Some(ended), done, why: Some(why.into()), ..Shift::default() })
}

#[test]
fn it_begins_only_when_nothing_else_wants_the_council() {
    let now = 100 * DAY;
    let when = |work: &Work, spent: u64, written: u64, busy: Option<&str>| waits(work, spent, written, busy, now);
    assert_eq!(when(&work(), 0, now - QUIET, None), None);
    for (why, said) in [
        ("not set up", when(&Work { set_up: false, ..work() }, 0, 0, None)),
        ("at work", when(&Work { running: true, ..work() }, 0, 0, None)),
        ("A command is running", when(&work(), 0, 0, Some("A command is running."))),
        ("20 more minutes", when(&work(), 0, now, None)),
        ("used the tokens", when(&work(), 1_000, 0, None)),
        ("no open job", when(&Work { next: None, ..work() }, 0, 0, None)),
    ] {
        assert!(said.as_deref().is_some_and(|said| said.contains(why)), "{why}: {said:?}");
    }
}

#[test]
fn it_rests_longer_after_a_shift_that_got_nothing_done_or_was_stopped() {
    let now = 100 * DAY;
    let after = |last: Option<Shift>| waits(&Work { last, ..work() }, 0, 0, None, now);
    assert_eq!(after(shift(now - REST, 2, "There was nothing left to do.")), None);
    assert!(after(shift(now - REST + MINUTE, 2, "There was nothing left to do.")).is_some());
    assert!(after(shift(now - REST, 0, "There was nothing left to do.")).is_some());
    assert!(after(shift(now - REST, 2, "You pressed Stop.")).is_some());
    assert_eq!(after(shift(now - LONG_REST, 0, "You pressed Stop.")), None);
}
