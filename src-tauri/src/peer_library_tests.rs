use super::*;
use crate::test_support::temp;
use std::sync::Arc;

fn hit(path: &str, text: &str, modified: u64) -> Passage {
    Passage { folder: "app".into(), path: path.into(), start: 1, end: 2, heading: String::new(), text: text.into(), modified, how: How::Words }
}

fn packet(node: &str, id: &str, kind: &str, text: &str) -> PeerPacket {
    PeerPacket {
        version: 1, id: id.into(), node_id: node.into(), timestamp_ms: crate::store::now_ms(), kind: PacketKind::Chat, seq: 0,
        payload: serde_json::json!({ "conversation": "", "title": "", "id": id, "sender": "system", "kind": kind, "to": [], "text": text }),
        payload_sha256: String::new(), mac: String::new(),
    }
}

#[test]
fn the_same_passage_on_two_computers_is_one_result_and_an_older_version_stands_beside_it() {
    let newer = "The installer is signed with the cobalt certificate before upload to the mirror.";
    let older = "The installer is signed with the cobalt certificate before upload.";
    let merged = merge(vec![
        (String::new(), vec![hit("docs/a.md", "same  text here", 5), hit("docs/release.md", older, 10)]),
        ("Laptop".into(), vec![hit("notes/copy.md", "same text\r\nhere", 6), hit("docs/release.md", newer, 20), hit("docs/other.md", "only on the laptop", 1)]),
        ("Desk".into(), vec![hit("old/release.md", older, 9)]),
    ], 10);
    assert_eq!(merged.len(), 3, "{merged:#?}");
    assert_eq!((merged[0].place.computer.as_str(), merged[0].also[0].path.as_str()), ("", "notes/copy.md"));
    let release = merged.iter().find(|one| one.place.path == "docs/release.md").unwrap();
    assert_eq!((release.place.computer.as_str(), release.text.as_str()), ("Laptop", newer), "the newer one is shown");
    let mut old: Vec<&str> = release.older.iter().map(|place| place.computer.as_str()).collect();
    old.sort_unstable();
    assert_eq!(old, ["", "Desk"]);
    // The older text again, once the newer one is shown, is an older version and not the same text.
    let late = merge(vec![("a".into(), vec![hit("r.md", older, 1)]), ("b".into(), vec![hit("r.md", newer, 9)]), ("c".into(), vec![hit("r.md", older, 1)])], 9);
    assert_eq!((late.len(), late[0].text.as_str(), late[0].also.len(), late[0].older.len()), (1, newer, 0, 2), "{late:#?}");
    // Two files with the same name and nothing else in common are two results.
    assert_eq!(merge(vec![("a".into(), vec![hit("README.md", "about apples and pears in autumn", 1)]), ("b".into(), vec![hit("README.md", "about engines and their many parts", 2)])], 9).len(), 2);
}

#[test]
fn similar_passages_stay_separate_when_times_are_equal_or_unknown() {
    let first = "The cobalt installer must be signed before upload.";
    let second = "The cobalt installer must be signed after upload.";
    for (here, there) in [(7, 7), (0, 7), (7, 0), (0, 0)] {
        let found = merge(vec![
            (String::new(), vec![hit("release.md", first, here)]),
            ("Laptop".into(), vec![hit("release.md", second, there)]),
        ], 10);
        assert_eq!(found.iter().map(|one| one.text.as_str()).collect::<Vec<_>>(), [first, second]);
        assert!(found.iter().all(|one| one.older.is_empty() && one.also.is_empty()));
    }
}

