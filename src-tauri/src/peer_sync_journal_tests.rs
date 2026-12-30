//! `mirrors.json` and its journal: what is on the disk after a save, a crash, a change of release
//! in either direction and a failure. Every check opens the folder again, as a start of the app
//! does, and compares it with what was last saved.

use super::*;
use crate::mirror_journal::FOLD_AFTER;
use std::collections::BTreeSet;

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("mirror-journal-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        Folder(root)
    }
    fn open(&self) -> Sync {
        Sync::new(Arc::new(Store::new(self.0.join("conversations")).unwrap()), &self.0)
    }
    fn main(&self) -> PathBuf {
        self.0.join("mirrors.json")
    }
    fn journal(&self) -> PathBuf {
        self.0.join("mirrors.journal.jsonl")
    }
    fn lines(&self) -> usize {
        std::fs::read_to_string(self.journal()).map_or(0, |text| text.lines().count().saturating_sub(1))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn file(sync: &Sync, ids: &[&str]) {
    let mut mirrors = sync.mirrors.lock().unwrap();
    mirrors.filed.extend(ids.iter().map(|id| id.to_string()));
    sync.save(&mirrors).unwrap();
}

/// The whole state in an order that does not depend on the run.
fn whole(mirrors: &Mirrors) -> Value {
    let mut value = serde_json::to_value(mirrors).unwrap();
    fn sorted(value: &mut Value) {
        match value {
            Value::Array(items) => {
                items.iter_mut().for_each(sorted);
                items.sort_by_key(|item| item.to_string());
            }
            Value::Object(fields) => fields.values_mut().for_each(sorted),
            _ => {}
        }
    }
    sorted(&mut value);
    value
}

fn state(sync: &Sync) -> Value {
    assert!(sync.unreadable.is_none(), "{:?}", sync.unreadable);
    whole(&sync.mirrors.lock().unwrap())
}

fn filed(sync: &Sync) -> BTreeSet<String> {
    assert!(sync.unreadable.is_none(), "{:?}", sync.unreadable);
    sync.mirrors.lock().unwrap().filed.iter().cloned().collect()
}

fn set(ids: &[&str]) -> BTreeSet<String> {
    ids.iter().map(|id| id.to_string()).collect()
}

/// `mirrors.json` as every release before the journal reads and writes it: whole, with the fields
/// it knows, and nothing said about ones it does not.
#[derive(Default, Serialize, Deserialize)]
struct EarlierRelease {
    map: HashMap<String, String>,
    #[serde(default)]
    filed: HashSet<String>,
    #[serde(default)]
    backfilled: HashSet<String>,
    #[serde(default)]
    chat_relayed: HashSet<String>,
}

impl EarlierRelease {
    fn read(folder: &Folder) -> Self {
        serde_json::from_slice(&std::fs::read(folder.main()).unwrap()).expect("an earlier release reads the file")
    }
    fn write(&self, folder: &Folder) {
        crate::store::write_atomic(&folder.main(), &serde_json::to_vec(self).unwrap()).unwrap();
    }
}

/// A small repeatable source of choices.
struct Dice(u64);
impl Dice {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % limit
    }
}

#[test]
fn whatever_is_done_a_new_start_reads_what_was_saved() {
    for seed in 0..12 {
        let folder = Folder::new();
        let mut dice = Dice(seed * 7_919 + 1);
        let mut sync = folder.open();
        let mut last_saved = state(&sync);
        for step in 0..160 {
            {
                let mut mirrors = sync.mirrors.lock().unwrap();
                for _ in 0..dice.below(4) {
                    let id = format!("id-{}", dice.below(40));
                    match dice.below(7) {
                        0..=2 => { mirrors.filed.insert(id); }
                        3 => { mirrors.filed.remove(&id); }
                        4 => { mirrors.chat_relayed.insert(id); }
                        5 => { mirrors.chat_confirmed.insert(id); }
                        _ => { mirrors.map.insert(format!("node/{id}"), format!("mirror-{step}")); }
                    }
                }
                // One save in five fails, and its caller does not undo what it did.
                if dice.below(5) == 0 {
                    let restore = std::fs::read(folder.main()).ok();
                    let _ = std::fs::remove_file(folder.main());
                    std::fs::create_dir(folder.main()).unwrap();
                    let before = whole(&mirrors);
                    let result = sync.save(&mirrors);
                    std::fs::remove_dir(folder.main()).unwrap();
                    if let Some(bytes) = restore { std::fs::write(folder.main(), bytes).unwrap(); }
                    assert!(result.is_err() || before == last_saved, "a save that could not reach the disk said it did");
                } else {
                    sync.save(&mirrors).unwrap();
                    last_saved = whole(&mirrors);
                }
            }
            if dice.below(9) == 0 {
                // It may take along what a failed save left behind in memory, as the next save would.
                assert!(sync.fold_mirrors(std::time::Duration::ZERO));
                let now = state(&folder.open());
                assert!(now == last_saved || now == state(&sync), "seed {seed}, step {step}");
                last_saved = now;
            }
            if dice.below(4) == 0 {
                sync = folder.open();
                assert_eq!(state(&sync), last_saved, "seed {seed}, step {step}");
            }
        }
    }
}

