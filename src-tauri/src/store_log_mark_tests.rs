//! `Store::load_after` reads only the lines added to a log since a mark. These tests hold it to
//! `Store::load`, which reads the whole log: it may leave out entries, but only old ones from the
//! front, and never after the log was cut short, rewritten or replaced.

use super::*;

fn temp(name: &str) -> (Store, PathBuf, String) {
    let dir = std::env::temp_dir().join(format!("consilium-log-mark-{name}-{}", uuid::Uuid::new_v4()));
    let store = Store::new(dir.clone()).unwrap();
    let id = store.create("Marked").unwrap().id;
    (store, dir, id)
}

/// A small repeatable source of chance, so a failure names the seed that reproduces it.
struct Chance(u64);
impl Chance {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, count: u64) -> u64 {
        self.next() % count.max(1)
    }
    fn one_in(&mut self, count: u64) -> bool {
        self.below(count) == 0
    }
}

/// Words of a message: short or longer than the bytes a mark keeps, with characters of two,
/// three and four bytes, so a cut can fall inside one.
fn words(chance: &mut Chance) -> String {
    let piece = ["plain words ", "žluťoučký kůň ", "日本語のテキスト ", "🙂🚀 ", "\"quoted\" and \\ slashed\nsecond line "];
    let count = if chance.one_in(4) { 60 + chance.below(60) } else { 1 + chance.below(4) };
    (0..count).map(|_| piece[chance.below(piece.len() as u64) as usize]).collect()
}

fn line_of(seq: u64, sender: &str, kind: &str, text: &str) -> Vec<u8> {
    let event = Event {
        id: uuid::Uuid::new_v4().to_string(), seq, ts: now_ms(), conversation: "elsewhere".into(),
        sender: sender.into(), kind: kind.into(), to: vec![], text: text.into(), requests: vec![], add_ai: vec![],
        seen: vec![], usage: None, attachments: vec![], via: None, source_event: None, trigger: None, signal_group: None,
    };
    let mut line = serde_json::to_vec(&event).unwrap();
    line.push(b'\n');
    line
}

fn add_bytes(path: &Path, bytes: &[u8]) {
    OpenOptions::new().create(true).append(true).open(path).unwrap().write_all(bytes).unwrap();
}

/// What the watcher does with a look: `load_after` must have left out nothing `load` has that
/// is newer than `after`, and what it did leave out must be the front of the log.
fn same_as_a_whole_read(store: &Store, id: &str, after: u64, mark: Option<&LogMark>, told: &str) -> (Vec<Event>, Option<LogMark>, usize) {
    let whole = store.load(id).unwrap_or_default();
    let (given, next) = store.load_after(id, after, mark).unwrap_or_default();
    assert!(given.len() <= whole.len(), "{told}: more entries than the log has");
    let left_out = whole.len() - given.len();
    assert!(whole[left_out..] == given[..], "{told}: not the end of the log as a whole read has it");
    assert!(whole[..left_out].iter().all(|event| event.seq <= after), "{told}: an entry newer than {after} was left out");
    (given, next, left_out)
}

