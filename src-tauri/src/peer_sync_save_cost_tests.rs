//! What `Sync::save` costs as `mirrors.json` grows. Filing one message from a linked computer saves
//! twice: the pending marker before the message is written to the conversation, and the filed
//! marker after. Each is a line in the journal (`mirror_journal`); a change to anything but the
//! journaled sets writes the whole file. Nothing is checked here; `docs/MIRROR_STORAGE.md` has the
//! figures.

use super::*;
use std::time::{Duration, Instant};

fn packet(node: &str, payload: Value) -> PeerPacket {
    PeerPacket {
        version: 1, id: uuid::Uuid::new_v4().to_string(), node_id: node.into(), timestamp_ms: 0,
        kind: PacketKind::Chat, seq: 0, payload, payload_sha256: String::new(), mac: String::new(),
    }
}

fn middle(mut times: Vec<Duration>) -> Duration {
    times.sort();
    times[times.len() / 2]
}

/// Bytes this process has asked the system to write so far. Linux only; elsewhere nothing.
fn written_so_far() -> Option<u64> {
    let io = std::fs::read_to_string("/proc/self/io").ok()?;
    io.lines().find_map(|line| line.strip_prefix("wchar: "))?.trim().parse().ok()
}

/// Run with
/// `cargo test --release --lib peer_sync::save_cost_tests::the_cost_of_saving_mirrors_on_a_large_sample -- --ignored --nocapture --test-threads=1`.
#[test]
#[ignore = "a measurement, not a check: it writes some hundreds of megabytes to the temp folder"]
fn the_cost_of_saving_mirrors_on_a_large_sample() {
    // A linked computer's id as the app makes them: 36 characters.
    let node = uuid::Uuid::new_v4().to_string();
    for messages in [5_000usize, 20_000, 100_000, 500_000] {
        let root = std::env::temp_dir().join(format!("peer-sync-save-cost-{}", uuid::Uuid::new_v4()));
        let (a_dir, b_dir) = (root.join("a"), root.join("b"));
        let a = Sync::new(Arc::new(Store::new(a_dir.join("c")).unwrap()), &a_dir);
        let b = Sync::new(Arc::new(Store::new(b_dir.join("c")).unwrap()), &b_dir);
        let conversation = a.store.create("Plans").unwrap().id;
        let say = |sender: &str, text: &str| {
            let event = a.store.append(&conversation, sender, "message", vec![], text).unwrap();
            packet(&node, a.outgoing(&event).expect("a message is shared"))
        };
        b.file(&say("human", "The first message makes the mirror."), "MacBook").unwrap().expect("filed");
        // What filing `messages` messages from linked computers leaves behind, as the first one
        // did: the packet's id and the message's own, in `filed`. The conversations they were in
        // and the computers they came from add nothing else that grows with each message.
        {
            let mut mirrors = b.mirrors.lock().unwrap();
            for _ in 1..messages {
                mirrors.filed.insert(uuid::Uuid::new_v4().to_string());
                mirrors.filed.insert(format!("ev:{node}/{}", uuid::Uuid::new_v4()));
            }
            b.save(&mirrors).unwrap();
        }
        assert!(b.fold_mirrors(Duration::ZERO));
        let size = std::fs::metadata(&b.path).unwrap().len();

        // A save with nothing changed: the whole state is still written out as text to compare.
        let unchanged = middle((0..7).map(|_| {
            let mirrors = b.mirrors.lock().unwrap();
            let started = Instant::now();
            b.save(&mirrors).unwrap();
            started.elapsed()
        }).collect());
        // A save after a new mirror was made: the whole file written and put in place.
        let checkpoint = middle((0..7).map(|n| {
            let mut mirrors = b.mirrors.lock().unwrap();
            mirrors.map.insert(format!("{node}/new-{n}"), format!("mirror-{n}"));
            let started = Instant::now();
            b.save(&mirrors).unwrap();
            started.elapsed()
        }).collect());
        // A save after one id was added: a line in the journal.
        let changed = middle((0..7).map(|_| {
            let mut mirrors = b.mirrors.lock().unwrap();
            mirrors.filed.insert(uuid::Uuid::new_v4().to_string());
            let started = Instant::now();
            b.save(&mirrors).unwrap();
            started.elapsed()
        }).collect());
        // One more message from the linked computer, through the real path.
        let mut rewrites = Vec::new();
        let filing = middle((0..7).map(|n| {
            let packet = say(if n % 2 == 0 { "claude" } else { "human" }, "One more message, of ordinary length, from the linked computer.");
            let before = written_so_far();
            let started = Instant::now();
            b.file(&packet, "MacBook").unwrap().expect("filed");
            let took = started.elapsed();
            if let (Some(before), Some(after)) = (before, written_so_far()) {
                rewrites.push((after - before) as f64 / size as f64);
            }
            took
        }).collect());
        let rewrites = if rewrites.is_empty() { "not counted on this system".to_string() } else {
            format!("{:.1}", rewrites.iter().sum::<f64>() / rewrites.len() as f64)
        };
        println!(
            "{messages} messages filed from linked computers: mirrors.json is {:.1} MB; a save with nothing changed {unchanged:.1?}, \
             with a new mirror {checkpoint:.1?}, with one id added {changed:.1?}; filing one more message {filing:.1?}, whole-file writes in it: {rewrites}",
            size as f64 / 1e6,
        );
        let _ = std::fs::remove_dir_all(root);
    }
}
