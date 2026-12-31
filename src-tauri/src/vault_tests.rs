use super::*;
use crate::test_support::{played, temp, Bench};
use crate::window_engine::test_dialog;

fn on(data: &Path) {
    crate::features::set(data, SWITCH, true).unwrap();
}

/// As after a restart: nothing is in memory.
fn forget(data: &Path) {
    held().remove(data);
}

fn on_disk(data: &Path, name: &str) -> String {
    std::fs::read_to_string(data.join(name)).unwrap()
}

#[test]
fn a_secret_is_kept_sealed_and_is_there_again_after_a_restart() {
    let data = temp("vault-system");
    let data = &data.0;
    assert_eq!(view(data).state, "none");
    assert!(act(data, Step::Create { passphrase: None }).is_err(), "off, nothing is started");
    on(data);
    act(data, Step::Create { passphrase: None }).unwrap();
    act(data, Step::Put { name: "Deploy token".into(), note: "for the build".into(), value: "lavender-41-orbit".into() }).unwrap();
    let shown = serde_json::to_string(&view(data)).unwrap();
    assert!(shown.contains("Deploy token") && shown.contains("for the build") && !shown.contains("lavender"), "{shown}");
    assert!(!on_disk(data, FILE).contains("lavender"));
    forget(data);
    assert_eq!(read(data, OWN, "Deploy token").unwrap().unwrap().as_str(), "lavender-41-orbit");
    assert!(read(data, "bridge", "Deploy token").unwrap().is_none(), "one kind is not another");

    act(data, Step::Remove { kind: OWN.into(), name: "Deploy token".into() }).unwrap();
    assert!(read(data, OWN, "Deploy token").unwrap().is_none());
}

#[cfg(unix)]
#[test]
fn only_this_user_can_read_the_file() {
    use std::os::unix::fs::PermissionsExt;
    let data = temp("vault-mode");
    on(&data.0);
    act(&data.0, Step::Create { passphrase: None }).unwrap();
    assert_eq!(std::fs::metadata(data.0.join(FILE)).unwrap().permissions().mode() & 0o777, 0o600);
}

#[test]
fn a_vault_that_does_not_open_is_locked_and_nothing_falls_back_to_plain_text() {
    let data = temp("vault-locked");
    let data = &data.0;
    on(data);
    act(data, Step::Create { passphrase: None }).unwrap();
    put(data, OWN, "one", "", "lavender-42-orbit").unwrap();
    let id = read_file(data).unwrap().unwrap().id;
    os::store::BROKEN.lock().unwrap().insert(id.clone());
    forget(data);
    assert!(read(data, OWN, "one").unwrap_err().contains("locked"));
    assert!(put(data, OWN, "two", "", "lavender-43-orbit").unwrap_err().contains("locked"));
    let shown = view(data);
    assert_eq!((shown.state, shown.entries.len()), ("locked", 1));
    assert!(std::fs::read_dir(data).unwrap().flatten().all(|file| !std::fs::read_to_string(file.path()).unwrap_or_default().contains("lavender-43")));

    // The store refused a moment ago, so it is not asked again until the person does it.
    os::store::BROKEN.lock().unwrap().remove(&id);
    assert!(read(data, OWN, "one").is_err());
    act(data, Step::Unlock { passphrase: None }).unwrap();
    assert!(read(data, OWN, "one").unwrap().is_some());

    act(data, Step::Lock).unwrap();
    assert!(read(data, OWN, "one").unwrap_err().contains("locked"), "locked by hand, it stays so");
}

#[test]
fn without_a_credential_store_no_vault_is_left_half_made() {
    let data = temp("vault-nostore");
    let made = File::new().unwrap();
    os::store::BROKEN.lock().unwrap().insert(made.0.id.clone());
    assert!(begin(&data.0, None, made).unwrap_err().contains("did not answer"));
    assert_eq!(view(&data.0).state, "none");
    assert!(!data.0.join(FILE).exists());
}

#[test]
fn a_passphrase_opens_it_and_either_protection_can_take_over_from_the_other() {
    let data = temp("vault-passphrase");
    let data = &data.0;
    on(data);
    let words = "seven slow silver boats";
    assert!(act(data, Step::Create { passphrase: Some("short".into()) }).is_err());
    act(data, Step::Create { passphrase: Some(words.into()) }).unwrap();
    put(data, OWN, "one", "", "lavender-44-orbit").unwrap();
    forget(data);
    assert_eq!((view(data).state, view(data).how), ("locked", "passphrase"));
    assert!(act(data, Step::Unlock { passphrase: Some("seven slow silver boat".into()) }).unwrap_err().contains("not the passphrase"));
    act(data, Step::Unlock { passphrase: Some(words.into()) }).unwrap();
    assert!(read(data, OWN, "one").unwrap().is_some());

    act(data, Step::Protect { passphrase: None }).unwrap();
    forget(data);
    assert_eq!((view(data).state, view(data).how), ("open", "system"));
    let id = read_file(data).unwrap().unwrap().id;
    act(data, Step::Protect { passphrase: Some(words.into()) }).unwrap();
    assert!(os::load(&id).unwrap().is_none(), "the store's copy of the key is gone");
    forget(data);
    assert_eq!(view(data).state, "locked");
}

