use super::*;
use crate::meaning_embed::scripted::{answer, ok, serve, Server};
use serde_json::json;
use std::sync::atomic::AtomicUsize;

struct Place {
    meaning: Arc<Meaning>,
    store: Arc<Store>,
    config: Arc<Config>,
    data: PathBuf,
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.data);
    }
}

const POLITE: Manners = Manners { answering: || false, short_of_memory: || false };

fn place(manners: Manners) -> Place {
    let data = std::env::temp_dir().join(format!("consilium-meaning-{}", uuid::Uuid::new_v4()));
    let store = Arc::new(Store::new(data.join("conversations")).unwrap());
    let config = Arc::new(Config::load(data.join("council.json")));
    let meaning = Arc::new(Meaning::new(&data, store.clone(), config.clone(), manners));
    Place { meaning, store, config, data }
}

impl Place {
    /// Switched on with the scripted server's model, as if it had been chosen.
    fn using(self, server: &Server) -> Self {
        self.config.set_meaning_search(true).unwrap();
        self.config.set_meaning_model(&server.url, "topics").unwrap();
        self
    }

    /// The same folder after a restart.
    fn restarted(&mut self) {
        self.meaning = Arc::new(Meaning::new(&self.data, self.store.clone(), self.config.clone(), POLITE));
    }

    fn say(&self, conversation: &str, text: &str) -> Event {
        self.store.append(conversation, "human", "message", vec![], text).unwrap()
    }

    /// A message with a time of its own, so which one is newest does not depend on the clock.
    fn said_at(&self, conversation: &str, text: &str, ts: u64) -> String {
        let source = format!("a-node/{}", uuid::Uuid::new_v4());
        match self.store.import_once_at(conversation, "human", "message", vec![], text, None, &source, None, Some(ts), || Ok(vec![])).unwrap() {
            crate::store::ImportResult::Inserted(event) => event.id,
            other => panic!("not added: {other:?}"),
        }
    }

    async fn round(&self) -> Result<(), String> {
        match self.meaning.round().await {
            Ok(()) => Ok(()),
            Err(Halt::Stopped) => Err("stopped".into()),
            Err(Halt::Failed(why)) => Err(why),
        }
    }

    async fn found(&self, query: &str) -> Vec<String> {
        let found = self.meaning.search(query).await.unwrap();
        assert_eq!(found.problem, None);
        found.hits.into_iter().map(|hit| hit.event).collect()
    }

    /// Messages in the file itself, not in memory.
    fn on_disk(&self) -> usize {
        std::fs::read(self.meaning.file()).ok().and_then(|bytes| Index::from_bytes(&bytes)).map_or(0, |(index, _)| index.counts().0)
    }
}

/// Waits for something another task does. The limit only catches a hang on a busy machine.
async fn until(what: &str, done: impl Fn() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < Duration::from_secs(120), "never happened: {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn a_message_is_found_by_its_topic_and_opened_like_a_word_result() {
    let server = serve(answer).await;
    let place = place(POLITE).using(&server);
    let (walks, money) = (place.store.create("Sunday").unwrap(), place.store.create("Accounts").unwrap());
    let walk = place.store.append(&walks.id, "claude", "message", vec![], "Take the ridge path up to the summit.").unwrap();
    let bill = place.say(&money.id, "The invoice is higher than the budget.");
    place.store.append(&walks.id, "consilium", "system", vec![], "A note about a trail").unwrap();
    place.store.append(&walks.id, "claude", "error", vec![], "The trail failed").unwrap();
    place.round().await.unwrap();

    let found = place.meaning.search("a hike").await.unwrap();
    assert_eq!(found.hits[0], Hit {
        conversation: walks.id.clone(), title: "Sunday".into(), event: walk.id.clone(), sender: "claude".into(), ts: walk.ts,
        snippet: "Take the ridge path up to the summit.".into(),
    });
    assert_eq!(place.found("how much money").await[0], bill.id);
    assert_eq!((found.status.phase, found.status.indexed, found.status.total, found.status.left_out), (Phase::Ready, 2, 2, 0));
    let mut sent = server.texts();
    sent.truncate(2);
    sent.sort();
    assert_eq!(sent, ["Take the ridge path up to the summit.", "The invoice is higher than the budget."], "only messages are sent");

    // The file holds none of the words, nor the names of the conversations and messages.
    let file = std::fs::read(place.meaning.file()).unwrap();
    for words in ["ridge", "invoice", "topics", &walks.id, &walk.id] {
        assert!(!file.windows(words.len()).any(|part| part == words.as_bytes()), "{words}");
    }
}

