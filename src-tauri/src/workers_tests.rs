use super::*;
use crate::test_support::{temp_engine, Bench};

const LOOK: Duration = Duration::from_millis(20);
const COUNCIL: &str = r#"{"members":["claude"],"access":{"claude":"edit"}}"#;

// Existing worker scenarios act on the latest displayed state. Race tests
// below keep and submit the revision the user originally saw.
fn act(engine: &Arc<Engine>, id: &str, what: Act, answer: &str) -> Result<(), String> {
    let revision = if what == Act::GoOn { checkpoint(&load(&engine.data, id)?) } else { None };
    act_at_checkpoint(engine, id, what, answer, revision.as_deref())
}

/// What the made-up AI was given, by job title, so tests beside each other do not mix.
static ASKED: Mutex<Vec<(PathBuf, String, Option<String>)>> = Mutex::new(Vec::new());

/// An AI that answers by what its step says.
fn made_up(ask: Ask) -> Asking {
    let tries = {
        let mut asked = ASKED.lock().unwrap();
        asked.push((ask.folder.clone(), ask.prompt.clone(), ask.session.clone()));
        asked.iter().filter(|(folder, ..)| *folder == ask.folder).count()
    };
    Box::pin(async move {
        assert!(ask.system.contains("Nobody is watching"));
        let now = ask.prompt.rsplit("DO THIS NOW:").next().unwrap().to_string();
        if now.contains("stuck") && !(now.contains("stuck once") && tries > 1) {
            ask.stop.cancelled().await;
            return (Err("stopped".into()), None);
        }
        (ask.beat)(agents::ActivitySignal { kind: "reading".into(), label: "Reading".into(), detail: String::new(), progress: None });
        tokio::time::sleep(Duration::from_millis(5)).await;
        if now.contains("fail") { return (Err(format!("the program broke with ghp_{}", "A1b2".repeat(10))), None); }
        if now.contains("blocked") && !now.contains("THE PERSON ADDS") { return (Ok("BLOCKED: which colour?".into()), None); }
        (Ok(format!("result of{now}")), Some("0199a213-81c0-7800-8aa1-bbab2a035a53".into()))
    })
}

struct Set {
    bench: Bench,
    conversation: String,
    folder: PathBuf,
}

fn set_up(council: &str) -> Set {
    let bench = temp_engine(council);
    crate::features::set(&bench.engine.data, SWITCH, true).unwrap();
    let conversation = bench.engine.store.create("Plans").unwrap().id;
    let folder = crate::working_folder(&bench.engine.store, &conversation, None).unwrap().0;
    Set { bench, conversation, folder }
}

impl Set {
    fn job(&self, steps: &[&str]) -> Wanted {
        Wanted {
            title: "Tidy".into(), agent: "claude".into(), conversation: self.conversation.clone(),
            steps: steps.iter().map(|step| step.to_string()).collect(), edit: true, stall_minutes: 3, after_restart: false,
        }
    }

    fn begin(&self, steps: &[&str]) -> String {
        let id = start(&self.bench.engine, self.job(steps)).unwrap().id;
        self.go();
        id
    }

    fn go(&self) {
        step_with(&self.bench.engine, false, LOOK, made_up);
    }