#[test]
fn a_damaged_vault_is_said_and_never_written_over() {
    let data = temp("vault-damaged");
    on(&data.0);
    std::fs::write(data.0.join(FILE), "{ not a vault").unwrap();
    assert_eq!(view(&data.0).state, "damaged");
    assert!(act(&data.0, Step::Create { passphrase: None }).is_err());
    assert!(act(&data.0, Step::Put { name: "a".into(), note: String::new(), value: "b".into() }).is_err());
    assert_eq!(on_disk(&data.0, FILE), "{ not a vault");
    act(&data.0, Step::StartOver).unwrap();
    assert_eq!(view(&data.0).state, "none");
    assert!(std::fs::read_dir(&data.0).unwrap().flatten().any(|file| file.file_name().to_string_lossy().ends_with(".locked.json")));
}

#[test]
fn the_ais_own_keys_move_in_and_out_whole() {
    let data = temp("vault-keys");
    let data = &data.0;
    on(data);
    let (one, two) = ("fern-key-".repeat(4), "moss-key-".repeat(4));
    let plain = serde_json::json!({ "grok": { "key": one, "model": "m1" }, ":azure-speech": { "key": two, "region": "north" } }).to_string();
    std::fs::write(data.join("api-keys.json"), &plain).unwrap();
    act(data, Step::Create { passphrase: None }).unwrap();
    assert_eq!(view(data).plain_keys, 2);
    act(data, Step::MoveKeys { into: true }).unwrap();
    let file = on_disk(data, "api-keys.json");
    assert!(!file.contains("fern-key") && !file.contains("moss-key") && file.contains("m1") && file.contains("north"), "{file}");
    assert_eq!(view(data).plain_keys, 0);
    assert_eq!(read(data, PROVIDER, "grok").unwrap().unwrap().as_str(), one);

    // Locked, a key can neither be read nor silently dropped.
    act(data, Step::Lock).unwrap();
    assert!(act(data, Step::MoveKeys { into: false }).is_err());
    assert!(on_disk(data, "api-keys.json").contains("vaulted"));
    act(data, Step::Unlock { passphrase: None }).unwrap();
    crate::features::set(data, SWITCH, false).unwrap();
    act(data, Step::MoveKeys { into: false }).unwrap();
    let back: serde_json::Value = serde_json::from_str(&on_disk(data, "api-keys.json")).unwrap();
    assert_eq!(back, serde_json::from_str::<serde_json::Value>(&serde_json::json!({ "grok": { "key": one, "model": "m1" }, ":azure-speech": { "key": two, "model": null, "region": "north" } }).to_string()).unwrap());
    assert!(names(data, PROVIDER).is_empty());
}

/// Two keys in the vault, as `the_ais_own_keys_move_in_and_out_whole` puts them there.
fn with_moved_keys(name: &str) -> crate::test_support::Folder {
    let data = temp(name);
    on(&data.0);
    let plain = serde_json::json!({ "grok": { "key": "fern-key-".repeat(4) }, "other": { "key": "moss-key-".repeat(4) } }).to_string();
    std::fs::write(data.0.join("api-keys.json"), plain).unwrap();
    act(&data.0, Step::Create { passphrase: None }).unwrap();
    act(&data.0, Step::MoveKeys { into: true }).unwrap();
    data
}

#[test]
fn a_vault_set_aside_does_not_keep_the_other_keys_from_being_saved() {
    let data = with_moved_keys("vault-aside");
    act(&data.0, Step::StartOver).unwrap();
    crate::apiagent::rewrite(&data.0.join("api-keys.json")).unwrap();
    let file = on_disk(&data.0, "api-keys.json");
    assert!(file.contains("vaulted") && file.contains("grok"), "what is lost is still named: {file}");
}

#[test]
fn a_damaged_vault_never_sends_a_key_to_the_plain_file() {
    let data = with_moved_keys("vault-damaged-keys");
    let path = data.0.join("api-keys.json");
    std::fs::write(data.0.join(FILE), "{ cut").unwrap();
    let mut all: serde_json::Value = serde_json::from_str(&on_disk(&data.0, "api-keys.json")).unwrap();
    all["fresh"] = serde_json::json!({ "key": "new-key-".repeat(4) });
    std::fs::write(&path, all.to_string()).unwrap();
    assert!(crate::apiagent::rewrite(&path).is_err(), "nobody can say whether keys belong in the vault");
}