#[test]
fn a_message_adds_a_line_and_leaves_the_checkpoint_alone() {
    let folder = Folder::new();
    let sync = folder.open();
    file(&sync, &["first"]);
    let checkpoint = std::fs::read(folder.main()).unwrap();
    for n in 0..20 { file(&sync, &[&format!("p{n}")]); }
    assert_eq!(std::fs::read(folder.main()).unwrap(), checkpoint);
    assert_eq!(folder.lines(), 20);
    assert_eq!(filed(&folder.open()).len(), 21);
}

#[test]
fn a_line_cut_short_by_a_crash_is_left_out_at_every_length() {
    let folder = Folder::new();
    let sync = folder.open();
    file(&sync, &["first"]);
    file(&sync, &["second"]);
    let two = std::fs::read(folder.journal()).unwrap();
    file(&sync, &["third"]);
    let three = std::fs::read(folder.journal()).unwrap();
    for end in 0..three.len() {
        std::fs::write(folder.journal(), &three[..end]).unwrap();
        // The line that holds "second" counts from the moment its line end is there.
        let expected = if end >= two.len() { set(&["first", "second"]) } else { set(&["first"]) };
        let again = folder.open();
        assert_eq!(filed(&again), expected, "cut after {end} bytes");
        // Going on from there works, and what is saved next is whole.
        if end % 9 == 0 {
            let kept = std::fs::read(folder.main()).unwrap();
            file(&again, &["later"]);
            file(&again, &["last"]);
            let mut more = expected;
            more.extend(["later".to_string(), "last".to_string()]);
            assert_eq!(filed(&folder.open()), more, "after {end} bytes");
            std::fs::write(folder.main(), kept).unwrap();
        }
    }
}

#[test]
fn a_damaged_line_or_a_later_form_pauses_sync_and_changes_nothing() {
    let folder = Folder::new();
    let sync = folder.open();
    file(&sync, &["first"]);
    file(&sync, &["second"]);
    let good = std::fs::read_to_string(folder.journal()).unwrap();
    let spoiled = [
        good.replacen("{\"add\"", "{\"\u{0}dd\"", 1),
        good.replacen("\"filed\"", "\"a_set_of_a_later_release\"", 1),
        good.replacen("\"add\"", "\"swap\"", 1),
        good.replacen("\"journal\":1", "\"journal\":2", 1),
        good.replacen("{\"journal\"", "\"journal\"", 1),
    ];
    let checkpoint = std::fs::read(folder.main()).unwrap();
    for text in spoiled {
        assert_ne!(text, good);
        std::fs::write(folder.journal(), &text).unwrap();
        let again = folder.open();
        assert!(again.unreadable.as_ref().is_some_and(|why| why.contains("paused") && why.contains("mirrors.journal.jsonl")), "{text}");
        assert!(again.save(&Mirrors::default()).is_err());
        assert!(again.fold_mirrors(std::time::Duration::ZERO));
        assert_eq!(std::fs::read_to_string(folder.journal()).unwrap(), text);
        assert_eq!(std::fs::read(folder.main()).unwrap(), checkpoint);
    }
}

