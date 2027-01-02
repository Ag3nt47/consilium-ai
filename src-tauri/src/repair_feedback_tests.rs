use super::*;
use crate::candidate::tests::project;
use crate::test_support::temp_engine;

#[tokio::test]
async fn faults_go_back_to_their_author_twice_at_most_and_then_to_the_person() {
    let folder = project(&[("data.json", "{}\n"), ("old.json", "{ broken\n")]);
    let bench = temp_engine(r#"{"members":["claude"],"default_access":"edit"}"#);
    let engine = &bench.engine;
    let conv = engine.store.create("Work").unwrap().id;
    engine.store.set_workspace(&conv, Some(&folder.0.to_string_lossy())).unwrap();
    // A fault that was there before the person asked is none of this answer's.
    std::fs::write(folder.0.join("mine.json"), "{ not mine\n").unwrap();
    let old = std::time::SystemTime::now() - Duration::from_secs(600);
    std::fs::File::options().write(true).open(folder.0.join("mine.json")).unwrap().set_modified(old).unwrap();
    engine.store.append(&conv, "human", "message", vec![], "Change the data").unwrap();
    let look = Look { agent: "claude".into(), workspace: folder.0.to_string_lossy().into_owned() };
    let said = || bench.texts(&conv).into_iter().filter(|text| text.contains("data.json") || text.contains("mine.json")).collect::<Vec<_>>();

    one(engine, &conv, &look).unwrap();
    assert!(said().is_empty(), "nothing was written since the message");

    let write = |text: &str| {
        // A system stamps files by a clock that lags a few milliseconds behind the message's.
        std::thread::sleep(Duration::from_millis(50));
        std::fs::write(folder.0.join("data.json"), text).unwrap();
    };
    write("{ \"a\": \n");
    one(engine, &conv, &look).unwrap();
    assert_eq!(said().len(), 1);
    let last = engine.store.load(&conv).unwrap().into_iter().rev().find(|event| event.text.contains("found faults")).unwrap();
    assert_eq!(last.to, ["claude"], "to the one that wrote it");
    assert!(!last.text.contains("mine.json") && !last.text.contains("old.json"), "{}", last.text);
    engine.stop_by_person(&conv).unwrap();
    engine.store.append(&conv, "human", "message", vec![], "Go on").unwrap();
    crate::held::let_go(engine.store.dir(), &conv).unwrap();

    // A new message of the person begins the count anew: the same fault twice, and it stops asking.
    write("{ \"b\": \n");
    one(engine, &conv, &look).unwrap();
    one(engine, &conv, &look).unwrap();
    one(engine, &conv, &look).unwrap();
    // What a command printed comes in the person's name, and is no new message of theirs.
    engine.store.append(&conv, "human", "message", vec![], &format!("{} `git status`: clean", crate::autocontinue::RAN)).unwrap();
    one(engine, &conv, &look).unwrap();
    let after: Vec<String> = said().split_off(1);
    assert_eq!(after.len(), 2, "{after:#?}");
    assert!(after[0].contains("found faults") && after[1].contains("No AI is asked about them again"));

    // Mended: nothing is said, and the next fault would be a first one.
    write("{}\n");
    one(engine, &conv, &look).unwrap();
    assert_eq!(said().len(), 3);
}

/// An AI that may only read here did not write it and could not mend it.
#[tokio::test]
async fn a_fault_is_not_handed_to_an_ai_that_may_not_change_files() {
    let folder = project(&[("data.json", "{}\n")]);
    let bench = temp_engine(r#"{"members":["claude"],"default_access":"read"}"#);
    let conv = bench.engine.store.create("Work").unwrap().id;
    bench.engine.store.append(&conv, "human", "message", vec![], "Look at the data").unwrap();
    std::fs::write(folder.0.join("data.json"), "{ \"a\": \n").unwrap();
    one(&bench.engine, &conv, &Look { agent: "claude".into(), workspace: folder.0.to_string_lossy().into_owned() }).unwrap();
    assert_eq!(bench.engine.store.load(&conv).unwrap().len(), 1);
}

/// "Check a cloud AI's work" reads the same files, so only one of the two sends a fault back.
#[tokio::test]
async fn a_fault_that_the_checks_will_find_is_not_handed_back_twice() {
    let folder = project(&[("data.json", "{}\n")]);
    let bench = crate::test_support::played(r#"{"members":["claude"],"default_access":"edit"}"#, |_, _| "Done.".into());
    let engine = &bench.engine;
    let conv = engine.store.create("Work").unwrap().id;
    engine.store.set_workspace(&conv, Some(&folder.0.to_string_lossy())).unwrap();
    crate::features::set(&engine.data, crate::preflight::SWITCH, true).unwrap();
    crate::auto_run::set(engine.store.dir(), &conv, true).unwrap();
    engine.send(&conv, "Change the data", vec!["claude".into()], 1).unwrap();
    bench.until(|events| events.iter().any(|event| event.sender == "claude" && event.kind == "message")).await;
    bench.idle(&conv).await;
    std::thread::sleep(Duration::from_millis(50));
    std::fs::write(folder.0.join("data.json"), "{ \"a\": \n").unwrap();
    let look = Look { agent: "claude".into(), workspace: folder.0.to_string_lossy().into_owned() };
    one(engine, &conv, &look).unwrap();
    assert!(!bench.texts(&conv).iter().any(|text| text.contains("found faults")), "the checks have it");
    crate::features::set(&engine.data, crate::preflight::SWITCH, false).unwrap();
    one(engine, &conv, &look).unwrap();
    assert!(bench.texts(&conv).iter().any(|text| text.contains("found faults")), "without them it goes back from here");
}

fn edit_box(engine: &Engine, project: &Path, conv: &str, agent: &str, file: &str, old: &str, new: &str) -> (crate::store::Event, crate::runcmd::Block) {
    let edit = format!("EDIT: {file}\n<<<<<<< SEARCH\n{old}\n=======\n{new}\n>>>>>>> REPLACE");
    let text = crate::local_edit::convert(&edit, project, &engine.skill_library, std::env::consts::OS).unwrap().unwrap();
    let event = engine.store.append(conv, agent, "message", vec![], &text).unwrap();
    let block = crate::runcmd::fenced_blocks(&event.text).remove(0);
    (event, block)
}

fn success(file: &str) -> crate::runcmd::Outcome {
    crate::runcmd::Outcome {
        code: Some(0), timed_out: false, elapsed: Duration::from_millis(20),
        output: format!("Changed {file} at line 1. Check it: git diff -- {file}\n"),
    }
}

#[tokio::test]
async fn a_confirmed_writer_gets_their_file_and_an_unclaimed_fault_stays_with_the_person() {
    let folder = project(&[("data.json", "{}\n"), ("other.json", "{}\n")]);
    let bench = temp_engine(r#"{"members":["claude","gpt"],"default_access":"edit"}"#);
    let engine = &bench.engine;
    crate::features::set(&engine.data, SWITCH, true).unwrap();
    let conv = engine.store.create("Work").unwrap().id;
    engine.store.set_workspace(&conv, Some(&folder.0.to_string_lossy())).unwrap();
    engine.store.append(&conv, "human", "message", vec![], "Change the data").unwrap();
    let (event, block) = edit_box(engine, &folder.0, &conv, "claude", "data.json", "{}", "{");
    let pending = receipt::prepare(engine, &folder.0, &event, 0, &block, false).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    std::fs::write(folder.0.join("data.json"), "{\n").unwrap();
    pending.finish(&folder.0, &success("data.json"));
    // A claim in an AI's message and a matching file on disk are not a receipt.
    edit_box(engine, &folder.0, &conv, "gpt", "other.json", "{}", "{");
    std::fs::write(folder.0.join("other.json"), "{\n").unwrap();
    let look = Look { agent: "gpt".into(), workspace: folder.0.to_string_lossy().into_owned() };
    one(engine, &conv, &look).unwrap();
    let events = engine.store.load(&conv).unwrap();
    let repair = events.iter().find(|e| e.text.contains("found faults")).unwrap();
    assert_eq!(repair.to, ["claude"]);
    assert!(repair.text.contains("data.json") && !repair.text.contains("other.json"));
    let note = events.iter().find(|e| e.text.contains("No AI was asked")).unwrap();
    assert!(note.to.is_empty() && note.text.contains("other.json") && !note.text.contains("data.json"));
}

#[tokio::test]
async fn a_receipt_requires_success_exact_contents_and_one_writer_from_the_committed_version() {
    let folder = project(&[("data.json", "{}\n")]);
    let bench = temp_engine(r#"{"members":["claude","gpt"],"default_access":"edit"}"#);
    let engine = &bench.engine;
    let conv = engine.store.create("Work").unwrap().id;
    let (event, block) = edit_box(engine, &folder.0, &conv, "claude", "data.json", "{}", "{");
    let pending = || receipt::prepare(engine, &folder.0, &event, 0, &block, false);
    assert!(pending().is_none(), "off by default");
    crate::features::set(&engine.data, SWITCH, true).unwrap();
    assert!(receipt::prepare(engine, &folder.0, &event, 0, &block, true).is_none());
    let mut linked = event.clone();
    linked.via = Some("other".into());
    assert!(receipt::prepare(engine, &folder.0, &linked, 0, &block, false).is_none());
    let (failed, timed_out, isolated, wrong, ok) = (pending().unwrap(), pending().unwrap(), pending().unwrap(), pending().unwrap(), pending().unwrap());
    wrong.finish(&folder.0, &success("data.json"));
    std::fs::write(folder.0.join("data.json"), "{\n").unwrap();
    failed.finish(&folder.0, &crate::runcmd::Outcome { code: Some(1), ..success("data.json") });
    timed_out.finish(&folder.0, &crate::runcmd::Outcome { timed_out: true, ..success("data.json") });
    isolated.finish(&folder.0, &crate::runcmd::Outcome { output: format!("[Isolation: copy]\n{}", success("data.json").output), ..success("data.json") });
    let load = || receipt::Writes::load(engine, &folder.0, &engine.store.load(&conv).unwrap());
    assert!(load().author("data.json", Some("{}\n"), "{\n").is_none());
    ok.finish(&folder.0, &success("data.json"));
    assert_eq!(load().author("data.json", Some("{}\n"), "{\n").unwrap().0, "claude");
    assert!(load().author("data.json", Some("[]\n"), "{\n").is_none());
    assert!(load().author("data.json", Some("{}\n"), "{\nchanged").is_none());
    assert!(load().author("data.json", None, "{\n").is_none());
    assert!(receipt::Writes::load(engine, &bench.engine.data, &[event]).author("data.json", Some("{}\n"), "{\n").is_none());
    let (other, block) = edit_box(engine, &folder.0, &conv, "gpt", "data.json", "{", "[");
    let pending = receipt::prepare(engine, &folder.0, &other, 0, &block, false).unwrap();
    std::fs::write(folder.0.join("data.json"), "[\n").unwrap();
    pending.finish(&folder.0, &success("data.json"));
    assert!(load().author("data.json", Some("{}\n"), "[\n").is_none(), "mixed authors");
}

#[path = "worktree_model_tests.rs"]
mod worktree_model;
