//! What a feature's tests need of the rest of the app: a throwaway data folder, an engine on it, a
//! council of made-up AIs, and a sample feature that proves each table is really read.
//!
//! - `temp("name")`: a folder that is deleted at the end of the test (`.0` is its path).
//! - `temp_engine(council)`: an engine on such a folder, with a window that remembers its signals.
//! - `played(council, script)`: the same, where `script(ai, events)` writes every AI's answer.
//! - `crate::engine::{local_answer, cloud_answer}`: one answer through the real prompt and HTTP
//!   path, with a scripted model server. They give back what the model was sent.
//!   `model_server` is that server alone.

use crate::agents::{Agent, AgentReply};
use crate::council;
use crate::engine::{AgentActivity, Engine, TurnState, Ui};
use crate::feature_approval::{Approved, Asker};
use crate::features::Flag;
use crate::guides::ExtraGuide;
use crate::prompt_sections::{Place, Section};
use crate::store::Event;
use crate::turn_hooks::{After, Hook};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

pub(crate) mod scripted_http;

pub(crate) use crate::restore::tests::Folder;

/// An empty folder that goes away with the test.
pub(crate) fn temp(name: &str) -> Folder {
    let folder = Folder(std::env::temp_dir().join(format!("consilium-{name}-{}", uuid::Uuid::new_v4())));
    std::fs::create_dir_all(&folder.0).unwrap();
    folder
}

/// A window that shows nothing and remembers what it was signalled.
#[derive(Default)]
pub(crate) struct Quiet {
    signals: Mutex<Vec<(String, serde_json::Value)>>,
    /// Stands for the terminal command, which is not the window.
    pub terminal: std::sync::atomic::AtomicBool,
}

impl Quiet {
    pub(crate) fn signals(&self) -> Vec<(String, serde_json::Value)> {
        self.signals.lock().unwrap().clone()
    }
}

impl Ui for Quiet {
    fn event(&self, _event: &Event) {}
    fn turn(&self, _turn: TurnState) {}
    fn activity(&self, _activity: &AgentActivity) {}
    fn signal(&self, topic: &str, payload: &serde_json::Value) {
        self.signals.lock().unwrap().push((topic.into(), payload.clone()));
    }
    fn is_window(&self) -> bool {
        !self.terminal.load(std::sync::atomic::Ordering::SeqCst)
    }
}

pub(crate) struct Bench {
    pub engine: Arc<Engine>,
    pub ui: Arc<Quiet>,
    _data: Folder,
}

/// An engine on a folder of its own. `council` is the text of its `council.json`; "" is a new one.
pub(crate) fn temp_engine(council: &str) -> Bench {
    build(council, |engine| engine)
}

/// What an AI answers: who it is, and the conversation it was given.
type Script = dyn Fn(&str, &[Event]) -> String + Send + Sync;

/// An answer that stands for the provider refusing because the allowance is used up.
pub(crate) const LIMIT: &str = "You have hit your usage limit";

/// `temp_engine` whose AIs answer with what `script` writes. Everything after an answer is real:
/// the notes, the hooks, the switches.
pub(crate) fn played(council: &str, script: impl Fn(&str, &[Event]) -> String + Send + Sync + 'static) -> Bench {
    let script: Arc<Script> = Arc::new(script);
    build(council, |engine| engine.with_host(Box::new(move |engine, pending| {
        Arc::new(Played { script: script.clone(), real: engine.real_host(pending) })
    })))
}

fn build(council: &str, finish: impl FnOnce(Engine) -> Engine) -> Bench {
    let data = temp("bench");
    if !council.is_empty() {
        std::fs::write(data.0.join("council.json"), council).unwrap();
    }
    let ui = Arc::new(Quiet::default());
    let engine = Engine::open(&data.0, ui.clone(), Box::new(|task| { tokio::spawn(task); })).unwrap();
    Bench { engine: Arc::new(finish(engine)), ui, _data: data }
}

