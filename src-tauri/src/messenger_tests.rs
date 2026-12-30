//! The bridges against services on this computer that speak as Telegram, Discord and Matrix do.

use super::*;
use crate::fake_web::{ok, serve as fake, Answer, Asked, Server};
use crate::test_support::{played, Bench};
use serde_json::{json, Value};

const PERSON: &str = "70001";
const STRANGER: &str = "70002";

/// Built here, so that nothing in this file looks like a token.
fn telegram_token() -> String {
    format!("123456:{}", "Ab3_".repeat(9))
}

/// A service with a list of messages, in the words of each of the three.
#[derive(Default)]
struct World {
    /// Sender, text, when, and more fields for the message.
    inbox: Vec<(String, String, u64, Value)>,
    sent: Vec<String>,
    members: Vec<&'static str>,
    invited: bool,
    /// What the next request is refused with, once.
    refuse: Option<Answer>,
}
type Shared = Arc<Mutex<World>>;

fn telegram(world: &Shared, asked: &Asked) -> Answer {
    let mut world = world.lock().unwrap();
    let Some(method) = asked.path.strip_prefix(&format!("/bot{}/", telegram_token())) else {
        return (401, String::new(), json!({ "ok": false, "error_code": 401, "description": "Unauthorized" }).to_string());
    };
    if method != "getMe" {
        if let Some(refusal) = world.refuse.take() { return refusal; }
    }
    match method {
        "getMe" => ok(json!({ "ok": true, "result": { "id": 123456, "is_bot": true, "username": "council_bot" } })),
        "getUpdates" => {
            let offset = asked.json()["offset"].as_u64().unwrap_or(0);
            let updates: Vec<Value> = world.inbox.iter().enumerate().filter(|(at, _)| *at as u64 >= offset).map(|(at, (from, text, sent, more))| {
                let from: i64 = from.parse().unwrap();
                let mut message = json!({ "message_id": at, "date": sent / 1000, "text": text,
                    "from": { "id": from, "is_bot": false, "first_name": "Ada" }, "chat": { "id": from, "type": "private" } });
                message.as_object_mut().unwrap().extend(more.as_object().cloned().unwrap_or_default());
                json!({ "update_id": at, "message": message })
            }).collect();
            drop(world);
            if updates.is_empty() { std::thread::sleep(Duration::from_millis(30)); }
            ok(json!({ "ok": true, "result": updates }))
        }
        "sendMessage" => {
            assert_eq!(asked.json()["link_preview_options"]["is_disabled"], true);
            assert_eq!(asked.json()["chat_id"].to_string(), PERSON, "nothing goes to anyone else");
            world.sent.push(asked.json()["text"].as_str().unwrap().into());
            ok(json!({ "ok": true, "result": {} }))
        }
        other => panic!("asked Telegram for {other}"),
    }
}

const CHANNEL: &str = "700000000000000001";
const DISCORD_PERSON: &str = "700000000000000002";

fn discord_service(world: &Shared, asked: &Asked) -> Answer {
    if asked.header("authorization") != Some("Bot a-bot-token") {
        return (401, String::new(), json!({ "message": "401: Unauthorized", "code": 0 }).to_string());
    }
    assert!(asked.header("user-agent").unwrap().starts_with("DiscordBot ("));
    let mut world = world.lock().unwrap();
    let path = asked.path.split('?').next().unwrap();
    match (asked.method.as_str(), path) {
        ("GET", "/users/@me") => ok(json!({ "id": "700000000000000009", "bot": true, "username": "council" })),
        ("POST", "/users/@me/channels") => ok(json!({ "id": CHANNEL, "type": 1, "recipients": [{ "id": asked.json()["recipient_id"] }] })),
        ("GET", path) if path == format!("/channels/{CHANNEL}/messages") => {
            if let Some(refusal) = world.refuse.take() { return refusal; }
            let after: u64 = asked.query("after").unwrap().parse().unwrap();
            let mut found: Vec<Value> = world.inbox.iter().enumerate().filter_map(|(at, (from, text, sent, more))| {
                let id = discord::id_at(*sent).parse::<u64>().unwrap() + at as u64;
                (id > after).then(|| {
                    let mut message = json!({ "id": id.to_string(), "type": 0, "content": text, "author": { "id": from, "username": "ada" }, "edited_timestamp": null });
                    message.as_object_mut().unwrap().extend(more.as_object().cloned().unwrap_or_default());
                    message
                })
            }).collect();
            found.reverse();
            drop(world);
            std::thread::sleep(Duration::from_millis(20));
            ok(found.into())
        }
        ("POST", path) if path == format!("/channels/{CHANNEL}/messages") => {
            let body = asked.json();
            assert_eq!(body["allowed_mentions"]["parse"], json!([]));
            assert!(body["content"].as_str().unwrap().encode_utf16().count() <= 2_000, "Discord takes no more");
            world.sent.push(body["content"].as_str().unwrap().into());
            ok(json!({ "id": "1" }))
        }
        other => panic!("asked Discord for {other:?}"),
    }
}

