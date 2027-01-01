use super::*;
use crate::restore::tests::{project, Folder};

struct Quiet;
impl crate::engine::Ui for Quiet {
    fn event(&self, _e: &Event) {}
    fn turn(&self, _t: crate::engine::TurnState) {}
    fn activity(&self, _a: &crate::engine::AgentActivity) {}
}

struct Bench {
    data: Folder,
    project: Folder,
    engine: Arc<Engine>,
    conv: String,
}

/// An engine whose rounds never run, so each AI message here is written by the test.
fn bench() -> Bench {
    let data = Folder(std::env::temp_dir().join(format!("consilium-mission-{}", uuid::Uuid::new_v4())));
    let engine = Arc::new(Engine::open(&data.0, Arc::new(Quiet), Box::new(|_| {})).unwrap());
    let project = project();
    // Checks of its own, so that a test never depends on what is installed.
    write(&project, ".consilium/checks.txt", "git diff --quiet HEAD -- old.txt\n");
    let conv = engine.store.create("Site").unwrap().id;
    engine.store.set_workspace(&conv, Some(&project.0.to_string_lossy())).unwrap();
    Bench { data, project, engine, conv }
}

fn write(project: &Folder, path: &str, text: &str) {
    let at = project.0.join(path);
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(at, text).unwrap();
}

fn read(project: &Folder, path: &str) -> Option<String> {
    std::fs::read_to_string(project.0.join(path)).ok().map(|text| text.replace("\r\n", "\n"))
}

impl Bench {
    /// A mission as `start_mission` leaves it, with no council to answer.
    fn start(&self, done_when: &[&str]) -> Mission {
        let id = uuid::Uuid::new_v4().to_string();
        // The folder as the conversation holds it: resolved, which on macOS and Windows reads
        // differently from the temporary folder's own name.
        let folder = self.engine.store.meta(&self.conv).unwrap().workspace.unwrap();
        let mission = Mission {
            before: restore::take(std::path::Path::new(&folder), &point_name(&id, "before")).unwrap(),
            id, goal: "Publish the site".into(), done_when: done_when.iter().map(|text| text.to_string()).collect(), state: State::Working,
            started: crate::store::now_ms(), started_seq: self.engine.store.last_seq(&self.conv), workspace: Some(folder), no_undo: None,
            reviewed: 0, tries: 0, ended: None, after: vec![], report: None, undone: None,
        };
        edit(&self.data.0, &self.conv, |all| { all.push(mission.clone()); Ok(()) }).unwrap();
        mission
    }
    fn say(&self, who: &str, text: &str) -> Event {
        self.engine.store.append(&self.conv, who, "message", vec![], text).unwrap()
    }
    /// An AI's command box, and the receipt Consilium writes when it has run.
    fn ran(&self, code: &str, exit: i32) {
        let asked = self.say("claude", &format!("```bash\n{code}\n```"));
        let status = if exit == 0 { "exit 0, succeeded".to_owned() } else { format!("exit {exit}, failed") };
        self.say("human", &format!("{}Claude's message ({status}, 0.1 s):\n```text\nok\n```\n{}", autocontinue::RAN, runcmd::reference(&asked.id, 0)));
    }
    async fn look(&self) -> Mission {
        let mission = active(&self.data.0, &self.conv).unwrap();
        self.engine.settle_claim(&self.conv, mission).await.unwrap();
        load(&self.data.0, &self.conv).unwrap().pop().unwrap()
    }
    fn last(&self) -> String {
        self.engine.store.load(&self.conv).unwrap().pop().unwrap().text
    }
}

#[test]
fn only_the_plain_line_claims_the_end() {
    assert!(claim("Nearly there.\nMISSION: publish the site").is_none());
    assert!(claim("Write this:\n```text\nMISSION: done\n```").is_none());
    assert_eq!(claim("All good.\nmission: Done.\nPROOF 2: file a.txt\nPROOF x: no").unwrap(), [(2, "file a.txt".to_string())]);
    assert_eq!((thousands(5), thousands(1_234_567)), ("5".into(), "1,234,567".into()));
}