#[test]
fn a_crash_between_a_checkpoint_and_its_journal_loses_nothing() {
    let folder = Folder::new();
    let sync = folder.open();
    file(&sync, &["first"]);
    file(&sync, &["second"]);
    let old_journal = std::fs::read(folder.journal()).unwrap();
    {
        // Taken away and then folded: the old journal would bring it back.
        let mut mirrors = sync.mirrors.lock().unwrap();
        mirrors.filed.remove("second");
        mirrors.map.insert("node/theirs".into(), "ours".into());
        sync.save(&mirrors).unwrap();
    }
    assert_eq!(std::fs::read(folder.journal()).unwrap(), old_journal, "the journal is replaced by the next line, not before");
    let again = folder.open();
    assert_eq!(filed(&again), set(&["first"]));
    file(&again, &["third"]);
    file(&again, &["fourth"]);
    assert_eq!(folder.lines(), 1);
    assert_eq!(filed(&folder.open()), set(&["first", "third", "fourth"]));
}

#[test]
fn the_file_of_the_last_release_is_taken_over_and_kept() {
    let folder = Folder::new();
    let earlier = EarlierRelease {
        map: HashMap::from([("node/theirs".to_string(), "ours".to_string())]),
        filed: HashSet::from(["old".to_string()]),
        ..Default::default()
    };
    earlier.write(&folder);
    let bytes = std::fs::read(folder.main()).unwrap();
    let sync = folder.open();
    assert_eq!(filed(&sync), set(&["old"]));
    assert_eq!(std::fs::read(folder.main()).unwrap(), bytes, "opening writes nothing");
    file(&sync, &["new"]);
    assert_eq!(std::fs::read(folder.0.join("mirrors.before-journal.json")).unwrap(), bytes);
    file(&sync, &["newer"]);
    sync.fold_mirrors(std::time::Duration::ZERO);
    assert_eq!(std::fs::read(folder.0.join("mirrors.before-journal.json")).unwrap(), bytes, "the first copy stays");
    assert_eq!(filed(&folder.open()), set(&["old", "new", "newer"]));
}

#[test]
fn going_back_to_the_last_release_and_forward_again_needs_no_step_by_hand() {
    let folder = Folder::new();
    let sync = folder.open();
    file(&sync, &["first"]);
    sync.mirrors.lock().unwrap().chat_relayed.insert("relayed".into());
    file(&sync, &["second"]);
    assert_eq!(EarlierRelease::read(&folder).filed, HashSet::from(["first".to_string()]), "after a hard stop it has the last checkpoint");
    // The app ended as it should: the earlier release finds everything.
    sync.fold_mirrors(std::time::Duration::ZERO);
    let mut earlier = EarlierRelease::read(&folder);
    assert_eq!(earlier.filed, HashSet::from(["first".to_string(), "second".to_string()]));
    assert!(earlier.chat_relayed.contains("relayed"));
    // A line that the earlier release never saw is beside the file when it takes over.
    file(&sync, &["unseen"]);
    earlier.filed.remove("first");
    earlier.filed.insert("by the earlier release".into());
    earlier.write(&folder);
    let back = folder.open();
    assert_eq!(filed(&back), set(&["second", "by the earlier release"]), "its file is the truth, whatever the journal says");
    file(&back, &["third"]);
    file(&back, &["fourth"]);
    assert_eq!(filed(&folder.open()), set(&["second", "by the earlier release", "third", "fourth"]));
}

#[test]
fn a_journal_that_cannot_be_written_falls_back_to_the_whole_file() {
    let folder = Folder::new();
    let sync = folder.open();
    file(&sync, &["first"]);
    std::fs::create_dir(folder.journal()).unwrap();
    file(&sync, &["second"]);
    assert_eq!(EarlierRelease::read(&folder).filed.len(), 2, "the save went into mirrors.json");
    std::fs::remove_dir(folder.journal()).unwrap();
    assert_eq!(filed(&folder.open()), set(&["first", "second"]));
}

#[test]
fn a_change_undone_after_a_failed_save_never_reaches_the_disk() {
    let folder = Folder::new();
    let sync = folder.open();
    file(&sync, &["first"]);
    let held = std::fs::read(folder.main()).unwrap();
    {
        let mut mirrors = sync.mirrors.lock().unwrap();
        std::fs::remove_file(folder.main()).unwrap();
        std::fs::create_dir(folder.main()).unwrap();
        mirrors.filed.insert("refused".into());
        mirrors.filed.remove("first");
        assert!(sync.save(&mirrors).is_err());
        mirrors.filed.remove("refused");
        mirrors.filed.insert("first".into());
        std::fs::remove_dir(folder.main()).unwrap();
        std::fs::write(folder.main(), held).unwrap();
        sync.save(&mirrors).unwrap();
    }
    file(&sync, &["second"]);
    assert_eq!(filed(&folder.open()), set(&["first", "second"]));
    let everything = [folder.main(), folder.journal()].map(|path| std::fs::read_to_string(path).unwrap_or_default()).concat();
    assert!(!everything.contains("refused"));
}