#[tokio::test]
async fn with_the_switch_off_or_no_model_nothing_is_sent_at_all() {
    let server = serve(answer).await;
    let place = place(POLITE);
    let chat = place.store.create("Sunday").unwrap();
    place.say(&chat.id, "A hike to the summit");
    assert!(!place.config.get().meaning_search, "off until the person turns it on");
    // A model is set and the switch is off, as after turning it off.
    place.config.set_meaning_model(&server.url, "topics").unwrap();
    place.round().await.unwrap();
    assert_eq!(place.meaning.search("a hike").await.unwrap(), Found { status: place.meaning.status(), ..Found::default() });
    assert!(place.meaning.find_models().await.is_err() && place.meaning.choose(&server.url, "topics").await.is_err());
    assert_eq!((place.meaning.status().phase, server.requests()), (Phase::Off, 0));
    assert!(!place.meaning.folder.exists());

    // The switch on and no model chosen.
    place.config.set_meaning_model("", "").unwrap();
    place.meaning.set_on(true).unwrap();
    place.round().await.unwrap();
    assert!(place.meaning.search("a hike").await.unwrap().hits.is_empty());
    assert_eq!((place.meaning.status().phase, server.requests()), (Phase::NoModel, 0));
}

/// Even an address written into the settings file by hand is refused, for the index and a search.
#[tokio::test]
async fn an_address_on_another_computer_is_refused() {
    let server = serve(answer).await;
    let place = place(POLITE).using(&server);
    let chat = place.store.create("Sunday").unwrap();
    place.say(&chat.id, "A hike to the summit");
    place.round().await.unwrap();
    let before = server.requests();
    for address in ["http://192.168.1.20:11434", "https://api.example.com/v1", "http://0.0.0.0:11434", "http://localhost.example.com"] {
        assert!(place.meaning.choose(address, "topics").await.unwrap_err().contains("on this computer"), "{address}");
        place.config.set_meaning_model(address, "topics").unwrap();
        place.say(&chat.id, "One more message");
        assert!(place.round().await.unwrap_err().contains("on this computer"), "{address}");
        assert!(place.meaning.search("a hike").await.unwrap_err().contains("on this computer"), "{address}");
    }
    assert_eq!(server.requests(), before);
}

#[tokio::test]
async fn only_what_is_new_is_sent_and_a_restart_goes_on_from_the_file() {
    let server = serve(answer).await;
    let mut place = place(POLITE).using(&server);
    let chat = place.store.create("Sunday").unwrap();
    place.say(&chat.id, "A hike to the summit");
    place.round().await.unwrap();
    let requests = server.requests();
    place.round().await.unwrap();
    assert_eq!(server.requests(), requests, "with nothing new the server is not contacted");

    place.restarted();
    let second = place.say(&chat.id, "Bread from the oven");
    place.round().await.unwrap();
    assert_eq!(server.texts(), ["A hike to the summit", "Bread from the oven"], "the first message was not sent again");
    assert_eq!((place.on_disk(), place.found("dinner recipe").await[0].clone()), (2, second.id));
}

