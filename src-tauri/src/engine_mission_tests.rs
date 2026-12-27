//! A mission through the engine's own turns: the goal is sent, an AI claims the end too early, is
//! sent back, does the work, claims it again, and the person puts the files back.

use super::*;
use crate::agents::AgentReply;
use crate::mission::State;
use crate::restore::tests::{project, Folder};

struct Quiet;
impl Ui for Quiet {
    fn event(&self, _event: &Event) {}
    fn turn(&self, _turn: TurnState) {}
    fn activity(&self, _activity: &AgentActivity) {}
}

/// Claims the end at once, and makes the file only when it is told that the file is not there.
struct Hasty(PathBuf);
impl council::Host for Hasty {
    fn ask(&self, _agent: &'static Agent, _answer: u32, _rounds: u32, events: Vec<Event>, _cancel: CancellationToken) -> council::Reply {
        if events.iter().any(|event| event.sender == council::CONSILIUM && event.text.contains("there is no file page.html")) {
            std::fs::write(self.0.join("page.html"), "<h1>Bread</h1>\n").unwrap();
        }
        let text = "The page is ready.\n\nMISSION: done\nPROOF 1: file page.html".to_owned();
        Box::pin(async move { Ok(council::CompletedReply::from(AgentReply { text, usage: None, model: None })) })
    }
    fn event(&self, _event: &Event) {}
    fn thinking(&self, _agents: Vec<String>, _round: u32) {}
    fn installed(&self, _agent: &'static Agent) -> bool { true }
    fn remember(&self, _agent: &'static Agent, _reply: &str) -> Option<String> { None }
}

async fn until(what: &str, done: impl Fn() -> bool) {
    let started = std::time::Instant::now();
    while !done() {
        assert!(started.elapsed() < Duration::from_secs(120), "never happened: {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn a_mission_goes_from_goal_to_checked_report_to_undo() {
    let data = Folder(std::env::temp_dir().join(format!("consilium-engine-mission-{}", uuid::Uuid::new_v4())));
    std::fs::create_dir_all(&data.0).unwrap();
    std::fs::write(data.0.join("council.json"), r#"{"members":["claude"]}"#).unwrap();
    let project = project();
    let folder = project.0.clone();
    let engine = Arc::new(Engine::open(&data.0, Arc::new(Quiet), Box::new(|task| { tokio::spawn(task); })).unwrap()
        .with_host(Box::new(move |_, _| Arc::new(Hasty(folder.clone())))));
    let conv = engine.store.create("Bakery").unwrap().id;
    engine.store.set_workspace(&conv, Some(&project.0.to_string_lossy())).unwrap();

    let view = engine.start_mission(&conv, "Make a page for the bakery", &["The page exists".into()], vec!["claude".into()]).unwrap();
    assert!(view.no_undo.is_none() && !view.can_undo);
    assert!(engine.store.load(&conv).unwrap()[0].text.contains("Done when:\n1. The page exists"));
    let newest = || crate::mission::list(&engine.data, &conv).unwrap().remove(0);
    until("the first answer", || !engine.busy(&conv)).await;
    // What the engine does by itself some seconds after a turn.
    engine.auto_continue(&conv);
    until("sent back", || newest().tries == 1).await;
    until("the second answer", || project.0.join("page.html").exists() && !engine.busy(&conv)).await;
    engine.auto_continue(&conv);
    until("the end", || newest().state != State::Working).await;

    let done = newest();
    assert_eq!((done.state, done.tries, done.can_undo), (State::Finished, 2, true), "{done:?}");
    until("the report", || engine.store.load(&conv).unwrap().last().unwrap().text.starts_with(crate::mission::REPORT)).await;
    until("quiet", || !engine.busy(&conv)).await;
    engine.undo_mission(&conv, &done.id).unwrap();
    assert!(!project.0.join("page.html").exists());
}