const BOT: &str = "@council:example.org";
const MATRIX_PERSON: &str = "@ada:example.org";

fn matrix_service(world: &Shared, asked: &Asked) -> Answer {
    if asked.header("authorization") != Some("Bearer a-bot-token") {
        return (401, String::new(), json!({ "errcode": "M_UNKNOWN_TOKEN", "error": "Unknown token" }).to_string());
    }
    let mut world = world.lock().unwrap();
    let path = asked.path.split('?').next().unwrap();
    match (asked.method.as_str(), path) {
        ("GET", "/_matrix/client/v3/account/whoami") => ok(json!({ "user_id": BOT })),
        ("GET", "/_matrix/client/v3/sync") => {
            let since: usize = asked.query("since").map_or(0, |since| since.trim_start_matches('s').parse().unwrap());
            let mut rooms = json!({});
            if world.invited {
                for (room, by) in [("!room:example.org", MATRIX_PERSON), ("!trap:example.org", "@eve:example.org")] {
                    rooms["invite"][room] = json!({ "invite_state": { "events": [{ "type": "m.room.member", "state_key": BOT, "sender": by, "content": { "membership": "invite" } }] } });
                }
            }
            let events: Vec<Value> = world.inbox.iter().enumerate().skip(since).map(|(at, (from, text, sent, more))| {
                let mut event = json!({ "event_id": format!("$e{at}"), "type": "m.room.message", "sender": from, "origin_server_ts": sent, "content": { "msgtype": "m.text", "body": text } });
                event.as_object_mut().unwrap().extend(more.as_object().cloned().unwrap_or_default());
                event
            }).collect();
            rooms["join"]["!room:example.org"] = json!({ "timeline": { "events": events } });
            let next = format!("s{}", world.inbox.len());
            drop(world);
            std::thread::sleep(Duration::from_millis(20));
            ok(json!({ "next_batch": next, "rooms": rooms }))
        }
        ("POST", "/_matrix/client/v3/rooms/%21room%3Aexample%2Eorg/join") => { world.invited = false; world.members.push(BOT); ok(json!({ "room_id": "!room:example.org" })) }
        ("GET", "/_matrix/client/v3/rooms/%21room%3Aexample%2Eorg/joined_members") => {
            ok(json!({ "joined": world.members.iter().map(|member| (member.to_string(), json!({}))).collect::<serde_json::Map<_, _>>() }))
        }
        ("PUT", path) if path.starts_with("/_matrix/client/v3/rooms/%21room%3Aexample%2Eorg/send/m.room.message/") => {
            world.sent.push(asked.json()["body"].as_str().unwrap().into());
            ok(json!({ "event_id": "$x" }))
        }
        other => panic!("asked Matrix for {other:?}"),
    }
}

