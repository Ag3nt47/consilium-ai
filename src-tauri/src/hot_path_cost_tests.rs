//! What the paths that run all the time cost, as p50, p95 and p99. A measurement, run by hand
//! before and after a change, on a quiet computer:
//!
//!   cargo test --release --lib hot_path_cost -- --ignored --nocapture --test-threads=1

use crate::{engine::Engine, store::{now_ms, Event}};
use std::{hint::black_box, path::PathBuf, sync::Arc, time::{Duration, Instant}};

struct Quiet;
impl crate::engine::Ui for Quiet {
    fn event(&self, _e: &Event) {}
    fn turn(&self, _t: crate::engine::TurnState) {}
    fn activity(&self, _a: &crate::engine::AgentActivity) {}
}

struct Bench(PathBuf, Engine);
impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn bench() -> Bench {
    let dir = std::env::temp_dir().join(format!("consilium-hot-path-{}", uuid::Uuid::new_v4()));
    let engine = Engine::open(&dir, Arc::new(Quiet), Box::new(|_| {})).unwrap();
    Bench(dir, engine)
}

/// Runs `work` a few times unmeasured, then `count` times, and prints what each run took.
fn measure<T>(name: &str, count: usize, mut work: impl FnMut() -> T) {
    for _ in 0..3 { black_box(work()); }
    let whole = Instant::now();
    let mut times: Vec<Duration> = (0..count).map(|_| { let started = Instant::now(); black_box(work()); started.elapsed() }).collect();
    let whole = whole.elapsed();
    times.sort();
    let at = |share: f64| times[((count as f64 * share).ceil() as usize).clamp(1, count) - 1].as_secs_f64() * 1e3;
    println!("{name:<58} p50 {:>9.3} ms  p95 {:>9.3} ms  p99 {:>9.3} ms  {:>9.1}/s", at(0.50), at(0.95), at(0.99), count as f64 / whole.as_secs_f64());
}

/// Memory in use now and at its highest, in MB. Linux only.
fn memory(when: &str) {
    let Ok(status) = std::fs::read_to_string("/proc/self/status") else { return };
    let mb = |name: &str| status.lines().find_map(|line| line.strip_prefix(name)?.split_whitespace().next()?.parse::<f64>().ok()).unwrap_or(0.0) / 1024.0;
    println!("{when:<58} {:.0} MB now, {:.0} MB at most", mb("VmRSS:"), mb("VmHWM:"));
}

/// A chat with `count` messages, some with a command and its receipt. Each is saved the way the
/// app saves it.
fn fill(engine: &Engine, title: &str, count: usize) -> String {
    let conversation = engine.store.create(title).unwrap().id;
    let words = "A sentence about the work that was done here. ".repeat(12);
    for i in 0..count {
        let sender = ["human", "claude", "gpt"][i % 3];
        let text = if i % 30 == 1 { format!("Step {i}.\n```bash\nnpm run step-{i}\n```") } else { format!("Step {i}. {words}") };
        engine.store.append(&conversation, sender, "message", vec![], &text).unwrap();
    }
    conversation
}

#[test]
#[ignore = "a measurement, not a check: about a minute, and some tens of megabytes in the temp folder"]
fn hot_path_cost() {
    let bench = bench();
    let engine = &bench.1;
    memory("at the start");
    let long = fill(engine, "Long", 5_000);
    for i in 0..30 { fill(engine, &format!("Chat {i}"), 300); }
    let hour_ago = now_ms() - 3_600_000;

    measure("append one message to a 5,000-message chat", 300, || engine.store.append(&long, "claude", "message", vec![], "One more.").unwrap());
    measure("read a 5,000-message chat", 60, || engine.store.load(&long).unwrap());
    let events = engine.store.load(&long).unwrap();
    measure("write what a cloud AI is sent of it", 60, || crate::prompt::transcript(&events, "claude", false));
    measure("write what a local AI is sent of it", 60, || crate::prompt::transcript(&events, "claude", true));
    drop(events);
    measure("list 31 chats", 100, || engine.store.list());
    measure("what waits for the person, 31 chats, nothing new", 40, || crate::approvals::waiting(engine, now_ms()));
    measure("what waits, after a message in the long chat", 30, || {
        engine.store.append(&long, "claude", "message", vec![], "One more.").unwrap();
        crate::approvals::waiting(engine, now_ms())
    });
    measure("what happened while away, 31 chats", 20, || crate::catch_up::since(engine, hour_ago, now_ms()));
    measure("search every chat", 20, || crate::search::search(&engine.store, "step 4711"));

    let conversations = engine.store.dir().to_path_buf();
    let board = crate::tasks::Board {
        tasks: (1..=400).map(|id| crate::tasks::Task {
            id, title: format!("Task {id} of the measured board"), owner: Some("claude".into()), status: crate::tasks::Status::Todo,
            priority: Default::default(), effort: Default::default(), note: None, by: "human".into(), updated: now_ms(),
        }).collect(),
        next: 401,
    };
    crate::tasks::migrate(&conversations).unwrap();
    crate::tasks::replace(&conversations, &long, &board).unwrap();
    measure("read a board of 400 tasks", 100, || crate::tasks::load(&conversations, &long));
    let mut turn = 0usize;
    measure("change one task of 400", 100, || {
        turn += 1;
        let mut board = crate::tasks::load(&conversations, &long);
        board.tasks[turn % 400].title = format!("Changed {turn}");
        crate::tasks::replace(&conversations, &long, &board).unwrap()
    });
    memory("at the end");
}
