use super::*;
use crate::apiagent::{self, Provider};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio_util::sync::CancellationToken;

pub(crate) const PIECES: &str = "text/event-stream; charset=utf-8";
const WHOLE: &str = "application/json";

pub(crate) struct Reply {
    status: &'static str,
    kind: &'static str,
    /// Sent one after another, so the reader sees each by itself.
    parts: Vec<Vec<u8>>,
    /// Hold the connection open after the last part instead of closing it.
    hold: bool,
}

pub(crate) fn reply(status: &'static str, kind: &'static str, parts: &[&str]) -> Reply {
    Reply { status, kind, parts: parts.iter().map(|part| part.as_bytes().to_vec()).collect(), hold: false }
}

fn whole(text: &str) -> String {
    json!({ "choices": [{ "message": { "content": text } }], "usage": { "prompt_tokens": 5, "completion_tokens": 2, "total_tokens": 7 } }).to_string()
}

pub(crate) fn piece(text: &str) -> String {
    format!("data: {}\n\n", json!({ "choices": [{ "index": 0, "delta": { "content": text }, "finish_reason": null }] }))
}

pub(crate) const STOP: &str = "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n";
const USED: &str = "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":5,\"completion_tokens\":2,\"total_tokens\":7}}\n\n";
const DONE: &str = "data: [DONE]\n\n";

/// Answers one request with each reply in turn; gives back the requests it was sent.
pub(crate) async fn server(replies: Vec<Reply>) -> (&'static str, tokio::task::JoinHandle<Vec<Value>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        let mut requests = Vec::new();
        for reply in replies {
            let mut socket = loop {
                let (socket, _) = listener.accept().await.unwrap();
                let mut socket = BufReader::new(socket);
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    if socket.read_line(&mut line).await.unwrap_or(0) == 0 || line.trim().is_empty() {
                        break;
                    }
                    if let Some((_, value)) = line.split_once(':').filter(|(name, _)| name.eq_ignore_ascii_case("content-length")) {
                        length = value.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; length];
                socket.read_exact(&mut body).await.unwrap();
                // Consilium also asks a local server about its models; only chats are scripted.
                match serde_json::from_slice::<Value>(&body) {
                    Ok(request) if request["messages"].is_array() => {
                        requests.push(request);
                        break socket;
                    }
                    _ => {
                        let _ = socket.write_all(b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").await;
                    }
                }
            };
            let head = format!("HTTP/1.1 {}\r\ncontent-type: {}\r\nconnection: close\r\n\r\n", reply.status, reply.kind);
            socket.write_all(head.as_bytes()).await.unwrap();
            for part in reply.parts {
                socket.write_all(&part).await.unwrap();
                socket.flush().await.unwrap();
                // Longer than drafts are held apart, so each part can be seen.
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            if reply.hold {
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_secs(600)).await;
                    drop(socket);
                });
            }
        }
        requests
    });
    (Box::leak(base.into_boxed_str()), task)
}

type Asked = Result<(String, Option<crate::store::TokenUsage>, String), String>;

/// One turn of a chat API at `base`, with the drafts it showed.
async fn ask(base: &'static str, live: bool) -> (Asked, Vec<String>) {
    let provider = Provider { base_url: base, env_var: "CONSILIUM_TEST_STREAM_KEY", key_page: "", prefer: &["test-model"], family: "test", local: false };
    ask_at(provider, live).await
}

/// A model on this computer.
pub(crate) fn local_provider(base: &'static str, model: &'static str) -> Provider {
    Provider { base_url: base, env_var: "", key_page: "", prefer: vec![model].leak(), family: "", local: true }
}

async fn ask_at(provider: Provider, live: bool) -> (Asked, Vec<String>) {
    watched(&provider, "test-model", live).await
}

pub(crate) async fn watched(provider: &Provider, model: &str, live: bool) -> (Asked, Vec<String>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let into = seen.clone();
    let sink: crate::draft::Sink = Arc::new(move |text| into.lock().unwrap().push(text));
    let cancel = CancellationToken::new();
    let work = apiagent::ask_for_test("Test", provider, "key", model, "rules", "request", &cancel);
    let answer = crate::draft::shown(live.then_some(sink), work).await;
    let seen = seen.lock().unwrap().clone();
    (answer, seen)
}