#[test]
fn an_opened_value_is_masked_everywhere_a_secret_is() {
    let data = temp("vault-mask");
    on(&data.0);
    act(&data.0, Step::Create { passphrase: None }).unwrap();
    put(&data.0, OWN, "db", "", "postgres-juniper-77").unwrap();
    put(&data.0, PROVIDER, "local", "", "any-word-12").unwrap();
    assert_eq!(crate::redact::scrub("it said postgres-juniper-77!"), "it said [REDACTED vault secret]!");
    assert_eq!(crate::redact::scrub("any-word-12"), "any-word-12", "a local server's made-up key is no secret");
}

#[test]
fn a_setting_can_name_a_secret_instead_of_holding_it() {
    let data = temp("vault-setting");
    on(&data.0);
    assert_eq!(resolved(&data.0, "plain").unwrap(), "plain");
    assert!(resolved(&data.0, "vault:Search key").is_err(), "a missing secret is not passed on as text");
    act(&data.0, Step::Create { passphrase: None }).unwrap();
    put(&data.0, OWN, "Search key", "", "cobalt-Reef-551").unwrap();
    assert_eq!(resolved(&data.0, "vault:Search key").unwrap(), "cobalt-Reef-551");
    put(&data.0, PROVIDER, "grok", "", "cobalt-Reef-552-cobalt").unwrap();
    assert!(resolved(&data.0, "vault:grok").is_err(), "only the person's own secrets");
}

const BOX: &str = "I need it once.\n```use-secret\n{\"secret\":\"Deploy token\",\"variable\":\"DEPLOY_TOKEN\",\"shell\":\"SHELL\",\"command\":\"COMMAND\"}\n```";

/// A chat whose AI asks once to run `command` with the secret.
async fn asked(command: &'static str) -> (Bench, String, String) {
    let shell = if cfg!(windows) { "powershell" } else { "sh" };
    let bench = played(r#"{"members":["claude"]}"#, move |_, events| {
        if events.iter().any(|event| event.text.contains("use-secret")) { "Noted.".into() }
        else { BOX.replace("SHELL", shell).replace("COMMAND", command) }
    });
    let data = &bench.engine.data;
    crate::window_engine::set(&bench.engine);
    on(data);
    crate::features::set(data, release::SWITCH, true).unwrap();
    act(data, Step::Create { passphrase: None }).unwrap();
    put(data, OWN, "Deploy token", "", "saffron-Tide-908").unwrap();
    let conv = bench.engine.store.create("Deploy").unwrap().id;
    bench.engine.send(&conv, "Deploy it", vec!["claude".into()], 1).unwrap();
    bench.until(|events| events.iter().any(|event| !event.requests.is_empty())).await;
    bench.idle(&conv).await;
    let request = bench.engine.store.load(&conv).unwrap().iter().find_map(|event| event.requests.first().cloned()).unwrap();
    (bench, conv, request)
}

#[cfg(not(windows))]
#[tokio::test]
async fn a_command_gets_the_secret_once_after_two_yeses_and_no_ai_sees_it() {
    let command = "echo relay-one ${#DEPLOY_TOKEN} $DEPLOY_TOKEN";
    let (bench, conv, request) = asked(command).await;
    assert!(request.contains(command) && request.contains("Deploy token") && !request.contains("saffron"), "{request}");
    test_dialog::expect("relay-one", true);
    bench.engine.send(&conv, &format!("Approved: {request}"), vec![], 1).unwrap();
    bench.until(|events| events.iter().any(|event| event.text.starts_with(release::RESULT))).await;
    bench.idle(&conv).await;
    let texts = bench.texts(&conv);
    let result = texts.iter().find(|text| text.starts_with(release::RESULT)).unwrap();
    assert!(result.contains("exit 0") && result.contains("relay-one 16 [REDACTED vault secret]"), "{result}");
    assert!(test_dialog::shown("relay-one").unwrap().contains(command));
    assert!(texts.iter().all(|text| !text.contains("saffron")));
    // The same yes again does nothing.
    bench.engine.send(&conv, &format!("Approved: {request}"), vec![], 1).unwrap();
    bench.idle(&conv).await;
    assert_eq!(bench.texts(&conv).iter().filter(|text| text.starts_with(release::RESULT)).count(), 1);
}

