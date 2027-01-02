use super::*;
use crate::agents::AgentReply;
use crate::candidate::tests::{edit_text, project};
use crate::candidate::Reply;
use crate::test_support::{temp_engine, Bench, Folder};

struct Said<F>(F);
impl<F: Fn(&str, &str) -> String + Send + Sync> Mind for Said<F> {
    fn ask(&self, agent: &str, _system: String, prompt: String, _stop: CancellationToken) -> Reply {
        let text = (self.0)(agent, &prompt);
        Box::pin(async move { Ok(AgentReply { text, usage: None, model: None }) })
    }
}

/// Its own check looks for a word in a file, so it fails until the word is there.
fn setup(check: &str) -> (Bench, Folder, String) {
    let project = project(&[("src/greet.txt", "hello\nyou\n"), ("notes.txt", "x\n")]);
    std::fs::write(project.0.join(".consilium/checks.txt"), format!("{check}\n")).unwrap();
    git(&project.0, &["commit", "--quiet", "--all", "--allow-empty", "-m", "A check"]).unwrap();
    let bench = temp_engine(r#"{"members":["claude","gpt"]}"#);
    let conv = bench.engine.store.create("Updates").unwrap().id;
    bench.engine.store.set_workspace(&conv, Some(&project.0.to_string_lossy())).unwrap();
    crate::features::set(&bench.engine.data, SWITCH, true).unwrap();
    (bench, project, conv)
}

fn action(project: &Folder, check: &str, source: Source) -> Value {
    json!({ "do": "run", "project": project.0.to_string_lossy(), "base": git(&project.0, &["rev-parse", "HEAD"]).unwrap(), "writers": ["claude"], "reviewer": "gpt", "checks": [check],
        "subject": Subject { title: "The greeting has no name".into(), detail: "It should say world.".into(), source } })
}

static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn ended(bench: &Bench) -> Proposal {
    for _ in 0..12_000 {
        let one = load(&bench.engine.data).unwrap().pop().unwrap();
        if one.state != State::Working && ACTIVE.lock().unwrap().is_none() { return one; }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("it never ended: {:?}", load(&bench.engine.data).unwrap());
}

const FINDS_WORLD: &str = "git grep -q world -- src";

/// The check fails at the start. The first try does not settle it, the second is refused by the
/// reviewer, the third passes both, and only the person's yes merges it.
#[tokio::test]
async fn a_failing_check_is_repaired_reviewed_delivered_and_followed() {
    let _turn = TURN.lock().await;
    let (bench, project, conv) = setup(FINDS_WORLD);
    let before = git(&project.0, &["rev-parse", "HEAD"]).unwrap();
    let seen = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
    let heard = seen.clone();
    let mind = Said(move |who: &str, prompt: &str| {
        let mut seen = heard.lock().unwrap();
        seen.push((who.to_owned(), prompt.to_owned()));
        let written = seen.iter().filter(|(who, prompt)| who == "claude" && prompt.contains("Write the edits now")).count();
        match (who, written) {
            ("claude", 0) => "FILES: `src/greet.txt`\nPROPOSAL: Say world, because the check looks for it.".into(),
            ("claude", 1) => edit_text("src/greet.txt", "you", "earth"),
            ("claude", 2) => edit_text("src/greet.txt", "you", "world!!!"),
            ("claude", _) => edit_text("src/greet.txt", "you", "world"),
            (_, 2) => "REVIEW: fix\nsrc/greet.txt: three marks are too many".into(),
            _ => "REVIEW: pass\nIt is right.".into(),
        }
    });
    begin(&bench.engine, &conv, &action(&project, FINDS_WORLD, Source::Checks), Arc::new(mind)).unwrap();
    let one = ended(&bench).await;
    assert_eq!(one.state, State::Ready, "{one:#?}");
    assert!(one.before.contains("fails"), "{}", one.before);
    assert_eq!(one.tried.len(), 3);
    assert!(one.tried[0].why.as_deref().unwrap().contains("fails") && one.tried[1].why.as_deref().unwrap().contains("three marks") && one.tried[2].why.is_none());
    assert_eq!((one.files.as_slice(), one.review.as_deref()), (["src/greet.txt".to_owned()].as_slice(), Some("It is right.")));
    let seen = seen.lock().unwrap().clone();
    assert!(seen[0].1.contains("src/greet.txt") && seen[0].1.contains("A check"), "the evidence has the files and the last commits");
    assert!(seen.iter().filter(|(who, _)| who == "gpt").all(|(_, prompt)| prompt.contains("The patch:")));
    assert_eq!(seen.iter().filter(|(who, _)| who == "gpt").count(), 2, "what fails a check is not sent to the reviewer");

    let branch = night_copy::branch(&one.job());
    assert_eq!(git(&project.0, &["show", &format!("{branch}:src/greet.txt")]).unwrap(), "hello\nworld");
    assert_eq!(git(&project.0, &["rev-parse", "HEAD"]).unwrap(), before);
    assert!(outcome(&one).iter().all(|step| step.state == "waiting"));

    ask_merge(&bench.engine, &one.id).unwrap();
    let request = bench.engine.store.load(&conv).unwrap().last().unwrap().requests[0].clone();
    bench.engine.send(&conv, &format!("Approved: {request}"), vec![], 1).unwrap();
    assert_eq!(load(&bench.engine.data).unwrap()[0].state, State::Merged, "{:?}", bench.texts(&conv));

    // Then it is followed: pushed (as this computer last fetched it), and in a release.
    let done = || outcome(&one).into_iter().filter(|step| step.state == "done").map(|step| step.name).collect::<Vec<_>>();
    assert_eq!(done(), ["Merged"]);
    git(&project.0, &["update-ref", "refs/remotes/origin/main", "HEAD"]).unwrap();
    git(&project.0, &["tag", "nightly"]).unwrap();
    assert_eq!(done(), ["Merged", "On GitHub"]);
    git(&project.0, &["tag", "v1.2.0"]).unwrap();
    assert_eq!(done(), ["Merged", "On GitHub", "Released"]);
}

#[tokio::test]
async fn a_missing_review_verdict_is_not_accepted_as_reviewed() {
    let _turn = TURN.lock().await;
    let (bench, project, conv) = setup(FINDS_WORLD);
    let reviews = Arc::new(Mutex::new(0usize));
    let seen_reviews = reviews.clone();
    let mind = Said(move |who: &str, prompt: &str| {
        if who == "claude" {
            if prompt.contains("Write the edits now") {
                return edit_text("src/greet.txt", "you", "world");
            }
            return "FILES: src/greet.txt\nPROPOSAL: Say world, because the check looks for it.".into();
        }
        let mut reviews = seen_reviews.lock().unwrap();
        *reviews += 1;
        if *reviews == 1 {
            "The patch looks good.".into()
        } else {
            "REVIEW: pass\nThe patch is correct.".into()
        }
    });
    begin(&bench.engine, &conv, &action(&project, FINDS_WORLD, Source::Checks), Arc::new(mind)).unwrap();
    let one = ended(&bench).await;
    assert_eq!(one.state, State::Ready, "{one:#?}");
    assert_eq!(one.tried.len(), 2, "the first prose-only review must be retried");
    assert!(one.tried[0].why.as_deref().is_some_and(|why| why.contains("explicit pass or fix verdict")));
    assert_eq!(one.review.as_deref(), Some("The patch is correct."));
    assert_eq!(*reviews.lock().unwrap(), 2);
}

/// The writer repairs the fixture, but the approved second reader is offline.
struct UnavailableReviewer;

impl Mind for UnavailableReviewer {
    fn ask(&self, agent: &str, _system: String, prompt: String, _stop: CancellationToken) -> Reply {
        if agent == "gpt" {
            assert!(prompt.contains("The patch:"));
            return Box::pin(async { Err("fixture provider diagnostic".into()) });
        }
        assert_eq!(agent, "claude");
        let text = if prompt.contains("Write the edits now") {
            edit_text("src/greet.txt", "you", "world")
        } else {
            "FILES: src/greet.txt\nPROPOSAL: Say world.".into()
        };
        Box::pin(async move { Ok(AgentReply { text, usage: None, model: None }) })
    }
}

#[tokio::test]
async fn a_named_reviewer_failure_leaves_no_branch_or_merge_request() {
    let _turn = TURN.lock().await;
    let (bench, project, conv) = setup(FINDS_WORLD);
    let plan = action(&project, FINDS_WORLD, Source::Checks);
    begin(&bench.engine, &conv, &plan, Arc::new(UnavailableReviewer)).unwrap();
    let one = ended(&bench).await;
    assert_eq!(one.state, State::Failed, "{one:#?}");
    assert!(one.after.contains("passed"));
    let why = one.why.as_deref().unwrap();
    assert!(why.contains("reviewer could not answer"), "{why}");
    assert!(!why.contains("fixture provider diagnostic"));
    assert!(one.review.is_none() && one.commit.is_none());
    assert!(git(&project.0, &["branch", "--list", "consilium/*"]).unwrap().is_empty());
    assert!(ask_merge(&bench.engine, &one.id).is_err());
}

#[tokio::test]
async fn a_proposal_approved_without_a_reviewer_can_still_be_delivered() {
    let _turn = TURN.lock().await;
    let (bench, project, conv) = setup(FINDS_WORLD);
    let mut plan = action(&project, FINDS_WORLD, Source::You);
    plan["reviewer"] = Value::Null;
    assert!(words(&plan).unwrap().contains("no second AI"));
    begin(&bench.engine, &conv, &plan, Arc::new(UnavailableReviewer)).unwrap();
    let one = ended(&bench).await;
    assert_eq!(one.state, State::Ready, "{one:#?}");
    assert!(one.reviewer.is_none() && one.review.is_none());
    let branch = night_copy::branch(&one.job());
    assert_eq!(git(&project.0, &["rev-parse", &branch]).unwrap(), one.commit.unwrap());
}

#[tokio::test]
async fn what_never_passes_leaves_no_branch_and_says_why() {
    let _turn = TURN.lock().await;
    let (bench, project, conv) = setup(FINDS_WORLD);
    let mind = Said(|_: &str, prompt: &str| if prompt.contains("Write the edits now") { edit_text("notes.txt", "x", "world") } else { "FILES: src/greet.txt\nPROPOSAL: Greet.".into() });
    begin(&bench.engine, &conv, &action(&project, FINDS_WORLD, Source::Checks), Arc::new(mind)).unwrap();
    let one = ended(&bench).await;
    assert_eq!((one.state, one.tried.len()), (State::Failed, 3));
    assert!(one.why.unwrap().contains("not one of the files it was given"));
    assert!(git(&project.0, &["branch", "--list", "consilium/*"]).unwrap().is_empty());
    assert!(!night_copy::root(&bench.engine.data, "update:x").parent().unwrap().read_dir().is_ok_and(|mut left| left.next().is_some()), "no copy is left");
}

#[tokio::test]
async fn a_failure_that_does_not_happen_here_is_said_and_no_ai_is_asked() {
    let _turn = TURN.lock().await;
    let (bench, project, conv) = setup("git --version");
    let mind = Said(|_: &str, _: &str| panic!("nobody is asked"));
    begin(&bench.engine, &conv, &action(&project, "git --version", Source::Checks), Arc::new(mind)).unwrap();
    let one = ended(&bench).await;
    assert_eq!(one.state, State::Failed);
    assert!(one.why.unwrap().contains("checks pass on this computer"));
}

#[test]
fn the_first_answer_names_a_few_real_files_and_one_sentence() {
    let known = ["src/a.rs".to_owned(), "src/b.rs".to_owned()];
    assert_eq!(chosen("**FILES:** `src/a.rs`, src/new.rs\nPROPOSAL: Less.", &known).unwrap().0.len(), 2, "marks around the words do no harm");
    assert!(chosen("PROPOSAL: Less.", &known).unwrap_err().contains("named 0 files"));
    assert_eq!(chosen("FILES: `src/a.rs`, src/new.rs\nPROPOSAL: Less.", &known).unwrap(), (vec!["src/a.rs".to_owned(), "src/new.rs".to_owned()], "Less.".to_owned()));
    assert!(chosen("FILES: a, b, c, d, e, f, g\nPROPOSAL: Much.", &known).is_err());
    assert!(chosen("FILES: ../secret\nPROPOSAL: Look.", &known).is_err());
    assert!(chosen("FILES: src/gone.rs\nPROPOSAL: Look.", &known).unwrap_err().contains("None of the files"));
    assert!(chosen("FILES: src/a.rs", &known).unwrap_err().contains("did not say"));
    let list = listed(&["docs/z.md".into(), "src/greet.rs".into()], "greet.rs:12 fails");
    assert!(list.starts_with("src/greet.rs\n"), "what the evidence names comes first");
}

#[test]
fn the_card_names_who_is_sent_what_and_what_runs() {
    let (bench, project, conv) = setup("git --version");
    let words = words(&action(&project, "git --version", Source::You)).unwrap();
    for part in ["“The greeting has no name”", "up to 6 source files", "`git --version`", "with your rights", "reviews it", &project.0.to_string_lossy()] {
        assert!(words.contains(part), "{part} is not in: {words}");
    }
    let mut noted = action(&project, "git --version", Source::You);
    noted["subject"]["detail"] = json!("x".repeat(400));
    let noted = super::words(&noted).unwrap();
    assert!(noted.contains("(400 characters)") && noted.contains("xxx") && noted.chars().count() <= 1000, "{noted}");
    assert!(super::words(&json!({ "do": "run", "subject": { "title": " ", "source": "you" } })).is_err());
    let seen = view(&bench.engine, Some(&conv)).unwrap();
    assert!(seen.problem.is_none() && seen.proposals.is_empty());
}

#[test]
fn unranked_local_models_must_be_on_to_write_or_review_a_proposal() {
    let local = "proposalpowerfixture";
    crate::customai::test_member(crate::customai::CustomAi {
        id: local.into(), name: local.into(), model: "fixture".into(), local: true,
        base_url: "http://127.0.0.1:1/v1".into(), host: None, launcher: None,
    });
    let bench = crate::test_support::played(r#"{"members":["gpt"],"auto_local_backup":false}"#, |_, _| panic!("approval was never given"));
    let engine = &bench.engine;
    engine.config.set_member(local, true).unwrap();
    crate::features::set(&engine.data, SWITCH, true).unwrap();
    let folder = project(&[("item.txt", "fixture\n")]);
    let chat = engine.store.create("Proposal power").unwrap().id;
    engine.store.set_workspace(&chat, Some(&folder.0.to_string_lossy())).unwrap();
    let subject = Subject { title: "Update the fixture".into(), detail: String::new(), source: Source::You };
    let ready = || view(engine, Some(&chat)).unwrap().ready;
    let latest = || engine.store.load(&chat).unwrap().last().unwrap().requests[0].clone();

    assert!(engine.config.get().auto_local_backup_priority().is_empty());
    assert_eq!(ready(), ["gpt"]);
    assert!(ask(engine, &chat, subject.clone(), local).unwrap_err().contains("cannot answer now"));
    assert!(!engine.store.load(&chat).unwrap().iter().any(|event| !event.requests.is_empty()));
    ask(engine, &chat, subject.clone(), "gpt").unwrap();
    assert!(latest().contains("no second AI is there to review it"));

    crate::localpower::test_power(local, true);
    let powered = ready();
    let with_reader = ask(engine, &chat, subject.clone(), "gpt");
    crate::localpower::test_power(local, false);
    assert_eq!(powered, ["gpt", local]);
    with_reader.unwrap();
    assert!(latest().contains(&format!("{local} reads the patch and reviews it")));
    assert_eq!(ready(), ["gpt"]);
    assert!(ask(engine, &chat, subject, local).is_err());
}