    /// Waits until nothing runs, and gives the job back.
    async fn rest(&self, id: &str) -> Job {
        let path = path_of(&self.bench.engine.data, id).unwrap();
        for _ in 0..2_000 {
            if !running().contains_key(&path) { return load(&self.bench.engine.data, id).unwrap(); }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("the job never came to rest");
    }

    fn asked(&self) -> Vec<(String, Option<String>)> {
        ASKED.lock().unwrap().iter().filter(|(folder, ..)| *folder == self.folder).map(|(_, prompt, session)| (prompt.clone(), session.clone())).collect()
    }

    /// Makes the last sign of life old, as if minutes had gone by.
    async fn let_it_hang(&self, id: &str) {
        let path = path_of(&self.bench.engine.data, id).unwrap();
        for _ in 0..400 {
            if load(&self.bench.engine.data, id).unwrap().next().is_some_and(|at| load(&self.bench.engine.data, id).unwrap().steps[at].tries.last().is_some_and(|one| one.end == End::Working)) { break; }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        tokio::time::sleep(LOOK).await;
        running().get(&path).unwrap().beat.store(1, Ordering::SeqCst);
    }

    fn skip_the_wait(&self, id: &str) {
        change(&self.bench.engine, id, |job| { assert!(job.not_before > crate::store::now_ms()); job.not_before = 0; Ok(()) }).unwrap();
        self.go();
    }
}

#[tokio::test]
async fn steps_run_in_order_and_later_ones_start_warm() {
    let set = set_up(COUNCIL);
    let id = set.begin(&["look at it", "change it", "check it"]);
    let job = set.rest(&id).await;
    assert_eq!((job.status, job.steps.iter().filter(|step| step.result.is_some()).count()), (Status::Done, 3));
    assert_eq!(job.steps.iter().map(|step| step.tries[0].warm).collect::<Vec<_>>(), [false, true, true]);
    assert!(job.steps.iter().all(|step| step.tries[0].first_ms.is_some() && step.tries[0].took_ms.is_some()));
    let asked = set.asked();
    assert!(asked[0].1.is_none() && asked[1].1.is_some());
    assert!(!asked[1].0.contains("result of"), "a warm start does not read the work before it again");
    let told = set.bench.texts(&set.conversation);
    assert!(told.len() == 1 && told[0].contains("finished the job \"Tidy\"") && told[0].contains("check it"), "{told:?}");
    assert!(set.bench.ui.signals().iter().any(|(topic, _)| topic == "workers/changed"));
}

#[tokio::test]
async fn a_worker_that_hangs_is_ended_and_tried_again_from_cold() {
    let set = set_up(COUNCIL);
    let id = set.begin(&["look at it", "stuck once"]);
    // The first step has answered by the time the second hangs: it is not done again.
    for _ in 0..400 { if load(&set.bench.engine.data, &id).unwrap().steps[0].result.is_some() { break; } tokio::time::sleep(Duration::from_millis(5)).await; }
    // This AI answers the second question it is asked, so make that one hang as well.
    let job = set.rest(&id).await;
    assert_eq!(job.status, Status::Done);

    let set = set_up(COUNCIL);
    let id = set.begin(&["stuck once"]);
    set.let_it_hang(&id).await;
    let job = set.rest(&id).await;
    assert_eq!((job.status, job.steps[0].tries[0].end, job.steps[0].tries[0].first_ms), (Status::Queued, End::Stalled, None));
    assert!(job.note.contains("no sign of life for 3 minutes"), "{}", job.note);
    set.go();
    assert_eq!(set.asked().len(), 1, "it waits before it tries again");
    set.skip_the_wait(&id);
    let job = set.rest(&id).await;
    assert_eq!((job.status, job.steps[0].tries.len(), job.steps[0].tries[1].warm), (Status::Done, 2, false));
    assert!(set.asked()[1].0.contains("An earlier try at this step was cut off."));
}

#[tokio::test]
async fn three_tries_and_then_the_person() {
    let set = set_up(COUNCIL);
    let id = set.begin(&["look at it", "fail"]);
    for turn in 1..TRIES {
        assert_eq!(set.rest(&id).await.status, Status::Queued, "try {turn}");
        set.skip_the_wait(&id);
    }
    let job = set.rest(&id).await;
    assert_eq!((job.status, job.steps[1].tries.len()), (Status::NeedsYou, TRIES));
    assert!(job.note.contains("the program broke") && !job.note.contains("A1b2A1b2"), "secrets are not kept: {}", job.note);
    set.go();
    assert_eq!(set.asked().len(), 1 + TRIES, "nothing more happens by itself");
    assert!(set.bench.texts(&set.conversation).last().unwrap().contains("needs you"));
    let asked = set.asked();
    assert!(asked.last().unwrap().0.contains("result of"), "a cold start is told what the steps before it brought");
    act(&set.bench.engine, &id, Act::GoOn, "").unwrap();
    set.go();
    let job = set.rest(&id).await;
    assert_eq!((job.steps[1].tries.len(), job.steps[1].counted, job.steps[0].tries.len()), (TRIES + 1, 1, 1), "the finished step stays finished");
}

#[tokio::test]
async fn a_restart_keeps_what_is_done_and_asks_before_it_goes_on() {
    for by_itself in [false, true] {
        let set = set_up(COUNCIL);
        let mut wanted = set.job(&["look at it", "change it"]);
        wanted.after_restart = by_itself;
        let id = start(&set.bench.engine, wanted).unwrap().id;
        // What a hard stop in the middle of the second step leaves on disk.
        change(&set.bench.engine, &id, |job| {
            job.status = Status::Running;
            job.steps[0].result = Some("done before".into());
            job.session = Some("0199a213-81c0-7800-8aa1-bbab2a035a53".into());
            job.steps[1].counted = 1;
            job.steps[1].tries.push(Try { at: 1, warm: true, end: End::Working, first_ms: None, took_ms: None });
            Ok(())
        }).unwrap();
        step_with(&set.bench.engine, true, LOOK, made_up);
        let job = load(&set.bench.engine.data, &id).unwrap();
        assert_eq!(job.steps[1].tries[0].end, End::CutOff);
        assert_eq!(job.status, if by_itself { Status::Queued } else { Status::Paused });
        if !by_itself {
            set.go();
            assert!(set.asked().is_empty(), "it waits for the person");
            assert!(set.bench.texts(&set.conversation)[0].contains("was cut off when Consilium closed"));
            act(&set.bench.engine, &id, Act::GoOn, "").unwrap();
        }
        set.go();
        let job = set.rest(&id).await;
        assert_eq!((job.status, job.steps[0].result.as_deref(), set.asked().len()), (Status::Done, Some("done before"), 1));
        assert!(set.asked()[0].1.is_some(), "it goes on with the session it had");
    }
}

#[tokio::test]
async fn recovery_waits_for_a_live_session_and_blocks_an_unverified_retry() {
    let set = set_up(COUNCIL);
    let engine = &set.bench.engine;
    let mut wanted = set.job(&["look"]);
    wanted.after_restart = true;
    let id = start(engine, wanted).unwrap().id;
    change(engine, &id, |job| { job.status = Status::Running; Ok(()) }).unwrap();
    assert!(matches!(begin_step(engine, &id).unwrap(), Next::Run { .. }));
    let path = path_of(&engine.data, &id).unwrap();
    let lease = program::Lease::take(&path).unwrap().unwrap();
    let receipt = path.with_extension("program");
    std::fs::write(&receipt, b"{").unwrap();
    step_with(engine, true, LOOK, made_up);
    assert_eq!(load(&engine.data, &id).unwrap().status, Status::Running);
    drop(lease);
    step_with(engine, true, LOOK, made_up);
    let job = load(&engine.data, &id).unwrap();
    assert_eq!(job.status, Status::NeedsYou);
    assert_eq!(job.steps[0].tries[0].end, End::CutOff);
    assert!(job.note.contains("previous worker"));
    assert!(job.note.contains(&format!("workers/{id}.program")));
    assert_eq!(act(engine, &id, Act::Delete, "").unwrap_err(), job.note);
    let second = start(engine, set.job(&["edit the same folder"])).unwrap().id;
    act(engine, &id, Act::GoOn, "").unwrap();
    set.go();
    assert_eq!(set.rest(&id).await.status, Status::NeedsYou);
    assert_eq!(set.rest(&second).await.status, Status::Queued);
    assert!(set.asked().is_empty());
    assert_eq!(std::fs::read(&receipt).unwrap(), b"{");
    std::fs::remove_file(receipt).unwrap();
    set.go();
    assert_eq!(set.rest(&second).await.status, Status::Done);
}

#[tokio::test]
async fn a_launch_without_a_pid_names_only_its_local_record_and_stays_on_hold() {
    let set = set_up(COUNCIL);
    let engine = &set.bench.engine;
    let id = start(engine, set.job(&["look"])).unwrap().id;
    let path = path_of(&engine.data, &id).unwrap();
    let receipt = path.with_extension("program");
    let nonce = uuid::Uuid::new_v4().to_string();
    let bytes = serde_json::to_vec(&json!({
        "owner": 12345, "nonce": nonce, "pid": null, "generation": null
    })).unwrap();
    std::fs::write(&receipt, &bytes).unwrap();
    recover_programs(&engine.data);
    set.go();
    let job = set.rest(&id).await;
    assert_eq!(job.status, Status::NeedsYou);
    assert!(job.note.contains(&format!("workers/{id}.program")));
    assert!(job.note.contains("child processes") && job.note.contains("docs/WORKERS.md"));
    assert!(!job.note.contains(&nonce));
    assert!(!job.note.contains(engine.data.to_string_lossy().as_ref()));
    act(engine, &id, Act::Stop, "").unwrap();
    assert_eq!(act(engine, &id, Act::Delete, "").unwrap_err(), job.note);
    assert_eq!(std::fs::read(receipt).unwrap(), bytes);
    assert!(path.is_file());
    assert!(set.asked().is_empty());
}

#[tokio::test]
async fn an_app_that_crashes_every_time_does_not_try_for_ever() {
    let set = set_up(COUNCIL);
    let mut wanted = set.job(&["look at it"]);
    wanted.after_restart = true;
    let id = start(&set.bench.engine, wanted).unwrap().id;
    for _ in 0..TRIES {
        change(&set.bench.engine, &id, |job| { job.status = Status::Running; Ok(()) }).unwrap();
        assert!(matches!(begin_step(&set.bench.engine, &id).unwrap(), Next::Run { .. }));
        step_with(&set.bench.engine, true, LOOK, made_up);
    }
    set.go();
    let job = set.rest(&id).await;
    assert_eq!(job.status, Status::NeedsYou);
    assert!(set.asked().is_empty());
}

#[tokio::test]
async fn go_on_rejects_a_late_result_or_changed_question_before_writing() {
    let set = set_up(COUNCIL);
    let engine = &set.bench.engine;
    let id = start(engine, set.job(&["first", "second"])).unwrap().id;
    act(engine, &id, Act::Pause, "").unwrap();
    let shown = || view(engine).jobs.into_iter().find(|item| item.job.id == id).unwrap().checkpoint.unwrap();
    let initial = shown();
    // A result lands after the panel's last read but before workers_act.
    change(engine, &id, |job| {
        job.steps[0].result = Some("late result".into());
        job.steps[1].counted = 2;
        Ok(())
    }).unwrap();
    let next = shown();
    let before = load(&engine.data, &id).unwrap();
    for revision in [None, Some(initial.as_str())] {
        assert!(act_at_checkpoint(engine, &id, Act::GoOn, "answer to first", revision).is_err());
        assert_eq!(load(&engine.data, &id).unwrap(), before);
    }
    change(engine, &id, |job| { job.note = "Which project?".into(); Ok(()) }).unwrap();
    let changed = load(&engine.data, &id).unwrap();
    assert!(act_at_checkpoint(engine, &id, Act::GoOn, "", Some(&next)).is_err());
    assert_eq!(load(&engine.data, &id).unwrap(), changed);
    act_at_checkpoint(engine, &id, Act::GoOn, "the new answer", Some(&shown())).unwrap();
    let saved = load(&engine.data, &id).unwrap();
    assert_eq!(saved.steps[0], before.steps[0]);
    assert_eq!(saved.steps[1].text, "second\n\nTHE PERSON ADDS: the new answer");
    assert_eq!((saved.status, saved.steps[1].counted), (Status::Queued, 0));
}

#[tokio::test]
async fn go_on_respects_a_live_lease_and_accepts_a_checkpoint_only_once() {
    let set = set_up(COUNCIL);
    let engine = &set.bench.engine;
    let id = start(engine, set.job(&["choose"])).unwrap().id;
    act(engine, &id, Act::Pause, "").unwrap();
    let path = path_of(&engine.data, &id).unwrap();
    let before = load(&engine.data, &id).unwrap();
    let revision = checkpoint(&before).unwrap();
    // Another session owns the job but has no heartbeat in our process.
    let lease = program::Lease::take(&path).unwrap().unwrap();
    assert!(act_at_checkpoint(engine, &id, Act::GoOn, "too soon", Some(&revision)).is_err());
    assert_eq!(load(&engine.data, &id).unwrap(), before);
    drop(lease);

    let ready = std::sync::Barrier::new(2);
    let submit = |answer: &str| {
        ready.wait();
        act_at_checkpoint(engine, &id, Act::GoOn, answer, Some(&revision))
    };
    let (first, second) = std::thread::scope(|scope| {
        let first = scope.spawn(|| submit("blue"));
        let second = submit("green");
        (first.join().unwrap(), second)
    });
    assert_ne!(first.is_ok(), second.is_ok());
    let saved = load(&engine.data, &id).unwrap();
    let winner = if first.is_ok() { "blue" } else { "green" };
    assert_eq!(saved.status, Status::Queued);
    assert_eq!(saved.steps[0].text, format!("choose\n\nTHE PERSON ADDS: {winner}"));
}

#[tokio::test]
async fn a_worker_that_cannot_go_on_asks_the_person_and_gets_the_answer() {
    let set = set_up(COUNCIL);
    let id = set.begin(&["blocked"]);
    let job = set.rest(&id).await;
    assert_eq!((job.status, job.note.as_str()), (Status::NeedsYou, "Step 1: which colour?"));
    act(&set.bench.engine, &id, Act::GoOn, "Blue.").unwrap();
    set.go();
    let job = set.rest(&id).await;
    assert_eq!(job.status, Status::Done);
    assert!(job.steps[0].text.ends_with("THE PERSON ADDS: Blue."));
}

#[tokio::test]
async fn pause_stop_and_the_switch_end_the_run_at_once() {
    let set = set_up(COUNCIL);
    let id = set.begin(&["stuck"]);
    assert!(act(&set.bench.engine, &id, Act::Delete, "").is_err());
    act(&set.bench.engine, &id, Act::Pause, "").unwrap();
    let job = set.rest(&id).await;
    assert_eq!(job.status, Status::Paused);
    assert!(job.steps[0].tries.iter().all(|one| one.end == End::CutOff));
    act(&set.bench.engine, &id, Act::GoOn, "").unwrap();
    set.go();
    crate::features::set(&set.bench.engine.data, SWITCH, false).unwrap();
    let job = set.rest(&id).await;
    assert_eq!((job.status, job.note.as_str()), (Status::Paused, "Workers were switched off."));
    assert!(act(&set.bench.engine, &id, Act::GoOn, "").is_err());
    act(&set.bench.engine, &id, Act::Stop, "").unwrap();
    assert!(act(&set.bench.engine, &id, Act::GoOn, "").is_err());
    act(&set.bench.engine, &id, Act::Delete, "").unwrap();
    assert!(all(&set.bench.engine.data).0.is_empty());
}

#[tokio::test]
async fn the_stop_button_and_stop_all_pause_a_worker() {
    for everywhere in [false, true] {
        let set = set_up(COUNCIL);
        let dir = set.bench.engine.store.dir().to_path_buf();
        let other = set.bench.engine.store.create("Other").unwrap().id;
        let stopped = if everywhere { &other } else { &set.conversation };
        // A Stop from before the job was started says nothing about the job.
        crate::held::hold(&dir, stopped, everywhere).unwrap();
        tokio::time::sleep(Duration::from_millis(5)).await;
        let id = set.begin(&["stuck", "look"]);
        tokio::time::sleep(LOOK * 5).await;
        assert_eq!(load(&set.bench.engine.data, &id).unwrap().status, Status::Running);
        if everywhere {
            crate::held::hold(&dir, stopped, true).unwrap();
        } else {
            // Stop in another conversation is not meant for this one.
            crate::held::hold(&dir, &other, false).unwrap();
            tokio::time::sleep(LOOK * 5).await;
            assert_eq!(load(&set.bench.engine.data, &id).unwrap().status, Status::Running);
            crate::held::let_go(&dir, stopped).unwrap();
            crate::held::hold(&dir, stopped, false).unwrap();
        }
        let job = set.rest(&id).await;
        assert_eq!((job.status, job.note.as_str(), job.steps[0].tries[0].end), (Status::Paused, "You pressed Stop.", End::CutOff));
        set.go();
        assert_eq!(set.asked().len(), 1);
        // The person lets it go on, although the conversation is still stopped.
        tokio::time::sleep(Duration::from_millis(5)).await;
        act(&set.bench.engine, &id, Act::GoOn, "").unwrap();
        set.go();
        tokio::time::sleep(LOOK * 5).await;
        assert_eq!(load(&set.bench.engine.data, &id).unwrap().status, Status::Running);
        act(&set.bench.engine, &id, Act::Stop, "").unwrap();
        set.rest(&id).await;
    }
}

/// An exit ends the AI's program and leaves on the disk what a crash leaves.
#[tokio::test(flavor = "multi_thread")]
async fn an_exit_ends_the_program_and_the_next_start_finds_the_job_cut_off() {
    let set = set_up(COUNCIL);
    let id = set.begin(&["look", "stuck"]);
    let path = path_of(&set.bench.engine.data, &id).unwrap();
    for _ in 0..400 {
        if load(&set.bench.engine.data, &id).unwrap().steps[1].tries.len() == 1 { break; }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let one = running().get(&path).unwrap().clone();
    let (ending, began) = (one.clone(), std::time::Instant::now());
    tokio::task::spawn_blocking(move || leave(&[ending])).await.unwrap();
    assert!(one.gone.load(Ordering::SeqCst) && began.elapsed() < Duration::from_secs(2));
    let job = load(&set.bench.engine.data, &id).unwrap();
    assert_eq!((job.status, job.steps[1].tries[0].end), (Status::Running, End::Working));
    // The next start.
    running().remove(&path);
    set.go();
    let job = load(&set.bench.engine.data, &id).unwrap();
    assert_eq!((job.status, job.steps[0].result.is_some(), job.steps[1].tries[0].end), (Status::Paused, true, End::CutOff));
    assert_eq!(set.asked().len(), 2);
}

#[tokio::test]
async fn a_worker_never_gets_more_than_the_person_gave_that_ai() {
    let chat = set_up(r#"{"members":["claude"],"access":{"claude":"chat"}}"#);
    assert!(start(&chat.bench.engine, chat.job(&["look"])).is_err());
    let read = set_up(r#"{"members":["claude"],"access":{"claude":"read"}}"#);
    assert!(start(&read.bench.engine, read.job(&["change it"])).is_err());
    let mut look = read.job(&["look"]);
    look.edit = false;
    assert_eq!(start(&read.bench.engine, look).unwrap().access, Access::Read);
    let everything = set_up(r#"{"members":["claude"],"access":{"claude":"unrestricted"}}"#);
    let job = start(&everything.bench.engine, everything.job(&["change it"])).unwrap();
    assert_eq!(job.access, Access::Edit, "a worker runs unwatched, so it never gets the commands");
    // Taken away in Settings after it started.
    everything.bench.engine.config.set_access("claude", Access::Chat).unwrap();
    everything.go();
    assert_eq!(everything.rest(&job.id).await.status, Status::NeedsYou);
    assert!(everything.asked().is_empty());
}

#[tokio::test]
async fn a_worker_keeps_to_offline_only_and_to_the_spending_limit() {
    let set = set_up(COUNCIL);
    let data = &set.bench.engine.data;
    crate::features::set(data, crate::council_rounds::PRESETS, true).unwrap();
    crate::features::set(data, crate::limits::SWITCH, true).unwrap();
    let presets = data.join("council-rounds.json");
    std::fs::write(&presets, json!({ "presets": { (set.conversation.as_str()): "offline_only" } }).to_string()).unwrap();
    let id = set.begin(&["look"]);
    let job = set.rest(&id).await;
    assert_eq!(job.status, Status::NeedsYou);
    assert!(job.note.contains("offline only"), "{}", job.note);
    assert!(set.asked().is_empty(), "a cloud AI was asked in a chat that is offline only");

    std::fs::remove_file(&presets).unwrap();
    std::fs::write(data.join("limits.json"), r#"{"each":{"claude":1000}}"#).unwrap();
    crate::limits::used(data, "claude", Some(crate::store::TokenUsage { input_tokens: 2_000, total_tokens: 2_000, ..Default::default() }));
    let id = set.begin(&["look"]);
    let job = set.rest(&id).await;
    assert_eq!((job.status, job.steps[0].counted), (Status::Queued, 0), "a limit is not the step's fault");
    assert!(job.note.contains("its limit is 1,000"), "{}", job.note);
    assert!(set.asked().is_empty(), "an AI over its limit was asked");

    // With a higher limit the same job goes on by itself.
    std::fs::write(data.join("limits.json"), r#"{"each":{"claude":5000}}"#).unwrap();
    set.skip_the_wait(&id);
    set.go();
    assert_eq!(set.rest(&id).await.status, Status::Done);
    assert_eq!(set.asked().len(), 1);
}

#[tokio::test]
async fn jobs_that_write_in_one_folder_take_turns_and_a_damaged_file_is_left_alone() {
    let set = set_up(COUNCIL);
    let (first, second) = (set.begin(&["stuck"]), start(&set.bench.engine, set.job(&["look"])).unwrap().id);
    // A folder inside the other one is the same place too.
    let inside = set.folder.join("inside");
    std::fs::create_dir_all(&inside).unwrap();
    change(&set.bench.engine, &second, |job| { job.folder = inside.clone(); Ok(()) }).unwrap();
    set.go();
    assert_eq!(load(&set.bench.engine.data, &second).unwrap().status, Status::Queued);
    act(&set.bench.engine, &first, Act::Stop, "").unwrap();
    set.rest(&first).await;
    set.go();
    assert_eq!(set.rest(&second).await.status, Status::Done);
    let broken = path_of(&set.bench.engine.data, &first).unwrap();
    std::fs::write(&broken, b"{\"id\":").unwrap();
    let (jobs, damaged) = all(&set.bench.engine.data);
    assert_eq!((jobs.len(), damaged), (1, 1));
    set.go();
    assert_eq!(std::fs::read(&broken).unwrap(), b"{\"id\":");
}

/// The whole way with a real program: a script that stands for Codex and really keeps a session.
#[cfg(unix)]
#[tokio::test]
async fn a_real_program_goes_on_with_its_session() {
    use std::os::unix::fs::PermissionsExt;
    let folder = crate::test_support::temp("worker-program");
    let program = folder.0.join("codex");
    std::fs::write(&program, r#"#!/bin/sh
cat > /dev/null
out=""; resumed=no; previous=""
for word in "$@"; do
  [ "$previous" = "-o" ] && out="$word"
  [ "$previous" = "resume" ] && resumed="$word"
  previous="$word"
done
printf '{"type":"thread.started","thread_id":"0199a213-81c0-7800-8aa1-bbab2a035a53"}\n'
printf 'resumed %s' "$resumed" > "$out"
"#).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let run = || agents::run_at(&program, agents::Kind::Codex, Access::Read, Some(&folder.0), "s", "p", Box::leak(Box::new(CancellationToken::new())), Duration::from_secs(20));
    let (first, session) = crate::provider_session::kept(None, run()).await;
    assert_eq!(first.unwrap(), "resumed no");
    let (second, _) = crate::provider_session::kept(session, run()).await;
    assert_eq!(second.unwrap(), "resumed 0199a213-81c0-7800-8aa1-bbab2a035a53");
}

/// The sandbox for the AIs' own programs and the freeze controls find a program by its run.
#[tokio::test(flavor = "multi_thread")]
async fn a_worker_is_a_known_run_and_rests_after_a_kill_of_everything() {
    static KNOWN: Mutex<Vec<(PathBuf, bool)>> = Mutex::new(Vec::new());
    fn looks(ask: Ask) -> Asking {
        Box::pin(async move {
            KNOWN.lock().unwrap().push((ask.data.clone(), crate::isolation::turns_on()));
            made_up(ask).await
        })
    }
    let set = set_up(COUNCIL);
    let engine = &set.bench.engine;
    crate::features::set(&engine.data, crate::isolation::TURNS, true).unwrap();
    let id = start(engine, set.job(&["stuck"])).unwrap().id;
    // It looks at the stop mark once an hour here: only the kill itself can end it in time.
    step_with(engine, false, Duration::from_secs(3600), looks);
    let mine = || crate::live_runs::rows(Some(&set.conversation), false).into_iter().find(|run| run.ended.is_none());
    for _ in 0..2_000 { if KNOWN.lock().unwrap().iter().any(|(data, _)| *data == engine.data) { break; } tokio::time::sleep(Duration::from_millis(5)).await; }
    assert!(KNOWN.lock().unwrap().iter().any(|(data, caged)| *data == engine.data && *caged), "the chosen sandbox covers a worker");
    let run = mine().expect("the worker is listed").id;
    let one = crate::freeze::act(engine, None, None, Some(run), crate::freeze::Action::Kill).await;
    assert!(one.unwrap_err().contains("its own panel") && mine().is_some());
    let done = crate::freeze::act(engine, Some(&set.conversation), None, None, crate::freeze::Action::Kill).await.unwrap();
    assert_eq!(done.ended, 1);
    let job = set.rest(&id).await;
    assert_eq!((job.status, job.note.as_str()), (Status::Paused, "You pressed Stop."));
}