#[test]
fn a_look_with_a_mark_reads_only_what_was_added() {
    let (store, dir, id) = temp("added");
    for n in 0..5 {
        store.append(&id, "human", "message", vec![], &format!("message {n}")).unwrap();
    }
    let (first, mark, left_out) = same_as_a_whole_read(&store, &id, 0, None, "first look");
    assert_eq!((first.len(), left_out), (5, 0), "without a mark the whole log is read");
    let mark = mark.expect("a readable log leaves a mark");
    assert_eq!(mark.end, store.log_len(&id));
    assert_eq!(mark.newest, 5);

    let sixth = store.append(&id, "claude", "message", vec![], "an answer").unwrap();
    let seventh = store.append(&id, "human", "message", vec![], "a message from the other window").unwrap();
    let (added, next, left_out) = same_as_a_whole_read(&store, &id, 5, Some(&mark), "second look");
    assert_eq!(added, vec![sixth, seventh], "only the two added entries are read");
    assert_eq!(left_out, 5);
    let next = next.unwrap();
    assert_eq!((next.end, next.newest), (store.log_len(&id), 7));

    let (nothing, same, _) = same_as_a_whole_read(&store, &id, 7, Some(&next), "third look");
    assert!(nothing.is_empty(), "nothing was added");
    assert_eq!(same.unwrap(), next, "and the mark stays where it was");

    // A caller that did not finish keeps its old mark and is given the same entries again.
    let (again, _, _) = same_as_a_whole_read(&store, &id, 5, Some(&mark), "the second look again");
    assert_eq!(again.len(), 2);
    // A caller whose place is before the mark's newest entry cannot use the mark at all.
    let (all, _, left_out) = same_as_a_whole_read(&store, &id, 6, Some(&next), "an older place");
    assert_eq!((all.len(), left_out), (7, 0));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_line_still_being_written_is_neither_read_nor_lost() {
    let (store, dir, id) = temp("torn");
    let path = store.log_path(&id);
    store.append(&id, "claude", "message", vec![], "before").unwrap();
    let (_, mark, _) = same_as_a_whole_read(&store, &id, 0, None, "first look");
    let mark = mark.unwrap();

    // Cut between characters: the log is still text, and the half line is not an entry yet.
    let line = line_of(2, "human", "message", "sent from the other window, žluťoučký 🙂");
    let cut = line.iter().position(|&byte| byte == b',').unwrap();
    add_bytes(&path, &line[..cut]);
    let (given, same, _) = same_as_a_whole_read(&store, &id, 1, Some(&mark), "half a line");
    assert!(given.is_empty());
    assert_eq!(same.clone().unwrap(), mark, "a half-written line does not move the mark");
    add_bytes(&path, &line[cut..]);
    let (given, next, _) = same_as_a_whole_read(&store, &id, 1, same.as_ref(), "the line finished");
    assert_eq!(given.iter().map(|event| event.seq).collect::<Vec<_>>(), [2], "read once, from its first byte");
    let next = next.unwrap();
    assert_eq!(next.end, store.log_len(&id));
    let (given, _, _) = same_as_a_whole_read(&store, &id, 2, Some(&next), "after it");
    assert!(given.is_empty(), "and not a second time");

    // Cut inside one character: a whole read gives nothing until the rest arrives, and so does
    // the short one. Nothing is passed over meanwhile.
    let line = line_of(3, "human", "message", "🙂 is four bytes");
    let cut = line.windows(4).position(|bytes| bytes == "🙂".as_bytes()).unwrap() + 2;
    add_bytes(&path, &line[..cut]);
    assert!(store.load(&id).unwrap().is_empty(), "a whole read of a log that is not all text is empty");
    let (given, kept, _) = same_as_a_whole_read(&store, &id, 2, Some(&next), "half a character");
    assert!(given.is_empty());
    assert!(kept.is_none(), "no mark comes from a log that could not be read");
    add_bytes(&path, &line[cut..]);
    let (given, _, _) = same_as_a_whole_read(&store, &id, 2, Some(&next), "the character finished");
    assert_eq!(given.iter().map(|event| event.seq).collect::<Vec<_>>(), [3]);

    // A writer that died mid-line: the next entry lands on the same line and both are unreadable,
    // to a whole read and to this one alike. The entry after that is read.
    let (_, mark, _) = same_as_a_whole_read(&store, &id, 3, None, "before the dead writer");
    add_bytes(&path, &line_of(4, "human", "message", "never finished")[..40]);
    add_bytes(&path, &line_of(4, "human", "message", "joined to the dead line"));
    add_bytes(&path, &line_of(5, "human", "message", "whole again"));
    let (given, _, _) = same_as_a_whole_read(&store, &id, 3, mark.as_ref(), "after the dead writer");
    assert_eq!(given.iter().map(|event| event.text.as_str()).collect::<Vec<_>>(), ["whole again"]);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_log_that_shrank_or_changed_is_read_whole() {
    let (store, dir, id) = temp("changed");
    let path = store.log_path(&id);
    let fill = |from: u64, count: u64| -> Vec<u8> {
        (from..from + count).flat_map(|seq| line_of(seq, "human", "message", &format!("entry {seq} {}", "x".repeat(seq as usize * 7 % 90)))).collect()
    };
    let marked = |told: &str| {
        let (_, mark, _) = same_as_a_whole_read(&store, &id, 0, None, told);
        mark.unwrap()
    };
    let whole_again = |after: u64, mark: &LogMark, told: &str| {
        let (given, _, left_out) = same_as_a_whole_read(&store, &id, after, Some(mark), told);
        assert_eq!(left_out, 0, "{told}: a changed log must be read from its start");
        given
    };

    fs::write(&path, fill(1, 40)).unwrap();
    let mark = marked("forty entries");

    // Cut short at a line end, then in the middle of a line, then to nothing.
    let bytes = fs::read(&path).unwrap();
    let line_ends: Vec<usize> = bytes.iter().enumerate().filter(|(_, &byte)| byte == b'\n').map(|(at, _)| at + 1).collect();
    fs::write(&path, &bytes[..line_ends[19]]).unwrap();
    assert_eq!(whole_again(40, &mark, "cut at a line end").len(), 20);
    fs::write(&path, &bytes[..line_ends[19] + 9]).unwrap();
    assert_eq!(whole_again(40, &mark, "cut inside a line").len(), 20);
    fs::write(&path, b"").unwrap();
    assert!(whole_again(40, &mark, "emptied").is_empty());

    // Cut short and grown past the mark again: longer than it was, and not the same log.
    let mut regrown = bytes[..line_ends[19]].to_vec();
    regrown.extend(fill(21, 60));
    fs::write(&path, &regrown).unwrap();
    assert!(regrown.len() as u64 > mark.end);
    assert_eq!(whole_again(40, &mark, "cut and regrown").len(), 80);

    // The oldest entries dropped and newer ones added, as a clean-up of old entries would do.
    fs::write(&path, &bytes).unwrap();
    let mark = marked("forty entries again");
    let mut compacted = bytes[line_ends[29]..].to_vec();
    compacted.extend(fill(41, 80));
    fs::write(&path, &compacted).unwrap();
    assert!(compacted.len() as u64 > mark.end);
    assert_eq!(whole_again(40, &mark, "compacted").len(), 90);

    // Another log put in its place, longer, with entries of its own numbered from 1.
    fs::write(&path, &bytes).unwrap();
    let mark = marked("forty entries once more");
    fs::write(&path, fill(1, 90)).unwrap();
    assert_eq!(whole_again(40, &mark, "replaced").len(), 90);

    // Removed, and then there again.
    fs::remove_file(&path).unwrap();
    let (given, none, _) = same_as_a_whole_read(&store, &id, 40, Some(&mark), "removed");
    assert!(given.is_empty() && none.is_none());
    fs::write(&path, fill(1, 3)).unwrap();
    assert_eq!(whole_again(40, &mark, "there again").len(), 3);

    // One early entry changed for a longer one: every later byte has moved.
    fs::write(&path, &bytes).unwrap();
    let mark = marked("forty entries a last time");
    let mut edited = line_of(1, "human", "message", "this entry was rewritten to say something else");
    edited.extend(&bytes[line_ends[0]..]);
    edited.extend(fill(41, 1));
    fs::write(&path, &edited).unwrap();
    assert_eq!(whole_again(40, &mark, "an early entry rewritten").len(), 41);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn deleted_messages_and_out_of_order_numbers_never_hide_an_entry() {
    let (store, dir, id) = temp("numbers");
    let path = store.log_path(&id);
    store.append(&id, "claude", "message", vec![], "one").unwrap();
    let two = store.append(&id, "human", "message", vec![], "two").unwrap();
    let three = store.append(&id, "human", "message", vec![], "three").unwrap();
    store.retract(&id, &three.id).unwrap();
    // The newest entry is deleted, so a watcher's place after this look is entry 2.
    let (given, mark, _) = same_as_a_whole_read(&store, &id, 0, None, "newest deleted");
    assert_eq!(given.last().unwrap().id, two.id);
    let mark = mark.unwrap();
    assert_eq!(mark.newest, 3, "the mark counts the deleted entry");
    let (_, _, left_out) = same_as_a_whole_read(&store, &id, 2, Some(&mark), "a place before the deleted entry");
    assert_eq!(left_out, 0, "a place older than the mark's newest entry reads the whole log");

    // A log from an old version whose numbers go backwards: an entry before the mark is newer
    // than the place of a caller who has seen the last one.
    add_bytes(&path, &line_of(9, "human", "message", "numbered too high"));
    add_bytes(&path, &line_of(4, "human", "message", "numbered after the deleted one"));
    let (given, mark, _) = same_as_a_whole_read(&store, &id, 3, None, "numbers going backwards");
    assert_eq!(given.last().unwrap().seq, 4);
    let mark = mark.unwrap();
    add_bytes(&path, &line_of(5, "human", "message", "added"));
    let (given, _, left_out) = same_as_a_whole_read(&store, &id, 4, Some(&mark), "after the last entry, before the highest");
    assert_eq!(left_out, 0);
    assert!(given.iter().any(|event| event.seq == 9), "the entry numbered 9 is still given");
    let _ = fs::remove_dir_all(dir);
}

/// One thing that can happen to a log between two looks.
fn disturb(store: &Store, other: &Store, id: &str, chance: &mut Chance, unfinished: &mut Option<Vec<u8>>) -> &'static str {
    let path = store.log_path(id);
    let bytes = fs::read(&path).unwrap_or_default();
    let newest = store.last_seq(id);
    let line_ends: Vec<usize> = bytes.iter().enumerate().filter(|(_, &byte)| byte == b'\n').map(|(at, _)| at + 1).collect();
    let sender = ["human", "human", "claude", "gpt", "consilium"][chance.below(5) as usize];
    let kind = if sender == "consilium" { "system" } else if chance.one_in(8) { "seen" } else { "message" };
    // Nothing can be added through the store while it has no conversation to add to.
    let there = store.conversation_exists(id);
    match chance.below(40) {
        0..=13 if there => { store.append(id, sender, kind, vec![], &words(chance)).unwrap(); "added" }
        14..=17 if there => { other.append(id, sender, kind, vec![], &words(chance)).unwrap(); "added by another handle" }
        18..=19 => { add_bytes(&path, b"not an entry at all\n"); "a line that is not an entry" }
        20 => { add_bytes(&path, b"\n\r\n"); "empty lines" }
        21 => {
            let mut line = line_of(newest + 1, sender, kind, &words(chance));
            line.pop();
            line.extend(b"\r\n");
            add_bytes(&path, &line);
            "a line ended the Windows way"
        }
        22 => { add_bytes(&path, &line_of(chance.below(newest + 4), "human", "message", "numbered out of order")); "a number out of order" }
        23..=26 if unfinished.is_none() => {
            // Any byte may be the last one written so far, the middle of a character included.
            let line = line_of(newest + 1, "human", "message", &words(chance));
            let cut = 1 + chance.below(line.len() as u64 - 1) as usize;
            add_bytes(&path, &line[..cut]);
            *unfinished = Some(line[cut..].to_vec());
            "half a line"
        }
        23..=28 if unfinished.is_some() => { add_bytes(&path, &unfinished.take().unwrap()); "the rest of the line" }
        29 if !line_ends.is_empty() => {
            *unfinished = None;
            fs::write(&path, &bytes[..line_ends[chance.below(line_ends.len() as u64) as usize]]).unwrap();
            "cut short at a line end"
        }
        30 if !bytes.is_empty() => {
            *unfinished = None;
            fs::write(&path, &bytes[..chance.below(bytes.len() as u64) as usize]).unwrap();
            "cut short anywhere"
        }
        31 if line_ends.len() > 2 => {
            *unfinished = None;
            let mut kept = bytes[line_ends[chance.below(line_ends.len() as u64 - 1) as usize]..].to_vec();
            for added in 0..chance.below(6) {
                kept.extend(line_of(newest + 1 + added, sender, "message", &words(chance)));
            }
            fs::write(&path, kept).unwrap();
            "oldest entries dropped"
        }
        32 => {
            *unfinished = None;
            let other_log: Vec<u8> = (1..=chance.below(2 * line_ends.len() as u64 + 3))
                .flat_map(|seq| line_of(seq, "human", "message", &words(chance))).collect();
            fs::write(&path, other_log).unwrap();
            "another log in its place"
        }
        33 => { *unfinished = None; let _ = fs::remove_file(&path); "removed" }
        34..=36 => {
            let humans: Vec<Event> = store.load(id).unwrap_or_default().into_iter().filter(|event| event.sender == "human" && event.kind == "message").collect();
            // More often the newest: a watcher's place then stops short of the log's last entry.
            let which = if chance.one_in(2) { humans.len().saturating_sub(1) } else { chance.below(humans.len() as u64) as usize };
            if let Some(event) = humans.get(which) {
                store.retract(id, &event.id).unwrap();
            }
            "a message deleted"
        }
        _ => "nothing",
    }
}

#[test]
fn any_history_of_a_log_reads_the_same_with_a_mark_as_without() {
    let (mut used, mut whole_reads, mut steps) = (0u64, 0u64, 0u64);
    for seed in 1..=24u64 {
        let mut chance = Chance(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let (store, dir, id) = temp("history");
        let other = Store::new(dir.clone()).unwrap();
        let mut unfinished = None;
        // What a watcher holds: its place in the conversation, and the mark of its last finished look.
        let (mut after, mut mark): (u64, Option<LogMark>) = (0, None);
        for step in 0..160 {
            let what = disturb(&store, &other, &id, &mut chance, &mut unfinished);
            let told = format!("seed {seed}, step {step}, after {what}, place {after}");
            let (given, next, left_out) = same_as_a_whole_read(&store, &id, after, mark.as_ref(), &told);
            steps += 1;
            if mark.is_some() && left_out > 0 { used += 1 } else { whole_reads += 1 }
            let last = given.last().map_or(after, |event| event.seq.max(after));
            match chance.below(10) {
                // A finished look: the place moves to the newest entry, and the mark with it.
                0..=6 => {
                    after = last;
                    if next.is_some() { mark = next; }
                }
                // A message could not be joined: the place stops before it and the old mark stays.
                7 => {
                    let newer: Vec<u64> = given.iter().map(|event| event.seq).filter(|seq| *seq > after).collect();
                    if !newer.is_empty() { after = newer[chance.below(newer.len() as u64) as usize]; }
                }
                // Another turn takes the conversation over from an earlier place.
                8 => after = chance.below(last + 2),
                // The mark kept without the place moving. The watcher never does this, and it
                // must still be safe: a mark is good for any place, or it is not used.
                _ => {
                    if next.is_some() { mark = next; }
                }
            }
        }
        let _ = fs::remove_dir_all(dir);
    }
    // The comparison is worth nothing if the mark was hardly ever used, or never refused.
    assert!(used > steps / 4, "a mark shortened only {used} of {steps} looks");
    assert!(whole_reads > steps / 10, "only {whole_reads} of {steps} looks read the whole log");
}

#[test]
fn two_writers_and_a_reader_with_a_mark_see_every_entry_once() {
    let (store, dir, id) = temp("writers");
    let store = std::sync::Arc::new(store);
    let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let writers: Vec<_> = (0..2).map(|writer| {
        let (dir, id) = (dir.clone(), id.clone());
        std::thread::spawn(move || {
            // Each writer has its own handle, as the app and the terminal command do.
            let store = Store::new(dir).unwrap();
            for n in 0..150u64 {
                // Some entries are large, so a reader has a chance of meeting one half written.
                let text = format!("writer {writer} entry {n} {}", "日本語 ".repeat(if n % 10 == 0 { 20_000 } else { 3 }));
                store.append(&id, "human", "message", vec![], &text).unwrap();
            }
        })
    }).collect();
    let reader = {
        let (store, id, done) = (store.clone(), id.clone(), done.clone());
        std::thread::spawn(move || {
            let (mut after, mut mark, mut read): (u64, Option<LogMark>, Vec<u64>) = (0, None, vec![]);
            loop {
                // Read the flag first: a look that starts after the last write sees all of it.
                let finished = done.load(std::sync::atomic::Ordering::SeqCst);
                let (given, next) = store.load_after(&id, after, mark.as_ref()).unwrap();
                read.extend(given.iter().map(|event| event.seq).filter(|seq| *seq > after));
                after = given.last().map_or(after, |event| event.seq.max(after));
                if next.is_some() { mark = next; }
                if finished { return read; }
            }
        })
    };
    for writer in writers { writer.join().unwrap(); }
    done.store(true, std::sync::atomic::Ordering::SeqCst);
    let read = reader.join().unwrap();
    assert_eq!(read, (1..=300).collect::<Vec<u64>>(), "every entry once, in order");
    assert_eq!(store.load(&id).unwrap().len(), 300);
    let _ = fs::remove_dir_all(dir);
}
