use super::*;
use crate::test_support::{temp, temp_engine};

fn on(data: &Path) {
    crate::features::set(data, SWITCH, true).unwrap();
}

fn spec(data: &Path, project: &Path) -> Spec {
    Spec { data: data.into(), project: project.into(), conversation: "c1".into(), agent: "claude".into(), program: "claude-code".into(), copy: "1".into(), said: data.join("said-now") }
}

fn question(command: &str, cwd: &Path) -> String {
    serde_json::json!({ "tool_name": "Bash", "cwd": cwd, "tool_input": { "command": command } }).to_string()
}

#[test]
fn the_hook_refuses_before_the_command_and_says_why() {
    let folder = temp("guard");
    let (data, project) = (folder.0.join("data"), folder.0.join("app"));
    std::fs::create_dir_all(&project).unwrap();
    std::fs::create_dir_all(&data).unwrap();
    on(&data);
    let spec = spec(&data, &project);
    assert_eq!(answer(&spec, &question("npm test", &project)), Ok(()));
    assert!(asked(&data, "claude-code").is_some(), "the program is proven to ask");
    let why = answer(&spec, &question("rm -rf ~", &project)).unwrap_err();
    assert!(why.contains("your home folder") && why.contains("Nothing was run"), "{why}");
    let kept = refusals(&data);
    assert_eq!((kept.len(), kept[0].at.as_str(), kept[0].part.as_str()), (1, "hook", "rm -rf ~"));
    // Whatever it cannot read is refused, never let through.
    for broken in ["", "{}", "not json", r#"{"tool_input":{}}"#] {
        assert!(answer(&spec, broken).is_err(), "{broken:?}");
    }
    crate::features::set(&data, SWITCH, false).unwrap();
    assert_eq!(answer(&spec, &question("rm -rf ~", &project)), Ok(()), "off means as before");
}

#[test]
fn a_refused_command_is_kept_without_its_secrets() {
    let folder = temp("guard-secret");
    on(&folder.0);
    let token = format!("ghp_{}", "a1B2".repeat(9));
    let _ = answer(&spec(&folder.0, &folder.0), &question(&format!("GH_TOKEN={token} gh repo delete me/app --yes"), &folder.0));
    let text = std::fs::read_to_string(log(&folder.0)).unwrap();
    assert!(text.contains("gh repo delete") && !text.contains(&token), "{text}");
}

fn armed(data: &Path, work: &Path, proven: bool) -> Armed {
    let mut spec = spec(data, work);
    spec.said = work.join("judged.jsonl");
    Armed { kind: Kind::ClaudeCode, spec, file: work.join("judge.json"), exe: Some("/opt/it's/consilium".into()), proven }
}

/// The stream shows a command at the moment the program asks about it. When the hook refused it the
/// turn goes on; without the hook's word the turn ends, as it always did.
#[test]
fn the_stream_brake_stands_behind_the_hook() {
    let folder = temp("guard-stream");
    on(&folder.0);
    let mut unproven = armed(&folder.0, &folder.0, false);
    assert_eq!(unproven.watch("npm test"), None);
    assert_eq!(unproven.watch("rm -rf ~"), Some("rm -rf ~".into()));
    let mut silent = armed(&folder.0, &folder.0, true);
    assert_eq!(silent.watch("rm -rf ~/Documents"), Some("rm -rf ~/Documents".into()), "a proven hook that says nothing this time is not trusted");
    let _ = answer(&silent.spec.clone(), &question("rm -rf ~/Desktop", &folder.0));
    assert_eq!(silent.watch("rm -rf ~/Desktop"), None);
    // The hook knows the folder a command runs in, the stream does not.
    let elsewhere = folder.0.join("scratch/deep");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let here = "find . -type f -exec rm {} +";
    assert_eq!(silent.watch(here), Some(here.into()), "in the project folder it would delete everything");
    assert_eq!(answer(&silent.spec.clone(), &question(here, &elsewhere)), Ok(()));
    assert_eq!(silent.watch(here), None);
    assert!(silent.refused().iter().all(|line| line["why"].is_string()), "what may run is not among the refusals");
    // One answer in this run is proof enough that the program asks.
    let mut new = armed(&folder.0, &folder.0, false);
    assert_eq!(new.watch("rm -rf ~/Desktop"), None);
}

