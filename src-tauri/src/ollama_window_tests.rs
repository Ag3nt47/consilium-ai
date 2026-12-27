use super::*;
use crate::api_stream::tests::{assert_grew, local_provider as provider, piece, reply, server, watched, PIECES, STOP};
use crate::apiagent;
use tokio_util::sync::CancellationToken;

const LINES: &str = "application/x-ndjson";

fn ask_for(base: &str, model: &str, window: usize) {
    SETTLED.lock().unwrap().insert(key(base, model), Some(window));
}

#[test]
fn a_window_is_asked_for_only_where_the_model_has_room_and_nobody_chose_one() {
    let about = |parameters: Value, holds: u64| json!({ "parameters": parameters, "model_info": { "general.architecture": "qwen3", "qwen3.context_length": holds, "qwen3.embedding_length": 99999 } });
    assert_eq!(roomier(&about(Value::Null, 40_960), 8192), Some(8192));
    assert_eq!(roomier(&about(json!("temperature 0.6\nstop \"<|im_end|>\""), 8192), 8192), Some(8192));
    assert_eq!(roomier(&about(json!("temperature 0.6\nnum_ctx                        4096"), 40_960), 8192), None, "its maker chose");
    assert_eq!(roomier(&about(Value::Null, 4096), 8192), None, "it holds no more");
    assert_eq!(roomier(&json!({}), 8192), None);
}

#[test]
fn a_request_is_said_in_the_words_of_ollamas_own_endpoint() {
    let body = json!({
        "model": "m", "messages": [{ "role": "user", "content": "hi" }], "stream": true, "stream_options": { "include_usage": true },
        "max_tokens": 700, "temperature": 0.2, "stop": ["\n[Human"], "reasoning_effort": "none",
        "response_format": { "type": "json_schema", "json_schema": { "name": "reply", "schema": { "type": "object" } } },
    });
    assert_eq!(native(&body, 8192), json!({
        "model": "m", "messages": [{ "role": "user", "content": "hi" }], "stream": true, "think": false, "format": { "type": "object" },
        "options": { "num_ctx": 8192, "num_predict": 700, "temperature": 0.2, "stop": ["\n[Human"] },
    }));
    // Nothing is decided for the model that was not decided before.
    assert_eq!(native(&json!({ "model": "m", "messages": [] }), 8192), json!({ "model": "m", "messages": [], "stream": false, "options": { "num_ctx": 8192 } }));
}

#[test]
fn an_answer_reads_like_any_other() {
    let text = completion(json!({ "model": "m", "message": { "role": "assistant", "content": "Hello.", "thinking": "Be brief." }, "done": true, "done_reason": "stop", "prompt_eval_count": 14, "eval_count": 3 }).to_string());
    let (reply, usage) = apiagent::parse_reply(&text).unwrap();
    let usage = usage.unwrap();
    assert_eq!((reply.as_str(), usage.input_tokens, usage.output_tokens), ("Hello.", 14, 3));
    assert_eq!(apiagent::thinking_of(&text).as_deref(), Some("Be brief."));
    for other in ["{\"choices\":[{\"message\":{\"content\":\"x\"}}]}", "{\"error\":\"no\"}", "not json"] {
        assert_eq!(completion(other.to_string()), other);
    }
}

#[tokio::test]
async fn the_window_is_named_in_every_request_and_the_answer_grows_as_it_arrives() {
    let line = |text: &str| format!("{}\n", json!({ "message": { "role": "assistant", "content": text }, "done": false }));
    let end = format!("{}\n", json!({ "message": { "role": "assistant", "content": "" }, "done": true, "done_reason": "stop", "prompt_eval_count": 6000, "eval_count": 4 }));
    let (base, requests) = server(vec![reply("200 OK", LINES, &[&line("One "), &line("two "), &line("three."), &end])]).await;
    ask_for(base, "roomy", 8192);
    let (answer, seen) = watched(&provider(base, "roomy"), "roomy", true).await;
    let (text, usage, _) = answer.unwrap();
    assert_eq!((text.as_str(), usage.unwrap().input_tokens), ("One two three.", 6000));
    assert_grew(&seen, "One two three.");
    let requests = requests.await.unwrap();
    assert_eq!((&requests[0]["options"]["num_ctx"], &requests[0]["stream"], requests[0].get("max_tokens")), (&json!(8192), &json!(true), None));
}

/// An answer that stops partway is an error here as well, never a short reply.
#[tokio::test]
async fn an_answer_that_breaks_off_is_not_taken_for_a_whole_one() {
    let line = format!("{}\n", json!({ "message": { "role": "assistant", "content": "rm -r build" }, "done": false }));
    let failed = format!("{}\n", json!({ "error": "model runner has unexpectedly stopped" }));
    let (base, requests) = server(vec![reply("200 OK", LINES, &[&line, &failed])]).await;
    ask_for(base, "breaks", 8192);
    let (answer, _) = watched(&provider(base, "breaks"), "breaks", true).await;
    assert!(answer.unwrap_err().contains("the reply broke off: model runner has unexpectedly stopped"));
    requests.await.unwrap();
}

