//! The catalogue and key store are process-wide. Run the cycle in a fresh process so
//! parallel engine tests can neither supply our settings nor see the synthetic AI.
use super::*;
use crate::{apiagent, test_support::scripted_http};
use serde_json::json;
use std::time::Duration;

#[tokio::test]
async fn add_check_ask_delete_and_reuse_a_custom_name() {
    let mut child = tokio::process::Command::new(std::env::current_exe().unwrap());
    child.args(["--exact", "customai::lifecycle_tests::isolated_cycle", "--ignored", "--nocapture"])
        .env("CONSILIUM_CUSTOM_AI_TEST", "isolated")
        .env("NO_PROXY", "127.0.0.1")
        .env("no_proxy", "127.0.0.1")
        .kill_on_drop(true);
    let output = tokio::time::timeout(Duration::from_secs(60), child.output()).await.unwrap().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("custom cycle finished"));
}

#[tokio::test]
#[ignore = "run in a fresh process by add_check_ask_delete_and_reuse_a_custom_name"]
async fn isolated_cycle() {
    if std::env::var("CONSILIUM_CUSTOM_AI_TEST").as_deref() != Ok("isolated") { return; }
    let home = crate::test_support::temp("custom-cycle");
    let (catalogue, keys) = (home.0.join("custom-ais.json"), home.0.join("api-keys.json"));
    apiagent::init(keys.clone());
    init(catalogue.clone());
    let server = scripted_http::serve(|path, body| match path {
        "/v1/models" => scripted_http::ok(json!({"data": [{"id": "fixture"}]})),
        "/v1/chat/completions" if body["model"] == "fixture" && body["messages"][1]["content"] == "Ping" =>
            scripted_http::ok(json!({"choices": [{"message": {"content": "Pong"}}]})),
        _ => (400, String::new(), String::new()),
    }).await;
    let url = format!("{}/v1", server.url);
    let id = crate::add_custom_ai("Test Bot".into(), url.clone(), "fixture".into(), true, String::new()).unwrap();
    assert_eq!(id, "testbot");
    assert_eq!(read(&catalogue)[0].base_url, url);
    let agent = by_id(&id).unwrap();
    let provider = agent.provider.unwrap();
    assert_eq!(apiagent::check(&id, agent.name, provider).await.unwrap(), "fixture");
    let (text, _, model) = apiagent::run_here(
        &id, agent.name, provider, "Reply briefly.", "Ping",
        &tokio_util::sync::CancellationToken::new(), Duration::from_secs(15), Some(4096)
    ).await.unwrap();
    assert_eq!((text.as_str(), model.as_str()), ("Pong", "fixture"));
    assert_eq!(server.requests(), 2);
    remove(&id).unwrap();
    assert!(by_id(&id).is_none() && entry(&id).is_none() && read(&catalogue).is_empty());
    assert!(!keys.exists());

    // Force a real write failure even on machines where read-only permissions are ignored.
    let other = format!("{}/other/v1", server.url);
    assert!(crate::add_custom_ai("Test Bot".into(), other.clone(), String::new(), false, "bad key".into()).is_err());
    assert!(list().is_empty() && read(&catalogue).is_empty());
    crate::add_custom_ai("Test Bot".into(), other, String::new(), false, "synthetic-key".into()).unwrap();
    assert!(!std::fs::read_to_string(&catalogue).unwrap().contains("synthetic-key"));
    assert!(!apiagent::has_key(&id, provider), "old endpoint must not inherit the new key");
    assert!(set_key(agent, "stale").is_err());
    let blocked = keys.with_extension(format!("tmp-{}", std::process::id()));
    std::fs::create_dir(&blocked).unwrap();
    assert!(remove(&id).is_err());
    assert!(by_id(&id).is_some() && entry(&id).is_some());
    assert!(std::fs::read_to_string(&keys).unwrap().contains("synthetic-key"));
    std::fs::remove_dir(blocked).unwrap();
    remove(&id).unwrap();
    assert!(!apiagent::has_saved_entry(&id).unwrap());

    // A leftover vault reference from a previous release reserves the name too.
    let leftover = r#"{"testbot":{"vaulted":true}}"#;
    std::fs::write(&keys, leftover).unwrap();
    assert!(add("Test Bot", &url, "fixture", true).is_err());
    assert_eq!(std::fs::read_to_string(&keys).unwrap(), leftover);
    assert!(list().is_empty() && read(&catalogue).is_empty());
    println!("custom cycle finished");
}