#[tokio::test]
async fn done_counts_only_with_proofs_consilium_can_find_and_everything_can_be_put_back() {
    let mut bench = bench();
    bench.start(&["The page exists", "The tests pass", "It reads well"]);
    assert!(newest_claim(&active(&bench.data.0, &bench.conv).unwrap(), &bench.engine.store.load(&bench.conv).unwrap()).is_none());

    // The command failed last, the file is not there, and nothing is said of the third.
    bench.ran("npm test", 0);
    bench.ran("npm test", 1);
    bench.say("claude", "MISSION: done\nPROOF 1: file site/index.html\nPROOF 2: command npm test");
    let mission = bench.look().await;
    assert_eq!((mission.state, mission.tries), (State::Working, 1));
    let back = bench.last();
    assert!(back.starts_with(NOT_YET) && back.contains("there is no file site/index.html") && back.contains("`npm test` failed the last time")
        && back.contains("no proof was given"), "{back}");
    assert!(guidance(&bench.data.0, &bench.conv).contains("Goal: Publish the site"));
    let told = tried(&bench.data.0, &bench.conv, &bench.engine.store.load(&bench.conv).unwrap());
    assert!(told.contains("Failed here and not solved since: `npm test`"), "{told}");

    write(&bench.project, "site/index.html", "<h1>Hello</h1>\n");
    bench.ran("npm test", 0);
    bench.say("claude", "MISSION: done\nPROOF 1: file `site/index.html`\nPROOF 2: command `npm test`\nPROOF 3: I read it twice.");
    let mission = bench.look().await;
    let report = mission.report.clone().unwrap();
    assert_eq!(mission.state, State::Finished, "{report:?}");
    assert_eq!(report.conditions.iter().map(|c| c.proof.clone()).collect::<Vec<_>>(), [
        Proof::File { path: "site/index.html".into(), changed: true },
        Proof::Command { command: "npm test".into() },
        Proof::Stated { text: "I read it twice.".into() },
    ]);
    assert_eq!((report.files, report.added, report.commands, report.commands_failed), (1, 1, 3, 1));
    assert!(report.checks.contains("Auto-run is off"), "a check of the project never runs where commands need a click");
    let said = bench.last();
    assert!(said.starts_with(&format!("{REPORT}: finished")) && said.contains("not checked, the AI says: I read it twice."), "{said}");
    assert_eq!(guidance(&bench.data.0, &bench.conv), "", "an ended mission asks nothing more of anyone");

    let view = list(&bench.data.0, &bench.conv).unwrap().remove(0);
    assert!(view.can_undo);
    // The round that "sent it back" never ends here, so nothing may be undone under it…
    assert!(bench.engine.undo_mission(&bench.conv, &view.id).unwrap_err().contains("at work"));
    // …until Consilium is opened again.
    bench.engine = Arc::new(Engine::open(&bench.data.0, Arc::new(Quiet), Box::new(|_| {})).unwrap());
    let undone = bench.engine.undo_mission(&bench.conv, &view.id).unwrap();
    assert_eq!(undone.restored, ["site/index.html"]);
    assert_eq!(read(&bench.project, "site/index.html"), None);
    assert_eq!(read(&bench.project, "src/app.txt").as_deref(), Some("one\ntwo, not saved to Git\n"), "unsaved work from before it stays");
    assert!(bench.engine.undo_mission(&bench.conv, &view.id).is_err(), "once is enough");
}

#[tokio::test]
async fn a_failing_check_holds_the_end_back_and_three_looks_end_it_with_its_gaps() {
    let bench = bench();
    crate::auto_run::set(bench.engine.store.dir(), &bench.conv, true).unwrap();
    bench.start(&["The page exists"]);
    write(&bench.project, "page.txt", "x\n");
    write(&bench.project, "old.txt", "broken by the mission\n");
    for look in 1..=TRIES {
        bench.say("claude", "MISSION: done\nPROOF 1: file page.txt");
        let mission = bench.look().await;
        assert_eq!(mission.tries, look);
        assert_eq!(mission.state, if look < TRIES { State::Working } else { State::Gaps });
    }
    let report = load(&bench.data.0, &bench.conv).unwrap().pop().unwrap().report.unwrap();
    assert!(report.gaps.len() == 1 && report.gaps[0].contains("git diff --quiet HEAD -- old.txt"), "{:?}", report.gaps);
    assert!(bench.last().contains("Still missing:"));
}

#[tokio::test]
async fn the_person_can_stop_it_at_any_time_and_their_word_stands() {
    let bench = bench();
    let mission = bench.start(&["The page exists"]);
    write(&bench.project, "page.txt", "half\n");
    bench.say("claude", "MISSION: done\nPROOF 1: file page.txt");
    bench.engine.stop_mission(&bench.conv).await.unwrap();
    let stopped = load(&bench.data.0, &bench.conv).unwrap().pop().unwrap();
    assert_eq!((stopped.state, stopped.report.as_ref().unwrap().files), (State::Stopped, 1));
    // A look that was under way when they stopped it changes nothing any more.
    assert!(bench.engine.settle_claim(&bench.conv, mission).await.is_err());
    assert_eq!(load(&bench.data.0, &bench.conv).unwrap().pop().unwrap().state, State::Stopped);
    assert!(bench.engine.stop_mission(&bench.conv).await.is_err());
}

