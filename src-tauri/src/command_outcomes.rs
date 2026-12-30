//! Reconcile durable command receipts with saved results before returning a chat.

use crate::{
    council::CONSILIUM,
    runcmd,
    store::{Event, Store},
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, Weak},
};

type ConversationKey = (PathBuf, String);
type ReconciliationLocks = HashMap<ConversationKey, Weak<Mutex<()>>>;

fn conversation_lock(store: &Store, conversation: &str) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<ReconciliationLocks>> = OnceLock::new();
    let mut locks = LOCKS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    locks.retain(|_, lock| lock.strong_count() > 0);
    let key = (store.dir().to_path_buf(), conversation.to_owned());
    if let Some(lock) = locks.get(&key).and_then(Weak::upgrade) {
        return lock;
    }
    let lock = Arc::new(Mutex::new(()));
    locks.insert(key, Arc::downgrade(&lock));
    lock
}

/// Positive cache only: a reference absent here still uses the canonical live check below.
/// Scan human result text once rather than searching/reloading the entire chat per old box.
fn handled_references(events: &[Event]) -> HashSet<String> {
    const PREFIX: &str = "(command ref ";
    let mut references = HashSet::new();
    for event in events {
        if event.sender == "human" && event.kind == "message" {
            for closed in event.text.split_inclusive(')') {
                if !closed.ends_with(')') {
                    continue;
                }
                // An outer/malformed prefix can use the canonical fallback. Cache the
                // innermost candidate once, without rescanning overlapping suffixes.
                if let Some(start) = closed.rfind(PREFIX) {
                    references.insert(closed[start..].to_owned());
                }
            }
        } else if event.sender == CONSILIUM && event.kind == "system" {
            if let Some(reference) = event
                .text
                .strip_prefix(runcmd::UNKNOWN_OUTCOME)
                .and_then(|text| text.strip_prefix('\n'))
            {
                if reference.starts_with(PREFIX)
                    && reference.ends_with(')')
                    && !reference.contains('\n')
                {
                    references.insert(reference.to_owned());
                }
            }
        }
    }
    references
}

/// Reload, classify and append under one conversation lock. A failed note append
/// leaves the receipt intact and still returns the chat; later loads retry it.
/// Production supplies the live claim check and Engine's note-persistence path.
pub fn load_reconciled(
    store: &Store,
    receipts: &Path,
    conversation: &str,
    running: impl Fn(&str, usize) -> bool,
    mut append_note: impl FnMut(&str) -> Result<(), String>,
) -> Result<Vec<Event>, String> {
    let lock = conversation_lock(store, conversation);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let events = store.load(conversation)?;
    let handled = handled_references(&events);
    let mut looked_again = false;

    for event in &events {
        if event.kind != "message"
            || event.sender == "human"
            || event.sender == CONSILIUM
        {
            continue;
        }
        for (index, _) in runcmd::fenced_blocks(&event.text).iter().enumerate() {
            // Durable results already in this snapshot cannot become unresolved. In a chat
            // with thousands of completed boxes this skips thousands of full-log reloads.
            if handled.contains(&runcmd::reference(&event.id, index)) {
                continue;
            }
            // A linked AI's box has a receipt only if the person ran it on this computer.
            // Claims precede receipts and remain held until result persistence finishes.
            if !runcmd::was_started(receipts, conversation, &event.id, index)
                || running(&event.id, index)
            {
                continue;
            }
            // A result may have been saved since the initial load, before claim release.
            looked_again = true;
            let current = store.load(conversation)?;
            if !runcmd::handled(&current, &event.id, index) {
                let text = runcmd::unknown_outcome_note(&event.id, index);
                if let Err(err) = append_note(&text) {
                    eprintln!(
                        "consilium: couldn't save outcome-unknown note for {}#{index}: {err}",
                        event.id
                    );
                }
            }
        }
    }

    // Nearly always no command was in question, and then a long chat is read once. What somebody
    // else adds meanwhile reaches the window as it happens.
    if looked_again { store.load(conversation) } else { Ok(events) }
}

/// Keep the active claim through execution and result persistence. On failure,
/// release it before reconciliation and preserve the original phase's error.
pub async fn run_and_record<O, T, Execute, Execution, Persist, Reconcile>(
    guard: runcmd::RunGuard,
    execute: Execute,
    persist: Persist,
    reconcile: Reconcile,
) -> Result<T, String>
where
    Execute: FnOnce() -> Execution,
    Execution: std::future::Future<Output = Result<O, String>>,
    Persist: FnOnce(O) -> Result<T, String>,
    Reconcile: FnOnce(),
{
    let result = match execute().await {
        Ok(outcome) => persist(outcome),
        Err(error) => Err(error),
    };
    drop(guard);
    if result.is_err() {
        reconcile();
    }
    result
}