#[test]
fn every_copy_must_support_the_order_before_a_passage_is_hidden() {
    let first = "The cobalt installer must be signed before upload.";
    let second = "The cobalt installer must be signed after upload.";
    for copy_time in [0, 10, 15] {
        let copy = ("Desk".into(), vec![hit("release.md", first, copy_time)]);
        let other = ("Laptop".into(), vec![hit("release.md", second, 10)]);
        for peers in [[copy.clone(), other.clone()], [other, copy]] {
            let mut answers = vec![(String::new(), vec![hit("release.md", first, 5)])];
            answers.extend(peers);
            let found = merge(answers, 10);
            assert_eq!(found.len(), 2, "{found:#?}");
            assert_eq!(found[0].also[0].computer, "Desk");
            assert_eq!(found[1].text, second);
            assert!(found.iter().all(|one| one.older.is_empty()));
        }
    }
}

#[test]
fn ordered_versions_keep_all_locations_before_the_result_limit_is_applied() {
    let early = "The cobalt installer must be signed before upload.";
    let middle = "The cobalt installer must be signed after upload.";
    let latest = "The cobalt installer must be signed during upload.";
    let found = merge(vec![
        (String::new(), vec![hit("release.md", early, 1)]),
        ("Desk".into(), vec![hit("release.md", middle, 3)]),
        ("Laptop".into(), vec![hit("release.md", latest, 5)]),
        ("Backup".into(), vec![hit("release.md", early, 2)]),
        ("Tablet".into(), vec![hit("release.md", latest, 4)]),
        ("Other".into(), vec![hit("news.md", "Different topic", 6)]),
    ], 1);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].text, latest);
    assert_eq!(found[0].place.computer, "Laptop");
    assert_eq!(found[0].also.iter().map(|p| p.modified).collect::<Vec<_>>(), [4]);
    let mut older = found[0].older.iter().map(|p| p.modified).collect::<Vec<_>>();
    older.sort_unstable();
    assert_eq!(older, [1, 2, 3]);
}

#[test]
fn two_copies_of_a_folder_are_compared_file_by_file() {
    let entry = |path: &str, print: &str, modified| Entry { path: path.into(), print: print.into(), modified };
    let found = compared(
        vec![entry("a", "1", 1), entry("b", "1", 9), entry("c", "1", 1), entry("mine", "1", 1)],
        vec![entry("a", "1", 7), entry("b", "2", 3), entry("c", "3", 5), entry("yours", "1", 1)],
    );
    assert_eq!((found.same, found.differ, found.only_here, found.only_there), (1, 2, 1, 1));
    assert_eq!(found.changed, [Changed { path: "b".into(), newer_here: Some(true) }, Changed { path: "c".into(), newer_here: Some(false) }]);
    assert_eq!((found.here, found.there), (vec!["mine".to_string()], vec!["yours".to_string()]));
}

#[test]
fn different_files_with_equal_or_missing_times_have_no_known_order() {
    let entry = |print: &str, modified| Entry { path: "a".into(), print: print.into(), modified };
    for (here, there) in [(1, 1), (0, 9), (9, 0)] {
        let found = compared(vec![entry("1", here)], vec![entry("2", there)]);
        assert_eq!(found.differ, 1);
        assert_eq!(found.changed[0].newer_here, None);
    }
}

#[test]
fn a_comparison_rejects_ambiguous_or_truncated_inventory_entries() {
    let good = Entry { path: "docs/guide.md".into(), print: "0123456789abcdef".into(), modified: 0 };
    assert!(valid_inventory(std::slice::from_ref(&good)));
    assert!(!valid_inventory(&[good.clone(), good.clone()]));
    assert!(!valid_inventory(&[Entry { print: "0123456789abcdef0".into(), ..good.clone() }]));
    assert!(!valid_inventory(&[Entry { print: "z".repeat(16), ..good.clone() }]));
    for path in [String::new(), "a\nb".into(), "a".repeat(401)] {
        assert!(!valid_inventory(&[Entry { path, ..good.clone() }]));
    }
    let oversized = (0..=MAX_ENTRIES).map(|i| Entry { path: i.to_string(), ..good.clone() }).collect::<Vec<_>>();
    assert!(valid_inventory(&oversized[..MAX_ENTRIES]));
    assert!(!valid_inventory(&oversized));
}

