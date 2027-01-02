use super::*;
use crate::agents::{Agent, AgentReply};
use crate::council;
use crate::engine::{AgentActivity, TurnState, Ui};
use crate::restore::git;
use crate::restore::tests::{project, Folder};
use tokio_util::sync::CancellationToken;

/// Only how long a broken night is waited for. A whole one takes seconds here, and over a minute on
/// a busy Windows machine, where starting Git is slow.
const PATIENCE: Duration = Duration::from_secs(240);

struct Quiet;
impl Ui for Quiet {
    fn event(&self, _event: &Event) {}
    fn turn(&self, _turn: TurnState) {}
    fn activity(&self, _activity: &AgentActivity) {}
}

/// What an AI does when it is asked: who it is, what was said, and the folder it works in.
type Script = dyn Fn(&str, &[Event], &Path) -> String + Send + Sync;

struct Played {
    script: Arc<Script>,
    folder: PathBuf,
    /// The models on this computer, best first.
    locals: Vec<String>,
}

/// An answer that is the provider refusing because the allowance is used up.
const LIMIT: &str = "You have hit your usage limit";

impl council::Host for Played {
    fn ask(&self, agent: &'static Agent, _answer: u32, _rounds: u32, events: Vec<Event>, _cancel: CancellationToken) -> council::Reply {
        let text = (self.script)(agent.id, &events, &self.folder);
        if text == LIMIT { return Box::pin(async move { Err(text) }); }
        Box::pin(async move { Ok(council::CompletedReply::from(AgentReply { text, usage: None, model: None })) })
    }
    fn event(&self, _event: &Event) {}
    fn thinking(&self, _agents: Vec<String>, _round: u32) {}
    fn installed(&self, _agent: &'static Agent) -> bool { true }
    fn remember(&self, _agent: &'static Agent, _reply: &str) -> Option<String> { None }
    fn local_ai_priority(&self) -> Vec<String> { self.locals.clone() }
    fn power_on_local(&self, id: &str) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send>> {
        crate::localpower::test_power(id, true);
        Box::pin(async { Ok(()) })
    }
}

struct Bench {
    data: Folder,
    project: Folder,
    engine: Arc<Engine>,
    home: String,
}

fn commands_allowed() -> Settings {
    Settings { commands: true, ..Settings::default() }
}

fn bench(script: impl Fn(&str, &[Event], &Path) -> String + Send + Sync + 'static) -> Bench {
    bench_of(r#"{"members":["claude","gpt"]}"#, script)
}

/// A council that also has a model on this computer, ranked to take over.
fn bench_with_local(local: &str, script: impl Fn(&str, &[Event], &Path) -> String + Send + Sync + 'static) -> Bench {
    crate::customai::test_member(crate::customai::CustomAi {
        id: local.into(), name: local.into(), base_url: "http://127.0.0.1:18080/v1".into(), model: "test".into(), local: true, host: None, launcher: None,
    });
    crate::localpower::test_power(local, true);
    bench_of(&format!(r#"{{"members":["{local}","claude","gpt"],"local_ai_favorite":"{local}"}}"#), script)
}

fn bench_of(council: &str, script: impl Fn(&str, &[Event], &Path) -> String + Send + Sync + 'static) -> Bench {
    let data = Folder(std::env::temp_dir().join(format!("consilium-shift-{}", uuid::Uuid::new_v4())));
    std::fs::create_dir_all(&data.0).unwrap();
    std::fs::write(data.0.join("council.json"), council).unwrap();
    let project = project();
    std::fs::create_dir_all(project.0.join(".consilium")).unwrap();
    // A check of its own, so that a test never depends on what is installed.
    std::fs::write(project.0.join(".consilium/checks.txt"), "git --version\n").unwrap();
    git(&project.0, &["add", "--all"]).unwrap();
    git(&project.0, &["commit", "--quiet", "-m", "Ready for the night"]).unwrap();
    let engine = open(&data, Arc::new(script));
    let home = engine.store.create("Site").unwrap().id;
    engine.store.set_workspace(&home, Some(&project.0.to_string_lossy())).unwrap();
    engine.night_settings(&home, commands_allowed(), 0).unwrap();
    Bench { data, project, engine, home }
}

fn open(data: &Folder, script: Arc<Script>) -> Arc<Engine> {
    Arc::new(Engine::open(&data.0, Arc::new(Quiet), Box::new(|task| { tokio::spawn(task); })).unwrap().with_host(Box::new(move |engine, pending| {
        let folder = engine.store.meta(&pending.conversation).ok().and_then(|meta| meta.workspace).map(PathBuf::from).unwrap_or_default();
        Arc::new(Played { script: script.clone(), folder, locals: engine.config.get().local_ai_priority() })
    })))
}

impl Bench {
    fn add(&self, title: &str) -> String {
        self.engine.night_add(&self.home, title, "", vec!["The page exists".into()], None).unwrap();
        self.jobs().last().unwrap().id.clone()
    }
    fn begin(&self) { self.engine.night_begin(None, now_ms()).unwrap(); }
    fn jobs(&self) -> Vec<Job> { load(&self.data.0).unwrap().jobs }
    fn shift(&self) -> Shift { load(&self.data.0).unwrap().shift.unwrap() }
    fn last_note(&self) -> String { self.engine.store.load(&self.home).unwrap().last().unwrap().text.clone() }
    /// Lets the night go on until `done`, doing what the engine does by itself after each turn.
    async fn until(&self, what: &str, done: impl Fn(&Bench) -> bool) {
        let started = std::time::Instant::now();
        while !done(self) {
            assert!(started.elapsed() < PATIENCE, "never happened: {what}\n{:#?}\n{:#?}\n{}", self.jobs(), self.shift(),
                self.jobs().iter().filter_map(|job| job.conversation.as_deref()).flat_map(|id| self.engine.store.load(id).unwrap()).map(|event| format!("{} {}: {}\n", event.sender, event.kind, short(&event.text, 200))).collect::<String>());
            self.engine.night_step(now_ms()).unwrap();
            for job in self.jobs() {
                if let Some(conversation) = job.conversation.filter(|_| job.state.at_work()) { self.engine.auto_continue(&conversation); }
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    }
    async fn to_the_end(&self) { self.until("the end of the shift", |bench| bench.shift().ended.is_some()).await; }

    /// Other tests in this process may briefly have a command running.
    async fn idle_look(&self, at: u64) -> String {
        let started = std::time::Instant::now();
        loop {
            let said = crate::idle_maintenance::look(&self.engine, at).unwrap();
            if said != "A command is running." { return said; }
            assert!(started.elapsed() < PATIENCE, "another command never finished");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Give the real installer discovery code a local build of the same version.
    /// Only the build number distinguishes a waiting update from a leftover stage.
    fn stage_build(&self, newer: bool) {
        let data = &self.data.0;
        let mut build = crate::build_id::Build::this();
        build.number += u64::from(newer);
        build.commit = "abcdef123456".into();
        #[cfg(target_os = "macos")]
        {
            let contents = crate::update::staged_app(data).join("Contents");
            std::fs::create_dir_all(&contents).unwrap();
            let plist = format!("<key>CFBundleShortVersionString</key><string>{}</string>", build.version);
            std::fs::write(contents.join("Info.plist"), plist).unwrap();
        }
        #[cfg(not(target_os = "macos"))]
        {
            let next = crate::update::staged_dir(data);
            std::fs::create_dir_all(&next).unwrap();
            std::fs::write(next.join("VERSION"), &build.version).unwrap();
        }
        std::fs::write(crate::update::build_stamp(data), serde_json::to_vec(&build).unwrap()).unwrap();
        assert_eq!(crate::update::staged_build(data), Some(build));
        assert_eq!(crate::update::staged(data).is_some(), newer);
    }
}

fn asked_to_review(events: &[Event]) -> bool {
    events.iter().rev().find(|event| event.sender == council::CONSILIUM || event.sender == "human").is_some_and(|event| event.text.starts_with(REVIEW))
}

const DONE: &str = "MISSION: done\nPROOF 1: file page.html";

/// Makes the page and says so; the other AI approves.
fn good(who: &str, events: &[Event], folder: &Path) -> String {
    if asked_to_review(events) {
        return "I read the change.\nREVIEW: pass".into();
    }
    if who != "claude" { return "PASS".into(); }
    std::fs::write(folder.join("page.html"), format!("<h1>{}</h1>\n", events[0].text.lines().next().unwrap())).unwrap();
    format!("Made it.\nLESSON: Pages live beside the readme.\n{DONE}")
}

#[tokio::test]
async fn jobs_are_done_apart_checked_reviewed_and_kept_as_branches() {
    let heard = Arc::new(Mutex::new(Vec::new()));
    let hear = heard.clone();
    let bench = bench(move |who, events, folder| { hear.lock().unwrap().push(events[0].text.clone()); good(who, events, folder) });
    let (first, second) = (bench.add("Make a page"), bench.add("Make another"));
    let before = git(&bench.project.0, &["rev-parse", "HEAD"]).unwrap();
    bench.begin();
    bench.to_the_end().await;

    let jobs = bench.jobs();
    for (job, id) in jobs.iter().zip([&first, &second]) {
        assert_eq!((&job.id, job.state, job.files, job.tries), (id, State::Ready, 1, 0), "{job:#?}");
        assert_eq!(job.review, Some(Review { by: "gpt".into(), passed: true, said: String::new() }), "not by the AI that made it");
        assert!(job.checks.as_deref().unwrap().contains("`git --version` passed"), "{job:#?}");
        assert!(git(&bench.project.0, &["show", &format!("{}:page.html", night_copy::branch(id))]).is_ok());
        let conversation = job.conversation.as_deref().unwrap();
        assert!(!auto_run::is_on(bench.engine.store.dir(), conversation), "the yes to commands ends with the job");
        assert!(bench.engine.store.meta(conversation).unwrap().title.starts_with(TITLE_START));
    }
    assert_eq!(git(&bench.project.0, &["rev-parse", "HEAD"]).unwrap(), before);
    assert!(!bench.project.0.join("page.html").exists(), "the person's files are as they were");
    assert_eq!(std::fs::read_dir(bench.data.0.join("night")).unwrap().count(), 0, "no copies are left");
    let shift = bench.shift();
    assert_eq!((shift.done, shift.set_aside, shift.why.as_deref()), (2, 0, Some("There was nothing left to do.")));
    let note = bench.last_note();
    assert!(note.starts_with("Night shift report: 2 done, 0 set aside.") && note.contains("**Ready for you to merge**\n- Make a page (1 file,") && note.contains("Nothing was pushed"), "{note}");
    // What the first job learned reached the second, and only it.
    assert_eq!(lessons(&bench.data.0).iter().map(|lesson| lesson.text.as_str()).collect::<Vec<_>>(), ["Pages live beside the readme."]);
    let heard = heard.lock().unwrap();
    assert!(!heard[0].contains("Pages live") && heard.last().unwrap().contains("Pages live beside the readme."), "{heard:#?}");

    let seen = bench.engine.night_changes(&first).unwrap();
    assert!(!seen.cut && seen.patch.contains("+++ b/page.html") && seen.patch.contains("+<h1>MISSION: Make a page</h1>"), "{}", seen.patch);
    bench.engine.night_job(&first, "merge").unwrap();
    assert!(bench.project.0.join("page.html").exists());
    assert_eq!(bench.jobs()[0].state, State::Merged);
    assert!(bench.engine.night_job(&second, "merge").unwrap_err().contains("nothing was changed"), "both made the same file");
    bench.engine.night_job(&second, "remove").unwrap();
    assert!(git(&bench.project.0, &["rev-parse", "--verify", &night_copy::branch(&second)]).is_err());
}

#[tokio::test]
async fn resetting_a_branch_to_its_base_does_not_mark_the_job_merged() {
    let bench = bench(good);
    let id = bench.add("Make a page");
    bench.begin();
    bench.to_the_end().await;
    let job = bench.jobs().remove(0);
    assert_eq!(job.state, State::Ready);
    let commit = job.commit.unwrap();
    let project = &bench.project.0;
    let branch = night_copy::branch(&id);
    git(project, &["branch", "-f", &branch, "HEAD"]).unwrap();
    assert_eq!(bench.engine.night_view(None).unwrap().jobs[0].state, State::Ready);
    assert_eq!(bench.jobs()[0].state, State::Ready);
    assert!(bench.engine.night_changes(&id).unwrap_err().contains("has changed"));

    git(project, &["merge", "--quiet", "--ff-only", &commit]).unwrap();
    git(project, &["branch", "-D", &branch]).unwrap();
    edit_job(&bench.data.0, &id, |job| job.commit = None).unwrap();
    assert_eq!(bench.engine.night_view(None).unwrap().jobs[0].state, State::Ready);
    edit_job(&bench.data.0, &id, |job| job.commit = Some(commit)).unwrap();
    assert_eq!(bench.engine.night_view(None).unwrap().jobs[0].state, State::Merged);
    assert_eq!(bench.jobs()[0].state, State::Merged);
}

#[tokio::test]
async fn what_the_review_finds_is_fixed_before_it_counts() {
    let bench = bench(|who, events, folder| {
        let text = |events: &[Event]| std::fs::read_to_string(folder.join("page.html")).unwrap_or_default() + &events.iter().map(|event| event.text.as_str()).collect::<String>();
        if asked_to_review(events) {
            // A reviewer that also touches the files: that must not be kept.
            std::fs::write(folder.join("stray.txt"), "x").unwrap();
            return if text(events).contains("<title>") { "REVIEW: pass".into() } else { "REVIEW: fix\n- page.html has no title".into() };
        }
        if who != "claude" { return "PASS".into(); }
        let told = events.iter().any(|event| event.text.contains("tried before") && event.text.contains("has no title"));
        std::fs::write(folder.join("page.html"), if told { "<title>Bread</title>\n" } else { "<h1>Bread</h1>\n" }).unwrap();
        DONE.into()
    });
    let id = bench.add("Make a page");
    bench.begin();
    bench.to_the_end().await;
    let job = bench.jobs().remove(0);
    assert_eq!((job.state, job.tries), (State::Ready, 1), "{job:#?}");
    let branch = night_copy::branch(&id);
    assert!(git(&bench.project.0, &["show", &format!("{branch}:page.html")]).unwrap().contains("<title>"));
    assert!(git(&bench.project.0, &["show", &format!("{branch}:stray.txt")]).is_err(), "only what was checked is kept");
    assert!(lessons(&bench.data.0)[0].text.contains("has no title"), "{:?}", lessons(&bench.data.0));
}

#[tokio::test]
async fn jobs_that_cannot_be_done_are_set_aside_and_three_in_a_row_end_the_night() {
    let bench = bench(|_, _, _| "MISSION: done\nPROOF 1: file nowhere.html".into());
    for title in ["One", "Two", "Three", "Four"] { bench.add(title); }
    bench.begin();
    bench.to_the_end().await;
    let jobs = bench.jobs();
    assert_eq!(jobs.iter().map(|job| job.state).collect::<Vec<_>>(), [State::SetAside, State::SetAside, State::SetAside, State::Waiting]);
    assert!(jobs[0].tries == TRIES && jobs[0].why.as_deref().unwrap().contains("nowhere.html"), "{:#?}", jobs[0]);
    assert!(bench.shift().why.unwrap().contains("in a row"));
    assert!(git(&bench.project.0, &["branch", "--list", "consilium/*"]).unwrap().is_empty());
    assert!(bench.engine.night_changes(&jobs[3].id).unwrap_err().contains("Nothing has been changed"));
    // It can be put back on the list, from the start.
    bench.engine.night_job(&jobs[0].id, "retry").unwrap();
    let again = bench.jobs().remove(0);
    assert_eq!((again.state, again.tries, again.copy), (State::Waiting, 0, None));
}

#[tokio::test]
async fn stop_ends_the_night_and_the_job_goes_on_where_it_was() {
    let bench = bench(|who, events, folder| {
        if asked_to_review(events) { return "REVIEW: pass".into(); }
        if who != "claude" { return "PASS".into(); }
        if !events.iter().any(|event| event.text.contains("goes on with this job")) {
            std::fs::write(folder.join("half.txt"), "half\n").unwrap();
            return "Half of it is there.".into();
        }
        assert!(folder.join("half.txt").exists(), "the same copy");
        std::fs::write(folder.join("page.html"), "whole\n").unwrap();
        DONE.into()
    });
    bench.add("Make a page");
    bench.begin();
    bench.engine.night_step(now_ms()).unwrap();
    let conversation = bench.jobs()[0].conversation.clone().unwrap();
    let copy = PathBuf::from(bench.jobs()[0].copy.clone().unwrap());
    let started = std::time::Instant::now();
    while !copy.join("half.txt").exists() || bench.engine.busy(&conversation) {
        assert!(started.elapsed() < PATIENCE);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    bench.engine.stop_by_person(&conversation).unwrap();
    bench.engine.night_step(now_ms()).unwrap();
    assert_eq!((bench.shift().why.as_deref(), bench.jobs()[0].state, bench.jobs()[0].tries), (Some("You pressed Stop."), State::Waiting, 0));
    bench.engine.night_step(now_ms()).unwrap();
    assert_eq!(bench.jobs()[0].state, State::Waiting, "nothing starts after Stop");
    assert!(bench.engine.held(&conversation));

    bench.begin();
    bench.to_the_end().await;
    let job = bench.jobs().remove(0);
    assert_eq!((job.state, job.files, job.conversation), (State::Ready, 2, Some(conversation)), "nothing was done twice");
}

#[tokio::test]
async fn stop_all_anywhere_ends_the_night() {
    let bench = bench(good);
    bench.add("Make a page");
    bench.begin();
    held::hold(bench.engine.store.dir(), &bench.home, true).unwrap();
    bench.engine.night_step(now_ms()).unwrap();
    assert_eq!((bench.shift().why.as_deref(), bench.jobs()[0].conversation.is_none()), (Some("You pressed Stop all."), true));
}

#[tokio::test]
async fn it_merges_by_itself_only_where_allowed_and_only_what_was_checked() {
    let bench = bench(good);
    bench.engine.night_settings(&bench.home, Settings { finish: Finish::Merge, ..commands_allowed() }, 0).unwrap();
    bench.add("Make a page");
    bench.begin();
    bench.to_the_end().await;
    assert_eq!(bench.jobs()[0].state, State::Merged, "{:#?}", bench.jobs()[0]);
    assert!(bench.project.0.join("page.html").exists());

    // The person commits while the next job is at work: it is kept for them.
    // An AI switched off in the person's chat has no part in the night either, not even as reviewer.
    crate::switched::set(bench.engine.store.dir(), &bench.home, "gpt", false).unwrap();
    bench.add("Make another");
    bench.begin();
    bench.until("the job at work", |bench| bench.jobs()[1].state.at_work()).await;
    std::fs::write(bench.project.0.join("day.txt"), "day\n").unwrap();
    git(&bench.project.0, &["add", "--all"]).unwrap();
    git(&bench.project.0, &["commit", "--quiet", "-m", "Day"]).unwrap();
    bench.to_the_end().await;
    let job = bench.jobs().remove(1);
    assert!(job.state == State::Ready && job.review.is_none() && job.why.as_deref() == Some("No second AI reviewed it."), "{job:#?}");
    assert!(night_copy::merge(&bench.project.0, &job.id, &job.title, job.base.as_deref()).unwrap_err().contains("moved on"));
}

#[tokio::test]
async fn the_projects_list_is_worked_through_once_and_then_one_idea_is_looked_for() {
    let bench = bench(|who, events, folder| {
        if asked_to_review(events) || who != "claude" { return if who == "claude" { "PASS".into() } else { "REVIEW: pass".into() }; }
        let name = events[0].text.lines().next().unwrap().len();
        std::fs::write(folder.join(format!("made-{name}.txt")), "x\n").unwrap();
        let proofs = (1..=6).map(|n| format!("PROOF {n}: file made-{name}.txt")).collect::<Vec<_>>().join("\n");
        format!("MISSION: done\n{proofs}")
    });
    std::fs::write(bench.project.0.join("TODO.md"), "- [ ] Rename the button\n- [ ] Ask about the name (owner decision)\n").unwrap();
    bench.engine.night_settings(&bench.home, Settings { from_list: true, look: true, ..commands_allowed() }, 0).unwrap();
    assert_eq!(bench.engine.night_items(&bench.home).unwrap().len(), 2);
    bench.begin();
    bench.to_the_end().await;
    let jobs = bench.jobs();
    assert_eq!(jobs.iter().map(|job| (job.source, job.state)).collect::<Vec<_>>(), [(Source::List, State::Ready), (Source::Look, State::Ready)], "{jobs:#?}");
    assert_eq!((jobs[0].title.as_str(), jobs[0].list_file.as_deref()), ("Rename the button", Some("TODO.md")));
    assert_eq!(bench.engine.night_items(&bench.home).unwrap().len(), 1, "an entry taken is not offered again");
    // The next night does not repeat it, although the list still has it.
    bench.engine.night_settings(&bench.home, Settings { from_list: true, ..commands_allowed() }, 0).unwrap();
    bench.begin();
    bench.to_the_end().await;
    assert_eq!(bench.jobs().len(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn jobs_side_by_side_know_what_the_others_changed() {
    let told = Arc::new(Mutex::new(Vec::new()));
    let hold = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let (seen, wait) = (told.clone(), hold.clone());
    let bench = bench(move |who, events, folder| {
        let goal = events.iter().find(|event| event.text.contains("MISSION: ")).map(|event| event.text.clone()).unwrap_or_default();
        if goal.contains("MISSION: Second") {
            seen.lock().unwrap().push(goal);
            std::fs::write(folder.join("page.html"), "<h1>Second</h1>\n").unwrap();
        } else {
            std::fs::write(folder.join("page.html"), "<h1>First</h1>\n").unwrap();
            // At work for as long as the second one needs to begin.
            let since = std::time::Instant::now();
            while wait.load(std::sync::atomic::Ordering::SeqCst) && since.elapsed() < PATIENCE { std::thread::sleep(Duration::from_millis(10)); }
        }
        if asked_to_review(events) { return "Looks right.\nREVIEW: pass".into(); }
        good(who, events, folder)
    });
    bench.engine.night_settings(&bench.home, Settings { abreast: 9, ..commands_allowed() }, 0).unwrap();
    assert_eq!(load(&bench.data.0).unwrap().settings.abreast, ABREAST, "never more than the limit");
    bench.engine.night_settings(&bench.home, Settings { abreast: 2, ..commands_allowed() }, 0).unwrap();
    let (first, second, third) = (bench.add("First"), bench.add("Second"), bench.add("Third"));
    bench.begin();
    let state = |bench: &Bench, id: &str| bench.jobs().into_iter().find(|job| job.id == id).unwrap().state;
    bench.until("two at work", |bench| state(bench, &first).at_work() && state(bench, &second) != State::Waiting).await;
    assert_eq!(state(&bench, &third), State::Waiting, "two at a time");
    let copies: Vec<_> = bench.jobs().iter().filter_map(|job| job.copy.clone()).collect();
    assert!(copies.len() == 2 && copies[0] != copies[1]);
    bench.until("the second is told", |_| !told.lock().unwrap().is_empty()).await;
    let goal = told.lock().unwrap()[0].clone();
    assert!(goal.contains("Leave their files alone") && goal.contains("- “First”: "), "{goal}");
    hold.store(false, std::sync::atomic::Ordering::SeqCst);
    bench.to_the_end().await;

    // Both changed page.html all the same, and the person is told before merging.
    let view = bench.engine.night_view(None).unwrap();
    assert_eq!((state(&bench, &first), state(&bench, &second)), (State::Ready, State::Ready), "{:?}", view.jobs);
    assert!(view.overlaps[&first].contains(&Overlap { title: "Second".into(), files: vec!["page.html".into()] }), "{:?}", view.overlaps);
    assert!(bench.last_note().contains("Changes the same files as “Second” (page.html)"), "{}", bench.last_note());
    // Merging both by hand is stopped at the conflict, and leaves the project whole.
    bench.engine.night_job(&first, "merge").unwrap();
    assert!(bench.engine.night_job(&second, "merge").is_err());
    // Git on Windows writes its own line endings when it merges.
    assert_eq!(std::fs::read_to_string(bench.project.0.join("page.html")).unwrap().trim_end(), "<h1>MISSION: First</h1>");
    assert_eq!(state(&bench, &second), State::Ready);
}

#[test]
fn the_list_every_job_brings_up_to_date_is_no_overlap() {
    let job = |title: &str, names: &[&str]| {
        let mut job = new_job("/p", title, "", vec![], Source::List);
        (job.state, job.list_file, job.names) = (State::Ready, Some("TODO.md".into()), names.iter().map(|name| name.to_string()).collect());
        job
    };
    let jobs = [job("a", &["TODO.md", "a.rs"]), job("b", &["TODO.md", "b.rs"]), job("c", &["TODO.md", "b.rs", "a.rs"])];
    assert_eq!(overlaps(&jobs[0], &jobs), [Overlap { title: "c".into(), files: vec!["a.rs".into()] }]);
    let mut next = job("d", &[]);
    next.state = State::Waiting;
    let text = taken(&next, &jobs);
    assert!(text.contains("- “b”: b.rs") && !text.contains("TODO.md"), "{text}");
    assert_eq!(taken(&next, &[]), "");
}

#[tokio::test]
async fn limits_silence_and_going_in_circles_end_a_try() {
    let bench = bench(|_, _, _| "Thinking about it.".into());
    bench.engine.night_settings(&bench.home, Settings { minutes: 10, ..commands_allowed() }, 0).unwrap();
    let id = bench.add("Make a page");
    bench.begin();
    bench.engine.night_step(now_ms()).unwrap();
    let conversation = bench.jobs()[0].conversation.clone().unwrap();
    let idle = || async { while bench.engine.busy(&conversation) { tokio::time::sleep(Duration::from_millis(20)).await; } };
    idle().await;
    // Nobody says anything for a while: somebody is asked to go on.
    bench.engine.night_step(now_ms() + QUIET + 1000).unwrap();
    assert_eq!(bench.jobs()[0].nudges, 1);
    assert!(bench.engine.store.load(&conversation).unwrap().iter().any(|event| event.text.contains("nobody is working on it")));
    idle().await;
    bench.engine.night_step(now_ms() + 11 * MINUTE).unwrap();
    let job = bench.jobs().remove(0);
    assert!(job.state == State::Waiting && job.tries == 1 && job.why.as_deref().unwrap().contains("longer than the 10 minutes"), "{job:#?}");
    assert!(mission::active(&bench.data.0, &conversation).is_none(), "its mission is over, so the next try starts one that knows why");

    // The same files a third time.
    bench.engine.night_step(now_ms()).unwrap();
    idle().await;
    let copy = PathBuf::from(bench.jobs()[0].copy.clone().unwrap());
    for text in ["a", "b", "a", "b", "a"] {
        std::fs::write(copy.join("back-and-forth.txt"), text).unwrap();
        bench.engine.night_step(now_ms()).unwrap();
    }
    let job = bench.jobs().remove(0);
    assert!(job.id == id && job.state == State::SetAside && job.why.as_deref().unwrap().contains("undoing each other"), "{job:#?}");
}

#[tokio::test]
async fn the_persons_own_work_goes_first_and_tokens_are_counted() {
    let bench = bench(good);
    bench.add("Make a page");
    bench.begin();
    let lock = bench.engine.store.try_turn_lock(&bench.home).unwrap();
    bench.engine.night_step(now_ms()).unwrap();
    assert!(bench.jobs()[0].conversation.is_none());
    assert!(bench.engine.night_view(None).unwrap().waiting_for.unwrap().contains("Site"));
    drop(lock);
    edit(&bench.data.0, |all| { all.shift.as_mut().unwrap().tokens = all.settings.tokens; Ok(()) }).unwrap();
    bench.engine.night_step(now_ms()).unwrap();
    assert!(bench.shift().why.unwrap().contains("tokens"));
}

#[tokio::test]
async fn a_restart_in_the_middle_goes_on() {
    let first = bench(|_, _, _| "Still at it.".into());
    first.add("Make a page");
    first.begin();
    // Closed after the conversation was made and before its mission began.
    let (copy, base) = night_copy::make(&first.data.0, &first.project.0, &first.jobs()[0].id).unwrap();
    let conversation = first.engine.store.create("Night shift: Make a page").unwrap().id;
    first.engine.store.set_workspace(&conversation, Some(&copy.to_string_lossy())).unwrap();
    edit(&first.data.0, |all| {
        let job = &mut all.jobs[0];
        (job.state, job.conversation, job.copy, job.base, job.started) = (State::Working, Some(conversation.clone()), Some(copy.to_string_lossy().into_owned()), Some(base), Some(now_ms()));
        Ok(())
    }).unwrap();
    let Bench { data, project, engine, home } = first;
    drop(engine);
    let again = Bench { engine: open(&data, Arc::new(good)), data, project, home };
    again.to_the_end().await;
    assert_eq!((again.jobs()[0].state, again.jobs()[0].conversation.as_ref()), (State::Ready, Some(&conversation)));
}

#[tokio::test]
async fn nothing_starts_without_the_persons_yes_or_twice_a_night() {
    let bench = bench(good);
    bench.engine.night_settings(&bench.home, Settings::default(), 0).unwrap();
    assert!(bench.engine.night_begin(None, now_ms()).unwrap_err().contains("Allow commands"));
    assert!(bench.engine.night_settings(&bench.home, Settings { on: true, ..Settings::default() }, 0).is_err());
    // On all day, with nothing to do: it looks once, and not again until the next one.
    let now = now_ms();
    // Keep the one-minute check in this shift even across UTC midnight.
    let start = ((now / MINUTE) % (24 * 60)) as u32;
    let always = Settings { on: true, from: start, until: start, ..commands_allowed() };
    bench.engine.night_settings(&bench.home, always, 0).unwrap();
    bench.engine.night_step(now).unwrap();
    bench.engine.night_step(now).unwrap();
    let first = bench.shift();
    assert!(first.ended.is_some());
    bench.engine.night_step(now + MINUTE).unwrap();
    assert_eq!(bench.shift(), first);
    bench.engine.night_step(now + 24 * 60 * MINUTE).unwrap();
    assert_ne!(bench.shift().started, first.started);
    // A conversation without a Git project has none, and neither has a job's own.
    let plain = bench.engine.store.create("Plain").unwrap().id;
    assert!(bench.engine.night_add(&plain, "x", "", vec![], None).unwrap_err().contains("project folder"));
}

#[tokio::test]
async fn a_question_waits_for_the_person_without_commands_running_on() {
    // Installing is never run unasked, whoever asks for it.
    let bench = bench(|who, _, _| if who == "claude" { format!("```{}\nnpm install left-pad\n```", if cfg!(windows) { "powershell" } else { "bash" }) } else { "PASS".into() });
    bench.add("Make a page");
    bench.begin();
    bench.until("the question", |bench| bench.jobs()[0].state == State::NeedsYou).await;
    let conversation = bench.jobs()[0].conversation.clone().unwrap();
    bench.to_the_end().await;
    assert_eq!(bench.jobs()[0].state, State::NeedsYou);
    assert!(!auto_run::is_on(bench.engine.store.dir(), &conversation), "the yes was for the shift");
    assert!(bench.last_note().contains("**Waiting for your answer**\n- Make a page"), "{}", bench.last_note());
}

#[test]
fn a_list_that_cannot_be_read_never_loosens_the_rule() {
    let data = Folder(std::env::temp_dir().join(format!("consilium-shift-{}", uuid::Uuid::new_v4())));
    std::fs::create_dir_all(&data.0).unwrap();
    assert!(!is_job(&data.0, "a"), "nobody set a shift up");
    std::fs::write(data.0.join(FILE), "{ broken").unwrap();
    assert!(is_job(&data.0, "a"));
}

#[test]
fn a_night_runs_past_midnight_in_the_persons_time() {
    let settings = Settings { from: 22 * 60, until: 7 * 60, ..Settings::default() };
    let at = |day: u64, hour: u64, minute: u64| (day * 24 * 60 + hour * 60 + minute) * MINUTE;
    assert_eq!(night(&settings, 0, at(10, 21, 59)), None);
    assert_eq!(night(&settings, 0, at(10, 22, 0)), Some((at(10, 22, 0), at(11, 7, 0))));
    assert_eq!(night(&settings, 0, at(11, 6, 59)), Some((at(10, 22, 0), at(11, 7, 0))));
    assert_eq!(night(&settings, 0, at(11, 7, 0)), None);
    // Five hours behind UTC: ten in the evening is three at night there.
    assert_eq!(night(&settings, -300, at(11, 3, 0)), Some((at(11, 3, 0), at(11, 12, 0))));
    let day = Settings { from: 9 * 60, until: 17 * 60, ..Settings::default() };
    assert_eq!(night(&day, 0, at(10, 12, 0)), Some((at(10, 9, 0), at(10, 17, 0))));
    assert_eq!(night(&day, 0, at(10, 8, 0)), None);
}

#[test]
fn a_verdict_is_read_only_where_one_is_given() {
    assert_eq!(verdict("Fine.\nREVIEW: pass"), Some((true, String::new())));
    assert_eq!(verdict("**REVIEW: fix**\n- a.rs: off by one"), Some((false, "- a.rs: off by one".into())));
    assert_eq!(verdict("REVIEW: fix, the test is empty"), Some((false, "the test is empty".into())));
    assert_eq!(verdict("```\nREVIEW: pass\n```"), None, "a quoted example");
    assert_eq!((verdict("REVIEW: pass or fix"), verdict("REVIEW: pass/fix")), (None, None), "the question repeated");
    assert_eq!(verdict("I will review it."), None);
}

#[tokio::test]
async fn a_local_ai_goes_on_with_the_job_when_the_cloud_ais_run_out() {
    let bench = bench_with_local("nightlocal", |who, events, folder| {
        if asked_to_review(events) { return "REVIEW: pass".into(); }
        match who {
            // It gets half way, and its allowance ends with the next answer.
            "claude" if !folder.join("half.txt").exists() => { std::fs::write(folder.join("half.txt"), "half\n").unwrap(); "Half of it is there.".into() }
            "nightlocal" => {
                // It has nothing to add while a cloud AI still can.
                let ran_out = format!("{} ran out of usage", crate::prompt::label("claude"));
                if !events.iter().any(|event| event.text.contains(&ran_out)) { return "PASS".into(); }
                std::fs::write(folder.join("page.html"), "whole\n").unwrap();
                DONE.into()
            }
            _ => LIMIT.into(),
        }
    });
    let id = bench.add("Make a page");
    bench.begin();
    // Six quiet minutes pass at once.
    let started = std::time::Instant::now();
    while bench.shift().ended.is_none() {
        assert!(started.elapsed() < PATIENCE, "{:#?}", bench.jobs());
        let conversation = bench.jobs()[0].conversation.clone();
        if let Some(id) = &conversation { bench.engine.auto_continue(id); }
        let busy = conversation.as_deref().is_some_and(|id| bench.engine.busy(id) || mission::is_checking(id));
        bench.engine.night_step(now_ms() + if busy { 0 } else { QUIET }).unwrap();
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    let job = bench.jobs().remove(0);
    assert_eq!((job.state, job.tries, job.files), (State::Ready, 0, 2), "one try, with what the first AI had done: {job:#?}");
    assert_eq!((job.by.as_deref(), job.who), (Some("nightlocal"), vec!["claude".to_owned(), "nightlocal".into()]));
    assert!(job.review.is_none() && job.why.as_deref() == Some("No second AI reviewed it."), "its own word is no review");
    assert!(git(&bench.project.0, &["show", &format!("{}:page.html", night_copy::branch(&id))]).is_ok());
    let note = bench.last_note();
    assert!(note.contains(&format!("by {} and {}", crate::prompt::label("claude"), crate::prompt::label("nightlocal"))), "{note}");
}

/// Work is merged by itself only where the project's own checks passed, and Consilium's reading of
/// the change is not one of them.
#[test]
fn consiliums_own_reading_is_no_check_of_the_project() {
    assert!(says_checks_passed("`cheat-check`, `file-check`, `npm test --silent` passed"));
    assert!(says_checks_passed("`cargo check --quiet` passed; not counted: `npm test --silent` (its program is not installed)"));
    for own in ["`cheat-check` passed", "`cheat-check`, `file-check` passed; not counted: `npm test --silent` (not finished after 7 minutes)", "none could run", "`npm test` fails", "none"] {
        assert!(!says_checks_passed(own), "{own}");
    }
}

#[test]
fn an_ai_that_only_passed_did_none_of_the_work() {
    let said = |seq: u64, who: &str, text: &str| -> Event {
        serde_json::from_value(serde_json::json!({ "id": format!("e{seq}"), "seq": seq, "ts": 0, "conversation": "c", "sender": who, "kind": "message", "text": text })).unwrap()
    };
    let events = [said(1, "human", "Make a page"), said(2, "gpt", "PASS"), said(3, "claude", "Half of it is there."), said(4, "gpt", "pass."), said(5, "claude", "Done.")];
    assert_eq!(worked(&events), ["claude"]);
}

#[tokio::test]
async fn a_job_waits_while_no_ai_can_work_and_goes_on_when_one_can() {
    let out = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let used_up = out.clone();
    let bench = bench(move |who, events, folder| if used_up.load(std::sync::atomic::Ordering::SeqCst) { LIMIT.into() } else { good(who, events, folder) });
    bench.add("Make a page");
    bench.begin();
    bench.engine.night_step(now_ms()).unwrap();
    let conversation = bench.jobs()[0].conversation.clone().unwrap();
    let ran_out = || ["claude", "gpt"].iter().all(|id| bench.engine.bench.until(id, now_ms()).is_some()) && !bench.engine.busy(&conversation);
    let started = std::time::Instant::now();
    while !ran_out() {
        assert!(started.elapsed() < PATIENCE);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // Longer than a job may take, looked at many times.
    let begun = now_ms();
    for look in 0..40 { bench.engine.night_step(begun + look * QUIET).unwrap(); }
    let job = bench.jobs().remove(0);
    assert_eq!((job.state, job.tries, job.nudges, job.idle_since), (State::Working, 0, 0, Some(begun)), "{job:#?}");
    assert_eq!(bench.engine.night_view(None).unwrap().waiting_for.as_deref(), Some(NOBODY));

    out.store(false, std::sync::atomic::Ordering::SeqCst);
    for id in ["claude", "gpt"] { bench.engine.bench.clear(id); }
    let later = begun + 40 * QUIET;
    bench.engine.night_step(later).unwrap();
    let job = bench.jobs().remove(0);
    assert!(job.idle_since.is_none() && later - job.started.unwrap() < MINUTE, "the wait is not the job's time: {job:#?}");
    bench.to_the_end().await;
    let job = bench.jobs().remove(0);
    assert_eq!((job.state, job.tries), (State::Ready, 0), "{job:#?}");
}

#[tokio::test]
async fn the_review_of_an_ai_that_took_the_reviewers_turn_counts() {
    let bench = bench_of(r#"{"members":["claude","gpt","gemini"]}"#, |who, events, folder| {
        if asked_to_review(events) { return if who == "gpt" { LIMIT.into() } else { "REVIEW: pass".into() }; }
        good(who, events, folder)
    });
    bench.add("Make a page");
    bench.begin();
    bench.to_the_end().await;
    let job = bench.jobs().remove(0);
    assert_eq!((job.state, job.by.as_deref(), job.review.map(|review| review.by).as_deref()), (State::Ready, Some("claude"), Some("gemini")));
}

#[tokio::test]
async fn a_ranked_model_that_is_off_is_switched_on_for_the_night() {
    let bench = bench_with_local("nightasleep", |who, events, folder| {
        if who != "nightasleep" { return LIMIT.into(); }
        good("claude", events, folder)
    });
    crate::localpower::test_power("nightasleep", false);
    for id in ["claude", "gpt"] { bench.engine.bench.bench(id, now_ms() + 60 * MINUTE, true); }
    bench.add("Make a page");
    bench.begin();
    bench.to_the_end().await;
    let job = bench.jobs().remove(0);
    assert_eq!((job.state, job.by.as_deref()), (State::Ready, Some("nightasleep")), "{job:#?}");
    assert!(!crate::localpower::is_powered_off("nightasleep"));
}

/// The whole way: the cloud allowances end in the middle, the app is started again while nobody can
/// work, the model on this computer goes on from the checkpoint, and the cloud AI that is back
/// reviews it. A model the person stopped is not woken for any of it.
#[tokio::test]
async fn the_checkpoint_carries_a_job_over_an_empty_allowance_a_restart_and_the_way_back() {
    let told = Arc::new(Mutex::new(Vec::new()));
    let heard = told.clone();
    let script = move |who: &str, events: &[Event], folder: &Path| {
        if asked_to_review(events) { return if who == "claude" { "REVIEW: pass".into() } else { "PASS".to_owned() }; }
        match who {
            "claude" if !folder.join("half.txt").exists() => {
                std::fs::write(folder.join("half.txt"), "half\n").unwrap();
                git(folder, &["add", "half.txt"]).unwrap();
                git(folder, &["commit", "--quiet", "-m", "The first half"]).unwrap();
                std::fs::write(folder.join("notes.txt"), "next: the page\n").unwrap();
                "Half of it is there.".into()
            }
            "nightcarrier" => {
                let Some(asked) = events.iter().rev().find(|event| event.text.starts_with(GOES_ON)) else { return "PASS".into() };
                heard.lock().unwrap().push(asked.text.clone());
                std::fs::write(folder.join("page.html"), "whole\n").unwrap();
                DONE.into()
            }
            _ => LIMIT.into(),
        }
    };
    let bench = bench_with_local("nightcarrier", script.clone());
    crate::localpower::test_power("nightcarrier", false);
    // Switched off by the person in this conversation: no wake may undo that.
    let id = bench.add("Make a page");
    bench.begin();
    bench.engine.night_step(now_ms()).unwrap();
    let conversation = bench.jobs()[0].conversation.clone().unwrap();
    crate::switched::set(bench.engine.store.dir(), &conversation, "nightcarrier", false).unwrap();
    let ran_out = |engine: &Engine| ["claude", "gpt"].iter().all(|id| engine.bench.until(id, now_ms()).is_some()) && !engine.busy(&conversation);
    let started = std::time::Instant::now();
    while !ran_out(&bench.engine) {
        assert!(started.elapsed() < PATIENCE);
        bench.engine.auto_continue(&conversation);
        bench.engine.night_step(now_ms() + if bench.engine.busy(&conversation) { 0 } else { QUIET }).unwrap();
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    for look in 0..5 { bench.engine.night_step(now_ms() + look * QUIET).unwrap(); }
    assert!(crate::localpower::is_powered_off("nightcarrier"), "what the person switched off stays off");
    assert!(told.lock().unwrap().is_empty());

    // The app starts again. The person switches the model on.
    let Bench { data, project, engine, home } = bench;
    drop(engine);
    let bench = Bench { engine: open(&data, Arc::new(script)), data, project, home };
    for id in ["claude", "gpt"] { bench.engine.bench.bench(id, now_ms() + 60 * MINUTE, true); }
    crate::switched::set(bench.engine.store.dir(), &conversation, "nightcarrier", true).unwrap();
    crate::localpower::test_power("nightcarrier", true);
    let started = std::time::Instant::now();
    while bench.jobs()[0].state != State::Reviewing && bench.jobs()[0].state != State::Ready {
        assert!(started.elapsed() < PATIENCE, "{:#?}", bench.jobs());
        bench.engine.auto_continue(&conversation);
        let busy = bench.engine.busy(&conversation) || mission::is_checking(&conversation);
        bench.engine.night_step(now_ms() + if busy { 0 } else { QUIET }).unwrap();
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    let told = told.lock().unwrap().clone();
    let first = told.first().expect("the model was asked to go on");
    for part in ["WHERE IT STANDS", "The page exists", "The first half", "notes.txt", "Next: "] { assert!(first.contains(part), "{part} is not in {first}"); }
    let job = bench.jobs().remove(0);
    assert_eq!((job.id.as_str(), job.tries, job.by.as_deref()), (id.as_str(), 0, Some("nightcarrier")), "the same job, still its first try");
    assert!(job.names.contains(&"half.txt".to_owned()) && job.names.contains(&"page.html".into()), "what the cloud AI had done is kept");

    // The allowance is back, and the work made meanwhile goes through the usual end.
    bench.engine.bench.clear("claude");
    bench.to_the_end().await;
    let job = bench.jobs().remove(0);
    assert_eq!(job.state, State::Ready, "{job:#?}");
}

/// Two linked computers began the same entry before either could see the other's conversation.
#[tokio::test]
async fn of_two_computers_on_one_entry_the_later_one_leaves_it() {
    let bench = bench(|_, _, _| "PASS".into());
    let start = |title: &str| {
        let mut job = new_job(&bench.project.0.to_string_lossy(), title, "", vec![], Source::List);
        job.list_file = Some("TODO.md".into());
        edit(&bench.data.0, |all| { all.jobs.push(job.clone()); Ok(()) }).unwrap();
        let all = load(&bench.data.0).unwrap();
        bench.engine.night_start(&all, job.clone(), now_ms()).unwrap();
        bench.jobs().into_iter().find(|known| known.id == job.id).unwrap()
    };
    bench.begin();
    let (mine, other) = (start("Say hello"), start("Say goodbye"));
    let title = |job: &Job| bench.engine.store.meta(job.conversation.as_deref().unwrap()).unwrap();
    let (first, second) = (title(&mine), title(&other));
    bench.engine.store.create_mirror(&format!("Den: {}", first.title), first.created - 5_000).unwrap();
    // The other computer began this one after us, so it is the one that leaves.
    bench.engine.store.create_mirror(&second.title, second.created + 5_000).unwrap();
    let taken = |job: &Job| bench.engine.night_taken_elsewhere(job, job.conversation.as_deref().unwrap());
    assert!(taken(&mine) && !taken(&other));
    bench.engine.night_leave_to_other(&mine).unwrap();
    let left = bench.jobs().into_iter().find(|job| job.id == mine.id).unwrap();
    assert_eq!((left.state, left.copy.as_deref()), (State::SetAside, None));
    assert!(left.why.unwrap().contains("linked computer") && !Path::new(mine.copy.as_deref().unwrap()).exists());
    // A copy that arrives after a night without a connection does not cost the work done meanwhile.
    std::fs::write(Path::new(other.copy.as_deref().unwrap()).join("page.html"), "made here\n").unwrap();
    bench.engine.night_leave_to_other(&other).unwrap();
    let kept = bench.jobs().into_iter().find(|job| job.id == other.id).unwrap();
    assert!(kept.state == State::SetAside && kept.why.unwrap().contains("kept in its copy"));
    assert!(Path::new(&kept.copy.unwrap()).join("page.html").exists());
    // What the person asked for here is theirs, whoever else does the same.
    assert!(!taken(&Job { source: Source::You, ..mine }));
}

/// It begins with nobody there, spends only what is left of the day, and once the person writes it
/// finishes the job it is on and begins no other.
#[tokio::test]
async fn a_shift_that_began_by_itself_gives_way_to_the_person() {
    let bench = bench(good);
    let write = |text: &str| bench.engine.store.append(&bench.home, "human", "message", vec![], text).unwrap();
    crate::features::set(&bench.data.0, crate::idle_maintenance::SWITCH, true).unwrap();
    let (first, second) = (bench.add("Make a page"), bench.add("Make another"));
    write("Hello");
    assert_eq!(bench.idle_look(now_ms()).await, "You wrote a moment ago. It waits 20 more minutes.");
    std::fs::write(bench.data.0.join("idle-maintenance.json"), format!(r#"[{{"at":{},"tokens":500}}]"#, now_ms())).unwrap();
    // Later, as far as this look can tell; the shift counts from then.
    let later = now_ms() + 21 * MINUTE;
    assert!(bench.idle_look(later).await.contains("It began with “Make a page”"));
    assert_eq!(bench.shift().budget, Some(Settings::default().tokens - 500), "what the day has cost already is taken off");
    edit(&bench.data.0, |all| { all.shift.as_mut().unwrap().started = now_ms(); Ok(()) }).unwrap();
    std::fs::write(bench.data.0.join("idle-maintenance.json"), format!(r#"[{{"at":{},"tokens":0}}]"#, bench.shift().started)).unwrap();
    bench.until("the first job is begun", |bench| bench.jobs()[0].conversation.is_some()).await;
    crate::idle_maintenance::look(&bench.engine, now_ms()).unwrap();
    assert_eq!(bench.shift().closing, None, "the job's own first message is not the person's");
    tokio::time::sleep(Duration::from_millis(5)).await;
    write("I am back");
    crate::idle_maintenance::look(&bench.engine, now_ms()).unwrap();
    assert!(bench.shift().closing.is_some());
    bench.to_the_end().await;
    let state = |id: &str| bench.jobs().into_iter().find(|job| job.id == id).unwrap().state;
    assert_eq!((state(&first), state(&second)), (State::Ready, State::Waiting));
    assert_eq!(bench.shift().why.as_deref(), Some("It gave way to your work."));
}

#[tokio::test]
async fn idle_upkeep_waits_for_an_update_and_finishes_only_the_job_underway() {
    let bench = bench(good);
    bench.add("Make a page");
    bench.add("Make another");
    bench.stage_build(true);
    assert_eq!(bench.idle_look(now_ms()).await, "An update is ready and comes first.");
    assert!(load(&bench.data.0).unwrap().shift.is_none());

    bench.stage_build(false);
    assert!(bench.idle_look(now_ms()).await.contains("It began with"));
    bench.until("the first job is begun", |bench| bench.jobs()[0].conversation.is_some()).await;
    bench.stage_build(true);
    crate::idle_maintenance::look(&bench.engine, now_ms()).unwrap();
    assert_eq!(bench.shift().closing.as_deref(), Some("It gave way to an update."));
    assert!(bench.shift().ended.is_none());
    bench.to_the_end().await;
    assert_eq!(bench.shift().why.as_deref(), Some("It gave way to an update."));
    let jobs = bench.jobs();
    assert_eq!((jobs[0].state, jobs[1].state), (State::Ready, State::Waiting));
    assert!(jobs[1].conversation.is_none() && jobs[1].copy.is_none());
}

#[tokio::test]
async fn an_update_between_idle_polls_stops_the_next_job_but_leaves_manual_work_alone() {
    let bench = bench(good);
    bench.add("Make a page");
    bench.engine.night_begin_idle(Settings::default().tokens, now_ms()).unwrap();
    bench.stage_build(true);
    // The faster night loop gets here before the next idle-maintenance poll.
    bench.engine.night_step(now_ms()).unwrap();
    assert_eq!(bench.shift().why.as_deref(), Some("It gave way to an update."));
    assert!(bench.jobs()[0].conversation.is_none());

    bench.begin();
    crate::idle_maintenance::look(&bench.engine, now_ms()).unwrap();
    assert_eq!(bench.shift().closing, None);
    bench.to_the_end().await;
    assert_eq!(bench.jobs()[0].state, State::Ready);
}

#[tokio::test]
async fn a_shift_with_less_than_a_night_to_spend_stops_there() {
    let bench = bench(good);
    bench.add("Make a page");
    bench.engine.night_begin_idle(0, now_ms()).unwrap();
    bench.engine.night_step(now_ms()).unwrap();
    assert!(bench.shift().why.unwrap().contains("used the tokens") && bench.jobs()[0].conversation.is_none());
}
