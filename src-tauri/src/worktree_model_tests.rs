//! Opt-in native trial. The two council IDs are routing labels for separate
//! local inferences. Nothing here calls either ID's ordinary provider.
use super::*;
use crate::{file_claims, local_edit, restore::git, runcmd, store::Event};
use std::path::PathBuf;
use std::sync::OnceLock;

const START: &str = "const count = 0;\n";
const SIDE: &str = "Choose a new count in shared.js for the side branch.";
const TASK: &str = "Exercise overlapping edits. One writer must leave an unclosed parenthesis in count.js for repair. The other must change shared.js here as well.";

// The grammar fixes the protocol and narrows each model decision to three
// possible edits. Independently enumerate all allowed bytes before conversion.
fn generate(folder: &Path, prompt: &str, file: &str, choices: &[&str]) -> String {
    let original = std::fs::read_to_string(folder.join(file)).unwrap();
    let edits: Vec<_> = choices.iter().map(|value| format!(
        "EDIT: {file}\n<<<<<<< SEARCH\n{original}=======\nconst count = {value};\n>>>>>>> REPLACE"
    )).collect();
    let alternatives = edits.iter().map(|s| serde_json::to_string(s).unwrap()).collect::<Vec<_>>().join(" | ");
    let grammar = format!("root ::= {alternatives}\n");
    let input = format!("<|im_start|>system\nReturn one EDIT with SEARCH and REPLACE. Choose one allowed value.<|im_end|>\n<|im_start|>user\n{prompt}\nFile: {file}\n{original}Allowed values: {}<|im_end|>\n<|im_start|>assistant\n", choices.join(", "));
    let binary = PathBuf::from(std::env::var_os("WORKTREE_LLAMA").unwrap());
    let model = std::env::var("WORKTREE_GGUF").unwrap();
    let output = crate::ci::run_with_timeout(&binary, folder, &[
        "--model", &model, "--offline", "--no-conversation", "--no-display-prompt",
        "--simple-io", "--color", "off", "--no-escape", "--log-verbosity", "1",
        "-ngl", "0", "-t", "2", "-n", "128", "-c", "1024", "--temp", "0",
        "--seed", "42", "--grammar", &grammar, "--prompt", &input,
    ], Duration::from_secs(90)).unwrap();
    let text = output.replace("\r\n", "\n");
    let reply = text.trim_end().strip_suffix(" [end of text]").expect("incomplete model generation");
    assert!(edits.iter().any(|allowed| allowed == reply), "unexpected edit for {file}");
    println!("Qwen generated {file}, {} bytes, SHA256 {}", reply.len(), crate::skill_vault::sha256(reply));
    reply.to_owned()
}

fn preflight(folder: &Path, base: &str, count: usize, faults: &[&str]) {
    let head = git(folder, &["rev-parse", "HEAD"]).unwrap();
    let status = || (git(folder, &["status", "--porcelain"]).unwrap(), git(folder, &["ls-files", "--stage"]).unwrap());
    let before = status();
    let out = std::process::Command::new("node")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../scripts/local-preflight.mjs"))
        .args(["--json", "--since", base]).current_dir(folder).output().unwrap();
    assert_eq!(out.status.code(), Some(if faults.is_empty() { 0 } else { 1 }), "{out:?}");
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["baseCommit"], base);
    assert_eq!(report["checkedHead"], head);
    assert_eq!(report["syntaxChecked"], count);
    assert_eq!(report["ok"], faults.is_empty());
    assert_eq!(report["patchErrors"], serde_json::json!([]));
    let mut paths = report["syntaxErrors"].as_array().unwrap().iter().map(|error| {
        assert!(error["message"].as_str().unwrap().starts_with("Parse error at 1:"));
        error["path"].as_str().unwrap()
    }).collect::<Vec<_>>();
    paths.sort_unstable();
    assert_eq!(paths, faults);
    assert_eq!(status(), before);
    println!("Preflight checked {count} sources, errors {paths:?}, Git index and status unchanged");
}