#[test]
fn compare_copies_keeps_exact_keys_or_refuses_the_folder_menu() {
    let receive = |folders: Vec<String>| bounded(Response { folders, ..Response::default() });
    let prefix = "a".repeat(120);
    let names = vec![prefix.clone(), "two  spaces".into(), "列".repeat(120)];
    assert_eq!(receive(names.clone()).into_folders().unwrap(), names);
    for folders in [
        vec![prefix.clone(), format!("{prefix}b")],
        vec!["one".into(), "on\u{202e}e".into()],
        vec!["a\nb".into()],
        vec![" ".into()],
        vec!["same".into(), "same".into()],
        vec!["my folder".into(), "my  folder".into()],
        (0..=MAX_FOLDERS).map(|n| n.to_string()).collect(),
    ] {
        let reply = receive(folders);
        assert!(reply.error.is_none(), "a search can still use its own results");
        assert_eq!(reply.into_folders().unwrap_err(), FOLDER_ERROR);
    }
}

#[tokio::test]
async fn a_shortened_folder_key_cannot_select_a_different_shared_folder() {
    let bench = crate::test_support::temp_engine("");
    let data = &bench.engine.data;
    crate::features::set(data, SWITCH, true).unwrap();
    let root = temp("folder-keys");
    let short = root.0.join("my folder");
    let other = root.0.join("my  folder");
    std::fs::create_dir(&short).unwrap();
    std::fs::create_dir(&other).unwrap();
    std::fs::write(data.join("library.json"), serde_json::json!({ "shared": [short, other] }).to_string()).unwrap();
    for wanted in [Wanted::Folders, Wanted::Files { folder: "my folder".into() }] {
        let response = answer(data, Request { request_id: "q".into(), asked_at_ms: 0, wanted }).await;
        assert_eq!(response.error.as_deref(), Some(FOLDER_ERROR));
        assert!(response.files.is_none() && response.folders.is_empty());
    }
}

