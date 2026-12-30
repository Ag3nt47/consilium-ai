//! Work that features do by themselves while the app is open, started from one place.
//!
//! `start_all` is called once, when the window opens. The terminal command does not call it.
//!
//! To add work that looks at something now and then, put a line in `WATCHERS` under your lane's
//! anchor. The loop, the switch and the thread are taken care of here. Such a step:
//! - says nothing on its first pass (`first` is true) about what was already so before it;
//! - keeps what it must remember in its own file, so a restart neither repeats nor loses a notice;
//! - before it posts into a conversation, leaves alone those that are held or copied from another
//!   computer (`Engine::held`, `peer_sync::is_mirror`).
//!
//! Work with another shape (a listener, say) is started by a line in `start_all` with
//! `engine.background(..)`. If it has to be ended with the app, its end goes into `stop_all`.

use crate::engine::Engine;
use std::sync::Arc;
use std::time::Duration;

#[allow(dead_code, reason = "for the watchers that features add under their lanes")]
pub struct Watcher {
    pub name: &'static str,
    /// The feature that switches it on, or None for one that has another switch of its own.
    pub switch: Option<&'static str>,
    pub every: Duration,
    /// One look. It runs on a thread where reading files and waiting are fine. `first` is true on
    /// the first look after the app started or the feature was switched on.
    pub step: fn(&Arc<Engine>, first: bool),
}

pub const WATCHERS: &[Watcher] = &[
    // lane: safety-exec
    // lane: deconstruct-agents
    Watcher { name: "proposals", switch: None, every: crate::proposals::EVERY, step: crate::proposals::step },
    Watcher { name: "new council members", switch: Some(crate::ai_onboarding::SWITCH), every: crate::ai_onboarding::EVERY, step: crate::ai_onboarding::step },
    // lane: routing-eval
    Watcher { name: "checks after cloud work", switch: Some(crate::preflight::SWITCH), every: Duration::from_secs(3), step: crate::preflight::step },
    Watcher { name: "mentor reports", switch: Some(crate::mentor::SWITCH), every: Duration::from_secs(3), step: crate::mentor::step },
    Watcher { name: "measured records", switch: Some(crate::self_profile::SWITCH), every: Duration::from_secs(300), step: crate::self_profile::step },
    Watcher { name: "efficiency benchmark", switch: Some(crate::prompt_bench::SWITCH), every: Duration::from_secs(1800), step: crate::prompt_bench::step },
    Watcher { name: "council rounds", switch: None, every: Duration::from_secs(2), step: crate::council_rounds::step },
    // lane: retrieval-proofs
    Watcher { name: "the search of files", switch: None, every: Duration::from_secs(30), step: crate::library::tend },
    // lane: mesh-storage
    Watcher { name: "mesh", switch: None, every: Duration::from_secs(5), step: crate::mesh::step },
    Watcher { name: "workers", switch: Some(crate::workers::SWITCH), every: Duration::from_secs(5), step: crate::workers::step },
    Watcher { name: "fleet votes", switch: Some(crate::fleet_votes::SWITCH), every: Duration::from_secs(5), step: crate::fleet_votes::step },
    // lane: bridges-vault
    // lane: ui-browser-spatial
    Watcher { name: "browser plans", switch: Some(crate::web_agent::SWITCH), every: Duration::from_secs(1), step: crate::web_agent::step },
    // lane: security-compliance
    Watcher { name: "defence drills", switch: Some(crate::defence_drills::SWITCH), every: Duration::from_secs(3600), step: crate::defence_drills::step },
    Watcher { name: "repair loop", switch: Some(crate::repair_loop::SWITCH), every: Duration::from_secs(10), step: crate::repair_loop::step },
    Watcher { name: "change review", switch: Some(crate::change_review::SWITCH), every: Duration::from_secs(30), step: crate::change_review::step },
    // lane: self-improvement
    Watcher { name: "idle maintenance", switch: Some(crate::idle_maintenance::SWITCH), every: Duration::from_secs(60), step: crate::idle_maintenance::step },
    Watcher { name: "file claims", switch: Some(crate::file_claims::SWITCH), every: Duration::from_secs(20), step: crate::file_claims::step },
    Watcher { name: "repair feedback", switch: Some(crate::repair_feedback::SWITCH), every: Duration::from_secs(3), step: crate::repair_feedback::step },
    Watcher { name: "step times", switch: Some(crate::step_times::SWITCH), every: Duration::from_secs(60), step: crate::step_times::step },
    Watcher { name: "bugs and fixes found", switch: Some(crate::fixes_found::SWITCH), every: crate::fixes_found::EVERY, step: crate::fixes_found::step },
];

/// Starts everything that features do by themselves.
pub fn start_all(engine: &Arc<Engine>) {
    for watcher in WATCHERS {
        engine.background(watch(engine.clone(), watcher));
    }
    // lane: safety-exec
    engine.background(crate::live_runs::serve(engine.clone()));
    // lane: deconstruct-agents
    // lane: routing-eval
    // lane: retrieval-proofs
    // lane: mesh-storage
    crate::fleet_votes::ready(engine);
    // lane: bridges-vault
    engine.background(crate::gateway::serve(engine.clone()));
    engine.background(crate::messenger::serve(engine.clone()));
    crate::window_engine::set(engine);
    engine.background(crate::vault::open_early(engine.clone()));
    // lane: ui-browser-spatial
    // lane: security-compliance
    engine.background(crate::link::hybrid::follow_switch(engine.clone()));
    // lane: self-improvement
    engine.background(crate::step_times::stop_when_off(engine.clone()));
}