/// Claude Code reports a refused command as a denied tool, for which an answer is thrown away.
#[test]
fn an_answer_after_a_refusal_is_kept_and_other_denials_still_count() {
    let folder = temp("guard-denials");
    on(&folder.0);
    let guard = armed(&folder.0, &folder.0, true);
    let question_with_id = serde_json::json!({ "tool_name": "Bash", "tool_use_id": "call-1", "cwd": &folder.0, "tool_input": { "command": "rm -rf ~" } }).to_string();
    let _ = answer(&guard.spec, &question_with_id);
    let result = |command: &str| serde_json::json!({ "type": "result", "result": "Done another way.", "permission_denials": [{ "tool_name": "Bash", "tool_input": { "command": command } }] }).to_string();
    let result_with_id = |id: &str, command: &str| serde_json::json!({ "type": "result", "result": "Done another way.", "permission_denials": [{ "tool_name": "Bash", "tool_use_id": id, "tool_input": { "command": command } }] }).to_string();
    let by_id = serde_json::json!({ "type": "result", "result": "Done another way.", "permission_denials": [{ "tool_name": "Bash", "tool_use_id": "call-1" }] }).to_string();
    let read = |text: String| serde_json::from_str::<serde_json::Value>(&text).unwrap()["permission_denials"].as_array().unwrap().len();
    assert_eq!(read(guard.without_own_refusals(&result_with_id("call-1", "rm -rf ~"))), 0);
    assert_eq!(read(guard.without_own_refusals(&result_with_id("call-2", "rm -rf ~"))), 1, "different tool_use_id keeps its own denial even for the same command");
    assert_eq!(read(guard.without_own_refusals(&by_id)), 0);
    assert_eq!(read(guard.without_own_refusals(&result("rm -rf ~"))), 0, "missing tool_use_id falls back to command digest");
    assert_eq!(read(guard.without_own_refusals(&result("something else"))), 1);

    // When the hook itself lacked a tool_use_id, matching falls back to command digest.
    let no_id_folder = temp("guard-denials-no-id");
    on(&no_id_folder.0);
    let no_id_guard = armed(&no_id_folder.0, &no_id_folder.0, true);
    let _ = answer(&no_id_guard.spec, &question("rm -rf ~", &no_id_folder.0));
    assert_eq!(read(no_id_guard.without_own_refusals(&result_with_id("call-3", "rm -rf ~"))), 0);
}