#[tokio::test]
async fn deleted_and_changed_messages_and_deleted_conversations_leave_the_index() {
    let server = serve(answer).await;
    let place = place(POLITE).using(&server);
    let (one, two) = (place.store.create("One").unwrap(), place.store.create("Two").unwrap());
    let gone = place.say(&one.id, "The trail to the summit");
    let kept = place.say(&one.id, "Soup for dinner");
    place.say(&two.id, "A walk along the path");
    place.round().await.unwrap();
    assert_eq!(place.on_disk(), 3);

    // Not found from the moment it is deleted, though it is still in the index.
    place.store.retract(&one.id, &gone.id).unwrap();
    assert!(!place.found("a hike").await.contains(&gone.id));
    assert_eq!(place.on_disk(), 3);
    place.store.delete(&two.id).unwrap();
    assert!(place.meaning.search("a hike").await.unwrap().hits.iter().all(|hit| hit.conversation == one.id));
    let sent = server.texts().len();
    place.round().await.unwrap();
    assert_eq!((place.on_disk(), server.texts().len()), (1, sent), "dropping them sends nothing");

    // A message whose text is now another: the old vector goes and the new text is indexed.
    let log = place.store.log_file(&one.id).unwrap();
    let text = std::fs::read_to_string(&log).unwrap().replace("Soup for dinner", "The crash in the parser, an error");
    std::fs::write(&log, text).unwrap();
    assert!(place.found("a recipe").await.is_empty(), "the old text is no longer there to show");
    place.round().await.unwrap();
    assert_eq!((place.on_disk(), place.found("a bug").await), (1, vec![kept.id]));
}

/// The switch off keeps the index, for turning it on again, but not what is deleted meanwhile.
#[tokio::test]
async fn deletions_reach_a_kept_index_with_the_switch_off_and_nothing_is_sent() {
    let server = serve(answer).await;
    let mut place = place(POLITE).using(&server);
    let (one, two) = (place.store.create("One").unwrap(), place.store.create("Two").unwrap());
    let gone = place.say(&one.id, "The trail to the summit");
    place.say(&one.id, "Soup for dinner");
    place.say(&two.id, "A walk along the path");
    place.round().await.unwrap();
    place.meaning.set_on(false).unwrap();
    place.restarted();
    let requests = server.requests();
    place.round().await.unwrap();
    assert_eq!(place.on_disk(), 3);
    place.store.retract(&one.id, &gone.id).unwrap();
    place.round().await.unwrap();
    assert_eq!(place.on_disk(), 2);
    place.store.delete(&two.id).unwrap();
    place.round().await.unwrap();
    assert_eq!((place.on_disk(), server.requests()), (1, requests));
    assert!(lock(&place.meaning.state).index.is_none(), "nothing is held in memory");
}

/// The store tells the running task, so a deletion does not wait for the next look.
#[tokio::test]
async fn the_running_task_drops_a_deleted_conversation() {
    let server = serve(answer).await;
    let place = place(POLITE).using(&server);
    let (one, two) = (place.store.create("One").unwrap(), place.store.create("Two").unwrap());
    place.say(&one.id, "Soup for dinner");
    place.say(&two.id, "A walk along the path");
    let task = tokio::spawn(place.meaning.clone().run(Duration::ZERO));
    until("both are indexed", || place.meaning.status().phase == Phase::Ready && place.on_disk() == 2).await;
    place.store.delete(&two.id).unwrap();
    // Other tests delete things too and may take this one's signal, so it is given again.
    until("the deleted one leaves", || { deleted_something(); place.on_disk() == 1 }).await;
    // And one turned off, then deleted, leaves no file and no index in memory.
    place.meaning.delete().await.unwrap();
    assert!(!place.meaning.folder.exists() && !place.config.get().meaning_search);
    task.abort();
}