/// The drafts began empty and each was more of `answer` than the last. How many there were depends
/// on how fast this computer read the parts, so that is not checked.
pub(crate) fn assert_grew(seen: &[String], answer: &str) {
    assert_eq!(seen[0], "");
    assert!(seen.len() > 1 && seen.windows(2).all(|two| two[1].starts_with(&two[0]) && two[1] != two[0]), "{seen:?}");
    assert_eq!(seen.last().unwrap(), answer);
}

#[tokio::test]
async fn an_answer_in_pieces_is_shown_as_it_grows_and_read_as_a_whole() {
    let mut split = piece("Größe ist ").into_bytes();
    // Break the body inside the two bytes of a letter, and inside a line.
    let rest = split.split_off(split.iter().position(|byte| *byte == 0xC3).unwrap() + 1);
    let mut first = reply("200 OK", PIECES, &[": keep-alive\n\n"]);
    first.parts.extend([split, rest]);
    first.parts.extend([piece("drei. ").into_bytes(), [piece("Fertig."), STOP.into(), USED.into(), DONE.into()].concat().into_bytes()]);
    let (base, sent) = server(vec![first]).await;
    let (answer, seen) = ask(base, true).await;
    let (text, usage, _) = answer.unwrap();
    assert_eq!(text, "Größe ist drei. Fertig.");
    assert_eq!(usage.unwrap().total_tokens, 7);
    assert_grew(&seen, "Größe ist drei. Fertig.");
    let sent = sent.await.unwrap();
    assert_eq!((&sent[0]["stream"], &sent[0]["stream_options"]["include_usage"]), (&json!(true), &json!(true)));
}

#[tokio::test]
async fn without_a_draft_the_request_is_the_one_always_sent() {
    let (base, sent) = server(vec![reply("200 OK", WHOLE, &[&whole("Done.")])]).await;
    let (answer, seen) = ask(base, false).await;
    assert_eq!(answer.unwrap().0, "Done.");
    assert!(seen.is_empty());
    let sent = sent.await.unwrap();
    assert_eq!(sent[0]["stream"], false);
    assert!(sent[0].get("stream_options").is_none());
}

#[tokio::test]
async fn hidden_reasoning_is_kept_out_of_the_draft_and_the_answer() {
    let beside = "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"private plan \",\"content\":\"\"}}]}\n\n";
    let (base, _) = server(vec![reply("200 OK", PIECES, &[beside, &piece("<think>secret "), &piece("plan</think>The "), &piece("answer."), STOP, DONE])]).await;
    let (answer, seen) = ask(base, true).await;
    assert_eq!(answer.unwrap().0, "The answer.");
    assert!(seen.iter().all(|draft| !draft.contains("plan") && !draft.contains("secret")), "{seen:?}");
}

#[tokio::test]
async fn a_server_that_refuses_pieces_is_asked_plainly_and_not_asked_for_them_again() {
    let no = r#"{"error":{"message":"unknown field stream_options"}}"#;
    let (base, sent) = server(vec![
        reply("400 Bad Request", WHOLE, &[no]),
        reply("200 OK", WHOLE, &[&whole("Plain.")]),
        reply("200 OK", WHOLE, &[&whole("Again.")]),
    ]).await;
    assert_eq!(ask(base, true).await.0.unwrap().0, "Plain.");
    assert_eq!(ask(base, true).await.0.unwrap().0, "Again.");
    let asked: Vec<bool> = sent.await.unwrap().iter().map(|request| request["stream"] == true).collect();
    assert_eq!(asked, [true, false, false]);
}

