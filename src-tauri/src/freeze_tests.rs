use super::*;
use crate::test_support::played;
use std::sync::atomic::{AtomicUsize, Ordering};

fn all(rows: &[(u32, u32, u32)]) -> HashMap<u32, (u32, u32, String)> {
    rows.iter().map(|(pid, parent, group)| (*pid, (*parent, *group, format!("t{pid}")))).collect()
}

#[test]
fn a_family_is_the_group_and_everything_started_by_it() {
    let rows = all(&[(10, 1, 10), (11, 10, 10), (12, 11, 12), (13, 12, 12), (20, 1, 20), (21, 20, 20)]);
    let mut pids: Vec<u32> = family(10, &rows).iter().map(|one| one.pid).collect();
    pids.sort_unstable();
    assert_eq!(pids, [10, 11, 12, 13], "a program that left the group is found by its parent");
    assert!(family(99, &rows).is_empty());
}

/// A program that left its process group outlives an ordinary stop. A kill finds it.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_kill_ends_a_program_that_had_left_its_group() {
    let bench = crate::test_support::temp_engine("");
    let data = bench.engine.data.clone();
    // `set -m` gives the job a group of its own, and it does not listen to a polite end.
    let code = "set -m\nbash -c 'trap \"\" TERM HUP; echo $$ > stray; while true; do sleep 1; done' &\nwait\n";
    let block = crate::runcmd::Block { lang: "bash".into(), closed: true, code: code.into() };
    let work = tokio::spawn({
        let data = data.clone();
        async move { live_runs::command_box(&data, "freeze-kill", "gpt", async { crate::runcmd::run(&block, &data, &data.join("run")).await }).await }
    });
    let until = Instant::now() + Duration::from_secs(30);
    let stray: u32 = loop {
        if let Some(pid) = std::fs::read_to_string(data.join("stray")).ok().and_then(|text| text.trim().parse().ok()) { break pid; }
        assert!(Instant::now() < until);
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert_ne!(processes()[&stray].1, chosen(&bench.engine.data, Some("freeze-kill"), None, None, false)[0].pid().unwrap(), "it is in another group");
    let id = chosen(&bench.engine.data, Some("freeze-kill"), None, None, false)[0].id;
    let done = act(&bench.engine, None, None, Some(id), Action::Kill).await.unwrap();
    assert_eq!(done.ended, 1);
    assert!(done.forced >= 1, "{done:?}");
    tokio::time::timeout(Duration::from_secs(20), work).await.unwrap().unwrap().unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(processes().get(&stray).is_none_or(|row| row.0 == 1 && answer("ps", &["-o", "stat=", "-p", &stray.to_string()]).is_none_or(|state| state.trim().starts_with('Z'))), "the stray program is gone");
}

/// Interrupt, kill and restart in real turns with made-up AIs, one of which never ends by itself.
#[tokio::test(flavor = "multi_thread")]
async fn one_ai_is_ended_and_asked_again() {
    // Several times: the restart falls at another moment of the turn's end each time.
    for _ in 0..12 { ended_and_asked_again().await; }
}

