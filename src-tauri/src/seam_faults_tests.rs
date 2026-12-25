//! One test for each fault found where Consilium meets a file, a program or a server
//! (docs/MAINTENANCE_0.4.2.md; the numbers are the ones used there). Each failed before its fix.

use crate::store::Store;
use serde_json::json;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("consilium-seam-{name}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn add_bytes(path: &Path, bytes: &[u8]) {
    std::fs::OpenOptions::new().append(true).open(path).unwrap().write_all(bytes).unwrap();
}

fn texts(store: &Store, id: &str) -> Vec<String> {
    store.load(id).unwrap().into_iter().map(|event| event.text).collect()
}

/// S1: the app died while saving a message, once between letters and once inside one.
#[test]
fn s1_a_message_saved_after_a_torn_one_is_kept_and_hides_nothing() {
    for torn in [&b"{\"id\":\"half-writ"[..], &b"{\"id\":\"x\",\"text\":\"\xf0\x9f"[..]] {
        let dir = temp("log");
        let store = Store::new(dir.clone()).unwrap();
        let id = store.create("x").unwrap().id;
        store.append(&id, "human", "message", vec![], "before").unwrap();
        add_bytes(&dir.join(format!("{id}.jsonl")), torn);
        assert_eq!(texts(&store, &id), ["before"], "a torn line hides nothing that was saved whole");
        store.append(&id, "human", "message", vec![], "after 🙂").unwrap();
        assert_eq!(texts(&store, &id), ["before", "after 🙂"]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

/// S1, for a log an older version already left with a joined, unreadable line in the middle.
#[test]
fn s1_a_line_damaged_long_ago_costs_only_itself() {
    let dir = temp("old-log");
    let store = Store::new(dir.clone()).unwrap();
    let id = store.create("x").unwrap().id;
    store.append(&id, "human", "message", vec![], "before").unwrap();
    add_bytes(&dir.join(format!("{id}.jsonl")), b"{\"text\":\"\xf0\x9f{\"id\":\"joined\"}\n");
    store.append(&id, "human", "message", vec![], "after").unwrap();
    assert_eq!(texts(&store, &id), ["before", "after"]);
    std::fs::remove_dir_all(dir).unwrap();
}

/// S2: the app died while noting a packet from a linked computer.
#[test]
fn s2_a_torn_ledger_line_does_not_stop_a_linked_computer() {
    use crate::peer_protocol::{PacketKind, PeerPacket, ReplayDisposition, ReplayLedger};
    let dir = temp("ledger");
    let path = dir.join("seen.jsonl");
    let packet = |seq| PeerPacket::signed("mac-host", 1_800_000_000_000, PacketKind::Chat, seq, json!({"text": "hello"}), &[7u8; 32]).unwrap();
    let (first, second) = (packet(1), packet(2));
    let ledger = ReplayLedger::with_capacity(path.clone(), 32);
    ledger.begin(&first).unwrap();
    assert!(ledger.commit(&first).unwrap());
    add_bytes(&path, b"{\"id\":\"half");
    let reopened = ReplayLedger::with_capacity(path.clone(), 32);
    assert_eq!(reopened.begin(&second).unwrap(), ReplayDisposition::New);
    assert!(reopened.commit(&second).unwrap());
    let again = ReplayLedger::with_capacity(path, 32);
    assert_eq!(again.begin(&first).unwrap(), ReplayDisposition::Duplicate, "what was noted before still counts");
    assert_eq!(again.begin(&second).unwrap(), ReplayDisposition::Duplicate);
    std::fs::remove_dir_all(dir).unwrap();
}

/// S4: settings that cannot be read, and settings from a newer version, survive a change.
#[test]
fn s4_unreadable_settings_are_never_replaced_by_defaults() {
    for saved in ["{\"members\":[\"gpt\",", r#"{"members":["gpt"],"default_access":"a-later-kind"}"#] {
        let dir = temp("council");
        let path = dir.join("council.json");
        std::fs::write(&path, saved).unwrap();
        let config = crate::config::Config::load(path.clone());
        let _ = config.join_local_models(&["grok".into()]);
        let _ = config.set_member("claude", false);
        let kept = std::fs::read_dir(&dir).unwrap().flatten()
            .any(|file| std::fs::read(file.path()).is_ok_and(|bytes| bytes == saved.as_bytes()));
        assert!(kept, "the settings as they were are still on the disk");
        std::fs::remove_dir_all(dir).unwrap();
    }
}

/// S5: a passing read error must not make this computer a stranger to the ones it is paired with.
#[test]
fn s5_an_unreadable_link_file_is_an_error_not_a_new_identity() {
    let dir = temp("link");
    std::fs::create_dir_all(dir.join("link.json")).unwrap();
    let opened = crate::link::Link::open(&dir, 0, std::sync::Arc::new(|_| Ok(())));
    assert!(opened.is_err());
    assert!(dir.join("link.json").is_dir(), "and nothing was put in its place");
    std::fs::remove_dir_all(dir).unwrap();
}

/// S8: a memory file the person saved in another encoding, as Windows PowerShell's `>>` does.
#[test]
fn s8_a_memory_file_in_another_encoding_is_left_alone() {
    let utf16: Vec<u8> = [0xff, 0xfe].into_iter().chain("# Mine\n".encode_utf16().flat_map(u16::to_le_bytes)).collect();
    let dir = temp("memory");
    let path = dir.join("memory.md");
    std::fs::write(&path, &utf16).unwrap();
    assert!(crate::memory::Memory::new(path.clone()).remember("claude", "2026-12-25", &["a fact".into()]).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), utf16);

    let entry = |text: &str| [crate::memory_bank::Entry { kind: crate::memory_bank::Kind::Now, text: text.into() }];
    let before = files(&dir);
    crate::memory_bank::record(&dir, &entry("first"), "claude", "2026-12-25");
    let made = files(&dir).into_iter().find(|file| !before.contains(file)).expect("a memory file was made");
    std::fs::write(&made, &utf16).unwrap();
    let notes = crate::memory_bank::record(&dir, &entry("second"), "claude", "2026-12-25");
    assert_eq!(std::fs::read(&made).unwrap(), utf16);
    assert!(notes.iter().any(|note| note.contains("was not updated")), "{notes:?}");
    std::fs::remove_dir_all(dir).unwrap();
}

fn files(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).unwrap().flatten().map(|entry| entry.path())
        .flat_map(|path| if path.is_dir() { files(&path) } else { vec![path] }).collect()
}

/// S9: an unreadable list of deleted messages is not an empty one.
#[test]
fn s9_deleting_a_message_never_brings_back_another() {
    let dir = temp("retracted");
    let store = Store::new(dir.clone()).unwrap();
    let id = store.create("x").unwrap().id;
    let sent: Vec<_> = ["one", "two"].iter().map(|text| store.append(&id, "human", "message", vec![], text).unwrap()).collect();
    store.retract(&id, &sent[0].id).unwrap();
    let list = dir.join(format!("{id}.retracted.json"));
    std::fs::write(&list, b"[\"half").unwrap();
    assert!(store.retract(&id, &sent[1].id).is_err());
    assert_eq!(std::fs::read(&list).unwrap(), b"[\"half");
    std::fs::remove_dir_all(dir).unwrap();
}

/// S11: the AIs a person stopped, when the list of them cannot be read. Another can still be
/// stopped, and the old list is not lost.
#[test]
fn s11_an_unreadable_list_of_stopped_ais_is_kept() {
    let dir = temp("switched");
    let path = dir.join("switched-off.json");
    std::fs::write(&path, b"{\"chat\":[\"gpt\"").unwrap();
    assert_eq!(crate::switched::set(&dir, "chat", "claude", false).unwrap(), ["claude"]);
    assert_eq!(std::fs::read(dir.join("switched-off.json.unreadable")).unwrap(), b"{\"chat\":[\"gpt\"");
    std::fs::remove_dir_all(dir).unwrap();
}

/// S4: settings that cannot be read for a moment. Nothing replaces them, and they are back after.
#[test]
fn s4_busy_settings_are_not_replaced() {
    let dir = temp("busy-settings");
    let path = dir.join("council.json");
    std::fs::write(&path, br#"{"members":["gpt"],"default_access":"own"}"#).unwrap();
    let config = crate::config::Config::load(path.clone());
    let held = dir.join("held");
    std::fs::rename(&path, &held).unwrap();
    std::fs::create_dir(&path).unwrap(); // cannot be read as a file on any system
    assert!(config.set_default_access(crate::config::Access::Chat).is_err());
    assert_eq!(config.get().default_access, crate::config::Access::Own, "goes on with what it last read");
    std::fs::remove_dir(&path).unwrap();
    std::fs::rename(&held, &path).unwrap();
    assert_eq!(config.get().default_access, crate::config::Access::Own);
    std::fs::remove_dir_all(dir).unwrap();
}

/// S3: which conversation belongs to which is not started anew, and nothing is filed twice.
#[test]
fn s3_unreadable_mirrors_pause_sync_and_are_kept() {
    let dir = temp("mirrors");
    let path = dir.join("mirrors.json");
    std::fs::write(&path, b"{\"map\":{\"node/").unwrap();
    let sync = crate::peer_sync::Sync::new(std::sync::Arc::new(Store::new(dir.join("chats")).unwrap()), &dir);
    let packet = crate::peer_protocol::PeerPacket::signed("mac-host", 1_800_000_000_000, crate::peer_protocol::PacketKind::Chat, 1, json!({"text": "hello"}), &[7u8; 32]).unwrap();
    let refused = sync.file(&packet, "Mac").unwrap_err();
    assert!(refused.contains("paused"), "{refused}");
    assert_eq!(std::fs::read(&path).unwrap(), b"{\"map\":{\"node/");
    std::fs::remove_dir_all(dir).unwrap();
}

/// S14: a board that cannot be read is not a board without tasks.
#[test]
fn s14_an_unreadable_board_is_an_error_where_it_decides() {
    let dir = temp("board");
    let store = Store::new(dir.clone()).unwrap();
    crate::tasks::load(store.dir(), "");
    let made = files(&dir);
    for file in made.iter().filter(|file| file.extension().is_some_and(|kind| kind == "json")) {
        std::fs::write(file, b"{\"tasks\":[{\"id\"").unwrap();
    }
    std::fs::write(crate::tasks::path(store.dir(), ""), b"{\"tasks\":[{\"id\"").unwrap();
    assert!(crate::tasks::load_checked(store.dir()).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
async fn box_run(code: &str, limit: Duration) -> (Result<crate::runcmd::Outcome, String>, Duration) {
    let dir = temp("box");
    let block = crate::runcmd::fenced_blocks(&format!("```bash\n{code}\n```")).remove(0);
    let started = Instant::now();
    let outcome = crate::runcmd::run_bounded(&block, &dir, &dir.join("scratch"), limit, &tokio_util::sync::CancellationToken::new()).await;
    let _ = std::fs::remove_dir_all(dir);
    (outcome, started.elapsed())
}

/// N3: a command that leaves a program running has itself finished.
#[cfg(unix)]
#[tokio::test]
async fn n3_a_background_program_does_not_hold_up_its_command() {
    let (outcome, took) = box_run("sleep 20 &\necho started", Duration::from_secs(12)).await;
    let outcome = outcome.unwrap();
    assert!(!outcome.timed_out, "took {took:?}");
    assert_eq!((outcome.code, outcome.output.as_str()), (Some(0), "started"));
}

/// N3: what a command printed before its time ran out is not thrown away.
#[cfg(unix)]
#[tokio::test]
async fn n3_a_command_out_of_time_still_shows_what_it_printed() {
    let (outcome, _) = box_run("echo first\nsleep 20", Duration::from_secs(2)).await;
    let outcome = outcome.unwrap();
    assert!(outcome.timed_out);
    assert!(outcome.output.contains("first"), "{:?}", outcome.output);
}

/// N1: the words of a real refused connection, not of an invented one; and a slow server is not
/// a stopped one.
#[tokio::test]
async fn n1_a_stopped_server_is_recognised_and_a_slow_one_is_not() {
    let ask = |port: u16, limit: Duration| async move {
        let agent = crate::customai::test_agent(serde_json::from_value(json!({
            "id": "local-seam", "name": "Seam", "base_url": format!("http://127.0.0.1:{port}/v1"), "model": "m", "local": true,
        })).unwrap());
        crate::apiagent::run_here("local-seam", "Seam", agent.provider.unwrap(), "s", "p", &tokio_util::sync::CancellationToken::new(), limit, Some(4096)).await.unwrap_err()
    };
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let refused = ask(closed, Duration::from_secs(5)).await;
    assert!(crate::apiagent::is_unreachable(&refused), "{refused}");
    let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let late = ask(silent.local_addr().unwrap().port(), Duration::from_millis(400)).await;
    assert!(!crate::apiagent::is_unreachable(&late), "{late}");
}
