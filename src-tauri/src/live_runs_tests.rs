use super::*;
use crate::test_support::{temp, temp_engine};

fn on(data: &Path) {
    crate::features::set(data, WATCH, true).unwrap();
}

fn texts(run: &Run) -> Vec<String> {
    run.kept().lines.iter().map(|line| line.text.clone()).collect()
}

#[tokio::test]
async fn a_run_is_found_from_below_and_is_gone_when_it_ends() {
    let folder = temp("live");
    assert!(current().is_none());
    turn(&folder.0.join("conversations"), "live-a", "claude", async {
        let run = current().unwrap();
        assert_eq!((run.data.as_path(), run.agent.as_str(), run.what), (folder.0.as_path(), "claude", What::Turn));
        assert!(current_box().is_none(), "a turn is not a box");
        assert_eq!(rows(Some("live-a"), false).len(), 1);
    }).await;
    assert!(rows(Some("live-a"), false).is_empty(), "nothing was watched, so nothing is kept");
}

#[tokio::test]
async fn lines_are_whole_masked_and_kept_only_while_watched() {
    let folder = temp("live-lines");
    let token = format!("ghp_{}", "a1B2".repeat(9));
    command_box(&folder.0, "live-b", "gpt", async {
        let run = current_box().unwrap();
        run.output(From::Out, b"before\n");
        assert!(texts(&run).is_empty(), "off keeps nothing");
        on(&folder.0);
        run.command(&format!("deploy --token {token}"));
        // The secret arrives in two pieces, as pipes do it.
        run.output(From::Out, format!("the key is {}", &token[..12]).as_bytes());
        assert_eq!(texts(&run).len(), 1, "half a line is not shown");
        run.output(From::Out, format!("{}\n10%\r50%\r100%\n\u{1b}[31mred\u{1b}[0m\n", &token[12..]).as_bytes());
        let kind = "RSA PRIVATE KEY";
        run.output(From::Err, format!("-----BEGIN {kind}-----\nabcdef\n-----END {kind}-----\nafter\nno end").as_bytes());
        let all = texts(&run).join("\n");
        assert!(!all.contains(&token) && !all.contains(&token[12..]) && !all.contains("abcdef"), "{all}");
        assert_eq!(texts(&run)[2..], ["100%", "red", "[a private key is not shown]", "after"]);
        run.output(From::Out, "y".repeat(300 * 1024).as_bytes());
        run.output(From::Out, b"tail of it\nnext\n");
        assert_eq!(texts(&run)[6..], ["[a very long line is not shown]", "next"]);
        for n in 0..LINES * 2 { run.output(From::Out, format!("{n}\n").as_bytes()); }
        assert_eq!(texts(&run).len(), LINES);
    }).await;
    let row = rows(Some("live-b"), true).pop().unwrap();
    assert!(row.ended.is_some() && row.command.is_none());
    assert_eq!(row.lines.last().unwrap().text, "no end", "what had no line end is shown at the end");
}

