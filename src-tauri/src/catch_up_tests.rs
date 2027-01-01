use super::*;
use crate::store::now_ms;
use std::sync::Arc;

struct Quiet;
impl crate::engine::Ui for Quiet {
    fn event(&self, _e: &Event) {}
    fn turn(&self, _t: crate::engine::TurnState) {}
    fn activity(&self, _a: &crate::engine::AgentActivity) {}
}

struct Bench(std::path::PathBuf, Engine);
impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn bench() -> Bench {
    let dir = std::env::temp_dir().join(format!("consilium-catch-up-{}", uuid::Uuid::new_v4()));
    let engine = Engine::open(&dir, Arc::new(Quiet), Box::new(|_| {})).unwrap();
    Bench(dir, engine)
}

impl Bench {
    fn say(&self, conversation: &str, sender: &str, kind: &str, text: &str) -> Event {
        self.1.store.append(conversation, sender, kind, vec![], text).unwrap()
    }
    fn ran(&self, conversation: &str, code: &str, exit: i32) {
        let shell = if cfg!(windows) { "powershell" } else { "bash" };
        let event = self.say(conversation, "claude", "message", &format!("Next.\n```{shell}\n{code}\n```"));
        let how = if exit == 0 { "exit 0, succeeded" } else { "exit 1, failed" };
        self.say(conversation, "human", "message", &format!("Ran command from Claude's message ({how}, 0.1 s):\n```text\nx\n```\n(command ref {}#0)", event.id));
    }
}

/// Lets the clock move on, so that "after" is after.
fn moment() -> u64 {
    std::thread::sleep(std::time::Duration::from_millis(5));
    let now = now_ms();
    std::thread::sleep(std::time::Duration::from_millis(5));
    now
}

#[test]
fn only_what_happened_since_is_told_and_what_went_wrong_comes_first() {
    let bench = bench();
    let [site, shed, old] = ["Site", "Shed", "Old"].map(|title| bench.1.store.create(title).unwrap().id);
    bench.say(&old, "claude", "message", "Long done.");
    bench.ran(&site, "npm run old", 1);
    let left = moment();
    assert!(since(&bench.1, left, now_ms()).chats.is_empty());

    bench.ran(&site, "npm test", 1);
    bench.ran(&site, "npm run build", 1);
    bench.ran(&site, "npm run build", 0);
    bench.say(&shed, "gpt", "message", "```text\nnoise\n```\n## The shed is **red** now\nMore.");
    let told = since(&bench.1, left, now_ms());
    assert_eq!(told.chats.iter().map(|chat| chat.title.as_str()).collect::<Vec<_>>(), ["Site", "Shed"], "the failure first, though the other is newer");
    let chat = &told.chats[0];
    assert_eq!((chat.commands, chat.failed_total, chat.failed.as_slice()), (3, 1, ["npm test".to_string()].as_slice()));
    assert_eq!((chat.replies, chat.by.as_slice()), (3, ["claude".to_string()].as_slice()));
    assert_eq!(told.chats[1].newest.as_ref().unwrap().text, "The shed is **red** now");
    assert_eq!((told.unread, told.more, told.tasks_total), (0, 0, 0));
}

#[test]
fn what_only_the_person_wrote_is_not_news_to_them() {
    let bench = bench();
    let conversation = bench.1.store.create("Notes").unwrap().id;
    let left = moment();
    bench.say(&conversation, "human", "message", "A note to myself");
    assert!(since(&bench.1, left, now_ms()).chats.is_empty());
    bench.say(&conversation, "claude", "error", "The model did not answer.");
    let told = since(&bench.1, left, now_ms());
    assert_eq!((told.chats.len(), told.chats[0].errors, told.chats[0].newest.is_none()), (1, 1, true));
}

#[test]
fn secrets_are_masked_and_long_absences_are_capped() {
    let bench = bench();
    let conversation = bench.1.store.create("Keys").unwrap().id;
    let left = moment();
    let key = format!("ghp_{}", "a1B2".repeat(9));
    bench.ran(&conversation, &format!("curl -H 'Authorization: Bearer {key}' https://example.com"), 1);
    bench.say(&conversation, "claude", "message", &format!("The token is {key}."));
    let told = since(&bench.1, left, now_ms());
    assert!(!serde_json::to_string(&told).unwrap().contains(&key));
    let now = now_ms();
    assert_eq!(since(&bench.1, 0, now).since, now - MOST_MS);
}

#[test]
fn failures_and_warnings_survive_a_full_page_of_newer_finished_missions() {
    use mission::State;

    let chat = |latest: u64, states: &[State]| Chat {
        conversation: latest.to_string(), title: format!("Chat {latest}"), latest,
        replies: 1, by: vec!["claude".into()], newest: None, commands: 0,
        failed: vec![], failed_total: 0, cut_off: vec![], errors: 0,
        missions: states.iter().enumerate().map(|(i, &state)| mission::View {
            id: i.to_string(), goal: "Build".into(), done_when: vec![], state,
            started: 0, ended: Some(latest), tries: 1, report: None,
            undone: None, can_undo: false, no_undo: None,
        }).collect(),
    };
    let mut out = CatchUp::default();
    out.chats.push(Chat { commands: 1, failed_total: 1, failed: vec!["npm test".into()], ..chat(1, &[]) });
    out.chats.push(Chat { commands: 1, cut_off: vec!["build".into()], ..chat(2, &[]) });
    out.chats.push(chat(3, &[State::Finished, State::Gaps]));
    out.chats.push(Chat { errors: 1, ..chat(4, &[]) });
    out.chats.extend((0..MAX_CHATS).map(|i| chat(5 + i as u64, &[State::Finished])));
    out.chats.push(chat(100, &[]));

    select_chats(&mut out);

    assert_eq!((out.chats.len(), out.more), (MAX_CHATS, 5));
    let times: Vec<_> = out.chats.iter().map(|c| c.latest).collect();
    assert_eq!(&times[..4], &[2, 1, 4, 3], "command problems first, then warnings, newest in each group");
    assert_eq!(times[4], 4 + MAX_CHATS as u64, "the newest finished mission precedes ordinary replies");
    assert_eq!(times.last(), Some(&9), "the four oldest successes made room for unresolved work");
}