#[tokio::test]
async fn a_refusal_for_another_reason_is_reported_as_before_and_not_held_against_the_server() {
    let no = r#"{"error":{"message":"model is retired"}}"#;
    let (base, sent) = server(vec![reply("400 Bad Request", WHOLE, &[no]), reply("400 Bad Request", WHOLE, &[no])]).await;
    let why = ask(base, true).await.0.unwrap_err();
    assert!(why.contains("model is retired"), "{why}");
    assert!(!refused(base));
    assert_eq!(sent.await.unwrap().len(), 2);
    // One about the key or the limit is not asked twice at all.
    let (base, sent) = server(vec![reply("429 Too Many Requests", WHOLE, &[r#"{"error":{"message":"slow down"}}"#])]).await;
    assert!(ask(base, true).await.0.is_err());
    assert_eq!(sent.await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_server_that_ignores_the_wish_and_answers_whole_is_read_as_before() {
    let (base, sent) = server(vec![reply("200 OK", WHOLE, &[&whole("Whole.")])]).await;
    let (answer, seen) = ask(base, true).await;
    assert_eq!(answer.unwrap().0, "Whole.");
    assert_eq!(seen, [""]);
    assert_eq!(sent.await.unwrap().len(), 1);
}

#[tokio::test]
async fn an_answer_that_stops_partway_is_never_taken_for_a_short_one() {
    // The server says so.
    let broken = "data: {\"error\":{\"message\":\"out of memory\"}}\n\n";
    let (base, _) = server(vec![reply("200 OK", PIECES, &[&piece("Run `rm -r build"), broken])]).await;
    let why = ask(base, true).await.0.unwrap_err();
    assert!(why.contains("broke off") && why.contains("out of memory"), "{why}");
    // It just ends: the whole is asked for, and that answer counts.
    let (base, sent) = server(vec![reply("200 OK", PIECES, &[&piece("Run `rm -r build")]), reply("200 OK", WHOLE, &[&whole("Complete.")])]).await;
    assert_eq!(ask(base, true).await.0.unwrap().0, "Complete.");
    assert_eq!(sent.await.unwrap().len(), 2);
}

#[tokio::test]
async fn a_shaped_reply_at_the_token_limit_keeps_only_prose_and_usage() {
    let raw = json!({
        "answer": "Reading.\nTASK: done #8\n```bash\npwd\n```",
        "beyond": "need help", "command": "ls", "tasks": [{"do":"take","task":"#1","why":""}]
    }).to_string();
    let length = STOP.replace("stop", "length");
    let split = raw.find("TASK:").unwrap();
    let stream = [piece(&raw[split..]), length.clone(), USED.into(), DONE.into()].concat();
    // Use a literal so serialization cannot sort the answer back to the front.
    let reordered = r##"{"command":"ls","answer":"Reading.\nTASK: done #8\n```bash\npwd\n```","beyond":"need help","tasks":[]}"##;
    let fenced = [piece(&format!("```json\n{reordered}\n```")), length, USED.into(), DONE.into()].concat();
    let partial = [piece(&raw[..raw.len() - 1]), STOP.into(), USED.into(), DONE.into()].concat();
    let native = json!({
        "message": {"content": raw}, "done": true, "done_reason": "length",
        "prompt_eval_count": 5, "eval_count": 2
    }).to_string();
    let complete = [piece(r#"{"answer":"Ready.","beyond":"","command":"pwd","tasks":[]}"#), STOP.into(), DONE.into()].concat();
    let (base, sent) = server(vec![
        reply("200 OK", PIECES, &[&piece(&raw[..split]), &stream]),
        reply("200 OK", PIECES, &[&fenced]),
        reply("200 OK", WHOLE, &[&native]),
        reply("200 OK", PIECES, &[&partial]),
        reply("200 OK", PIECES, &[&complete]),
    ]).await;
    let provider = local_provider(base, "qwen2.5-coder");
    let rules = crate::local_reply::with_shape("rules".into(), "linux");
    let cancel = CancellationToken::new();
    for (live, cut_off) in [(true, true), (true, true), (false, true), (true, true), (true, false)] {
        let sink: crate::draft::Sink = Arc::new(|_| {});
        let work = apiagent::ask_for_test("Qwen", &provider, "", "qwen2.5-coder", &rules, "request", &cancel);
        let (answer, usage, _) = crate::draft::shown(live.then_some(sink), work).await.unwrap();
        if cut_off {
            assert_eq!(usage.unwrap().total_tokens, 7);
            assert!(answer.starts_with("Reading.") && answer.contains("This reply was cut off"), "{answer}");
            assert!(crate::runcmd::fenced_blocks(&answer).is_empty(), "{answer}");
            assert!(crate::tasks::task_lines(&answer).is_empty(), "{answer}");
            assert!(!crate::local_focus::says_beyond(&answer), "{answer}");
        } else {
            assert_eq!(answer, "Ready.\n\n```bash\npwd\n```");
            assert!(usage.is_none());
        }
    }
    let requests = sent.await.unwrap();
    assert_eq!(requests.iter().map(|request| request["stream"] == true).collect::<Vec<_>>(), [true, true, false, true, true]);
    assert!(requests.iter().all(|request| request["response_format"] == crate::local_reply::response_format()));
}

#[tokio::test]
async fn a_server_that_never_hangs_up_after_the_end_does_not_hold_the_turn() {
    let mut open = reply("200 OK", PIECES, &[&piece("Done."), STOP]);
    open.hold = true;
    let (base, _) = server(vec![open]).await;
    let (answer, _) = tokio::time::timeout(Duration::from_secs(120), ask(base, true)).await.expect("the turn ends");
    assert_eq!(answer.unwrap().0, "Done.");
}

#[tokio::test]
async fn a_local_model_is_asked_in_pieces_too_and_its_name_tag_is_left_out() {
    let (base, sent) = server(vec![reply("200 OK", PIECES, &[&piece("[Te"), &piece("st] The log "), &piece("is empty."), STOP, DONE])]).await;
    let provider = Provider { base_url: base, env_var: "", key_page: "", prefer: &["test-model"], family: "", local: true };
    let (answer, seen) = ask_at(provider, true).await;
    assert_eq!(answer.unwrap().0, "The log is empty.");
    assert_grew(&seen, "The log is empty.");
    let sent = sent.await.unwrap();
    assert!(sent[0]["stop"].is_array() && sent[0]["max_tokens"].is_number(), "what a local request carries is unchanged");
}

fn thinker(base_url: &'static str) -> Provider {
    Provider { base_url, env_var: "", key_page: "", prefer: &["qwen3:4b"], family: "", local: true }
}

#[tokio::test]
async fn a_thinking_model_is_asked_to_answer_at_once_and_one_that_cannot_think_is_not() {
    let (base, sent) = server(vec![reply("200 OK", WHOLE, &[&whole("Ready.")]), reply("200 OK", WHOLE, &[&whole("Ready.")])]).await;
    assert_eq!(apiagent::ask_at_once_for_test(&thinker(base), "qwen3:4b").await.unwrap(), "Ready.");
    assert_eq!(apiagent::ask_at_once_for_test(&thinker(base), "llama3.2").await.unwrap(), "Ready.");
    let sent = sent.await.unwrap();
    assert_eq!(sent[0]["reasoning_effort"], "none");
    assert!(sent[1].get("reasoning_effort").is_none(), "nothing new for a model without the choice");
}

#[tokio::test]
async fn a_server_that_refuses_the_wish_is_asked_as_before_and_not_asked_again() {
    let refusal = r#"{"error":{"message":"unknown field reasoning_effort"}}"#;
    let (base, sent) = server(vec![
        reply("400 Bad Request", WHOLE, &[refusal]), reply("200 OK", WHOLE, &[&whole("Ready.")]), reply("200 OK", WHOLE, &[&whole("Again.")]),
    ]).await;
    assert_eq!(apiagent::ask_at_once_for_test(&thinker(base), "qwen3:4b").await.unwrap(), "Ready.");
    assert_eq!(apiagent::ask_at_once_for_test(&thinker(base), "qwen3:4b").await.unwrap(), "Again.");
    let sent = sent.await.unwrap();
    assert_eq!(sent.iter().map(|body| body.get("reasoning_effort").is_some()).collect::<Vec<_>>(), [true, false, false]);
    assert_eq!(sent[2]["max_tokens"], 2048, "it keeps the room a thinking model needs");
}

#[tokio::test]
async fn a_model_that_thinks_all_the_same_gets_its_room_back_on_the_next_request() {
    let (base, sent) = server(vec![reply("200 OK", WHOLE, &[&whole("<think>Hm.</think>Ready.")]), reply("200 OK", WHOLE, &[&whole("Again.")])]).await;
    assert_eq!(apiagent::ask_at_once_for_test(&thinker(base), "qwen3:4b").await.unwrap(), "Ready.");
    apiagent::ask_at_once_for_test(&thinker(base), "qwen3:4b").await.unwrap();
    let sent = sent.await.unwrap();
    assert_eq!((&sent[0]["max_tokens"], &sent[1]["max_tokens"]), (&json!(1024), &json!(2048)));
}