#[test]
fn the_programs_own_events_are_read_as_commands_and_output() {
    let event = |text: &str| serde_json::from_str::<serde_json::Value>(text).unwrap();
    assert_eq!(printed(Kind::Codex, &event(r#"{"type":"item.completed","item":{"type":"command_execution","aggregated_output":"a\nb\n"}}"#)), ["a\nb"]);
    assert_eq!(printed(Kind::ClaudeCode, &event(r#"{"type":"user","tool_use_result":{"stdout":"out\n","stderr":"bad"}}"#)), ["out", "bad"]);
    assert_eq!(printed(Kind::ClaudeCode, &event(r#"{"type":"user","tool_use_result":"Error: refused"}"#)), ["Error: refused"]);
    assert!(printed(Kind::ClaudeCode, &event(r#"{"type":"user","tool_use_result":{"file":{"content":"private"}}}"#)).is_empty(), "a file it read is not terminal output");
}

/// A real command box: its command and lines are there while it runs, and the window is told.
#[tokio::test(flavor = "multi_thread")]
async fn a_box_is_seen_while_it_runs_and_its_stop_ends_it() {
    let bench = temp_engine("");
    let data = bench.engine.data.clone();
    on(&data);
    let serving = tokio::spawn(serve(bench.engine.clone()));
    let windows = std::env::consts::OS == "windows";
    let block = crate::runcmd::Block { lang: if windows { "powershell" } else { "bash" }.into(), closed: true, code: if windows { "Write-Output first; Start-Sleep 120" } else { "echo first; sleep 120" }.into() };
    let work = tokio::spawn({
        let (data, folder) = (data.clone(), data.clone());
        async move { command_box(&data, "live-c", "gpt", async { crate::runcmd::run(&block, &folder, &folder.join("run")).await }).await }
    });
    let started = std::time::Instant::now();
    let run = loop {
        if let Some(run) = all().into_iter().find(|run| run.conversation == "live-c" && texts(run).iter().any(|line| line == "first")) { break run; }
        assert!(started.elapsed().as_secs() < 60, "{:?}", rows(Some("live-c"), true));
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert!(run.pid().is_some() && rows(Some("live-c"), false)[0].command.as_deref().is_some_and(|text| text.contains("first")));
    run.stop.cancel();
    let outcome = tokio::time::timeout(Duration::from_secs(30), work).await.unwrap().unwrap().unwrap();
    assert!(outcome.code.is_none() && outcome.output.contains("first") && outcome.output.contains("The person stopped this command"), "{}", outcome.output);
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while !bench.ui.signals().iter().any(|(topic, _)| topic == "terminal_watch/changed") { assert!(std::time::Instant::now() < until); tokio::time::sleep(Duration::from_millis(20)).await; }
    crate::features::set(&data, WATCH, false).unwrap();
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while !rows(Some("live-c"), true).is_empty() { assert!(std::time::Instant::now() < until, "off forgets"); tokio::time::sleep(Duration::from_millis(20)).await; }
    serving.abort();
}

/// An AI's own program, played by a script that speaks Codex's event stream: the command is there
/// while the program still runs, with its process, and what it printed follows.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn an_ais_program_is_seen_while_it_works() {
    use std::os::unix::fs::PermissionsExt;
    let folder = temp("live-turn");
    on(&folder.0);
    let (tool, go) = (folder.0.join("tool"), folder.0.join("go"));
    std::fs::write(&tool, format!(r#"#!/bin/sh
while [ "$1" != "-o" ]; do shift; done; out="$2"
cat >/dev/null
echo '{{"type":"item.started","item":{{"type":"command_execution","command":"npm test"}}}}'
while [ ! -e '{}' ]; do sleep 0.05; done
echo '{{"type":"item.completed","item":{{"type":"command_execution","command":"npm test","aggregated_output":"3 passed"}}}}'
printf done > "$out"
"#, go.display())).unwrap();
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
    let conversations = folder.0.join("conversations");
    let work = tokio::spawn(async move {
        for _ in 0..20 {
            let reply = turn(&conversations, "live-d", "gpt", crate::agents::run_at(&tool, Kind::Codex, crate::config::Access::Chat, None, "s", "p", &CancellationToken::new(), Duration::from_secs(60))).await;
            // Another test's fork may hold the script open for a moment.
            if !reply.as_ref().is_err_and(|error| error.contains("Text file busy")) { return reply; }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Err("the script never started".into())
    });
    let started = std::time::Instant::now();
    let run = loop {
        if let Some(run) = all().into_iter().find(|run| run.conversation == "live-d" && !run.ended() && texts(run) == ["npm test"]) { break run; }
        assert!(started.elapsed().as_secs() < 60 && !work.is_finished(), "{:?}", rows(Some("live-d"), true));
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert!(run.pid().is_some());
    std::fs::write(&go, "").unwrap();
    assert_eq!(work.await.unwrap().unwrap(), "done");
    assert_eq!(texts(&run), ["npm test", "3 passed"]);
}

#[tokio::test]
async fn a_deleted_conversation_takes_its_terminal_along() {
    let data = temp("live-deleted");
    on(&data.0);
    for conversation in ["live-gone", "live-kept"] {
        command_box(&data.0, conversation, "claude", async { current().unwrap().command("echo hello") }).await;
    }
    forget_conversation(&data.0, "live-gone");
    assert_eq!((rows(Some("live-gone"), true).len(), rows(Some("live-kept"), true).len()), (0, 1));
}