struct Phone {
    bench: Bench,
    world: Shared,
    server: Server,
    kind: Kind,
    chat: String,
    person: &'static str,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Phone {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Phone {
    async fn new(kind: Kind, says: impl Fn(&str, &[crate::store::Event]) -> String + Send + Sync + 'static) -> Phone {
        let bench = played(r#"{"members":["claude"]}"#, says);
        let engine = bench.engine.clone();
        for switch in [SWITCH, crate::vault::SWITCH] {
            crate::features::set(&engine.data, switch, true).unwrap();
        }
        crate::vault::for_tests(&engine.data);
        let chat = engine.store.create("Work").unwrap().id;
        let world: Shared = Arc::new(Mutex::new(World { members: vec![MATRIX_PERSON], ..Default::default() }));
        let spoken = world.clone();
        let server = fake(move |asked| match kind {
            Kind::Telegram => telegram(&spoken, asked),
            Kind::Discord => discord_service(&spoken, asked),
            Kind::Matrix => matrix_service(&spoken, asked),
        }).await;
        let task = tokio::spawn(super::serve(engine));
        let person = match kind { Kind::Telegram => PERSON, Kind::Discord => DISCORD_PERSON, Kind::Matrix => MATRIX_PERSON };
        Phone { bench, world, server, kind, chat, person, task }
    }

    fn data(&self) -> &Path {
        &self.bench.engine.data
    }

    fn row(&self) -> Row {
        view(self.data()).unwrap().bridges.into_iter().find(|row| row.service == self.kind).unwrap()
    }

    async fn connect(&self) -> Result<(), String> {
        let host = http::host_of(&self.server.url);
        crate::window_engine::test_dialog::expect(&host, true);
        let token = if self.kind == Kind::Telegram { telegram_token() } else { "a-bot-token".into() };
        let person = if self.kind == Kind::Telegram { "" } else { self.person };
        act(&self.bench.engine, Step::Connect { service: self.kind, server: self.server.url.clone(), token, person: person.into() }).await
    }

    fn write(&self, from: &str, text: &str, age_ms: u64, more: Value) {
        self.world.lock().unwrap().inbox.push((from.into(), text.into(), crate::store::now_ms() - age_ms, more));
    }

    fn say(&self, text: &str) {
        self.write(self.person, text, 0, json!({}));
    }

    async fn wait(&self, what: &str, done: impl Fn(&Phone) -> bool) {
        for _ in 0..1_500 {
            if done(self) { return; }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("{what} never came: {:?}, {:?}, {:?}", self.world.lock().unwrap().sent, self.row(), self.bench.texts(&self.chat));
    }

    async fn hears(&self, words: &str) {
        self.wait(words, |phone| phone.world.lock().unwrap().sent.iter().any(|text| text.contains(words))).await;
    }

    async fn paired(self) -> Phone {
        self.connect().await.unwrap();
        self.wait("the first look", |phone| live(phone.data(), phone.kind, |live| live.connected)).await;
        self.say(&self.row().code);
        self.wait("the pairing", |phone| phone.row().state == "on").await;
        self.hears("this chat is paired").await;
        self
    }
}

fn echo(agent: &str, events: &[crate::store::Event]) -> String {
    let asked = events.iter().rev().find(|event| event.sender == "human").map(|event| event.text.clone()).unwrap_or_default();
    format!("{agent} heard: {asked}")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_bridge_pairs_one_chat_and_carries_a_question_and_its_answer() {
    for kind in KINDS {
        let phone = Phone::new(kind, echo).await;
        phone.world.lock().unwrap().invited = true;
        let phone = phone.paired().await;
        phone.say("How far is the parser?");
        phone.hears("heard: How far is the parser?").await;
        let events = phone.bench.engine.store.load(&phone.chat).unwrap();
        let question = events.iter().find(|event| event.sender == "human").unwrap();
        assert_eq!((question.text.as_str(), question.via.as_deref()), ("How far is the parser?", Some(kind.name())));
        // What is asked at the computer is not sent by itself.
        phone.bench.idle(&phone.chat).await;
        phone.bench.engine.send(&phone.chat, "Written at the desk", vec!["claude".into()], 1).unwrap();
        phone.bench.until(|events| events.iter().any(|event| event.sender == "claude" && event.text.contains("at the desk"))).await;
        phone.say("status");
        phone.hears("Tasks: 0 of 0").await;
        let world = phone.world.lock().unwrap();
        assert!(!world.sent.iter().any(|text| text.contains("at the desk")), "{:?}", world.sent);
        assert_eq!(world.sent.iter().filter(|text| text.contains("heard: How far")).count(), 1, "one answer, once");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn strangers_old_words_repeats_forwards_and_edits_reach_no_ai() {
    for kind in KINDS {
        let phone = Phone::new(kind, echo).await;
        phone.world.lock().unwrap().invited = true;
        let phone = phone.paired().await;
        let stranger = match kind { Kind::Telegram => STRANGER, Kind::Discord => "700000000000000003", Kind::Matrix => "@eve:example.org" };
        phone.write(stranger, "stranger says hello", 0, json!({}));
        // Telegram and Matrix hand over what was written while nobody looked. Discord's ids hold
        // the time, so an old one is not even asked for.
        if kind != Kind::Discord {
            phone.write(phone.person, "old words", guard::MAX_AGE_MS + 60_000, json!({}));
            phone.hears("came too late").await;
        }
        phone.write(phone.person, "forwarded words", 0, match kind {
            Kind::Telegram => json!({ "forward_origin": { "type": "user" } }),
            Kind::Discord => json!({ "message_snapshots": [] }),
            Kind::Matrix => json!({ "content": { "msgtype": "m.text", "body": "forwarded words", "m.relates_to": { "rel_type": "m.replace" } } }),
        });
        phone.hears("was not taken").await;
        phone.say("a real question");
        phone.hears("heard: a real question").await;
        // The service forgets how far it was read and sends everything again.
        let path = ledger_path(phone.data(), kind);
        let mut kept: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let (sent, asked) = (phone.world.lock().unwrap().sent.len(), phone.server.seen.lock().unwrap().len());
        crate::features::set(phone.data(), SWITCH, false).unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        kept["cursor"] = match kind { Kind::Telegram => "0".into(), Kind::Discord => Value::Null, Kind::Matrix => "s0".into() };
        std::fs::write(&path, kept.to_string()).unwrap();
        crate::features::set(phone.data(), SWITCH, true).unwrap();
        phone.wait("another look", |phone| phone.server.seen.lock().unwrap().len() > asked + 6).await;
        let world = phone.world.lock().unwrap();
        assert_eq!(world.sent.len(), sent, "{:?}", world.sent);
        assert!(!world.sent.iter().any(|text| text.contains("stranger") || text.contains("heard: old") || text.contains("heard: forwarded")), "{:?}", world.sent);
        drop(world);
        let texts = phone.bench.texts(&phone.chat).join("\n");
        assert!(texts.contains("a real question") && !texts.contains("old words") && !texts.contains("stranger says") && !texts.contains("forwarded words"), "{texts}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_the_right_code_pairs_and_guessing_ends_it() {
    let phone = Phone::new(Kind::Telegram, echo).await;
    phone.connect().await.unwrap();
    let code = phone.row().code;
    assert_eq!((phone.row().state, code.len()), ("pairing", 8));
    phone.write(STRANGER, "/start", 0, json!({}));
    for guess in 0..MAX_WRONG {
        phone.write(STRANGER, &format!("GUESS{guess:03}"), 0, json!({}));
    }
    phone.wait("the end of the pairing", |phone| phone.row().state == "failed").await;
    assert!(phone.row().detail.contains("Too many wrong codes"), "{}", phone.row().detail);
    phone.write(PERSON, &code, 0, json!({}));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(link(phone.data(), Kind::Telegram).unwrap().unwrap().chat.is_empty());
    assert!(phone.world.lock().unwrap().sent.is_empty(), "a stranger learns nothing");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_request_is_answered_by_its_mark_and_only_after_it_was_shown() {
    let phone = Phone::new(Kind::Telegram, |_, events| {
        match events.iter().rev().find(|event| event.sender == "human").map(|event| event.text.as_str()).unwrap_or_default() {
            text if text.starts_with("Approved:") => "Done as approved.".into(),
            text if text.starts_with("Plan") => format!("Here it is.\nREQUEST: Move the old notes?\nREQUEST: {} Rotate the key", crate::prompt::HUMAN_ONLY_REQUEST_MARKER),
            _ => "Fine.".into(),
        }
    }).await.paired().await;
    phone.bench.engine.send(&phone.chat, "Plan the week", vec!["claude".into()], 1).unwrap();
    phone.bench.until(|events| events.iter().any(|event| !event.requests.is_empty())).await;
    phone.bench.idle(&phone.chat).await;
    let events = phone.bench.engine.store.load(&phone.chat).unwrap();
    let (requests, elsewhere) = waiting(&phone.bench.engine);
    assert_eq!((requests.len(), elsewhere), (1, 1), "what is for the person alone stays at the computer");
    let mark = requests[0].tag.clone();
    phone.say(&format!("approve {mark}"));
    phone.hears("was not shown a request with that mark").await;
    phone.say("yes");
    phone.hears("say which one").await;
    phone.say("Approved: Move the old notes?");
    phone.hears("reads like an approval given at the computer").await;
    assert_eq!(phone.bench.engine.store.load(&phone.chat).unwrap().iter().filter(|event| event.sender == "human").count(), 1, "none of these was posted");
    phone.say("requests");
    phone.hears(&format!("approve {mark}")).await;
    phone.hears("1 more can only be answered at the computer").await;
    assert!(!phone.world.lock().unwrap().sent.iter().any(|text| text.contains("Rotate the key")));
    phone.say(&format!("/approve {mark}"));
    phone.hears("Done as approved.").await;
    let answer = phone.bench.engine.store.load(&phone.chat).unwrap().into_iter().rfind(|event| event.sender == "human").unwrap();
    assert_eq!((answer.text.as_str(), answer.via.as_deref()), ("Approved: Move the old notes?", Some("Telegram")));
    assert!(answer.seq > events.last().unwrap().seq);
    phone.say(&format!("approve {mark}"));
    phone.hears("does not wait any more").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_token_stays_in_the_vault_and_out_of_everything_else() {
    let phone = Phone::new(Kind::Telegram, echo).await;
    assert!(phone.connect().await.is_ok());
    let token = telegram_token();
    let secret = token.split_once(':').unwrap().1.to_owned();
    for file in std::fs::read_dir(folder(phone.data())).unwrap().flatten() {
        assert!(!std::fs::read_to_string(file.path()).unwrap().contains(&secret), "{:?}", file.path());
    }
    assert!(!std::fs::read_to_string(phone.data().join("vault.json")).unwrap().contains(&secret));
    // A service that says the token back, and one that is not there at all.
    phone.world.lock().unwrap().refuse = Some((403, String::new(), json!({ "ok": false, "description": format!("Forbidden for {token}") }).to_string()));
    phone.wait("the refusal", |phone| phone.row().state == "failed").await;
    assert!(phone.row().detail.contains("refused (HTTP 403)") && !phone.row().detail.contains(&secret), "{}", phone.row().detail);
    // Two programs asking at once is over soon, so the bridge tries again by itself.
    let clash = fake(|_| (409, String::new(), json!({ "ok": false, "description": "Conflict" }).to_string())).await;
    let twice = Kind::Telegram.service(&clash.url, Zeroizing::new(token.clone())).unwrap();
    assert!(matches!(telegram::sign_in(&twice).await, Err(Failure::Other(_))));
    let gone = Kind::Telegram.service("http://127.0.0.1:9", Zeroizing::new(token)).unwrap();
    let why = telegram::sign_in(&gone).await.unwrap_err().to_string();
    assert!(why.contains("cannot be reached") && !why.contains(&secret) && !why.contains("127.0.0.1"), "{why}");
    act(&phone.bench.engine, Step::Disconnect { service: Kind::Telegram }).await.unwrap();
    assert!(crate::vault::names(phone.data(), KEPT_AS).is_empty() && phone.row().state == "off");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nothing_connects_without_a_yes_a_vault_or_a_bot() {
    let phone = Phone::new(Kind::Discord, echo).await;
    let step = |token: &str, person: &str| Step::Connect { service: Kind::Discord, server: phone.server.url.clone(), token: token.into(), person: person.into() };
    let engine = &phone.bench.engine;
    // No dialog is expected yet, and without one the answer is no.
    assert!(act(engine, step("a-bot-token", DISCORD_PERSON)).await.unwrap_err().contains("Nothing was connected"));
    assert!(act(engine, step("a-bot-token", "ada")).await.unwrap_err().contains("user id"));
    assert!(act(engine, step("two\nlines", DISCORD_PERSON)).await.is_err());
    assert_eq!(phone.server.seen.lock().unwrap().len(), 0, "nothing was sent before the yes");
    crate::window_engine::test_dialog::expect(&http::host_of(&phone.server.url), true);
    assert!(act(engine, step("another-token", DISCORD_PERSON)).await.unwrap_err().contains("HTTP 401"));
    assert!(crate::vault::names(phone.data(), KEPT_AS).is_empty(), "a token that does not work is not kept");
    crate::features::set(&engine.data, crate::vault::SWITCH, false).unwrap();
    assert!(act(engine, step("a-bot-token", DISCORD_PERSON)).await.unwrap_err().contains("Secrets vault"));
    let far = Step::Connect { service: Kind::Telegram, server: "https://example.org".into(), token: telegram_token(), person: String::new() };
    crate::features::set(&engine.data, crate::vault::SWITCH, true).unwrap();
    assert!(act(engine, far).await.unwrap_err().contains("on this computer"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn matrix_joins_only_the_persons_room_and_sends_nothing_once_others_are_in_it() {
    let phone = Phone::new(Kind::Matrix, echo).await;
    phone.world.lock().unwrap().invited = true;
    let phone = phone.paired().await;
    assert!(!phone.server.seen.lock().unwrap().iter().any(|asked| asked.path.contains("trap")), "someone else's invitation is left alone");
    phone.world.lock().unwrap().members.push("@eve:example.org");
    phone.say("Is anyone else here?");
    phone.wait("the stop", |phone| phone.row().state == "failed").await;
    assert!(phone.row().detail.contains("does not hold you and the bot alone"), "{}", phone.row().detail);
    assert!(!phone.world.lock().unwrap().sent.iter().any(|text| text.contains("anyone else")));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_encrypted_matrix_room_is_refused_in_plain_words() {
    let phone = Phone::new(Kind::Matrix, echo).await;
    phone.connect().await.unwrap();
    phone.wait("the first look", |phone| live(phone.data(), phone.kind, |live| live.connected)).await;
    phone.write(MATRIX_PERSON, "", 0, json!({ "type": "m.room.encrypted", "content": { "algorithm": "m.megolm.v1.aes-sha2" } }));
    phone.wait("the refusal", |phone| phone.row().state == "failed").await;
    assert!(phone.row().detail.contains("encrypted"), "{}", phone.row().detail);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_service_that_asks_to_wait_is_given_time_and_the_answer_still_comes() {
    let phone = Phone::new(Kind::Telegram, echo).await.paired().await;
    phone.world.lock().unwrap().refuse = Some((429, String::new(), json!({ "ok": false, "description": "Too Many Requests", "parameters": { "retry_after": 1 } }).to_string()));
    phone.say("Patience?");
    phone.hears("heard: Patience?").await;
    assert_eq!(phone.world.lock().unwrap().sent.iter().filter(|text| text.contains("heard: Patience?")).count(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_person_may_follow_requests_or_everything_and_stop_the_ais() {
    let phone = Phone::new(Kind::Telegram, |_, _| "A desk answer.\nREQUEST: Tidy the folder?".into()).await.paired().await;
    act(&phone.bench.engine, Step::Follow { service: Kind::Telegram, follow: Follow::Requests }).await.unwrap();
    phone.bench.engine.send(&phone.chat, "At the desk", vec!["claude".into()], 1).unwrap();
    phone.hears("asks: Tidy the folder?").await;
    phone.bench.idle(&phone.chat).await;
    assert!(!phone.world.lock().unwrap().sent.iter().any(|text| text.contains("A desk answer")));
    act(&phone.bench.engine, Step::Follow { service: Kind::Telegram, follow: Follow::All }).await.unwrap();
    // The first look under the new choice marks where each conversation is.
    phone.wait("its place", |phone| std::fs::read_to_string(folder(phone.data()).join("telegram-sent.json")).is_ok_and(|text| text.contains(&phone.chat))).await;
    phone.bench.engine.send(&phone.chat, "Again", vec!["claude".into()], 1).unwrap();
    phone.hears("A desk answer.").await;
    phone.say("/stop");
    phone.hears("stay stopped until you write again").await;
    assert!(crate::held::is_held(phone.bench.engine.store.dir(), &phone.chat));
}

/// The words `src/features/phone-bridges/api.ts` sends and reads.
#[test]
fn the_window_and_the_engine_use_the_same_words() {
    for step in [
        json!({ "what": "connect", "service": "matrix", "server": "", "token": "t", "person": "" }), json!({ "what": "disconnect", "service": "telegram" }),
        json!({ "what": "test", "service": "discord" }), json!({ "what": "follow", "service": "telegram", "follow": "requests" }),
    ] {
        assert!(serde_json::from_value::<Step>(step.clone()).is_ok(), "{step}");
    }
    let data = crate::test_support::temp("bridge-words");
    let shown = serde_json::to_value(view(&data.0).unwrap()).unwrap();
    assert_eq!((&shown["bridges"][0]["service"], &shown["bridges"][0]["state"], &shown["bridges"][0]["follow"]), (&json!("telegram"), &json!("off"), &json!("asked")));
    assert!(shown["blocked"].as_str().unwrap().contains("Turn the phone bridges on"));
}