/// Ends what must not outlive the app: child processes, containers, listeners. Called once as the
/// app quits, on the window's thread, so each line is quick.
pub fn stop_all() {
    // lane: safety-exec
    // lane: deconstruct-agents
    // lane: routing-eval
    // lane: retrieval-proofs
    // lane: mesh-storage
    crate::workers::stop_all();
    crate::peer_sync::fold_at_exit();
    // lane: bridges-vault
    crate::gateway::stop();
    // lane: ui-browser-spatial
    crate::web_agent::stop_all();
    // lane: security-compliance
    // lane: self-improvement
}

/// Looks every so often for as long as the app runs, and at once when a switch is changed. A step
/// that fails is reported and tried again next time.
async fn watch(engine: Arc<Engine>, watcher: &'static Watcher) {
    let mut switches = crate::features::changes();
    let mut first = true;
    loop {
        let on = crate::features::allows(&engine.data, watcher.switch);
        if on {
            let (engine, step) = (engine.clone(), watcher.step);
            match tokio::task::spawn_blocking(move || step(&engine, first)).await {
                Ok(()) => first = false,
                // A first look that failed has not seen what was there, so the next is a first too.
                // Otherwise it would announce everything old as new.
                Err(error) => eprintln!("{}: {error}", watcher.name),
            }
        } else {
            first = true;
        }
        let next = tokio::time::sleep(watcher.every);
        tokio::pin!(next);
        loop {
            tokio::select! {
                _ = &mut next => break,
                changed = switches.changed() => {
                    // Another feature's switch is no reason for a look of one that is running.
                    if changed.is_err() || crate::features::allows(&engine.data, watcher.switch) != on {
                        break;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{temp_engine, SAMPLE};
    use std::sync::Mutex;

    #[test]
    fn every_watcher_names_a_switch_that_exists_and_leaves_time_between_two_looks() {
        for (at, watcher) in WATCHERS.iter().enumerate() {
            assert!(WATCHERS[..at].iter().all(|other| other.name != watcher.name), "{}", watcher.name);
            assert!(watcher.switch.is_none_or(|id| crate::features::FLAGS.iter().any(|flag| flag.id == id)), "{}", watcher.name);
            assert!(watcher.every >= Duration::from_secs(1), "{}", watcher.name);
        }
    }

    static LOOKS: Mutex<Vec<bool>> = Mutex::new(Vec::new());
    static SLOW: Watcher = Watcher {
        name: "test", switch: Some(SAMPLE), every: Duration::from_secs(3_600),
        step: |_, first| {
            LOOKS.lock().unwrap().push(first);
            if first { panic!("a step that fails is tried again") }
        },
    };

    async fn looks(count: usize) -> Vec<bool> {
        for _ in 0..3_000 {
            if LOOKS.lock().unwrap().len() >= count { break; }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        LOOKS.lock().unwrap().clone()
    }

    /// A watcher that looks once an hour still starts the moment its feature is switched on.
    #[tokio::test]
    async fn a_watcher_waits_for_its_switch_and_starts_at_once() {
        let bench = temp_engine("");
        let data = bench.engine.data.clone();
        let running = tokio::spawn(watch(bench.engine.clone(), &SLOW));
        tokio::time::sleep(Duration::from_millis(80)).await;
        assert!(LOOKS.lock().unwrap().is_empty(), "off, it does nothing");
        crate::features::set(&data, SAMPLE, true).unwrap();
        assert_eq!(looks(1).await, [true]);
        // Another switch does not make it look again, and it is still alive after its failure.
        crate::features::set(&data, "turn_facts", true).unwrap();
        tokio::time::sleep(Duration::from_millis(80)).await;
        assert_eq!(LOOKS.lock().unwrap().len(), 1);
        // Off for a moment and on again. A busy computer can miss a short moment, so it gets a few.
        for pause in [80, 400, 2_000, 8_000] {
            if LOOKS.lock().unwrap().len() > 1 { break; }
            crate::features::set(&data, SAMPLE, false).unwrap();
            tokio::time::sleep(Duration::from_millis(pause)).await;
            crate::features::set(&data, SAMPLE, true).unwrap();
            tokio::time::sleep(Duration::from_millis(pause)).await;
        }
        assert_eq!(looks(2).await, [true, true], "switched on again, it starts afresh");
        running.abort();
    }

    static FLAKY_LOOKS: Mutex<Vec<bool>> = Mutex::new(Vec::new());
    static FLAKY: Watcher = Watcher {
        name: "flaky", switch: None, every: Duration::from_millis(20),
        step: |_, first| {
            let mut looks = FLAKY_LOOKS.lock().unwrap_or_else(|e| e.into_inner());
            looks.push(first);
            assert!(looks.len() > 1, "the first look fails");
        },
    };

    #[tokio::test]
    async fn a_first_look_that_failed_is_made_again_as_a_first_look() {
        let bench = temp_engine("");
        let running = tokio::spawn(watch(bench.engine.clone(), &FLAKY));
        let seen = || FLAKY_LOOKS.lock().unwrap_or_else(|e| e.into_inner()).clone();
        for _ in 0..3_000 {
            if seen().len() >= 3 { break; }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        running.abort();
        assert_eq!(seen()[..3], [true, true, false]);
    }

    #[tokio::test]
    async fn starting_and_stopping_everything_is_safe_with_nothing_switched_on() {
        let bench = temp_engine("");
        start_all(&bench.engine);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(bench.engine.store.list().is_empty() && bench.ui.signals().is_empty());
        stop_all();
    }
}