#[cfg(not(windows))]
#[tokio::test]
async fn a_short_secret_and_the_lines_of_a_long_one_are_masked_in_the_output_too() {
    let data = temp("vault-short");
    let block = |code: &str| crate::runcmd::Block { lang: "sh".into(), code: code.into(), closed: true };
    let run = |code: &'static str, value: &'static str| {
        let folder = data.0.clone();
        async move { crate::runcmd::run_with_secret(&block(code), &folder, &folder.join("run"), ("PIN_CODE", value)).await.unwrap().output }
    };
    assert_eq!(run("echo pin $PIN_CODE", "4711").await, "pin [REDACTED vault secret]");
    let lines = run("printf '%s' \"$PIN_CODE\" | tail -n 1", "first-line-of-it\nsecond-line-of-it").await;
    assert_eq!(lines, "[REDACTED vault secret]");
}

#[tokio::test]
async fn a_vault_switched_off_after_the_question_gives_nothing_out() {
    let (bench, conv, request) = asked("echo relay-three").await;
    test_dialog::expect("relay-three", true);
    crate::features::set(&bench.engine.data, SWITCH, false).unwrap();
    bench.engine.send(&conv, &format!("Approved: {request}"), vec![], 1).unwrap();
    bench.until(|events| events.iter().any(|event| event.text.contains("vault is switched off"))).await;
    assert!(test_dialog::shown("relay-three").is_none());
    assert!(bench.texts(&conv).iter().all(|text| !text.starts_with(release::RESULT)));
}

#[tokio::test]
async fn a_no_in_the_systems_dialog_runs_nothing() {
    let (bench, conv, request) = asked("echo relay-two").await;
    test_dialog::expect("relay-two", false);
    bench.engine.send(&conv, &format!("Approved: {request}"), vec![], 1).unwrap();
    bench.until(|events| events.iter().any(|event| event.text.contains("not confirmed in the system's dialog"))).await;
    assert!(bench.texts(&conv).iter().all(|text| !text.starts_with(release::RESULT)));
}

#[test]
fn a_box_that_a_person_could_not_judge_is_refused() {
    let shell = if cfg!(windows) { "powershell" } else { "bash" };
    let words = |change: &dyn Fn(&mut serde_json::Value)| {
        let mut action = serde_json::json!({ "secret": "Deploy token", "variable": "DEPLOY_TOKEN", "shell": shell, "command": "deploy", "agent": "claude" });
        change(&mut action);
        release::words(&action)
    };
    assert!(words(&|_| {}).is_ok());
    for (field, value) in [
        ("variable", "PATH"), ("variable", "LD_PRELOAD"), ("variable", "NODE_OPTIONS"), ("variable", "lower"), ("shell", "python"),
        ("command", ""), ("command", "one\ntwo"), ("secret", "a\"b"),
    ] {
        assert!(words(&|action| action[field] = value.into()).is_err(), "{field} {value:?}");
    }
    assert!(words(&|action| action["command"] = "x".repeat(601).into()).is_err());
    assert!(words(&|action| action["extra"] = 1.into()).is_err(), "a field the card would not show");
    assert!(words(&|action| action["command"] = "sudo deploy".into()).is_err(), "administrator commands have their own request");
}

#[test]
fn the_ais_are_told_names_only() {
    let bench = crate::test_support::temp_engine("");
    let data = &bench.engine.data;
    on(data);
    act(data, Step::Create { passphrase: None }).unwrap();
    put(data, OWN, "Deploy token", "", "saffron-Tide-909").unwrap();
    let settings = bench.engine.config.get();
    let ask = |topic: Option<&'static str>| crate::prompt_sections::Ask {
        data, conversation: "c", agent: crate::agents::by_id("claude").unwrap(), local: false, reviewing: false, workspace: None,
        access: settings.default_access, settings: &settings, events: &[], topic,
    };
    let told = release::for_prompt(&ask(None));
    assert!(told.contains("\"Deploy token\"") && !told.contains("saffron"));
    assert!(release::for_prompt(&ask(Some("what is the weather"))).is_empty());
}

#[test]
fn the_dialog_says_first_what_a_command_would_destroy_and_where_it_runs() {
    let folder = temp("vault-pages");
    let pages = |command: &str| release::pages_of(&folder.0, command);
    assert_eq!(pages("rm -r ~").len(), 1, "the command judge is off");
    assert!(!pages("ls")[0].contains("behind a wall"));
    for switch in [crate::command_guard::SWITCH, crate::isolation::BOXES] { crate::features::set(&folder.0, switch, true).unwrap(); }
    let shown = pages("rm -r ~");
    assert!(shown.len() == 2 && shown[0].contains("your home folder") && shown[1].contains("\"Deploy token\""), "{shown:?}");
    assert!(pages("ls").len() == 1 && pages("ls")[0].contains("not behind a wall"));
}