#[cfg(test)]
#[path = "conversation_open_cost_tests.rs"]
mod open_cost_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc, time::Duration};

    struct Fixture {
        root: PathBuf,
        store: Store,
        conversation: String,
        command: Event,
    }

    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!(
                "consilium-command-outcomes-{}",
                uuid::Uuid::new_v4()
            ));
            let store = Store::new(root.join("conversations")).unwrap();
            let conversation = store.create("outcome tests").unwrap().id;
            let fence = char::from(96).to_string().repeat(3);
            let shell = if cfg!(target_os = "windows") {
                "powershell"
            } else {
                "bash"
            };
            let text = format!("{fence}{shell}\necho ready\n{fence}");
            let command = store
                .append(&conversation, "gpt", "message", vec![], &text)
                .unwrap();
            let fixture = Self {
                root,
                store,
                conversation,
                command,
            };
            runcmd::mark_started(
                &fixture.receipts(),
                &fixture.conversation,
                &fixture.command.id,
                0,
            )
            .unwrap();
            fixture
        }

        fn receipts(&self) -> PathBuf {
            self.root.join("run-started")
        }

        fn save_note(&self, text: &str) -> Result<(), String> {
            self.store
                .append(&self.conversation, CONSILIUM, "system", vec![], text)
                .map(|_| ())
        }

        fn reconcile(&self) -> Vec<Event> {
            load_reconciled(
                &self.store,
                &self.receipts(),
                &self.conversation,
                |_, _| false,
                |text| self.save_note(text),
            )
            .unwrap()
        }

        fn count_notes(&self, events: &[Event]) -> usize {
            let expected = runcmd::unknown_outcome_note(&self.command.id, 0);
            events
                .iter()
                .filter(|e| e.sender == CONSILIUM && e.kind == "system" && e.text == expected)
                .count()
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let temp = std::env::temp_dir();
            let expected_name = self
                .root
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("consilium-command-outcomes-"));
            if self.root.parent() == Some(temp.as_path()) && expected_name {
                let _ = std::fs::remove_dir_all(&self.root);
            }
        }
    }

    async fn assert_failed_lifecycle(execution_fails: bool) {
        let f = Fixture::new();
        let events = f.store.load(&f.conversation).unwrap();
        let (_, _, guard) = runcmd::take(&events, &f.command.id, 0).unwrap();
        let executions = std::cell::Cell::new(0usize);
        let persistences = std::cell::Cell::new(0usize);
        let reconciliations = std::cell::Cell::new(0usize);

        let result: Result<(), String> = run_and_record(
            guard,
            || {
                executions.set(executions.get() + 1);
                assert!(runcmd::is_running(&f.conversation, &f.command.id, 0));
                assert!(runcmd::was_started(
                    &f.receipts(),
                    &f.conversation,
                    &f.command.id,
                    0,
                ));
                std::future::ready(if execution_fails {
                    Err("injected execution failure".to_owned())
                } else {
                    Ok("executed outcome")
                })
            },
            |outcome| {
                persistences.set(persistences.get() + 1);
                assert_eq!(outcome, "executed outcome");
                assert!(runcmd::is_running(&f.conversation, &f.command.id, 0));
                Err("injected result-save failure".to_owned())
            },
            || {
                reconciliations.set(reconciliations.get() + 1);
                assert!(!runcmd::is_running(&f.conversation, &f.command.id, 0));
                assert!(runcmd::was_started(
                    &f.receipts(),
                    &f.conversation,
                    &f.command.id,
                    0,
                ));
                let events = load_reconciled(
                    &f.store,
                    &f.receipts(),
                    &f.conversation,
                    |id, index| runcmd::is_running(&f.conversation, id, index),
                    |text| f.save_note(text),
                )
                .unwrap();
                assert_eq!(f.count_notes(&events), 1);
            },
        )
        .await;

        let expected = if execution_fails {
            "injected execution failure"
        } else {
            "injected result-save failure"
        };
        assert_eq!(result, Err(expected.to_owned()));
        assert_eq!(executions.get(), 1);
        assert_eq!(persistences.get(), usize::from(!execution_fails));
        assert_eq!(reconciliations.get(), 1, "reconcile before returning");
        assert!(!runcmd::is_running(&f.conversation, &f.command.id, 0));
        assert!(runcmd::was_started(
            &f.receipts(),
            &f.conversation,
            &f.command.id,
            0,
        ));
        assert!(
            runcmd::mark_started(&f.receipts(), &f.conversation, &f.command.id, 0,).is_err(),
            "the receipt must prevent command re-execution"
        );
        assert_eq!(f.count_notes(&f.reconcile()), 1);
        assert_eq!(f.count_notes(&f.reconcile()), 1);
    }

    #[tokio::test]
    async fn execution_failure_releases_claim_and_reconciles_immediately() {
        assert_failed_lifecycle(true).await;
    }

    #[tokio::test]
    async fn result_save_failure_releases_claim_and_reconciles_immediately() {
        assert_failed_lifecycle(false).await;
    }

    #[test]
    fn concurrent_reconciliation_saves_once_without_blocking_other_chats() {
        let fixture = Fixture::new();
        let unrelated = fixture.store.create("unrelated").unwrap().id;
        std::thread::scope(|scope| {
            let f = &fixture;
            let (entered_tx, entered_rx) = mpsc::channel();
            let (release_tx, release_rx) = mpsc::channel();
            let first = scope.spawn(move || {
                load_reconciled(
                    &f.store,
                    &f.receipts(),
                    &f.conversation,
                    |_, _| false,
                    |text| {
                        entered_tx.send(()).unwrap();
                        release_rx.recv_timeout(Duration::from_secs(10)).unwrap();
                        f.save_note(text)
                    },
                )
            });
            entered_rx.recv_timeout(Duration::from_secs(10)).unwrap();

            let (started_tx, started_rx) = mpsc::channel();
            let (done_tx, done_rx) = mpsc::channel();
            let second = scope.spawn(move || {
                started_tx.send(()).unwrap();
                let result = load_reconciled(
                    &f.store,
                    &f.receipts(),
                    &f.conversation,
                    |_, _| false,
                    |text| f.save_note(text),
                );
                done_tx.send(()).unwrap();
                result
            });
            started_rx.recv_timeout(Duration::from_secs(10)).unwrap();

            let (other_tx, other_rx) = mpsc::channel();
            let other = scope.spawn(move || {
                let result = load_reconciled(
                    &f.store,
                    &f.receipts(),
                    &unrelated,
                    |_, _| false,
                    |_| panic!("empty chat needs no note"),
                );
                other_tx.send(()).unwrap();
                result
            });

            let second_finished_early = done_rx.recv_timeout(Duration::from_millis(100)).is_ok();
            let other_finished = other_rx.recv_timeout(Duration::from_secs(2)).is_ok();
            release_tx.send(()).unwrap();
            first.join().unwrap().unwrap();
            second.join().unwrap().unwrap();
            other.join().unwrap().unwrap();

            assert!(
                !second_finished_early,
                "same-chat reconciliation must wait for the first append"
            );
            assert!(
                other_finished,
                "another chat must not wait for this chat's lock"
            );
        });
        assert_eq!(fixture.count_notes(&fixture.reconcile()), 1);
    }

    #[test]
    fn failed_note_save_keeps_chat_readable_and_receipt_blocks_reexecution() {
        let f = Fixture::new();
        let mut attempts = 0;
        let events = load_reconciled(
            &f.store,
            &f.receipts(),
            &f.conversation,
            |_, _| false,
            |_| {
                attempts += 1;
                Err("injected append failure".into())
            },
        )
        .unwrap();

        assert_eq!(attempts, 1);
        assert_eq!(events.len(), 1, "chat remains readable");
        assert_eq!(f.count_notes(&events), 0);
        assert!(runcmd::was_started(
            &f.receipts(),
            &f.conversation,
            &f.command.id,
            0
        ));
        assert!(runcmd::mark_started(&f.receipts(), &f.conversation, &f.command.id, 0).is_err());

        let now = crate::store::now_ms();
        assert!(crate::autocontinue::pending_boxes(&events, now, |_, _| {
            false
        }));
        assert!(!crate::autocontinue::pending_boxes(
            &events,
            now,
            |id, index| { runcmd::was_started(&f.receipts(), &f.conversation, id, index) }
        ));

        assert_eq!(f.count_notes(&f.reconcile()), 1);
        assert_eq!(
            f.count_notes(&f.reconcile()),
            1,
            "successful retry stays idempotent"
        );
    }

    #[test]
    fn result_saved_after_initial_load_prevents_an_unknown_note() {
        let f = Fixture::new();
        let report = format!(
            "Ran command from GPT's message:\n(no output)\n{}",
            runcmd::reference(&f.command.id, 0),
        );
        let events = load_reconciled(
            &f.store,
            &f.receipts(),
            &f.conversation,
            |_, _| {
                // Model result persistence between the initial load and claim release.
                f.store
                    .append(&f.conversation, "human", "message", vec![], &report)
                    .unwrap();
                false
            },
            |_| panic!("a saved result must prevent the unknown note"),
        )
        .unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(f.count_notes(&events), 0);
        assert!(runcmd::handled(&events, &f.command.id, 0));
    }

    #[test]
    fn a_linked_command_started_here_without_a_result_gets_the_unknown_note() {
        let f = Fixture::new();
        let linked = f.store.append_imported_with_trigger(
            &f.conversation, "claude", "message", vec![], &f.command.text,
            Some("MSI-AGENT47".into()), Some("ev:peer-node/original-1".into()), None, None,
        ).unwrap();
        let note = runcmd::unknown_outcome_note(&linked.id, 0);
        assert!(!f.reconcile().iter().any(|e| e.text == note), "never started here");
        runcmd::mark_started(&f.receipts(), &f.conversation, &linked.id, 0).unwrap();
        for _ in 0..2 {
            assert_eq!(f.reconcile().iter().filter(|e| e.text == note).count(), 1);
        }
    }

    #[test]
    fn active_claim_is_excluded_until_it_is_released() {
        let f = Fixture::new();
        let events = load_reconciled(
            &f.store,
            &f.receipts(),
            &f.conversation,
            |_, _| true,
            |_| panic!("active command must not be classified unknown"),
        )
        .unwrap();
        assert_eq!(f.count_notes(&events), 0);
        assert_eq!(f.count_notes(&f.reconcile()), 1);
    }

    #[test]
    fn saved_timeout_report_with_empty_output_is_already_handled() {
        let f = Fixture::new();
        let report = format!(
            "Ran command from GPT's message (stopped after 10 minutes without finishing):\n(no output)\n{}",
            runcmd::reference(&f.command.id, 0),
        );
        f.store
            .append(&f.conversation, "human", "message", vec![], &report)
            .unwrap();
        let events = f.reconcile();
        assert_eq!(f.count_notes(&events), 0);
        assert!(runcmd::handled(&events, &f.command.id, 0));
    }

    #[test]
    fn settled_history_needs_no_live_command_or_receipt_rechecks() {
        let f = Fixture::new();
        let mut commands = vec![f.command.clone()];
        for _ in 1..64 {
            let command = f
                .store
                .append(&f.conversation, "gpt", "message", vec![], &f.command.text)
                .unwrap();
            runcmd::mark_started(&f.receipts(), &f.conversation, &command.id, 0).unwrap();
            commands.push(command);
        }
        let report = commands
            .iter()
            .map(|event| runcmd::reference(&event.id, 0))
            .collect::<Vec<_>>()
            .join("\n");
        f.store
            .append(&f.conversation, "human", "message", vec![], &report)
            .unwrap();
        let events = load_reconciled(
            &f.store,
            &f.receipts(),
            &f.conversation,
            |_, _| panic!("a saved result does not need a live claim check"),
            |_| panic!("settled history needs no new note"),
        )
        .unwrap();
        assert_eq!(events.len(), 65);
        assert_eq!(f.count_notes(&events), 0);
    }

    #[test]
    fn exact_unknown_notes_are_settled_without_live_rechecks() {
        let f = Fixture::new();
        f.save_note(&runcmd::unknown_outcome_note(&f.command.id, 0))
            .unwrap();
        let events = load_reconciled(
            &f.store,
            &f.receipts(),
            &f.conversation,
            |_, _| panic!("the exact durable unknown note already settles this box"),
            |_| panic!("the existing note must not be duplicated"),
        )
        .unwrap();
        assert_eq!(f.count_notes(&events), 1);
    }

    #[test]
    fn ai_text_and_noncanonical_system_notes_do_not_settle_commands() {
        let f = Fixture::new();
        let reference = runcmd::reference(&f.command.id, 0);
        f.store
            .append(
                &f.conversation,
                "gpt",
                "message",
                vec![],
                &format!("Ran command {reference}"),
            )
            .unwrap();
        f.save_note(&format!(
            "{}\n{reference}\nExtra untrusted text",
            runcmd::UNKNOWN_OUTCOME
        ))
        .unwrap();
        assert_eq!(f.count_notes(&f.reconcile()), 1);
    }
}