#[test]
fn a_missing_inventory_is_not_an_empty_folder() {
    let received = |text: &str| bounded(serde_json::from_str::<Response>(text).unwrap());
    let folders = received(r#"{"request_id":"q","folders":["notes"]}"#);
    assert_eq!(folders.folders, ["notes"]);
    assert!(folders.error.is_none());
    assert!(serde_json::to_value(&folders).unwrap().get("files").is_none());
    assert!(folders.into_inventory().is_err());
    assert!(received(r#"{"request_id":"q","files":null}"#).into_inventory().is_err());
    let refused = received(r#"{"request_id":"q","error":"Not shared"}"#);
    assert_eq!(refused.into_inventory().unwrap_err(), "Not shared");
    let invalid = received(r#"{"request_id":"q","files":[{"path":"a","print":"bad","modified":1}]}"#);
    assert!(invalid.into_inventory().unwrap_err().contains("invalid"));
    let empty = received(r#"{"request_id":"q","files":[]}"#);
    assert_eq!(serde_json::to_value(&empty).unwrap()["files"], serde_json::json!([]));
    assert!(empty.into_inventory().unwrap().is_empty());
}

#[tokio::test]
async fn a_computer_answers_from_the_ticked_folders_only_and_only_while_switched_on() {
    let bench = crate::test_support::temp_engine("");
    let data = &bench.engine.data;
    let (open, closed) = (temp("peer-open"), temp("peer-closed"));
    std::fs::write(open.0.join("a.md"), "The cobalt certificate. password=abcdefgh12345").unwrap();
    std::fs::write(closed.0.join("b.md"), "A cobalt secret of the diary.").unwrap();
    let request = |wanted| Request { request_id: uuid::Uuid::new_v4().to_string(), asked_at_ms: 0, wanted };
    let search = || request(Wanted::Search { query: "cobalt".into() });
    assert!(answer(data, search()).await.error.unwrap().contains("switched off"));
    crate::features::set(data, SWITCH, true).unwrap();
    assert!(answer(data, search()).await.error.unwrap().contains("No folder is ticked"));

    std::fs::write(data.join("library.json"), serde_json::json!({ "shared": [open.0], "vaults": [{ "path": closed.0, "for_ais": true }] }).to_string()).unwrap();
    let found = answer(data, search()).await;
    assert_eq!((found.hits.len(), found.hits[0].path.as_str(), found.error), (1, "a.md", None));
    assert!(!found.hits[0].text.contains("abcdefgh12345") && found.hits[0].text.contains("[REDACTED"));
    let name = open.0.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(answer(data, request(Wanted::Folders)).await.folders, std::slice::from_ref(&name));
    assert_eq!(answer(data, request(Wanted::Files { folder: name })).await.into_inventory().unwrap().len(), 1);
    let hidden = closed.0.file_name().unwrap().to_string_lossy().into_owned();
    assert!(answer(data, request(Wanted::Files { folder: hidden })).await.error.unwrap().contains("not ticked"));

    // Two folders with many results do not hide the one of a third.
    let many: Vec<_> = (0..3).map(|n| temp(&format!("peer-many-{n}"))).collect();
    for (n, dir) in many.iter().enumerate() {
        for file in 0..if n == 2 { 1 } else { 9 } {
            std::fs::write(dir.0.join(format!("{file}.md")), format!("Cobalt note {n} {file}.")).unwrap();
        }
    }
    std::fs::write(data.join("library.json"), serde_json::json!({ "shared": many.iter().map(|dir| &dir.0).collect::<Vec<_>>() }).to_string()).unwrap();
    let hits = answer(data, search()).await.hits;
    assert!(hits.len() == MAX_HITS && hits.iter().any(|hit| hit.text.contains("note 2")), "{hits:#?}");
}

/// Through the real dispatch of what linked computers send: an answer reaches the question once,
/// from the computer that was asked, and what is broken or hostile is dropped without an error.
#[tokio::test]
async fn an_answer_arrives_once_and_only_from_the_computer_that_was_asked() {
    let dir = temp("peer-library-sync");
    let sync = crate::peer_sync::Sync::new(Arc::new(crate::store::Store::new(dir.0.join("c")).unwrap()), &dir.0);
    let id = uuid::Uuid::new_v4().to_string();
    let (done, mut answered) = oneshot::channel();
    lock(&WAITING).insert(id.clone(), Waiting { node: "node-b".into(), done });
    let text = serde_json::json!({ "request_id": id, "hits": [
        { "folder": "app\u{202E}", "path": "a\nb.md", "start": 3, "end": 1, "heading": "", "text": "x".repeat(9_000), "modified": 1, "how": "words" },
    ], "folders": vec!["f"; 99] }).to_string();
    for (node, packet_id, kind, text) in [
        ("node-c", "1", RESPONSE_KIND, text.as_str()), ("node-b", "2", RESPONSE_KIND, "{\"request_id\":4"), ("node-b", "3", REQUEST_KIND, "not json"),
    ] {
        assert!(sync.file(&packet(node, packet_id, kind, text), "Other").unwrap().is_none());
    }
    assert!(answered.try_recv().is_err(), "nothing yet from the right computer");
    let right = packet("node-b", "4", RESPONSE_KIND, &text);
    assert!(sync.file(&right, "Laptop").unwrap().is_none());
    let response = answered.try_recv().unwrap();
    assert_eq!((response.hits[0].path.as_str(), response.hits[0].folder.as_str(), response.hits[0].end), ("ab.md", "app", 3));
    assert_eq!((response.hits[0].text.chars().count(), response.folders.len()), (1_700, MAX_FOLDERS));
    assert!(sync.file(&right, "Laptop").unwrap().is_none(), "the same packet again does nothing");
    assert_eq!(std::fs::read_dir(dir.0.join("c")).unwrap().filter(|entry| entry.as_ref().unwrap().path().extension().is_some_and(|end| end == "jsonl")).count(), 0, "no conversation came of it");
}