#[tokio::test]
async fn a_server_that_fails_midway_loses_nothing_and_goes_on_later() {
    let answered = Arc::new(AtomicUsize::new(0));
    let broken = Arc::new(AtomicBool::new(true));
    let (count, down) = (answered.clone(), broken.clone());
    let server = serve(move |path, body| {
        // The test text and one request with messages are answered, then everything fails.
        if path.contains("embed") && count.fetch_add(1, Ordering::SeqCst) >= 2 && down.load(Ordering::SeqCst) {
            return (500, String::new(), json!({ "error": "out of memory" }).to_string());
        }
        answer(path, body)
    }).await;
    let place = place(POLITE).using(&server);
    let chat = place.store.create("Long").unwrap();
    for n in 0..BATCH + 3 {
        place.say(&chat.id, &format!("Trail number {n}"));
    }
    let error = place.round().await.unwrap_err();
    assert!(error.contains("out of memory"), "{error}");
    assert_eq!(place.on_disk(), BATCH);
    let status = place.meaning.status();
    assert_eq!((status.indexed, status.total, status.skipped), (BATCH, BATCH + 3, 0));
    let found = place.meaning.search("a hike").await.unwrap();
    assert!(found.hits.is_empty() && found.problem.unwrap().contains("out of memory"));

    broken.store(false, Ordering::SeqCst);
    server.seen.lock().unwrap().clear();
    place.round().await.unwrap();
    assert_eq!((place.on_disk(), server.texts().len()), (BATCH + 3, 3), "only the ones that were missing are sent");
}

#[tokio::test]
async fn vectors_of_another_size_are_never_mixed_in() {
    let grown = Arc::new(AtomicBool::new(false));
    let longer = grown.clone();
    let server = serve(move |path, body| {
        let texts = body["input"].as_array().map_or(0, Vec::len);
        // The test text still gets the old size: only the messages come back longer.
        if longer.load(Ordering::SeqCst) && path == "/v1/embeddings" && body["input"][0] != embed::PROBE {
            return ok(json!({ "data": vec![json!({ "embedding": [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0] }); texts] }));
        }
        answer(path, body)
    }).await;
    let place = place(POLITE).using(&server);
    let chat = place.store.create("Sunday").unwrap();
    place.say(&chat.id, "A hike to the summit");
    place.round().await.unwrap();
    let before = std::fs::read(place.meaning.file()).unwrap();
    grown.store(true, Ordering::SeqCst);
    place.say(&chat.id, "Bread from the oven");
    assert!(place.round().await.unwrap_err().contains("another size"));
    assert_eq!(std::fs::read(place.meaning.file()).unwrap(), before);
    assert!(place.meaning.search("a hike").await.unwrap().problem.unwrap().contains("another size"));
}

#[tokio::test]
async fn another_model_under_the_same_name_or_a_new_choice_makes_the_index_again() {
    let other = Arc::new(AtomicBool::new(false));
    let turned = other.clone();
    let server = serve(move |path, body| {
        if turned.load(Ordering::SeqCst) && path == "/v1/embeddings" {
            // The same size, and numbers that mean something else.
            let vectors: Vec<_> = body["input"].as_array().unwrap().iter()
                .map(|text| { let mut v = crate::meaning_embed::scripted::topics(text.as_str().unwrap()); v.reverse(); json!({ "embedding": v }) }).collect();
            return ok(json!({ "data": vectors }));
        }
        answer(path, body)
    }).await;
    let place = place(POLITE).using(&server);
    let chat = place.store.create("Sunday").unwrap();
    let hike = place.say(&chat.id, "A hike to the summit");
    place.round().await.unwrap();
    other.store(true, Ordering::SeqCst);
    place.say(&chat.id, "Bread from the oven");
    server.seen.lock().unwrap().clear();
    place.round().await.unwrap();
    assert_eq!((server.texts().len(), place.on_disk()), (2, 2), "both are asked for again");
    assert_eq!(place.found("the trail").await[0], hike.id);

    server.seen.lock().unwrap().clear();
    place.meaning.choose(&server.url, "topics-two").await.unwrap();
    assert!(place.meaning.search("the trail").await.unwrap().hits.is_empty(), "the old model's index is not used");
    place.round().await.unwrap();
    assert_eq!(server.texts().len(), 2);
    assert_eq!(place.found("the trail").await[0], hike.id);
}

