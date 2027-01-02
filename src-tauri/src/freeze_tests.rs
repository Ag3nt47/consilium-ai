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

#[test]
fn a_late_process_snapshot_adds_new_descendants_without_dropping_birth_guards() {
    let initial = vec![Process { pid: 10, born: "t10".into() }];
    let later = vec![
        Process { pid: 10, born: "t10".into() },
        Process { pid: 11, born: "t11".into() },
        // A reused PID is retained as a separate guarded record, not overwritten.
        Process { pid: 10, born: "new10".into() },
    ];

    let merged = merge_processes(initial, later);

    assert_eq!(merged.len(), 3);
    assert!(merged.contains(&Process { pid: 11, born: "t11".into() }));
    assert!(merged.contains(&Process { pid: 10, born: "t10".into() }));
    assert!(merged.contains(&Process { pid: 10, born: "new10".into() }));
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
    assert_ne!(processes()[&stray].1, chosen(&bench.engine.data, Some("freeze-kill"), None, None)[0].pid().unwrap(), "it is in another group");
    let id = chosen(&bench.engine.data, Some("freeze-kill"), None, None)[0].id;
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
    while chosen(&bench.engine.data, Some(&conversation), Some("claude"), None).is_empty() { assert!(Instant::now() < until); tokio::time::sleep(Duration::from_millis(10)).await; }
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
    while chosen(&bench.engine.data, None, None, None).is_empty() { assert!(Instant::now() < until); tokio::time::sleep(Duration::from_millis(10)).await; }
    act(&bench.engine, Some(&conversation), None, None, Action::Interrupt).await.unwrap();
    assert!(!stop.is_cancelled());
    let done = act(&bench.engine, None, None, None, Action::Interrupt).await.unwrap();
    assert_eq!((done.ended, stop.is_cancelled()), (1, true));
    work.await.unwrap();
}

/// Keep the run alive long enough to inspect exactly which cancellation token Restart reaches.
async fn waiting_run(engine: &Engine, chat: &str, agent: &'static str, what: What) -> (Arc<Run>, tokio::task::JoinHandle<()>) {
    let (ready, started) = tokio::sync::oneshot::channel();
    let (data, chat) = (engine.data.clone(), chat.to_owned());
    let task = tokio::spawn(async move {
        let wait = async move {
            let run = live_runs::current().unwrap();
            assert!(ready.send(run.clone()).is_ok());
            run.stop.cancelled().await;
        };
        match what {
            What::Beside => live_runs::beside(&data, &chat, agent, &tokio_util::sync::CancellationToken::new(), wait).await,
            What::Box => live_runs::command_box(&data, &chat, agent, wait).await,
            What::Turn => unreachable!(),
        }
    });
    (tokio::time::timeout(GONE, started).await.unwrap().unwrap(), task)
}

#[tokio::test(flavor = "multi_thread")]
async fn restart_ends_background_work_without_restarting_it() {
    let asked = Arc::new(AtomicUsize::new(0));
    let count = asked.clone();
    let (release, wait) = std::sync::mpsc::channel::<()>();
    let wait = std::sync::Mutex::new(wait);
    let bench = played(r#"{"members":["claude"]}"#, move |_, _| {
        if count.fetch_add(1, Ordering::SeqCst) == 0 {
            // The scripted host runs this on a blocking thread. Hold only the first answer.
            let _ = wait.lock().unwrap().recv_timeout(GONE);
            "cut off".into()
        } else {
            "asked again".into()
        }
    });
    let id = bench.engine.store.create("Freeze background").unwrap().id;
    let (side, work) = waiting_run(&bench.engine, &id, "claude", What::Beside).await;
    bench.engine.send(&id, "Go", vec!["claude".into()], 1).unwrap();
    let until = Instant::now() + GONE;
    while asked.load(Ordering::SeqCst) == 0 {
        assert!(Instant::now() < until);
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let done = act(&bench.engine, Some(&id), Some("claude"), None, Action::Restart).await.unwrap();
    release.send(()).unwrap();
    assert_eq!((done.ended, done.asked_again), (2, 1));
    assert!(side.stop.is_cancelled() && side.ended());
    tokio::time::timeout(GONE, work).await.unwrap().unwrap();
    bench.until(|events| events.iter().any(|event| event.text == "asked again")).await;
    bench.idle(&id).await;
    assert_eq!(asked.load(Ordering::SeqCst), 2);
    assert!(!bench.texts(&id).iter().any(|text| text == "cut off"));
}

#[tokio::test(flavor = "multi_thread")]
async fn restart_leaves_boxes_and_unrelated_work_alone_and_never_asks_for_a_background_run() {
    let bench = played(r#"{"members":["claude"]}"#, |_, _| "unexpected".into());
    let engine = &bench.engine;
    let id = engine.store.create("Here").unwrap().id;
    let other = engine.store.create("Elsewhere").unwrap().id;
    let selected = waiting_run(engine, &id, "claude", What::Beside).await;
    let peer = waiting_run(engine, &id, "gpt", What::Beside).await;
    let command = waiting_run(engine, &id, "claude", What::Box).await;
    let separate = waiting_run(engine, &other, "claude", What::Beside).await;
    let loose = waiting_run(engine, "", "claude", What::Beside).await;

    let done = act(engine, Some(&id), Some("claude"), None, Action::Interrupt).await.unwrap();
    assert_eq!(done.ended, 0, "a single AI's Interrupt still targets only its answer");
    let done = act(engine, Some(&id), Some("claude"), None, Action::Restart).await.unwrap();
    assert_eq!((done.ended, done.asked_again), (1, 0));
    assert!(selected.0.ended() && !peer.0.stop.is_cancelled());
    let done = act(engine, Some(&id), None, None, Action::Restart).await.unwrap();
    assert_eq!((done.ended, done.asked_again), (1, 0));
    assert!(peer.0.ended());
    assert!(bench.texts(&id).is_empty());
    for (run, task) in [command, separate, loose] {
        assert!(!run.stop.is_cancelled());
        run.stop.cancel();
        task.await.unwrap();
    }
    selected.1.await.unwrap();
    peer.1.await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_switched_off_ai_can_be_started_again_without_an_active_turn() {
    let bench = played(r#"{"members":["claude"]}"#, |_, _| "back".into());
    let engine = &bench.engine;
    let id = engine.store.create("Start again").unwrap().id;
    let stale = act(engine, Some(&id), Some("claude"), None, Action::Restart).await.unwrap();
    assert_eq!((stale.ended, stale.asked_again), (0, 0));
    engine.set_ai_on(&id, "claude", false).unwrap();
    let started = act(engine, Some(&id), Some("claude"), None, Action::Restart).await.unwrap();
    assert_eq!((started.ended, started.asked_again), (0, 1));
    assert!(!crate::switched::is_chat_off(engine.store.dir(), &id, "claude"));
    bench.until(|events| events.iter().any(|event| event.text == "back")).await;
    bench.idle(&id).await;
}
