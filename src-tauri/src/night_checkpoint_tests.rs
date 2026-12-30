use super::*;
use crate::candidate::tests::project;
use crate::test_support::temp;
use serde_json::json;

fn job(copy: &Path, base: &str) -> Job {
    serde_json::from_value(json!({ "id": "one", "title": "Make a page", "detail": "", "done_when": ["The page exists"], "project": "/projects/site", "source": "you", "state": "working", "added": 0, "started": 0,
        "copy": copy.to_string_lossy(), "base": base, "conversation": "none" })).unwrap()
}

#[test]
fn it_says_what_git_and_the_commands_say_and_what_to_do_next() {
    let (folder, data) = (project(&[("a.txt", "one\n")]), temp("checkpoint"));
    let base = git(&folder.0, &["rev-parse", "HEAD"]).unwrap();
    let mut job = job(&folder.0, &base);
    let first = take(&data.0, &job, &[]).unwrap();
    assert!(first.changed.is_empty() && first.next.contains("Nothing is changed yet"));

    std::fs::write(folder.0.join("page.html"), "half\n").unwrap();
    git(&folder.0, &["add", "page.html"]).unwrap();
    git(&folder.0, &["commit", "--quiet", "-m", "Half of the page"]).unwrap();
    std::fs::write(folder.0.join("a.txt"), "two\n").unwrap();
    let said = hand_over(&data.0, &job, &[]);
    let kept = read(&data.0, "one").unwrap();
    assert_eq!((kept.steps.as_slice(), kept.changed.as_slice(), kept.uncommitted.as_slice()),
        (["Half of the page".to_owned()].as_slice(), ["a.txt".to_owned(), "page.html".into()].as_slice(), ["a.txt".to_owned()].as_slice()));
    for part in ["Half of the page", "The page exists", "Changed, not committed:\n- a.txt", "git diff HEAD"] { assert!(said.contains(part), "{part} is not in {said}"); }

    // What the last try left open comes before everything else.
    job.why = Some("The page has no title".into());
    let said = hand_over(&data.0, &job, &[]);
    assert!(said.contains("Open:\n- The page has no title") && said.contains("Settle what is open"));

    // Kept while the job is, and gone with it.
    tidy(&data.0, std::slice::from_ref(&job));
    assert!(read(&data.0, "one").is_some());
    job.state = State::Merged;
    tidy(&data.0, &[job]);
    assert!(read(&data.0, "one").is_none());
}

#[test]
fn it_stays_small_enough_for_a_model_on_this_computer() {
    let many = |word: &str| (0..500).map(|at| format!("{word} {at} {}", "x".repeat(60))).collect::<Vec<_>>();
    let text = words(&Checkpoint { base: "a".repeat(40), commit: "b".repeat(40), requirements: many("need"), steps: many("step"), uncommitted: many("file"), blockers: many("open"), next: "Go on.".into(), ..Checkpoint::default() });
    assert!(text.len() < MOST + 300, "{}", text.len());
    assert!(text.contains("open 499") && !text.contains("open 12 "), "the newest are the ones kept");
    assert!(text.ends_with("Next: Go on."));
}

#[test]
fn a_job_without_a_copy_has_nothing_to_hand_over() {
    let data = temp("checkpoint-none");
    let job = job(Path::new("/nowhere/at/all"), "abc");
    assert_eq!(hand_over(&data.0, &job, &[]), "");
    assert!(read(&data.0, "one").is_none());
}

/// Every answer begins a new session at the provider: what an AI knows comes from Consilium's own
/// record, so a session that grew too long, or was lost, is never carried into the next turn.
#[test]
fn every_turn_is_a_new_session_at_the_provider() {
    use crate::{agents::{plan, Kind}, config::Access};
    let folder = Path::new("work");
    let reply = folder.join("reply.txt");
    for kind in [Kind::Codex, Kind::ClaudeCode, Kind::GeminiCli, Kind::Antigravity] {
        for access in [Access::Chat, Access::Edit, Access::Own, Access::Unrestricted] {
            let made = plan(kind, access, folder, &reply, "the rules", "the whole conversation");
            let args: Vec<String> = made.args.iter().map(|arg| arg.to_string_lossy().into_owned()).collect();
            for carries in ["resume", "--resume", "-r", "--continue", "-c", "--session-id", "--session", "--conversation", "--fork-session"] {
                assert!(!args.iter().any(|arg| arg == carries), "{kind:?} {carries}");
            }
            assert!(made.input.contains("the whole conversation"), "{kind:?} is told everything");
            // The two that would keep a session on disk are told not to.
            match kind {
                Kind::Codex => assert!(args.iter().any(|arg| arg == "--ephemeral")),
                Kind::ClaudeCode => assert!(args.iter().any(|arg| arg == "--no-session-persistence")),
                _ => {}
            }
        }
    }
}
