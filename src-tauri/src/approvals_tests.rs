use super::*;
use crate::store::now_ms;

fn engine() -> (std::path::PathBuf, Engine) {
    struct Quiet;
    impl crate::engine::Ui for Quiet {
        fn event(&self, _e: &Event) {}
        fn turn(&self, _t: crate::engine::TurnState) {}
        fn activity(&self, _a: &crate::engine::AgentActivity) {}
    }
    let dir = std::env::temp_dir().join(format!("consilium-approvals-{}", uuid::Uuid::new_v4()));
    let engine = Engine::open(&dir, std::sync::Arc::new(Quiet), Box::new(|_| {})).unwrap();
    (dir, engine)
}

fn command(code: &str) -> String {
    format!("```{}\n{code}\n```", if cfg!(windows) { "powershell" } else { "bash" })
}

fn shown(waiting: &Waiting) -> Vec<(String, Kind, String)> {
    waiting.groups.iter().flat_map(|group| group.items.iter().map(|item| (group.title.clone(), item.kind, item.text.clone()))).collect()
}

#[test]
fn everything_waiting_in_every_chat_is_listed_once_and_leaves_when_it_is_answered() {
    let (dir, engine) = engine();
    let site = engine.store.create("Site").unwrap().id;
    let book = engine.store.create("Book").unwrap().id;
    engine.store.create("Quiet chat").unwrap();
    let say = |conv: &str, who: &str, text: &str| engine.store.append(conv, who, "message", vec![], text).unwrap();
    say(&site, "human", "Publish the site");
    let first = say(&site, "claude", &format!("Two things.\n\nREQUEST: Use the blue logo\n\n{}\n\nREQUEST: Buy the domain", command("git status")));
    say(&book, "human", "Tidy chapter 3");
    say(&book, "gpt", &command("rm -rf old-drafts"));

    let now = now_ms();
    let all = waiting(&engine, now);
    assert_eq!((all.total, all.unread), (4, 0));
    // Within a message the requests come first, then the boxes.
    assert_eq!(shown(&all), [
        ("Site".into(), Kind::Request, "Use the blue logo".into()),
        ("Site".into(), Kind::Request, "Buy the domain".into()),
        ("Site".into(), Kind::Command, "git status".into()),
        ("Book".into(), Kind::Command, "rm -rf old-drafts".into()),
    ]);
    let items = &all.groups[0].items;
    assert_eq!(items[0].event, first.id);
    assert_eq!((items[0].index, items[1].index), (2, 8), "a request is named by its line, as its card is");
    assert!(all.groups[1].items[0].risk.is_some(), "a command that deletes says so");
    assert_eq!((items[2].index, items[2].risk), (0, None));

    // Answered the way each card answers it.
    say(&site, "human", "Approved: Use the blue logo");
    say(&site, "human", &format!("{} git status.\n{}", autocontinue::DENIED, runcmd::reference(&first.id, 0)));
    // Started once, and then Consilium closed: its outcome is unknown, and it is never offered again.
    let deletes = &all.groups[1].items[0];
    runcmd::mark_started(&engine.data.join("run-started"), &book, &deletes.event, deletes.index).unwrap();
    let left = waiting(&engine, now);
    assert_eq!(shown(&left), [("Site".into(), Kind::Request, "Buy the domain".into())]);

    // A day later it is still in the chat, but no longer in the way here.
    assert_eq!(waiting(&engine, now + FRESH_MS + 60_000).total, 0);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_same_words_asked_twice_are_two_items_and_quoted_examples_are_none() {
    let (dir, engine) = engine();
    let conv = engine.store.create("Chat").unwrap().id;
    engine.store.append(&conv, "human", "message", vec![], "REQUEST: is what an AI writes to ask me").unwrap();
    engine.store.append(&conv, "claude", "message", vec![], "REQUEST: Merge it").unwrap();
    let second = engine.store.append(&conv, "claude", "message", vec![], "REQUEST: Merge it").unwrap();
    assert_eq!(waiting(&engine, now_ms()).total, 2);
    engine.store.append(&conv, "human", "message", vec![], "Approved: Merge it").unwrap();
    let left = waiting(&engine, now_ms());
    assert_eq!((left.total, left.groups[0].items[0].event.as_str()), (1, second.id.as_str()));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_long_list_is_cut_but_counted_and_the_longest_wait_comes_first() {
    let (dir, engine) = engine();
    for name in ["One", "Two"] {
        let conv = engine.store.create(name).unwrap().id;
        for n in 0..70 {
            engine.store.append(&conv, "claude", "message", vec![], &format!("REQUEST: Step {n}")).unwrap();
        }
    }
    let all = waiting(&engine, now_ms());
    assert_eq!(all.total, 140);
    assert_eq!(all.groups.iter().map(|group| (group.title.as_str(), group.items.len())).collect::<Vec<_>>(), [("One", 70), ("Two", 30)]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_busy_chat_cannot_hide_an_older_call_and_offscreen_chats_still_count() {
    let item = |ts: u64, kind| Item {
        kind, ts, event: ts.to_string(), index: 0, sender: "helper".into(), text: "private".into(),
        label: "private".into(), linked: false, risk: None,
    };
    let group = |id: &str, items| Group { conversation: id.into(), title: id.into(), items, auto_run: false };
    let burst = (0..MAX_ITEMS).map(|n| item(n as u64 * 2, Kind::Command)).collect();
    let mut list = Waiting {
        groups: vec![
            group("busy", burst),
            group("between", vec![item(1, Kind::Tool)]),
            group("latest", vec![item(500, Kind::Tool)]),
        ],
        ..Waiting::default()
    };
    finish_list(&mut list);
    assert_eq!((list.total, list.conversations, list.tool_calls), (MAX_ITEMS + 2, 3, 2));
    assert_eq!(list.groups.len(), 2);
    assert_eq!(list.groups[0].items.len(), MAX_ITEMS - 1);
    assert_eq!(list.groups[1].conversation, "between");
}

#[test]
fn a_quiet_chat_is_read_again_as_soon_as_something_is_written_there() {
    let (dir, engine) = engine();
    let conv = engine.store.create("Chat").unwrap().id;
    engine.store.append(&conv, "claude", "message", vec![], "All done.").unwrap();
    assert_eq!(waiting(&engine, now_ms()).total, 0);
    assert_eq!(waiting(&engine, now_ms()).total, 0);
    engine.store.append(&conv, "claude", "message", vec![], "REQUEST: Merge it").unwrap();
    assert_eq!(waiting(&engine, now_ms()).total, 1);
    engine.store.append(&conv, "human", "message", vec![], "Denied: Merge it").unwrap();
    assert_eq!(waiting(&engine, now_ms()).total, 0);
    engine.store.append(&conv, "claude", "message", vec![], "REQUEST: Merge it now").unwrap();
    assert_eq!(waiting(&engine, now_ms()).total, 1);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_unavailable_tool_can_start_waiting_without_a_new_message() {
    let (dir, engine) = engine();
    let now = now_ms();
    for (tag, should_recheck) in [("mcp", true), (" MCP", true), ("McP extra", true), ("mcp-example", false)] {
        let conv = engine.store.create(tag).unwrap().id;
        let text = format!("```{tag}\n{{\"server\":\"aurelia\",\"tool\":\"gods_eye_view\",\"arguments\":{{\"query\":\"map\"}}}}\n```");
        engine.store.append(&conv, "claude", "message", vec![], &text).unwrap();
        assert_eq!(waiting(&engine, now).total, 0, "no server is running");
        let path = engine.store.dir().join(format!("{conv}.jsonl"));
        let cached = QUIET.lock().unwrap().as_ref().is_some_and(|known| known.contains_key(&path));
        assert_eq!(!cached, should_recheck, "tag {tag}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Prints what one look costs: 40 chats used today, 1,500 messages each.
#[test]
#[ignore = "a measurement, not a check"]
fn cost_of_one_look() {
    let (dir, engine) = engine();
    let filler = "progress on the long-running job, with some words to read. ".repeat(12);
    for n in 0..40 {
        let conv = engine.store.create(&format!("Chat {n}")).unwrap().id;
        for m in 0..1_500 {
            let text = if n < 3 && m % 1_000 == 0 { format!("{filler}\n{}", command("git status")) } else { filler.clone() };
            engine.store.append(&conv, if m % 5 == 1 { "human" } else { "claude" }, "message", vec![], &text).unwrap();
        }
    }
    for _ in 0..3 {
        let start = std::time::Instant::now();
        let all = waiting(&engine, now_ms());
        println!("LOOK {} items in {:?}", all.total, start.elapsed());
    }
    let _ = std::fs::remove_dir_all(dir);
}