#[test]
fn a_new_mirror_is_in_the_checkpoint_at_once() {
    let folder = Folder::new();
    let sync = folder.open();
    file(&sync, &["first"]);
    file(&sync, &["second"]);
    let mut mirrors = sync.mirrors.lock().unwrap();
    mirrors.map.insert("node/theirs".into(), "ours".into());
    sync.save(&mirrors).unwrap();
    // The task board and the sync check read this file by themselves.
    let earlier = EarlierRelease::read(&folder);
    assert_eq!(earlier.map["node/theirs"], "ours");
    assert_eq!(earlier.filed.len(), 2);
}

#[test]
fn a_checkpoint_somebody_removed_is_written_again() {
    let folder = Folder::new();
    let sync = folder.open();
    file(&sync, &["first"]);
    std::fs::remove_file(folder.main()).unwrap();
    file(&sync, &["second"]);
    assert_eq!(filed(&folder.open()), set(&["first", "second"]));
}

#[test]
fn the_journal_is_folded_before_it_grows_long() {
    let folder = Folder::new();
    let sync = folder.open();
    for n in 0..FOLD_AFTER + 10 { file(&sync, &[&format!("p{n}")]); }
    assert!(folder.lines() < 20, "{} lines", folder.lines());
    assert_eq!(filed(&folder.open()).len(), FOLD_AFTER + 10);
    // And not while messages still arrive.
    let before = std::fs::read(folder.main()).unwrap();
    sync.fold_mirrors(std::time::Duration::from_secs(3_600));
    assert_eq!(std::fs::read(folder.main()).unwrap(), before);
    sync.fold_mirrors(std::time::Duration::ZERO);
    assert_eq!(EarlierRelease::read(&folder).filed.len(), FOLD_AFTER + 10);
}

/// The real path: a message from a linked computer, a hard stop, and the same packet again.
#[test]
fn a_message_filed_before_a_hard_stop_is_not_filed_twice() {
    let (theirs, ours) = (Folder::new(), Folder::new());
    let (a, b) = (theirs.open(), ours.open());
    let conversation = a.store.create("Plans").unwrap().id;
    let packet = |id: &str, text: &str| {
        let event = a.store.append(&conversation, "human", "message", vec![], text).unwrap();
        PeerPacket {
            version: 1, id: id.into(), node_id: "node-a".into(), timestamp_ms: 0, kind: PacketKind::Chat, seq: 0,
            payload: a.outgoing(&event).unwrap(), payload_sha256: String::new(), mac: String::new(),
        }
    };
    b.file(&packet("p1", "one"), "MacBook").unwrap().expect("filed");
    let checkpoint = std::fs::read(ours.main()).unwrap();
    let second = packet("p2", "two");
    let mirror = b.file(&second, "MacBook").unwrap().expect("filed").conversation;
    assert_eq!(std::fs::read(ours.main()).unwrap(), checkpoint, "the second message only added lines");
    let again = ours.open();
    assert!(again.file(&second, "MacBook").unwrap().is_none());
    assert_eq!(again.store.load(&mirror).unwrap().iter().filter(|event| event.text == "two").count(), 1);
}

/// A vote is a message between the programs: it is taken once, and no conversation shows it.
#[test]
fn a_vote_packet_is_taken_once_and_files_nothing() {
    let folder = Folder::new();
    let sync = folder.open();
    let packet = PeerPacket {
        version: 1, id: "vote-1".into(), node_id: "node-a".into(), timestamp_ms: 0, kind: PacketKind::Chat, seq: 0,
        payload: serde_json::json!({ "conversation": "", "title": "", "id": "v", "sender": "system", "kind": crate::fleet_votes::KIND, "to": [], "text": "{}" }),
        payload_sha256: String::new(), mac: String::new(),
    };
    for _ in 0..2 { assert!(sync.file(&packet, "MacBook").unwrap().is_none()); }
    assert_eq!(filed(&folder.open()), set(&["vote-1"]));
    assert!(sync.store.list().is_empty());
}