/// Not enough memory for the larger window: the prompt is fitted again and asked the usual way.
#[tokio::test]
async fn a_window_ollama_cannot_give_falls_back_to_its_own_and_the_prompt_is_fitted_again() {
    let whole = json!({ "choices": [{ "message": { "content": "Done." }, "finish_reason": "stop" }] }).to_string();
    let (base, requests) = server(vec![
        reply("500 Internal Server Error", "application/json", &["{\"error\":\"model requires more system memory (9.1 GiB) than is available\"}"]),
        reply("200 OK", "application/json", &[&whole]),
    ]).await;
    ask_for(base, "large", 8192);
    let long = "an older line of the conversation\n".repeat(600);
    let run = apiagent::run_here("fallback-test", "Test", &provider(base, "large"), "rules", &format!("{long}LATEST REQUEST"), &CancellationToken::new(), Duration::from_secs(20), Some(8192)).await;
    assert_eq!(run.unwrap().0, "Done.");
    assert_eq!(asked(base, "large"), None, "not tried again until Consilium restarts");
    let requests = requests.await.unwrap();
    let sent = |at: usize| requests[at]["messages"][1]["content"].as_str().unwrap().len();
    assert_eq!((&requests[0]["options"]["num_ctx"], requests[1].get("options")), (&json!(8192), None));
    assert!(sent(0) > 4096 * 4 && sent(1) < 4096 * 3, "{} then {}", sent(0), sent(1));
    assert!(requests[1]["messages"][1]["content"].as_str().unwrap().ends_with("LATEST REQUEST"));
}

#[tokio::test]
async fn other_servers_and_settled_models_are_asked_as_before() {
    let (base, requests) = server(vec![reply("200 OK", PIECES, &[&piece("Hi."), STOP])]).await;
    // Not Ollama's address on this computer, so nothing is looked up or changed.
    assert_eq!(settle(base, "other", 4096).await, 4096);
    let (answer, _) = watched(&provider(base, "other"), "other", true).await;
    assert_eq!(answer.unwrap().0, "Hi.");
    assert!(requests.await.unwrap()[0].get("options").is_none());
}

/// `OLLAMA_TEST=http://127.0.0.1:11555 OLLAMA_TEST_MODEL=qwen3:1.7b cargo test --lib -- --ignored a_real_ollama`
#[tokio::test]
#[ignore = "needs a running Ollama"]
async fn a_real_ollama_reads_the_instructions_its_default_window_has_no_room_for() {
    let base: &'static str = format!("{}/v1", std::env::var("OLLAMA_TEST").unwrap()).leak();
    let model: &'static str = std::env::var("OLLAMA_TEST_MODEL").unwrap().leak();
    let provider = provider(base, model);
    let client = reqwest::Client::new();
    let loaded = || async {
        let ps: Value = client.get(format!("{}/api/ps", root(base))).send().await.unwrap().json().await.unwrap();
        ps["models"][0]["context_length"].as_u64().unwrap()
    };
    client.post(format!("{}/api/generate", root(base))).json(&json!({ "model": model })).send().await.unwrap();
    assert_eq!(loaded().await, 4096, "the default to begin with");
    apiagent::set_local_thinking(false);
    // The word is in the instructions, which a prompt that does not fit is cut at.
    let rules = format!("{}\nThe secret word is MARIGOLD.", "The ferry leaves the harbour at nine and comes back in the evening.\n".repeat(200));
    let question = format!("{}\nWhat is the secret word? Answer with that word only.", "The baker opens at six and closes at two.\n".repeat(120));
    let run = |window: usize| {
        let (provider, rules, question) = (&provider, rules.as_str(), question.as_str());
        async move { apiagent::run_here("window-test", "Test", provider, rules, question, &CancellationToken::new(), Duration::from_secs(150), Some(window)).await.unwrap() }
    };
    let (text, usage, _) = run(4096).await;
    println!("window 4096: {text:?}, {} tokens read", usage.unwrap().input_tokens);
    assert!(!text.contains("MARIGOLD"));
    assert_eq!(settle_at(base, model, 4096, 8192).await, 8192);
    let (text, usage, _) = run(8192).await;
    println!("window 8192: {text:?}, {} tokens read", usage.unwrap().input_tokens);
    assert!(text.contains("MARIGOLD"));
    assert_eq!(loaded().await, 8192);
    ollama::warm_once(root(base), model).await;
    assert_eq!(loaded().await, 8192, "keeping it loaded keeps its window");
}