#[tokio::test]
async fn a_damaged_index_is_made_again() {
    let server = serve(answer).await;
    let mut place = place(POLITE).using(&server);
    let chat = place.store.create("Sunday").unwrap();
    let hike = place.say(&chat.id, "A hike to the summit");
    place.say(&chat.id, "Bread from the oven");
    place.say(&chat.id, "The invoice");
    place.round().await.unwrap();
    let whole = std::fs::read(place.meaning.file()).unwrap();
    let mut flipped = whole.clone();
    flipped[whole.len() - 20] ^= 1;
    // What is in the file, and how many of the three messages have to be sent again.
    for (what, bytes, again) in [
        ("not an index", b"hello".to_vec(), 3), ("empty", vec![], 3), ("zeros", vec![0; whole.len()], 3), ("only the start", whole[..20].to_vec(), 3),
        ("cut inside the last record", whole[..whole.len() - 7].to_vec(), 1), ("one bit changed in the last", flipped, 1),
        ("rubbish at the end", [whole.as_slice(), b"rubbish"].concat(), 0),
    ] {
        std::fs::write(place.meaning.file(), bytes).unwrap();
        place.restarted();
        server.seen.lock().unwrap().clear();
        // A search before the repair does not trust it either.
        let _ = place.meaning.search("a hike").await.unwrap();
        server.seen.lock().unwrap().clear();
        place.round().await.unwrap();
        assert_eq!((server.texts().len(), place.on_disk()), (again, 3), "{what}");
        assert_eq!(std::fs::metadata(place.meaning.file()).unwrap().len() as usize, whole.len(), "{what}");
        assert_eq!(place.found("a hike").await[0], hike.id, "{what}");
    }
}

#[tokio::test]
async fn a_text_the_model_will_not_take_is_shortened_or_left_out_once() {
    let server = serve(|path, body| {
        let texts = || body["input"].as_array().unwrap().iter().map(|text| text.as_str().unwrap().to_string());
        // Long texts are too much for this model, and one word makes it fail whatever the length.
        if path == "/v1/embeddings" && texts().any(|text| text.chars().count() > 600 || text.contains("poison")) {
            return (400, String::new(), json!({ "error": { "message": "input is too large" } }).to_string());
        }
        answer(path, body)
    }).await;
    let place = place(POLITE).using(&server);
    let chat = place.store.create("Sunday").unwrap();
    let long = place.say(&chat.id, &format!("The trail {}", "goes on and ".repeat(70)));
    place.say(&chat.id, &"poison ".repeat(20));
    let short = place.say(&chat.id, "Bread from the oven");
    place.round().await.unwrap();
    assert_eq!(place.found("a hike").await[0], long.id);
    assert_eq!(place.found("a recipe").await[0], short.id);
    let status = place.meaning.status();
    assert_eq!((status.phase, status.indexed, status.skipped), (Phase::Ready, 3, 1));
    let requests = server.requests();
    place.round().await.unwrap();
    assert_eq!(server.requests(), requests, "the one left out is not asked for again and again");
}

#[tokio::test]
async fn a_long_message_is_found_by_its_end_and_a_secret_in_it_is_never_sent() {
    let server = serve(answer).await;
    let place = place(POLITE).using(&server);
    let chat = place.store.create("Notes").unwrap();
    let key = format!("ghp_{}", "a1B2".repeat(9));
    let text = format!("{} token {key} {} and at last the summit path", "filler words here ".repeat(54), "more filler text ".repeat(120));
    let note = place.say(&chat.id, &text);
    place.round().await.unwrap();
    let sent = server.texts();
    assert!(sent.len() > 2 && sent.iter().all(|piece| piece.chars().count() <= PIECE));
    assert!(!sent.concat().contains("ghp_") && !sent.concat().contains("a1B2a1B2") && sent.concat().contains("[REDACTED"));
    let found = place.meaning.search(&format!("a hike {key}")).await.unwrap();
    assert_eq!((found.hits[0].event.clone(), found.hits.len()), (note.id, 1), "one result for one message");
    assert!(found.hits[0].snippet.starts_with('…'));
    assert!(!server.texts().last().unwrap().contains("ghp_"), "nor in the question");
}

