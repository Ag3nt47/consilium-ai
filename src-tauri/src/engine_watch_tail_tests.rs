//! The watcher looks for messages sent from the other process by reading only what was added to
//! the log since its last finished look (`Engine::sent_elsewhere_since`). These tests hold that
//! to the look that reads the whole log (`Engine::sent_elsewhere`), and run the watcher itself
//! over a message that arrives in two halves.

use super::*;
use crate::agents::AgentReply;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};

struct Quiet;
impl Ui for Quiet {
    fn event(&self, _event: &Event) {}
    fn turn(&self, _turn: TurnState) {}
    fn activity(&self, _activity: &AgentActivity) {}
}

/// An AI that answers "heard: <the human's newest message>", the first time only when let go.
struct Held {
    first: AtomicBool,
    entered: Arc<tokio::sync::Notify>,
    release: Arc<tokio::sync::Notify>,
}
impl council::Host for Held {
    fn ask(&self, _agent: &'static Agent, _answer: u32, _rounds: u32, events: Vec<Event>, cancel: CancellationToken) -> council::Reply {
        let heard = events.iter().rev().find(|event| event.sender == "human" && event.kind == "message").map(|event| event.text.clone());
        let text = format!("heard: {}", heard.unwrap_or_default());
        let first = self.first.swap(false, Ordering::SeqCst);
        let (entered, release) = (self.entered.clone(), self.release.clone());
        Box::pin(async move {
            if first {
                entered.notify_one();
                tokio::select! {
                    _ = release.notified() => {}
                    _ = cancel.cancelled() => return Err("stopped".into()),
                }
            }
            Ok(council::CompletedReply::from(AgentReply { text, usage: None, model: None }))
        })
    }
    fn event(&self, _event: &Event) {}
    fn thinking(&self, _agents: Vec<String>, _round: u32) {}
    fn installed(&self, _agent: &'static Agent) -> bool { true }
    fn remember(&self, _agent: &'static Agent, _reply: &str) -> Option<String> { None }
}

fn engine(name: &str, host: Arc<dyn council::Host>) -> (Arc<Engine>, PathBuf) {
    let dir = std::env::temp_dir().join(format!("consilium-watch-tail-{name}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("council.json"), r#"{"members":["gpt"]}"#).unwrap();
    let engine = Engine::open(&dir, Arc::new(Quiet), Box::new(|task| { tokio::spawn(task); }))
        .unwrap().with_host(Box::new(move |_, _| host.clone()));
    (Arc::new(engine), dir)
}

fn held() -> Arc<Held> {
    Arc::new(Held { first: AtomicBool::new(true), entered: Arc::new(tokio::sync::Notify::new()), release: Arc::new(tokio::sync::Notify::new()) })
}

/// One line of a log, as the other process would write it.
fn line_of(conversation: &str, seq: u64, sender: &str, kind: &str, to: &[&str], text: &str) -> (Event, Vec<u8>) {
    let event = Event {
        id: uuid::Uuid::new_v4().to_string(), seq, ts: store::now_ms(), conversation: conversation.into(),
        sender: sender.into(), kind: kind.into(), to: to.iter().map(|id| id.to_string()).collect(), text: text.into(),
        requests: vec![], add_ai: vec![], seen: vec![], usage: None, attachments: vec![], via: None, source_event: None,
        trigger: None, signal_group: None, harness: false, harness_scope: None,
    };
    let mut line = serde_json::to_vec(&event).unwrap();
    line.push(b'\n');
    (event, line)
}

fn add_bytes(path: &Path, bytes: &[u8]) {
    let mut log = OpenOptions::new().create(true).append(true).open(path).unwrap();
    log.write_all(bytes).unwrap();
    log.sync_data().unwrap();
}

/// A small repeatable source of chance, so a failure names the seed that reproduces it.
struct Chance(u64);
impl Chance {
    fn below(&mut self, count: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % count.max(1)
    }
}

#[test]
fn a_look_at_what_was_added_finds_the_same_messages_as_a_look_at_the_whole_log() {
    let (mut found, mut shortened, mut looks) = (0, 0, 0);
    for seed in 1..=12u64 {
        let mut chance = Chance(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let (app, dir) = engine("same", held());
        let conversation = app.store.create("Two looks").unwrap().id;
        let path = app.store.log_file(&conversation).unwrap();
        let mut unfinished: Option<Vec<u8>> = None;
        // What the watcher holds for a running turn: its place, and the mark of its last finished look.
        let (mut place, mut mark): (u64, Option<store::LogMark>) = (0, None);
        // And what it holds to show the window what was added: the newest entry shown, and a mark.
        let (mut shown, mut shown_mark): (u64, Option<store::LogMark>) = (0, None);
        for step in 0..160 {
            let newest = app.store.last_seq(&conversation);
            let what = match chance.below(24) {
                0..=5 => {
                    app.store.append(&conversation, "human", "message", vec!["gpt".into()], "sent from the other process").unwrap();
                    "a message from the other process"
                }
                6..=8 => {
                    // As `submit` does: the message is this process's own before any look can see it.
                    let mut mine = app.mine.lock().unwrap();
                    let event = app.store.append(&conversation, "human", "message", vec!["gpt".into()], "sent here").unwrap();
                    mine.insert(event.id);
                    "a message sent here"
                }
                9 => {
                    // As `submit` does when its message could not start or join a turn here.
                    let mut mine = app.mine.lock().unwrap();
                    let handed_over = mine.iter().next().cloned();
                    if let Some(id) = handed_over { mine.remove(&id); }
                    "a message left to the watcher"
                }
                10..=13 => {
                    let (sender, kind) = [("gpt", "message"), ("consilium", "system"), ("gpt", "seen")][chance.below(3) as usize];
                    app.store.append(&conversation, sender, kind, vec![], &"An answer. ".repeat(1 + chance.below(200) as usize)).unwrap();
                    "an answer or a note"
                }
                14..=15 => {
                    let humans: Vec<Event> = app.store.load(&conversation).unwrap_or_default().into_iter()
                        .filter(|event| event.sender == "human" && event.kind == "message").collect();
                    if let Some(event) = humans.last().filter(|_| chance.below(2) == 0).or(humans.get(chance.below(humans.len() as u64) as usize)) {
                        app.store.retract(&conversation, &event.id).unwrap();
                    }
                    "a message deleted"
                }
                16..=17 if unfinished.is_none() => {
                    let (_, line) = line_of(&conversation, newest + 1, "human", "message", &["gpt"], "sent in two halves, žluťoučký 🙂");
                    let cut = 1 + chance.below(line.len() as u64 - 1) as usize;
                    add_bytes(&path, &line[..cut]);
                    unfinished = Some(line[cut..].to_vec());
                    "half a message"
                }
                16..=19 if unfinished.is_some() => {
                    add_bytes(&path, &unfinished.take().unwrap());
                    "the other half"
                }
                20 => {
                    // Not something the app does to a log; the short look must notice all the same.
                    unfinished = None;
                    let bytes = std::fs::read(&path).unwrap_or_default();
                    std::fs::write(&path, &bytes[..chance.below(bytes.len() as u64 + 1) as usize]).unwrap();
                    "the log cut short"
                }
                21 => {
                    unfinished = None;
                    let other: Vec<u8> = (1..=1 + chance.below(2 * newest + 4))
                        .flat_map(|seq| line_of(&conversation, seq, "human", "message", &["gpt"], "from another log").1).collect();
                    std::fs::write(&path, other).unwrap();
                    "another log in its place"
                }
                _ => "nothing",
            };
            let whole = app.sent_elsewhere(&conversation, place);
            let (added, next) = app.sent_elsewhere_since(&conversation, place, mark.as_ref());
            assert_eq!(added, whole, "seed {seed}, step {step}, after {what}, place {place}");
            found += whole.0.len();
            let read_all = app.store.load(&conversation).unwrap_or_default().len();
            let read_added = app.store.load_after(&conversation, place, mark.as_ref()).unwrap_or_default().0.len();
            shortened += usize::from(read_added < read_all);
            looks += 1;
            // The window is shown what was added only when the log's length changed, so not at every step.
            if chance.below(3) > 0 {
                let all = app.store.load(&conversation).unwrap_or_default();
                let newest = all.last().map_or(shown, |event| event.seq);
                let unseen: Vec<Event> = all.into_iter().filter(|event| event.seq > shown).collect();
                let (added, last, next) = app.added_for_window(&conversation, shown, shown_mark.as_ref());
                assert_eq!((added, last), (unseen, newest), "seed {seed}, step {step}, after {what}, shown {shown}");
                shown = last;
                if next.is_some() { shown_mark = next; }
            }
            let (messages, last) = whole;
            match chance.below(10) {
                // Every message joined: the place moves to the newest entry and the mark is kept.
                0..=6 => {
                    place = last;
                    if next.is_some() { mark = next; }
                }
                // One could not be joined: the place stops at the one before it, the old mark stays.
                7..=8 => {
                    if let Some(joined) = messages.get(chance.below(messages.len() as u64) as usize) { place = joined.seq; }
                }
                _ => {}
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }
    // The comparison is worth nothing if no look ever found a message, or the mark was hardly used.
    assert!(found > looks / 8, "only {found} messages were found in {looks} looks");
    assert!(shortened > looks / 4, "the mark shortened only {shortened} of {looks} looks");
}

async fn until(what: &str, mut done: impl FnMut() -> bool) {
    // A wait on a condition with a long limit, not a measure of speed: a loaded computer may take seconds.
    let started = std::time::Instant::now();
    while !done() {
        assert!(started.elapsed() < Duration::from_secs(120), "{what} never happened");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_watcher_joins_a_message_that_arrives_in_two_halves_once() {
    let host = held();
    let (app, dir) = engine("halves", host.clone());
    let conversation = app.store.create("Two halves").unwrap().id;
    let path = app.store.log_file(&conversation).unwrap();
    app.send(&conversation, "Keep the turn open", vec!["gpt".into()], 1).unwrap();
    host.entered.notified().await;
    let cursor = app.running.lock().unwrap()[&conversation].cursor.clone();
    let watcher = tokio::spawn(app.clone().watch(false));

    // Several finished looks, each leaving a mark: the watcher's place passes each note.
    for n in 0..3 {
        let note = app.store.append(&conversation, council::CONSILIUM, "system", vec![], &format!("note {n}")).unwrap();
        until("the watcher passing a note", || *cursor.lock().unwrap() >= note.seq).await;
    }

    // The other process writes a message; the first half reaches the disk some looks before the rest.
    let (message, line) = line_of(&conversation, app.store.last_seq(&conversation) + 1, "human", "message", &["gpt"], "sent in two halves");
    let cut = line.len() / 2;
    add_bytes(&path, &line[..cut]);
    tokio::time::sleep(WATCH_EVERY * 4).await;
    assert!(*cursor.lock().unwrap() < message.seq, "half a message was taken for a whole one");
    add_bytes(&path, &line[cut..]);
    until("the watcher joining the message", || *cursor.lock().unwrap() >= message.seq).await;

    // And one more, whole, after it: nothing before it was passed over or is read twice.
    let last = app.store.append(&conversation, "human", "message", vec!["gpt".into()], "sent whole").unwrap();
    until("the watcher joining the last message", || *cursor.lock().unwrap() >= last.seq).await;

    host.release.notify_one();
    until("the turn ending", || !app.busy(&conversation)).await;
    watcher.abort();
    let _ = watcher.await;
    let said: Vec<String> = app.store.load(&conversation).unwrap().into_iter()
        .filter(|event| event.sender == "gpt" && event.kind == "message").map(|event| event.text).collect();
    assert_eq!(said.iter().filter(|text| *text == "heard: Keep the turn open").count(), 1, "{said:?}");
    assert!(said.iter().any(|text| text == "heard: sent whole"), "the joined messages were answered: {said:?}");
    assert!(said.len() <= 3, "no message was joined twice: {said:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// A conversation of long messages: 3 in 8 entries are AI messages of about 5.9 kB.
fn large_log(conversation: &str, count: u64) -> Vec<u8> {
    let paragraph = "The loop stops one page early because the count is rounded down before the remainder is added. ";
    let body = (0..60).map(|n| format!("{paragraph}{n}")).collect::<Vec<_>>().join("\n");
    let output = "test pager::last_page ... ok\n".repeat(40);
    let mut log = Vec::new();
    for n in 0..count {
        let agent = ["claude", "gpt", "gemini"][(n % 3) as usize];
        let (_, line) = match n % 8 {
            0 => line_of(conversation, n + 1, "human", "message", &[], "Fix the pager so the last page is shown."),
            3 => line_of(conversation, n + 1, agent, "seen", &[], ""),
            4 => line_of(conversation, n + 1, "human", "message", &[agent], &format!("Command output:\n{output}")),
            6 => line_of(conversation, n + 1, "consilium", "system", &[], "Tasks: Claude took #1 Fix the pager; finished #2 Write the test. Progress: 3 of 7 done (43%)."),
            7 => line_of(conversation, n + 1, agent, "error", &[], "Claude could not answer: the service did not respond"),
            _ => line_of(conversation, n + 1, agent, "message", &[], &body),
        };
        log.extend(line);
    }
    log
}

/// What one look of the watcher costs in a long conversation, before and after. Run with
/// `cargo test --release --lib engine::watch_tail_tests::the_cost_of_one_look_on_a_large_sample -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement, not a check: it writes some tens of megabytes to the temp folder"]
fn the_cost_of_one_look_on_a_large_sample() {
    let middle = |mut times: Vec<Duration>| { times.sort(); times[times.len() / 2] };
    for count in [5_000u64, 20_000] {
        let (app, dir) = engine("cost", held());
        let conversation = app.store.create("Sample").unwrap().id;
        let path = app.store.log_file(&conversation).unwrap();
        let log = large_log(&conversation, count);
        std::fs::write(&path, &log).unwrap();
        let mut place = count;
        // Before: every look reads and parses the whole log.
        let whole = middle((0..11).map(|_| {
            let started = std::time::Instant::now();
            let found = app.sent_elsewhere(&conversation, place);
            let took = started.elapsed();
            assert_eq!(found, (vec![], count));
            took
        }).collect());
        // After: the first look of a turn still does, and leaves a mark.
        let (_, mut mark) = app.sent_elsewhere_since(&conversation, place, None);
        assert!(mark.is_some());
        // A look with nothing added since, which is most of them while an AI is thinking.
        let idle = middle((0..11).map(|_| {
            let started = std::time::Instant::now();
            let (found, _) = app.sent_elsewhere_since(&conversation, place, mark.as_ref());
            let took = started.elapsed();
            assert_eq!(found, (vec![], count));
            took
        }).collect());
        // A look after one long answer was added.
        let added = middle((0..11).map(|_| {
            let answer = app.store.append(&conversation, "gpt", "message", vec![], &"A line of an answer.\n".repeat(280)).unwrap();
            let started = std::time::Instant::now();
            let (found, next) = app.sent_elsewhere_since(&conversation, place, mark.as_ref());
            let took = started.elapsed();
            assert_eq!(found, app.sent_elsewhere(&conversation, place));
            assert_eq!(found.1, answer.seq);
            place = found.1;
            mark = next;
            took
        }).collect());
        // The app's watcher also shows the window what was added, once for each change to a log.
        let (_, mut shown, mut shown_mark) = app.added_for_window(&conversation, place, None);
        let (mut shown_whole, mut shown_added) = (vec![], vec![]);
        for _ in 0..11 {
            let answer = app.store.append(&conversation, "gpt", "message", vec![], &"A line of an answer.\n".repeat(280)).unwrap();
            let started = std::time::Instant::now();
            let all = app.store.load(&conversation).unwrap_or_default();
            let before = (all.iter().filter(|event| event.seq > shown).cloned().collect::<Vec<_>>(), all.last().map_or(shown, |event| event.seq));
            shown_whole.push(started.elapsed());
            let started = std::time::Instant::now();
            let (unseen, last, next) = app.added_for_window(&conversation, shown, shown_mark.as_ref());
            shown_added.push(started.elapsed());
            assert_eq!((unseen, last), before);
            assert_eq!(last, answer.seq);
            shown = last;
            shown_mark = next;
        }
        println!(
            "{count} entries, {:.1} MB: one look for messages reading the whole log {whole:.2?}; reading what was added: nothing {idle:.2?}, \
             one answer of 5.9 kB {added:.2?}. Showing the window one added answer: {:.2?} reading the whole log, {:.2?} reading what was added",
            log.len() as f64 / 1e6, middle(shown_whole), middle(shown_added),
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
