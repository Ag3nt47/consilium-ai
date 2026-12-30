//! API clients against a service on this computer.

use super::*;
use crate::fake_web::{ok, serve, Asked as Request, Server};
use crate::test_support::{played, Bench};

const DESCRIPTION: &str = include_str!("../../tests/fixtures/pet-api.json");
const KEY: &str = "pet-Key-77-quiet-river";

async fn service() -> Server {
    serve(|asked: &Request| match (asked.method.as_str(), asked.path.as_str()) {
        (_, path) if path.starts_with("/v1/away") => (302, "Location: https://example.org/\r\n".into(), String::new()),
        ("GET", "/v1/pets/away") => (302, "Location: /v1/pets\r\n".into(), String::new()),
        ("GET", path) if path.starts_with("/v1/pets") => ok(json!({ "path": path, "key": asked.header("x-api-key"), "trace": asked.header("x-trace") })),
        ("POST", "/v1/pets") => ok(json!({ "id": "9", "got": asked.json() })),
        _ => (404, String::new(), "{}".into()),
    }).await
}

async fn bench(server: &Server, says: &'static str) -> Bench {
    let bench = played(r#"{"members":["claude"]}"#, move |_, events| {
        if events.iter().any(|event| event.text.starts_with(RESULT)) { "Thanks.".into() } else { says.into() }
    });
    let engine = &bench.engine;
    for switch in [SWITCH, CALLS, crate::vault::SWITCH] { crate::features::set(&engine.data, switch, true).unwrap(); }
    crate::vault::for_tests(&engine.data);
    crate::window_engine::set(engine);
    act(engine, Step::Add { name: "Pet shop".into(), base: format!("{}/v1/", server.url), text: DESCRIPTION.into(), key: KEY.into() }).await.unwrap();
    bench
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_call_goes_to_the_chosen_server_with_the_key_and_no_key_comes_back() {
    let server = service().await;
    let bench = bench(&server, "").await;
    let engine = &bench.engine;
    let given = json!({ "params": { "limit": 2, "tag": ["a b", "c&d"], "X-Trace": "t1" } });
    let look = act(engine, Step::Look { id: "pet-shop".into(), operation: "listPets".into(), given: given.clone() }).await.unwrap().text;
    assert_eq!(look, format!("send GET {}/v1/pets?limit=2&tag=a+b&tag=c%26d to the API \"Pet shop\", signed in with its saved key, with the headers {{\"X-Trace\":\"t1\"}}", server.url));
    let done = act(engine, Step::Send { id: "pet-shop".into(), operation: "listPets".into(), given }).await.unwrap();
    assert_eq!(done.status, 200);
    let said: Value = serde_json::from_str(&done.text).unwrap();
    assert_eq!((&said["path"], &said["trace"]), (&json!("/v1/pets?limit=2&tag=a+b&tag=c%26d"), &json!("t1")));
    assert!(!done.text.contains(KEY), "a service that says the key back does not show it: {}", done.text);
    assert_eq!(server.seen.lock().unwrap()[0].header("x-api-key"), Some(KEY));
    assert!(!std::fs::read_to_string(engine.data.join("api-clients.json")).unwrap().contains(KEY));
    // A redirect would take the key along.
    let away = act(engine, Step::Send { id: "pet-shop".into(), operation: "get_pets_pet_id".into(), given: json!({ "params": { "pet-id": "away" } }) }).await.unwrap();
    assert_eq!((away.status, server.seen.lock().unwrap().len()), (302, 2));
    act(engine, Step::Remove { id: "pet-shop".into() }).await.unwrap();
    assert!(crate::vault::names(&engine.data, KEPT_AS).is_empty() && load(&engine.data).unwrap().is_empty());
}

