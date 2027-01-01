//! What opening a long conversation costs on this side of the window: `load_conversation` reads
//! and checks the whole log (`load_reconciled`) and sends every entry as one JSON text. Nothing
//! is checked here; it is the measurement behind the open row in `docs/UPGRADE_STATUS.md`.

use super::*;
use std::time::{Duration, Instant};

/// A conversation of long messages: 3 in 8 entries are AI messages of about 5.9 kB.
fn large_log(conversation: &str, count: u64) -> Vec<u8> {
    let paragraph = "The loop stops one page early because the count is rounded down before the remainder is added. ";
    let body = (0..60).map(|n| format!("{paragraph}{n}")).collect::<Vec<_>>().join("\n");
    let output = "test pager::last_page ... ok\n".repeat(40);
    let mut log = Vec::new();
    for n in 0..count {
        let agent = ["claude", "gpt", "gemini"][(n % 3) as usize];
        let (sender, kind, text) = match n % 8 {
            0 => ("human", "message", "Fix the pager so the last page is shown.".to_string()),
            3 => (agent, "seen", String::new()),
            4 => ("human", "message", format!("Command output:\n{output}")),
            6 => (CONSILIUM, "system", "Tasks: Claude took #1 Fix the pager; finished #2 Write the test. Progress: 3 of 7 done (43%).".to_string()),
            7 => (agent, "error", "Claude could not answer: the service did not respond".to_string()),
            _ => (agent, "message", body.clone()),
        };
        let event = Event {
            id: uuid::Uuid::new_v4().to_string(), seq: n + 1, ts: crate::store::now_ms(), conversation: conversation.into(),
            sender: sender.into(), kind: kind.into(), to: vec![], text, requests: vec![], add_ai: vec![], seen: vec![],
            usage: None, attachments: vec![], via: None, source_event: None, trigger: None, signal_group: None, harness: false, harness_scope: None,
        };
        serde_json::to_writer(&mut log, &event).unwrap();
        log.push(b'\n');
    }
    log
}

fn middle(mut times: Vec<Duration>) -> Duration {
    times.sort();
    times[times.len() / 2]
}

/// Run with
/// `cargo test --release --lib command_outcomes::open_cost_tests::the_cost_of_opening_a_conversation_on_a_large_sample -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement, not a check: it writes some tens of megabytes to the temp folder"]
fn the_cost_of_opening_a_conversation_on_a_large_sample() {
    for count in [5_000u64, 20_000] {
        let root = std::env::temp_dir().join(format!("consilium-open-cost-{}", uuid::Uuid::new_v4()));
        let store = Store::new(root.join("conversations")).unwrap();
        let conversation = store.create("Sample").unwrap().id;
        let log = large_log(&conversation, count);
        std::fs::write(store.log_file(&conversation).unwrap(), &log).unwrap();
        let receipts = root.join("run-started");
        let open = || load_reconciled(&store, &receipts, &conversation, |_, _| false, |_| Ok(())).unwrap();
        // What `load_conversation` does before it answers.
        let loaded = middle((0..7).map(|_| {
            let started = Instant::now();
            assert_eq!(open().len() as u64, count);
            started.elapsed()
        }).collect());
        // What sending the answer to the window starts with: every entry as JSON text.
        let events = open();
        let mut sent = 0;
        let written = middle((0..7).map(|_| {
            let started = Instant::now();
            sent = serde_json::to_string(&events).unwrap().len();
            started.elapsed()
        }).collect());
        // For comparison only, and not something the app does: the entries in the last 512 kB.
        let mut newest = 0;
        let tail = middle((0..7).map(|_| {
            let started = Instant::now();
            let (text, _) = store.raw_log_tail(&conversation, 512 * 1024).unwrap();
            newest = text.lines().filter_map(|line| serde_json::from_str::<Event>(line).ok()).count();
            started.elapsed()
        }).collect());
        println!(
            "{count} entries, {:.1} MB log: read and checked in {loaded:.1?}, written as {:.1} MB of JSON in {written:.1?}; \
             reading only the newest {newest} entries would take {tail:.2?}",
            log.len() as f64 / 1e6, sent as f64 / 1e6,
        );
        let _ = std::fs::remove_dir_all(root);
    }
}