#[test]
fn a_message_is_cut_at_spaces_with_nothing_lost() {
    assert_eq!(pieces("  short  "), ["short"]);
    let text = (0..900).map(|n| format!("word{n}")).collect::<Vec<_>>().join(" ");
    let cut = pieces(&text);
    assert!(cut.len() > 5 && cut.len() <= most_pieces(text.chars().count()));
    for word in text.split(' ') {
        assert!(cut.iter().any(|piece| piece.split(' ').any(|w| w == word)), "{word}");
    }
    // One long run with no space in it, and more text than is indexed.
    let run = "é".repeat(5000);
    assert!(pieces(&run).iter().all(|piece| piece.chars().count() <= PIECE) && pieces(&run).len() <= most_pieces(5000));
    assert_eq!((pieces(&"a b ".repeat(20_000)).len(), most_pieces(80_000), most_pieces(1000), most_pieces(1001)), (MAX_PIECES, MAX_PIECES, 1, 2));
    assert_eq!(one_line("a\n\n  b\tc"), "a b c");
}

#[tokio::test]
async fn at_its_cap_the_index_keeps_the_newest_messages() {
    let server = serve(answer).await;
    let mut place = place(POLITE).using(&server);
    // Room for about twenty short messages from this model.
    Arc::get_mut(&mut place.meaning).unwrap().cap = 100 + 20 * record_size(5);
    let chat = place.store.create("Long").unwrap();
    let mut said = Vec::new();
    for n in 0..30 {
        said.push(place.said_at(&chat.id, &format!("Trail {n}"), 1_000 + n));
    }
    place.round().await.unwrap();
    let status = place.meaning.status();
    assert!((15..=20).contains(&status.indexed) && status.indexed + status.left_out == 30, "{status:?}");
    assert!(status.bytes <= status.cap_bytes);
    let sent = server.texts().len();
    assert_eq!(sent, status.indexed, "what does not fit is not sent");
    for n in 30..40 {
        said.push(place.said_at(&chat.id, &format!("Trail {n}"), 1_000 + n));
        place.round().await.unwrap();
        let status = place.meaning.status();
        assert!(status.phase == Phase::Ready && status.bytes <= status.cap_bytes, "{status:?}");
    }
    assert_eq!(server.texts().len(), sent + 10, "making room never sends an old message again");
    let found = place.found("a hike").await;
    assert!(found.contains(said.last().unwrap()) && !found.contains(&said[0]));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn indexing_gives_way_to_a_local_ai_and_drops_the_request_under_way() {
    static ANSWERING: AtomicBool = AtomicBool::new(true);
    // The first request with a message in it is held until the local AI has started.
    let held = Arc::new(AtomicUsize::new(0));
    let count = held.clone();
    let server = serve(move |path, body| {
        if path == "/v1/embeddings" && body["input"][0] != embed::PROBE && count.fetch_add(1, Ordering::SeqCst) == 0 {
            ANSWERING.store(true, Ordering::SeqCst);
            // Held until the test has seen it give way, so the reply always comes too late.
            // The runtime is told, or work queued behind this thread would wait with it.
            tokio::task::block_in_place(|| {
                let started = Instant::now();
                while ANSWERING.load(Ordering::SeqCst) && started.elapsed() < Duration::from_secs(120) {
                    std::thread::sleep(Duration::from_millis(10));
                }
            });
        }
        answer(path, body)
    }).await;
    let place = place(Manners { answering: || ANSWERING.load(Ordering::SeqCst), short_of_memory: || false }).using(&server);
    let chat = place.store.create("Sunday").unwrap();
    let hike = place.say(&chat.id, "A hike to the summit");
    let task = tokio::spawn(place.meaning.clone().run(Duration::ZERO));
    until("it waits", || place.meaning.status().phase == Phase::Waiting).await;
    assert!(place.meaning.status().note.contains("local AI"));
    assert_eq!(server.requests(), 0, "nothing is sent while a local AI answers");
    ANSWERING.store(false, Ordering::SeqCst);
    until("a request is under way", || held.load(Ordering::SeqCst) == 1).await;
    until("it gives way", || place.meaning.status().phase == Phase::Waiting).await;
    assert_eq!(place.on_disk(), 0);
    ANSWERING.store(false, Ordering::SeqCst);
    until("it goes on", || place.meaning.status().phase == Phase::Ready).await;
    assert_eq!((held.load(Ordering::SeqCst), place.found("the trail").await), (2, vec![hike.id]));
    task.abort();
}

#[tokio::test]
async fn pause_the_switch_and_delete_stop_the_indexing() {
    let server = serve(answer).await;
    let place = place(POLITE).using(&server);
    let chat = place.store.create("Sunday").unwrap();
    place.say(&chat.id, "A hike to the summit");
    place.meaning.pause(true);
    place.round().await.unwrap();
    assert_eq!((place.meaning.status().phase, place.meaning.status().total, server.requests()), (Phase::Paused, 1, 0));
    place.meaning.pause(false);
    place.round().await.unwrap();
    assert_eq!((place.meaning.status().phase, place.on_disk()), (Phase::Ready, 1));

    // Settings that changed while a batch was out: nothing of it is written, even after Delete.
    let old = place.meaning.settings();
    place.meaning.delete().await.unwrap();
    let late = Message { conversation: [1; 16], message: [2; 16], text: [3; 8], pieces: vec![vec![1.0; 5]] };
    assert_eq!(place.meaning.add(vec![late], &old.stop), Ok(false));
    assert!(matches!(place.meaning.look_now(&old), Err(Halt::Stopped)));
    assert!(!place.meaning.folder.exists());
    assert_eq!((place.meaning.status().phase, place.meaning.status().indexed), (Phase::Off, 0));
    // The conversation itself is untouched, and the model is remembered for the next time.
    assert_eq!((place.store.load(&chat.id).unwrap().len(), place.config.get().meaning_model.as_str()), (1, "topics"));
}

/// What the background task costs on a large history, without the model: reading everything the
/// first time, and looking again when nothing changed. Half of the messages are long enough for
/// two pieces.
#[tokio::test]
#[ignore = "a measurement, run by hand"]
async fn the_cost_of_a_look() {
    const CHATS: u64 = 400;
    const EACH: u64 = 200;
    let place = place(POLITE);
    let mut bytes = 0;
    for chat in 0..CHATS {
        let id = place.store.create(&format!("Chat {chat}")).unwrap().id;
        let log: String = (0..EACH).map(|n| {
            let text = format!("Message {n} of chat {chat}. {}", "Some words about a trail and its summit. ".repeat(if n % 2 == 0 { 5 } else { 30 }));
            json!({ "id": uuid::Uuid::new_v4(), "seq": n + 1, "ts": chat * EACH + n, "conversation": id, "sender": "human", "kind": "message", "text": text }).to_string() + "\n"
        }).collect();
        bytes += log.len();
        std::fs::write(place.store.log_file(&id).unwrap(), log).unwrap();
    }
    place.config.set_meaning_search(true).unwrap();
    place.config.set_meaning_model("http://127.0.0.1:9", "topics").unwrap();
    println!("{} messages in {CHATS} conversations, {:.0} MB of logs", CHATS * EACH, bytes as f64 / 1e6);
    for what in ["the first look", "the next look, nothing changed"] {
        let started = Instant::now();
        let missing = place.meaning.look_now(&place.meaning.settings()).unwrap_or_default();
        println!("{what}: {:?} ({} to index)", started.elapsed(), missing.iter().map(|(_, plans)| plans.len()).sum::<usize>());
    }
}