async fn ended_and_asked_again() {
    let asked = AtomicUsize::new(0);
    let bench = played(r#"{"members":["claude"]}"#, move |_, events| {
        let first = asked.fetch_add(1, Ordering::SeqCst) == 0;
        if first { std::thread::sleep(Duration::from_millis(1500)); }
        if events.iter().any(|event| event.text.starts_with("Restarted")) { "again".into() } else { "too late".into() }
    });
    let conversation = bench.engine.store.create("Freeze").unwrap().id;
    bench.engine.send(&conversation, "Go", vec!["claude".into()], 1).unwrap();
    let until = Instant::now() + Duration::from_secs(20);
    while chosen(&bench.engine.data, Some(&conversation), Some("claude"), None, false).is_empty() { assert!(Instant::now() < until); tokio::time::sleep(Duration::from_millis(10)).await; }
    let done = act(&bench.engine, Some(&conversation), Some("claude"), None, Action::Restart).await.unwrap();
    assert_eq!((done.ended, done.asked_again), (1, 1));
    bench.until(|events| events.iter().any(|event| event.text == "again")).await;
    bench.idle(&conversation).await;
    assert!(!bench.texts(&conversation).iter().any(|text| text == "too late"), "the answer that was cut off is not posted");

    act(&bench.engine, Some(&conversation), Some("claude"), None, Action::Kill).await.unwrap();
    assert_eq!(crate::switched::off(bench.engine.store.dir(), &conversation), ["claude"]);
    act(&bench.engine, Some(&conversation), None, None, Action::Kill).await.unwrap();
    assert!(bench.engine.held(&conversation), "all of them stay stopped until the person goes on");
    assert!(act(&bench.engine, Some(&conversation), None, Some(1), Action::Restart).await.is_err(), "a box runs once");
}

/// Restart stops same-conversation background work but asks the interrupted turn again only once.
#[tokio::test(flavor = "multi_thread")]
async fn restart_ends_background_work_without_restarting_it() {
    let asked = AtomicUsize::new(0);
    let bench = played(r#"{"members":["claude"]}"#, move |_, _| {
        asked.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(1_500));
        "answer".into()
    });
    let conversation = bench.engine.store.create("Freeze background").unwrap().id;
    let stop = tokio_util::sync::CancellationToken::new();
    let work = tokio::spawn({
        let data = bench.engine.data.clone();
        let conversation = conversation.clone();
        let stop = stop.clone();
        async move { live_runs::beside(&data, &conversation, "claude", &stop, stop.cancelled()).await }
    });
    bench.engine.send(&conversation, "Go", vec!["claude".into()], 1).unwrap();
    let until = Instant::now() + Duration::from_secs(20);
    while chosen(&bench.engine.data, Some(&conversation), Some("claude"), None, true).len() < 2 {
        assert!(Instant::now() < until);
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    let done = act(&bench.engine, Some(&conversation), Some("claude"), None, Action::Restart).await.unwrap();
    assert_eq!((done.ended, done.asked_again), (2, 1));
    assert!(stop.is_cancelled(), "Restart must cancel the background run");
    tokio::time::timeout(Duration::from_secs(5), work).await.unwrap().unwrap();
    assert_eq!(asked.load(Ordering::SeqCst), 2, "only the interrupted turn is re-asked");
    bench.until(|events| events.iter().any(|event| event.text == "answer")).await;
    assert!(chosen(&bench.engine.data, Some(&conversation), Some("claude"), None, true).iter().all(|run| run.what != What::Beside));
}

/// A measurement or a vote asks an AI for no conversation. "Everywhere" ends it, and one
/// conversation's own stop does not.
#[tokio::test(flavor = "multi_thread")]
async fn work_of_no_conversation_is_ended_with_everything() {
    let bench = crate::test_support::temp_engine("");
    let conversation = bench.engine.store.create("Here").unwrap().id;
    let stop = tokio_util::sync::CancellationToken::new();
    let work = tokio::spawn({
        let (data, stop) = (bench.engine.data.clone(), stop.clone());
        async move { live_runs::beside(&data, "", "gpt", &stop, stop.cancelled()).await }
    });
    let until = Instant::now() + Duration::from_secs(20);
    while chosen(&bench.engine.data, None, None, None, false).is_empty() { assert!(Instant::now() < until); tokio::time::sleep(Duration::from_millis(10)).await; }
    act(&bench.engine, Some(&conversation), None, None, Action::Interrupt).await.unwrap();
    assert!(!stop.is_cancelled());
    let done = act(&bench.engine, None, None, None, Action::Interrupt).await.unwrap();
    assert_eq!((done.ended, stop.is_cancelled()), (1, true));
    work.await.unwrap();
}