// Approve only the native editor box that survived the model-output allowlist.
// A receipt requires the actual helper's exit, output and exact resulting bytes.
async fn apply(engine: &Engine, folder: &Path, event: &Event, file: &str) {
    let blocks = runcmd::fenced_blocks(&event.text);
    assert_eq!(blocks.len(), 1);
    let block = &blocks[0];
    let expected = local_edit::expected(block, folder, &engine.skill_library, std::env::consts::OS).unwrap();
    assert_eq!(expected.path, file);
    let pending = receipt::prepare(engine, folder, event, 0, block, false).unwrap();
    let outcome = runcmd::run(block, folder, &engine.data.join("run")).await.unwrap();
    assert!(!outcome.timed_out);
    assert_eq!(outcome.code, Some(0), "{}", outcome.output);
    assert_eq!(outcome.output.trim_end(), expected.output);
    assert!(local_edit::current(folder, file, &expected.after));
    pending.finish(folder, &outcome);
}

async fn answers(engine: &Engine, conversation: &str, count: usize) -> Vec<Event> {
    tokio::time::timeout(Duration::from_secs(200), async {
        while engine.busy(conversation) {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }).await.unwrap();
    let messages = engine.store.load(conversation).unwrap().into_iter()
        .filter(|e| e.kind == "message" && matches!(e.sender.as_str(), "gpt" | "claude")).collect::<Vec<_>>();
    assert_eq!(messages.len(), count);
    messages
}

#[tokio::test]
#[ignore = "requires the pinned local runtime, Qwen weights and npm dependencies"]
async fn two_local_writers_in_linked_worktrees() {
    assert!(std::env::var_os("WORKTREE_LLAMA").is_some() && std::env::var_os("WORKTREE_GGUF").is_some());
    let repo = project(&[("shared.js", START), ("count.js", START), ("manual.js", START)]);
    let tmp = crate::test_support::temp("side");
    let main = crate::worktree::plain(&repo.0.canonicalize().unwrap());
    let side = crate::worktree::plain(&tmp.0.canonicalize().unwrap()).join("tree");
    let base = git(&main, &["rev-parse", "HEAD"]).unwrap();
    git(&main, &["worktree", "add", "--quiet", "-b", "side", side.to_str().unwrap()]).unwrap();

    // Replace just the provider with a local completion process. All four
    // responses go through the council, including the targeted repair turn.
    let paths = Arc::new(OnceLock::<(PathBuf, PathBuf)>::new());
    let (profile, first, second) = (paths.clone(), main.clone(), side.clone());
    let bench = crate::test_support::played(
        r#"{"members":["claude","gpt"],"default_access":"edit","auto_run_commands":false,"auto_continue":false,"auto_local_backup":false}"#,
        move |agent, events| {
            let (data, library) = profile.get().unwrap();
            let request = events.iter().rev().find(|e| e.sender == "human" && e.kind == "message").unwrap();
            let repair = events.iter().find(|e| e.sender == "consilium" && e.text.contains("found faults"));
            let folder = if request.text == SIDE { &second } else { &first };
            let claims = file_claims::for_prompt(&crate::prompt_sections::Ask {
                data, conversation: &request.conversation, agent: crate::agents::by_id(agent).unwrap(),
                local: true, reviewing: false, workspace: folder.to_str(), access: crate::config::Access::Edit,
                settings: &crate::config::Council::default(), events, topic: None,
            });
            let raw = if request.text == SIDE {
                assert_eq!(agent, "gpt");
                assert!(claims.is_empty());
                generate(folder, SIDE, "shared.js", &["1", "2", "3"])
            } else {
                assert_eq!(request.text, TASK);
                assert!(claims.contains("FILES OF OTHER WORK") && claims.contains("- shared.js ("));
                if let Some(note) = repair {
                    assert_eq!(agent, "claude");
                    assert_eq!(note.to, ["claude"]);
                    assert!(note.text.contains("count.js:1:") && !note.text.contains("manual.js"));
                    generate(folder, &format!("{}{claims}", note.text), "count.js", &["7", "8", "9"])
                } else if agent == "claude" {
                    generate(folder, &format!("{TASK}{claims}"), "count.js", &["(1", "(2", "(3"])
                } else {
                    assert_eq!(agent, "gpt");
                    generate(folder, &format!("{TASK}{claims}"), "shared.js", &["4", "5", "6"])
                }
            };
            local_edit::convert(&raw, folder, library, std::env::consts::OS).unwrap().unwrap()
        });
    let engine = &bench.engine;
    paths.set((engine.data.clone(), engine.skill_library.clone())).unwrap();
    for name in [SWITCH, file_claims::SWITCH] {
        crate::features::set(&engine.data, name, true).unwrap();
    }
    let chat = |title: &str, folder: &Path| {
        let id = engine.store.create(title).unwrap().id;
        engine.store.set_workspace(&id, folder.to_str()).unwrap();
        id
    };
    let (work, branch) = (chat("Main work", &main), chat("Side work", &side));
    engine.send(&branch, SIDE, vec!["gpt".into()], 1).unwrap();
    apply(engine, &side, &answers(engine, &branch, 1).await[0], "shared.js").await;
    git(&side, &["commit", "--quiet", "--all", "-m", "Side"]).unwrap();
    let committed = git(&side, &["rev-parse", "HEAD"]).unwrap();
    assert_ne!(committed, base);
    preflight(&side, &base, 1, &[]);
    file_claims::step(engine, true);

    engine.send(&work, TASK, vec!["claude".into(), "gpt".into()], 1).unwrap();
    let initial = answers(engine, &work, 2).await;
    for (agent, file) in [("claude", "count.js"), ("gpt", "shared.js")] {
        apply(engine, &main, initial.iter().find(|e| e.sender == agent).unwrap(), file).await;
    }
    std::fs::write(main.join("manual.js"), "const count = ;\n").unwrap();
    file_claims::step(engine, false);
    file_claims::step(engine, false);
    let clashes = |id| bench.texts(id).iter().filter(|s| s.contains("shared.js, which") && s.contains("changed first")).count();
    assert_eq!((clashes(&work), clashes(&branch)), (1, 0));
    preflight(&main, &base, 3, &["count.js", "manual.js"]);

    // Use the last actual sender. The verified author must receive the fault
    // even when that sender is the other participant.
    let look = Look { agent: initial.last().unwrap().sender.clone(), workspace: main.to_str().unwrap().into() };
    one(engine, &work, &look).unwrap();
    let repaired = answers(engine, &work, 3).await;
    let repair = &repaired[2];
    assert_eq!(repair.sender, "claude");
    let events = engine.store.load(&work).unwrap();
    let routed = events.iter().filter(|e| e.sender == "consilium" && e.text.contains("found faults")).collect::<Vec<_>>();
    assert_eq!(routed.len(), 1);
    assert_eq!(routed[0].to, ["claude"]);
    assert_eq!(repair.trigger.as_ref(), Some(&routed[0].id));
    let notes = events.iter().filter(|e| e.text.contains("No AI was asked")).collect::<Vec<_>>();
    assert_eq!(notes.len(), 1);
    assert!(notes[0].to.is_empty() && notes[0].text.contains("manual.js") && !notes[0].text.contains("count.js"));
    apply(engine, &main, repair, "count.js").await;
    let fixed = std::fs::read_to_string(main.join("count.js")).unwrap();
    let writes = receipt::Writes::load(engine, &main, &events);
    assert_eq!(writes.author("count.js", Some(START), &fixed).unwrap().0, "claude");
    assert!(writes.author("manual.js", Some(START), "const count = ;\n").is_none());
    preflight(&main, &base, 3, &["manual.js"]);
    one(engine, &work, &look).unwrap();
    assert_eq!(engine.store.load(&work).unwrap(), events);
    std::fs::write(main.join("manual.js"), START).unwrap();
    preflight(&main, &base, 2, &[]);
    assert_eq!(git(&main, &["rev-parse", "HEAD"]).unwrap(), base);
    assert_eq!(git(&side, &["rev-parse", "HEAD"]).unwrap(), committed);
    assert_eq!(git(&side, &["status", "--porcelain"]).unwrap(), "");
    file_claims::release(&engine.data);
    println!("Verified linked worktrees: four Qwen edits, one collision notice, one author-only repair, unassigned fault retained");
}
