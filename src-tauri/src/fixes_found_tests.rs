use super::*;
use crate::candidate::tests::project;
use crate::test_support::{played, temp, temp_engine, Bench, Folder};

/// Only one fix goes to main at a time, in the whole program.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct Setup { bench: Bench, project: Folder, origin: Folder, conv: String }

fn put(dir: &Path, file: &str, text: &str, message: &str) -> String {
    std::fs::write(dir.join(file), text).unwrap();
    git(dir, &["add", "--all"]).unwrap();
    git(dir, &["commit", "--quiet", "-m", message]).unwrap();
    git(dir, &["rev-parse", "HEAD"]).unwrap()
}

/// A project with a main at an origin, an AI's branch open, and a conversation about it. The
/// project's own check fails when a file says “broken”.
fn setup(push: bool) -> Setup {
    let project = project(&[("app.txt", "one\ntwo\nthree\nfour\nfive\nsix\n"), ("other.txt", "x\n")]);
    put(&project.0, ".consilium/checks.txt", "git grep -q three -- app.txt\n", "A check");
    let origin = temp("fixes-origin");
    git(&origin.0, &["init", "--quiet", "--bare", "-b", "main"]).unwrap();
    git(&project.0, &["remote", "add", "origin", &origin.0.to_string_lossy()]).unwrap();
    git(&project.0, &["push", "--quiet", "origin", "main"]).unwrap();
    let bench = temp_engine(r#"{"members":["claude"]}"#);
    let conv = bench.engine.store.create("A feature").unwrap().id;
    bench.engine.store.set_workspace(&conv, Some(&project.0.to_string_lossy())).unwrap();
    crate::features::set(&bench.engine.data, SWITCH, true).unwrap();
    crate::features::set(&bench.engine.data, PUSH, push).unwrap();
    git(&project.0, &["switch", "--quiet", "-c", "feature"]).unwrap();
    Setup { bench, project, origin, conv }
}

impl Setup {
    fn data(&self) -> &Path { &self.bench.engine.data }

    fn entry(&self) -> Entry {
        Entry {
            id: String::new(), title: String::new(), detail: String::new(), agent: "claude".into(), conversation: self.conv.clone(), found: now_ms(), since: 0,
            workspace: self.project.0.to_string_lossy().into_owned(), named: None, project: None, commit: None, may_edit: true, state: State::Open, said: String::new(), landed: None, changed: 0, next: 0,
        }
    }

    fn report(&self, title: &str, commit: Option<&str>) -> Entry { self.report_as(self.entry(), title, commit) }

    fn report_as(&self, new: Entry, title: &str, commit: Option<&str>) -> Entry {
        keep(self.data(), &new, Report { title: title.into(), detail: String::new(), commit: commit.map(str::to_owned), repo: None }).unwrap().unwrap()
    }

    /// One look, on a thread that may wait, as the watcher takes it.
    async fn look(&self) {
        let _ = FILE.change(self.data(), |list| { list.entries.iter_mut().for_each(|entry| entry.next = 0); Ok(()) });
        let engine = self.bench.engine.clone();
        tokio::task::spawn_blocking(move || step(&engine, false)).await.unwrap();
    }

    fn now(&self, id: &str) -> Entry { find(self.data(), id).unwrap() }
    fn main(&self) -> String { git(&self.origin.0, &["rev-parse", "main"]).unwrap() }
    fn on_origin(&self, file: &str) -> String { git(&self.origin.0, &["show", &format!("main:{file}")]).unwrap() }
}

#[test]
fn reports_are_read_strictly() {
    let block = |body: &str| format!("Done.\n```fix-found\n{body}\n```\n");
    let one = |body: &str| reports(&block(body)).remove(0);
    let found = one(r#"{"title":"  Upload   stops ","commit":"ABCDEF1234"}"#).unwrap();
    assert_eq!((found.title.as_str(), found.commit.as_deref()), ("Upload stops", Some("abcdef1234")));
    assert!(one(r#"{"title":"Open"}"#).unwrap().commit.is_none());
    for wrong in [r#"{"title":""}"#, r#"{"title":"x","commit":"main"}"#, r#"{"title":"x","commit":"--force"}"#, r#"{"title":"x","push":true}"#, "nothing"] {
        assert!(one(wrong).is_err(), "{wrong}");
    }
    assert!(reports("```fix-found\n{\"title\":\"cut off\"}").is_empty() && reports("nothing").is_empty());
    assert_eq!(reports(&format!("{}{}", block(r#"{"title":"a"}"#), block(r#"{"title":"b"}"#))).len(), 2);
}

/// Through a real turn: the reply puts it on the list and a note says so. The same again adds
/// nothing, and with the switch off nothing is kept.
#[tokio::test]
async fn a_reply_puts_a_fix_on_the_list_and_the_chat_is_told() {
    let bench = played(r#"{"members":["claude"]}"#, |_, _| "Built it.\n```fix-found\n{\"title\":\"Retries never stop\",\"detail\":\"The limit was not read.\"}\n```".into());
    let conv = bench.engine.store.create("Found").unwrap().id;
    let ask = |answers: usize| {
        bench.engine.send(&conv, "Go on", vec!["claude".into()], 1).unwrap();
        let (bench, conv) = (&bench, &conv);
        async move {
            bench.until(|events| events.iter().filter(|event| event.sender == "claude" && event.kind == "message").count() == answers).await;
            bench.idle(conv).await;
        }
    };
    ask(1).await;
    assert!(view(&bench.engine.data).entries.is_empty());
    crate::features::set(&bench.engine.data, SWITCH, true).unwrap();
    ask(2).await;
    ask(3).await;
    let list = view(&bench.engine.data).entries;
    assert_eq!((list.len(), list[0].title.as_str(), list[0].state), (1, "Retries never stop", State::Open));
    assert_eq!(bench.texts(&conv).iter().filter(|text| text.starts_with("Bugs/Fixes found: “Retries never stop”")).count(), 1);
    assert!(listed(&bench.engine.data).contains("Retries never stop"));
}

/// The point of it all: of an AI's branch only the fix goes to main, after main moved on, and the
/// unfinished work around it stays where it is. The person's own checkout is not touched.
#[tokio::test]
async fn only_the_fix_goes_to_the_newest_main() {
    let _turn = TURN.lock().await;
    let setup = setup(true);
    let at = &setup.project.0;
    put(at, "feature.txt", "half done\n", "Begin the feature");
    let fix = put(at, "app.txt", "ONE\ntwo\nthree\nfour\nfive\nsix\n", "Fix the first line");
    git(at, &["commit", "--quiet", "--amend", "--no-edit", "--author", "Ann <ann@example.com>"]).unwrap();
    let fix = git(at, &["rev-parse", "HEAD"]).unwrap_or(fix);
    let head = put(at, "feature.txt", "nearly done\n", "Go on");
    // Somebody else pushes meanwhile.
    let other = temp("fixes-other");
    git(&other.0, &["clone", "--quiet", &setup.origin.0.to_string_lossy(), "."]).unwrap();
    put(&other.0, "other.txt", "y\n", "Theirs");
    git(&other.0, &["push", "--quiet", "origin", "HEAD:main"]).unwrap();

    let id = setup.report("The first line was wrong", Some(&fix[..9])).id;
    setup.look().await;
    let done = setup.now(&id);
    assert_eq!(done.state, State::OnMain, "{}", done.said);
    assert_eq!(done.landed.as_deref(), Some(setup.main().as_str()));
    assert_eq!((setup.on_origin("app.txt").lines().next(), setup.on_origin("other.txt").as_str()), (Some("ONE"), "y"));
    assert_eq!(git(&setup.origin.0, &["show", "--no-patch", "--format=%an", "main"]).unwrap(), "Ann", "it stays the work of who made it");
    assert!(git(&setup.origin.0, &["show", "main:feature.txt"]).is_err(), "unfinished work stays on its branch");
    assert_eq!(git(at, &["rev-parse", "HEAD"]).unwrap(), head);
    assert_eq!(git(at, &["status", "--porcelain"]).unwrap(), "");
    assert_eq!(git(at, &["for-each-ref", "refs/consilium"]).unwrap(), "", "nothing is held once it is there");
    assert!(!night_copy::root(setup.data(), &format!("fix:{id}")).exists());
    assert!(setup.bench.texts(&setup.conv).iter().any(|text| text.contains("is on main now")));

    // The same patch under another id counts as there.
    let again = setup.report("The same, reported again", Some(&fix)).id;
    setup.look().await;
    assert_eq!((setup.now(&again).state, setup.now(&again).said.as_str()), (State::OnMain, "It is on main."));
}

/// When main has not moved, the commit itself goes, so the person's branch stays in step.
#[tokio::test]
async fn a_fix_right_on_top_of_main_keeps_its_id() {
    let _turn = TURN.lock().await;
    let setup = setup(true);
    let fix = put(&setup.project.0, "app.txt", "ONE\ntwo\nthree\n", "Fix");
    setup.report("A", Some(&fix));
    setup.look().await;
    assert_eq!(setup.main(), fix);
}

#[tokio::test]
async fn without_the_second_switch_it_is_kept_and_only_the_person_sends_it() {
    let _turn = TURN.lock().await;
    let setup = setup(false);
    let before = setup.main();
    let fix = put(&setup.project.0, "app.txt", "ONE\ntwo\nthree\n", "Fix");
    let id = setup.report("A", Some(&fix)).id;
    setup.look().await;
    assert_eq!((setup.now(&id).state, setup.main()), (State::Waiting, before));
    // The branch goes, and the fix does not go with it.
    git(&setup.project.0, &["switch", "--quiet", "main"]).unwrap();
    git(&setup.project.0, &["branch", "--quiet", "-D", "feature"]).unwrap();
    assert_eq!(git(&setup.project.0, &["rev-parse", &held(&id)]).unwrap(), fix);
    push_now(&setup.bench.engine, &id).unwrap();
    for _ in 0..3_000 {
        if setup.now(&id).state == State::OnMain { break; }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!((setup.now(&id).state, setup.main()), (State::OnMain, fix));
    while view(setup.data()).running.is_some() { tokio::time::sleep(Duration::from_millis(5)).await; }
}

/// Everything that must not go by itself stays on the list with its reason, and main stays as it is.
#[tokio::test]
async fn what_must_not_go_waits_for_the_person() {
    let _turn = TURN.lock().await;
    let setup = setup(true);
    let (at, before) = (&setup.project.0, setup.main());
    let branch = |name: &str| git(at, &["switch", "--quiet", "-c", name, "main"]).unwrap();
    let mut cases = Vec::new();
    branch("fails");
    cases.push((setup.entry(), put(at, "app.txt", "one\n", "Breaks the check"), "fails on the newest main"));
    branch("hooks");
    std::fs::create_dir_all(at.join(".github/workflows")).unwrap();
    cases.push((setup.entry(), put(at, ".github/workflows/ci.yml", "on: push\n", "Changes the checks"), "decides what is checked or run"));
    branch("secret");
    let secret = format!("key = \"ghp_{}\"\n", "A1b2".repeat(9));
    cases.push((setup.entry(), put(at, "key.txt", &secret, "Has a key"), "looks like a secret"));
    branch("stacked");
    put(at, "app.txt", "one\ntwo\nthree\nnew\n", "Other work");
    cases.push((setup.entry(), put(at, "app.txt", "one\ntwo\nthree\nnewer\n", "Builds on it"), "does not fit"));
    branch("old");
    let old = put(at, "other.txt", "old\n", "From before");
    cases.push((Entry { since: now_ms() + 60_000, ..setup.entry() }, old, "older than this conversation"));
    branch("reader");
    cases.push((Entry { may_edit: false, ..setup.entry() }, put(at, "other.txt", "z\n", "By a reader"), "may not change files"));
    for (new, commit, why) in cases {
        let id = setup.report_as(new, why, Some(&commit)).id;
        setup.look().await;
        let kept = setup.now(&id);
        assert_eq!(kept.state, State::NeedsYou, "{why}: {}", kept.said);
        assert!(kept.said.contains(why), "{why}: {}", kept.said);
        assert_eq!(setup.main(), before, "{why}");
        assert!(setup.bench.texts(&setup.conv).iter().any(|text| text.contains("did not go to main") && text.contains(why)), "{why}");
    }
    // A repaired fix under the same title takes the entry up again.
    branch("repaired");
    let commit = put(at, "app.txt", "ONE\ntwo\nthree\n", "Repaired");
    let id = setup.report("fails on the newest main", Some(&commit)).id;
    setup.look().await;
    assert_eq!(setup.now(&id).state, State::OnMain);
    assert_eq!(view(setup.data()).entries.len(), 6);
}

#[tokio::test]
async fn an_origin_out_of_reach_only_delays_it_and_a_refusal_is_said() {
    let _turn = TURN.lock().await;
    let setup = setup(true);
    let fix = put(&setup.project.0, "app.txt", "ONE\ntwo\nthree\n", "Fix");
    let id = setup.report("A", Some(&fix)).id;
    let away = setup.origin.0.with_extension("away");
    std::fs::rename(&setup.origin.0, &away).unwrap();
    setup.look().await;
    std::fs::rename(&away, &setup.origin.0).unwrap();
    assert_eq!(setup.now(&id).state, State::Waiting);
    assert!(setup.now(&id).said.contains("could not be read") && setup.now(&id).next > now_ms());
    // A main that takes no pushes.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let hook = setup.origin.0.join("hooks/pre-receive");
        std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
        std::fs::write(&hook, "#!/bin/sh\necho main is protected >&2\nexit 1\n").unwrap();
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
        setup.look().await;
        let kept = setup.now(&id);
        assert_eq!(kept.state, State::NeedsYou);
        assert!(kept.said.contains("main is protected"), "{}", kept.said);
        std::fs::remove_file(&hook).unwrap();
        dismiss(&setup.bench.engine, &id, true).unwrap();
        setup.look().await;
        assert_eq!(setup.now(&id).state, State::Dismissed);
        dismiss(&setup.bench.engine, &id, false).unwrap();
        setup.look().await;
        assert_eq!((setup.now(&id).state, setup.main()), (State::OnMain, fix));
    }
}

/// A folder an AI names is opened only when it is the project's, or the update source.
#[test]
fn a_named_folder_outside_the_project_is_left_alone() {
    let setup_ = project(&[("a.txt", "a\n")]);
    let elsewhere = project(&[("b.txt", "b\n")]);
    let data = temp("fixes-named");
    let entry = |named: &Path| Entry {
        id: "x".into(), title: "t".into(), detail: String::new(), agent: "claude".into(), conversation: "c".into(), found: 0, since: 0, workspace: setup_.0.to_string_lossy().into_owned(),
        named: Some(named.to_string_lossy().into_owned()), project: None, commit: None, may_edit: true, state: State::Waiting, said: String::new(), landed: None, changed: 0, next: 0,
    };
    assert_eq!(repo_of(&data.0, &entry(&setup_.0)).unwrap(), setup_.0);
    assert!(repo_of(&data.0, &entry(&elsewhere.0)).is_err());
    git(&elsewhere.0, &["remote", "add", "origin", "https://github.com/someone/consilium.git"]).unwrap();
    assert!(repo_of(&data.0, &entry(&elsewhere.0)).is_err(), "no update source was chosen");
    std::fs::write(data.0.join("update-source.json"), r#"{"repository":"someone/consilium"}"#).unwrap();
    assert_eq!(repo_of(&data.0, &entry(&elsewhere.0)).unwrap(), elsewhere.0);
    git(&elsewhere.0, &["remote", "set-url", "--push", "origin", "https://github.com/another/consilium.git"]).unwrap();
    assert!(repo_of(&data.0, &entry(&elsewhere.0)).is_err(), "it would be pushed elsewhere");
}

/// A full list makes room by what is settled and never by what is not.
#[test]
fn nothing_unsettled_is_ever_dropped() {
    let data = temp("fixes-full");
    let new = Entry {
        id: String::new(), title: String::new(), detail: String::new(), agent: "claude".into(), conversation: "c".into(), found: 0, since: 0, workspace: "/p".into(),
        named: None, project: None, commit: None, may_edit: true, state: State::Open, said: String::new(), landed: None, changed: 0, next: 0,
    };
    let report = |at: usize| Report { title: format!("Bug {at}"), detail: String::new(), commit: None, repo: None };
    FILE.change(&data.0, |list| { list.entries = (0..KEPT).map(|at| Entry { id: at.to_string(), title: format!("Bug {at}"), ..new.clone() }).collect(); Ok(()) }).unwrap();
    assert!(keep(&data.0, &new, report(KEPT)).unwrap_err().contains("full"));
    FILE.change(&data.0, |list| { list.entries[7].state = State::OnMain; Ok(()) }).unwrap();
    assert!(keep(&data.0, &new, report(KEPT)).unwrap().is_some());
    let list = FILE.read(&data.0).entries;
    assert!(list.len() == KEPT && list.iter().all(|entry| entry.id != "7"));
}