#[test]
fn a_mission_is_refused_where_it_could_not_be_kept_apart() {
    let bench = bench();
    assert!(bench.engine.start_mission(&bench.conv, "  ", &[], vec![]).is_err());
    bench.start(&["x"]);
    assert!(bench.engine.start_mission(&bench.conv, "Another", &[], vec![]).unwrap_err().contains("already has a mission"));
    let other = bench.engine.store.create("Other").unwrap().id;
    bench.engine.store.set_workspace(&other, Some(&bench.project.0.to_string_lossy())).unwrap();
    assert!(bench.engine.start_mission(&other, "Another", &[], vec![]).unwrap_err().contains("same project folder"));
    // Deleting the conversation takes its restore points out of the repository.
    let refs = || String::from_utf8(std::process::Command::new("git").arg("-C").arg(&bench.project.0).args(["for-each-ref", "refs/consilium"]).output().unwrap().stdout).unwrap();
    assert_eq!(refs().lines().count(), 1);
    forget(&bench.data.0, &bench.conv);
    assert_eq!(refs(), "");
}

#[test]
fn another_jobs_tasks_do_not_hold_this_one_up() {
    let bench = bench();
    bench.start(&["x"]);
    let events = [bench.say("claude", "TASK: add Write the page")];
    let task = |id: u32, title: &str, status: &str| serde_json::from_value::<tasks::Task>(serde_json::json!({ "id": id, "title": title, "status": status, "by": "claude", "updated": 0 })).unwrap();
    let board = tasks::Board { tasks: vec![task(1, "Write the page", "todo"), task(2, "Paint the shed", "todo"), task(3, "Write", "done")], ..Default::default() };
    assert_eq!(open_tasks(&board, &events, 0), ["#1 Write the page"]);
}

#[test]
fn a_command_cut_off_partway_is_to_be_looked_at_and_not_repeated() {
    let bench = bench();
    bench.start(&["x"]);
    let asked = bench.say("claude", "```bash\ngit push origin main\n```");
    bench.engine.store.append(&bench.conv, council::CONSILIUM, "system", vec![], &runcmd::unknown_outcome_note(&asked.id, 0)).unwrap();
    let told = tried(&bench.data.0, &bench.conv, &bench.engine.store.load(&bench.conv).unwrap());
    assert!(told.contains("outcome unknown: `git push origin main`. Look at what it already changed"), "{told}");
}

#[test]
fn every_conversation_hears_what_failed_until_it_works() {
    let bench = bench();
    let told = || tried(&bench.data.0, &bench.conv, &bench.engine.store.load(&bench.conv).unwrap());
    assert_eq!(told(), "");
    bench.ran("cargo build", 101);
    assert!(told().contains("TRIED HERE") && told().contains("`cargo build`"));
    bench.ran("cargo build", 0);
    assert_eq!(told(), "");
    bench.ran("npm run deploy", 1);
    for i in 0..LOOK_BACK { bench.say("claude", &format!("Step {i}")); }
    assert_eq!(told(), "", "what failed long ago is no longer news");
}

#[test]
fn a_checkpoint_needs_an_unfinished_original_in_the_same_project() {
    let b = bench();
    let second = b.engine.store.create("New work").unwrap().id;
    let folder = b.engine.store.meta(&b.conv).unwrap().workspace.unwrap();
    let original = b.start(&["The page exists"]);
    let offered = || for_handoff(&b.engine, &b.conv, &second);
    assert!(offered().is_err());
    b.engine.store.set_workspace(&second, Some(&folder)).unwrap();
    assert!(offered().unwrap().is_empty());
    for state in [State::Stopped, State::Gaps, State::Finished] {
        edit(&b.data.0, &b.conv, |all| { all[0].state = state; Ok(()) }).unwrap();
        let candidates = offered().unwrap();
        if state == State::Finished {
            assert!(candidates.is_empty());
        } else {
            assert_eq!(candidates.len(), 1);
            assert_eq!(candidates[0].id, original.id);
        }
    }
    edit(&b.data.0, &b.conv, |all| {
        all[0].state = State::Stopped;
        all[0].workspace = None;
        Ok(())
    }).unwrap();
    assert!(offered().unwrap().is_empty());
    b.engine.store.set_workspace(&b.conv, None).unwrap();
    assert!(offered().is_err());
}