#[test]
fn only_what_the_description_allows_is_put_together() {
    let api = parse(DESCRIPTION).unwrap();
    let client = Client { name: "Pet shop".into(), base: "https://pets.example.org/v1".into(), api, made: 0 };
    let call = |operation: &str, given: Value| prepare(&client, false, operation, &given);
    assert_eq!(call("class", json!({ "params": { "pet-id": "../a?b#c/%2e" } })).unwrap().url, "https://pets.example.org/v1/pets/%2E%2E%2Fa%3Fb%23c%2F%252e");
    assert_eq!(call("listPets_2", json!({ "body": { "name": "Bo", "kind": "cat", "born": null } })).unwrap().method, "POST");
    for (operation, given, why) in [
        ("class", json!({}), "needs the parameter"),
        ("class", json!({ "params": { "pet-id": ".." } }), "only dots"),
        ("class", json!({ "params": { "pet-id": "a", "x": 1 } }), "has no parameter"),
        ("class", json!({ "params": { "pet-id": "a" }, "body": {} }), "takes no body"),
        ("listPets", json!({ "params": { "limit": "two" } }), "not of the kind"),
        ("listPets", json!({ "params": { "X-Trace": "a\r\nX-Api-Key: b" } }), "a header cannot have"),
        ("listPets_2", json!({}), "needs a body"),
        ("listPets_2", json!({ "body": { "name": "Bo", "kind": "fish" } }), "not of the kind"),
        ("listPets", json!({ "url": "https://example.org" }), "only \"params\""),
        ("nothing", json!({}), "no operation"),
    ] {
        let got = call(operation, given).unwrap_err();
        assert!(got.contains(why), "{got}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_ai_asks_the_person_approves_once_and_the_answer_comes_back_as_data() {
    let server = service().await;
    let bench = bench(&server, "I need one pet.\n```api-call\n{\"client\":\"Pet shop\",\"operation\":\"listPets_2\",\"body\":{\"name\":\"Bo\",\"kind\":\"cat\"}}\n```").await;
    let engine = &bench.engine;
    let chat = engine.store.create("Pets").unwrap().id;
    engine.send(&chat, "Add Bo", vec!["claude".into()], 1).unwrap();
    bench.until(|events| events.iter().any(|event| !event.requests.is_empty())).await;
    bench.idle(&chat).await;
    let request = engine.store.load(&chat).unwrap().into_iter().find_map(|event| event.requests.first().cloned()).unwrap();
    assert!(request.contains(&format!("send POST {}/v1/pets to the API \"Pet shop\", signed in with its saved key, with this body: {{", server.url)) && request.contains("\"Bo\""), "{request}");
    assert_eq!(server.seen.lock().unwrap().len(), 0, "nothing is sent before the yes");
    let place = format!("{}/v1/pets", server.url);
    crate::window_engine::test_dialog::expect(&place, true);
    engine.send(&chat, &format!("Approved: {request}"), vec![], 1).unwrap();
    bench.until(|events| events.iter().any(|event| event.text == "Thanks.")).await;
    assert!(crate::window_engine::test_dialog::shown(&place).unwrap().contains("\"Bo\""), "the system's dialog shows the body as well");
    let result = bench.texts(&chat).into_iter().find(|text| text.starts_with(RESULT)).unwrap();
    assert!(result.contains("HTTP 200") && result.contains("\"id\": \"9\"") && !result.contains(KEY), "{result}");
    engine.send(&chat, &format!("Approved: {request}"), vec![], 1).unwrap();
    bench.until(|events| events.iter().any(|event| event.text.contains("answered before"))).await;
    assert_eq!(server.seen.lock().unwrap().len(), 1, "one yes, one call");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_yes_in_the_chat_alone_sends_nothing() {
    let server = service().await;
    let bench = bench(&server, "```api-call\n{\"client\":\"Pet shop\",\"operation\":\"listPets\"}\n```").await;
    let engine = &bench.engine;
    let chat = engine.store.create("Pets").unwrap().id;
    engine.send(&chat, "List them", vec!["claude".into()], 1).unwrap();
    bench.until(|events| events.iter().any(|event| !event.requests.is_empty())).await;
    bench.idle(&chat).await;
    let request = engine.store.load(&chat).unwrap().into_iter().find_map(|event| event.requests.first().cloned()).unwrap();
    engine.send(&chat, &format!("Approved: {request}"), vec![], 1).unwrap();
    bench.until(|events| events.iter().any(|event| event.text.contains("not confirmed in the system's dialog"))).await;
    assert_eq!(server.seen.lock().unwrap().len(), 0);
}

#[test]
fn a_key_is_found_however_an_answer_writes_it() {
    let key = "a/b+c\"d=e";
    for said in [key.to_owned(), json!({ "k": key }).to_string(), format!("?k={}", part(key)), "?k=a%2Fb%2Bc%22d%3De&x=1".into()] {
        let shown = without(said.clone(), key);
        assert!(shown.contains("[key]") && !shown.contains("22d") && !shown.contains("d=e"), "{said} became {shown}");
    }
}

#[test]
fn types_that_name_themselves_many_times_are_looked_at_for_a_moment_only() {
    let many: Vec<Value> = (0..40).map(|_| json!({ "$ref": "#/components/schemas/A" })).collect();
    let api = parse(&json!({ "openapi": "3.1.0", "paths": { "/a": { "post": { "requestBody": { "required": true, "content": { "application/json": { "schema": { "$ref": "#/components/schemas/A" } } } } } } }, "components": { "schemas": { "A": { "allOf": many } } } }).to_string()).unwrap();
    let client = Client { name: "x".into(), base: "https://x.example".into(), api, made: 0 };
    assert!(prepare(&client, false, "post_a", &json!({ "body": 1 })).is_ok());
    let round: Vec<Value> = (0..40).map(|_| json!({ "$ref": "#/x/a" })).collect();
    let api = parse(&json!({ "openapi": "3.1.0", "x": { "a": { "allOf": round } }, "paths": { "/a": { "get": {} } }, "components": { "schemas": { "A": { "$ref": "#/x/a" } } } }).to_string()).unwrap();
    assert_eq!(api.types["A"], Type::Any);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_that_changed_after_the_question_sends_nothing() {
    let server = service().await;
    let bench = bench(&server, "").await;
    let data = &bench.engine.data;
    let call = prepare(&find(data, "Pet shop").unwrap(), true, "listPets", &Value::Null).unwrap();
    change(data, |all| { all.get_mut("pet-shop").unwrap().base = "http://127.0.0.1:9/v1".into(); Ok(()) }).unwrap();
    assert!(send(data, &call).await.unwrap_err().contains("was changed"));
    // The second switch alone is what lets an AI ask, and the names are told only then.
    let settings = bench.engine.config.get();
    let asked = |topic: Option<&str>| for_prompt(&crate::prompt_sections::Ask {
        data, conversation: "c", agent: crate::agents::by_id("claude").unwrap(), local: false, reviewing: false, workspace: None,
        access: settings.default_access, settings: &settings, events: &[], topic,
    });
    assert!(asked(None).contains("Pet shop") && asked(None).contains("class(pet-id)") && !asked(None).contains(KEY));
    assert!(asked(Some("the weather")).is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn generated_code_is_written_into_the_project_and_never_over_the_persons_own() {
    let server = service().await;
    let bench = bench(&server, "").await;
    let engine = &bench.engine;
    let project = crate::test_support::temp("api-project");
    let chat = engine.store.create("Code").unwrap().id;
    engine.store.set_workspace(&chat, Some(&project.0.to_string_lossy())).unwrap();
    let write = |code: &str| act(engine, Step::Save { id: "pet-shop".into(), conversation: chat.clone(), language: "python".into(), code: code.into() });
    let code = format!("# {MARK}. x\nfirst = 1\n");
    assert_eq!(write(&code).await.unwrap().text, "clients/pet_shop_client.py");
    let path = project.0.join("clients/pet_shop_client.py");
    write(&code.replace("first", "second")).await.unwrap();
    assert!(std::fs::read_to_string(&path).unwrap().contains("second"), "its own file is made again");
    assert!(write("import os\n").await.is_err());
    std::fs::write(&path, "mine = 1\n").unwrap();
    assert!(write(&code).await.unwrap_err().contains("left as it is"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "mine = 1\n");
}

/// The words `src/features/api-clients/api.ts` sends.
#[test]
fn the_window_and_the_engine_use_the_same_words() {
    for step in [
        json!({ "what": "read", "text": "" }), json!({ "what": "add", "name": "", "base": "", "text": "", "key": "" }), json!({ "what": "key", "id": "", "key": "" }), json!({ "what": "remove", "id": "" }),
        json!({ "what": "look", "id": "", "operation": "", "given": {} }), json!({ "what": "send", "id": "", "operation": "", "given": null }),
        json!({ "what": "save", "id": "", "conversation": "", "language": "python", "code": "" }),
    ] {
        assert!(serde_json::from_value::<Step>(step.clone()).is_ok(), "{step}");
    }
}