#[test]
fn unreadable_hook_inputs_record_a_hook_error_and_never_strip_denials() {
    let folder = temp("guard-hook-error");
    on(&folder.0);
    let guard = armed(&folder.0, &folder.0, true);
    std::fs::write(&guard.file, serde_json::to_string(&guard.spec).unwrap()).unwrap();
    assert_eq!(worker_run(Some(&guard.file), "{".as_bytes()), 2);
    assert_eq!(guard.hook_error_states(&["call-1"]), (false, true));
    assert!(answer(&guard.spec, r#"{"tool_use_id":"call-1","tool_input":{}}"#).is_err());
    assert_eq!(guard.hook_error_states(&["call-1"]), (true, true));
    assert_eq!(guard.hook_error_states(&["call-2"]), (false, true));
    assert!(guard.refused().is_empty());
    let denied = serde_json::json!({ "type": "result", "result": "x", "permission_denials": [{ "tool_name": "Bash", "tool_input": { "command": "ls" } }] }).to_string();
    let kept = serde_json::from_str::<serde_json::Value>(&guard.without_own_refusals(&denied)).unwrap();
    assert_eq!(kept["permission_denials"].as_array().unwrap().len(), 1);
}

/// The fingerprint is Codex's own (0.180): another text or another order of it is not trusted, and
/// the hook would silently not run.
#[test]
fn the_programs_are_given_the_hook_in_their_own_form() {
    let command = "/bin/x --judge-command || exit 2";
    let codex = codex_setting(command);
    assert!(codex.contains("trusted_hash=\"sha256:2cad8730e732b12c3467f6d040d31a8c4fe78e89727f8b05215bce893713028c\""), "{codex}");
    let mut cmd = tokio::process::Command::new("claude");
    let folder = temp("guard-arm");
    armed(&folder.0, &folder.0, false).arm(&mut cmd);
    let args: Vec<String> = cmd.as_std().get_args().map(|arg| arg.to_string_lossy().into_owned()).collect();
    assert_eq!(args[0], "--settings");
    let settings: serde_json::Value = serde_json::from_str(&args[1]).unwrap();
    let hook = settings["hooks"]["PreToolUse"][0]["hooks"][0]["command"].as_str().unwrap();
    assert!(hook.ends_with(&format!("{WORKER_ARG} || exit 2")), "{hook}");
    if !windows() { assert_eq!(hook, r"'/opt/it'\''s/consilium' --judge-command || exit 2"); }
    assert!(folder.0.join("judge.json").is_file());
    assert_eq!(cmd.as_std().get_envs().find(|(name, _)| *name == SPEC).unwrap().1.unwrap(), folder.0.join("judge.json"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_box_that_would_destroy_waits_for_a_click_and_the_chat_is_told_once() {
    let bench = temp_engine("");
    let engine = &bench.engine;
    let project = temp("guard-box");
    let conversation = engine.store.create("Boxes").unwrap().id;
    let lang = if windows() { "powershell" } else { "bash" };
    let text = format!("```{lang}\nrm -r ~\n```\n```{lang}\necho hello\n```");
    let event = engine.store.append(&conversation, "claude", "message", vec![], &text).unwrap();
    let blocks = runcmd::fenced_blocks(&text);
    let held = || hold(engine, &conversation, 0, &event, &blocks[0], &project.0);
    assert_eq!(held(), Ok(()), "off means as before");
    assert_eq!(warning(engine, &conversation, &event.id, 0, &project.0), None);
    on(&engine.data);
    assert!(held().is_err() && held().is_err());
    assert_eq!(hold(engine, &conversation, 1, &event, &blocks[1], &project.0), Ok(()));
    let notes: Vec<String> = bench.texts(&conversation).into_iter().filter(|text| text.contains("left command box 1")).collect();
    assert_eq!(notes.len(), 1, "{notes:?}");
    let page = warning(engine, &conversation, &event.id, 0, &project.0).unwrap();
    assert!(page.contains("rm -r ~") && page.contains("your home folder"), "{page}");
    assert_eq!(warning(engine, &conversation, &event.id, 1, &project.0), None);
}

/// Alone or with all others: what was refused in a deleted conversation is not kept, and what was
/// refused elsewhere is.
#[test]
fn deleting_a_conversation_deletes_what_was_refused_in_it() {
    let bench = temp_engine("");
    let (data, store) = (&bench.engine.data, &bench.engine.store);
    let ids: Vec<String> = ["One", "Two"].map(|title| store.create(title).unwrap().id).into();
    let refused = |conversation: &str| Refusal { ts: 1, conversation: conversation.into(), agent: "claude".into(), why: "w".into(), part: "rm -rf ~".into(), at: "hook".into(), reference: None };
    for id in ids.iter().map(String::as_str).chain(["elsewhere"]) { keep(data, &refused(id)); }
    crate::own_files::forget_conversation(data, &ids[0]);
    assert_eq!(refusals(data).iter().map(|one| one.conversation.as_str()).collect::<Vec<_>>(), [ids[1].as_str(), "elsewhere"]);
    let mut all = crate::conversation_cleanup::CleanupOperation::open(store, "node-one", "8f05e46a-d379-496b-aca8-1b48f3afad37").unwrap();
    all.finish(store).unwrap();
    assert_eq!(refusals(data), [refused("elsewhere")]);
}

#[test]
fn a_command_outside_a_box_is_judged_too_while_it_is_on() {
    let folder = temp("guard-caution");
    let block = |code: &str| runcmd::Block { lang: "bash".into(), code: code.into(), closed: true };
    assert_eq!(caution(&folder.0, &block("rm -r ~"), &folder.0), None, "off");
    on(&folder.0);
    assert!(caution(&folder.0, &block("rm -r ~"), &folder.0).unwrap().contains("your home folder"));
    assert_eq!(caution(&folder.0, &block("ls"), &folder.0), None);
}