impl Bench {
    /// Waits until some conversation is as `done` says, and fails after a while if it never is.
    pub(crate) async fn until(&self, done: impl Fn(&[Event]) -> bool) {
        for _ in 0..3_000 {
            if self.engine.store.list().iter().any(|meta| done(&self.engine.store.load(&meta.id).unwrap_or_default())) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("it never came to that: {:?}", self.engine.store.list().iter().map(|meta| self.texts(&meta.id)).collect::<Vec<_>>());
    }

    /// Waits until nobody is answering in `conversation`.
    pub(crate) async fn idle(&self, conversation: &str) {
        for _ in 0..3_000 {
            if !self.engine.busy(conversation) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the turn never ended");
    }

    /// What was said in `conversation`, notes included.
    pub(crate) fn texts(&self, conversation: &str) -> Vec<String> {
        self.engine.store.load(conversation).unwrap().into_iter().map(|event| event.text).collect()
    }
}

struct Played {
    script: Arc<Script>,
    real: Arc<dyn council::Host>,
}

impl council::Host for Played {
    fn ask(&self, agent: &'static Agent, _answer: u32, _rounds: u32, events: Vec<Event>, cancel: CancellationToken) -> council::Reply {
        // Beside the turn, as a real AI answers: a script may take its time, and can be stopped.
        let script = self.script.clone();
        Box::pin(async move {
            let text = tokio::select! {
                text = tokio::task::spawn_blocking(move || script(agent.id, &events)) => text.expect("the script of the made-up AIs failed"),
                () = cancel.cancelled() => return Err("stopped".into()),
            };
            if text == LIMIT { return Err(text); }
            Ok(council::CompletedReply::from(AgentReply { text, usage: None, model: None }))
        })
    }
    fn event(&self, event: &Event) { self.real.event(event); }
    fn thinking(&self, agents: Vec<String>, round: u32) { self.real.thinking(agents, round); }
    fn installed(&self, _agent: &'static Agent) -> bool { true }
    fn remember(&self, _agent: &'static Agent, _reply: &str) -> Option<String> { None }
    fn after_answer(&self, agent: &'static Agent, reply: &str, event: &Event, stop: &CancellationToken) -> After {
        self.real.after_answer(agent, reply, event, stop)
    }
    fn fact(&self, kind: &'static str, fields: serde_json::Value) { self.real.fact(kind, fields); }
    fn sits_out(&self, agent: &'static Agent) -> Option<String> { self.real.sits_out(agent) }
    fn may_answer(&self, agent: &'static Agent) -> bool { self.real.may_answer(agent) }
}

// The sample feature. It has a line in each table in test builds only, so that the tests go the
// whole way round: switch, hook, section, guide, question.

/// The switch of the sample feature.
pub(crate) const SAMPLE: &str = "sample_feature";

pub(crate) const FLAG: Flag = Flag {
    id: SAMPLE, title: "Sample feature", note: "Only in the tests.", pane: "council", needs: "", widens_ai: true,
};

pub(crate) const HOOK: Hook = Hook {
    switch: Some(SAMPLE),
    run: |answer| {
        if !answer.event.text.starts_with("SAMPLE:") {
            return After::default();
        }
        assert!(!answer.event.text.contains("break"), "the sample hook has a mistake in it");
        After {
            notes: vec![format!("The sample hook read {}.", answer.agent.id)],
            later: vec![Box::pin(async { vec!["The sample hook finished.".to_string()] })],
        }
    },
};

pub(crate) const SYSTEM_SECTION: Section = Section {
    name: "sample-system", place: Place::System, switch: Some(SAMPLE), max_chars: 200, local_chars: 100,
    // The count would break the caching rule if a System section were given the messages.
    text: |ask| format!("\n\nSAMPLE FEATURE\nIt is on for {} ({} messages).", ask.agent.id, ask.events.len()),
};

pub(crate) const LIVE_SECTION: Section = Section {
    name: "sample-live", place: Place::Live, switch: Some(SAMPLE), max_chars: 200, local_chars: 100,
    text: |ask| format!("\n\nSAMPLE STATUS\n{} message(s) so far.", ask.events.len()),
};

pub(crate) const GUIDE: ExtraGuide = ExtraGuide {
    switch: Some(SAMPLE),
    name: "sample",
    offers: "a sample that only the tests know",
    words: &["samovar"],
    phrases: &["tea urn"],
    marks: &["```sample"],
    offered: |ctx| ctx.workspace.is_some(),
    text: || "\n\nSamples: write one closed `sample` fence.".into(),
};

/// What the sample feature did or was refused, with its conversation. One list for all tests.
pub(crate) static ASKED: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

fn tidy(action: &serde_json::Value) -> &str {
    action["tidy"].as_str().unwrap_or_default()
}

pub(crate) const ASKER: Asker = Asker {
    feature: SAMPLE,
    words: |action| match action["tidy"].as_str() {
        Some("") | None => Err("Only a folder can be tidied.".into()),
        Some(folder) => Ok(format!("tidy the folder {folder}")),
    },
    approved: |_, approved: Approved| {
        assert!(tidy(approved.action()) != "break", "the sample feature fails while it acts");
        ASKED.lock().unwrap().push((approved.conversation().into(), format!("approved {}", tidy(approved.action()))));
    },
    denied: |_, conversation, action| ASKED.lock().unwrap().push((conversation.into(), format!("denied {}", tidy(action)))),
};
