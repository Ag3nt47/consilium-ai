use super::*;

// Cold native process startup can exceed two seconds on a loaded macOS CI runner.
// Positive progress fixtures run for six seconds, crossing this idle budget.
const FIXTURE_IDLE: Duration = Duration::from_secs(5);

fn native_fixture() -> &'static Path {
    static PROGRAM: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    PROGRAM
        .get_or_init(|| {
            let directory = std::env::temp_dir()
                .join(format!("consilium-runner-fixture-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&directory).unwrap();
            let program = directory.join(if cfg!(windows) {
                "runner.exe"
            } else {
                "runner"
            });
            let source =
                Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/agent_runner.rs");
            let mut compiler = std::process::Command::new(
                std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()),
            );
            compiler
                .args(["--edition=2021", "-o"])
                .arg(&program)
                .arg(source);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                compiler.creation_flags(0x0800_0000);
            }
            let output = compiler
                .output()
                .expect("The existing Rust toolchain must compile the native fixture");
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            program
        })
        .as_path()
}

fn deadline_codex_fixture() -> &'static Path {
    static PROGRAM: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    PROGRAM
        .get_or_init(|| {
            let directory = std::env::temp_dir().join(format!(
                "consilium-deadline-codex-fixture-{}",
                uuid::Uuid::new_v4()
            ));
            std::fs::create_dir_all(&directory).unwrap();
            let program = directory.join(if cfg!(windows) {
                "deadline-codex.exe"
            } else {
                "deadline-codex"
            });
            let source = directory.join("deadline_codex.rs");
            std::fs::write(
                &source,
                r###"
use std::io::{Read, Write};
use std::time::Duration;

fn main() {
    let mode = std::env::args().nth(1).unwrap();
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input).unwrap();
    if mode != "no-message" {
        println!(r#"{{"type":"item.completed","item":{{"type":"agent_message","text":"Status before timeout.\nTASK: done #7\nREQUEST: Approve unsafe action?\n```bash\necho unsafe\n```"}}}}"#);
        std::io::stdout().flush().unwrap();
    }
    loop {
        println!(r#"{{"type":"item.started","item":{{"type":"reasoning","text":"private"}}}}"#);
        std::io::stdout().flush().unwrap();
        std::thread::sleep(Duration::from_millis(100));
    }
}
"###,
            )
            .unwrap();
            let mut compiler = std::process::Command::new(
                std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()),
            );
            compiler
                .args(["--edition=2021", "-o"])
                .arg(&program)
                .arg(source);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                compiler.creation_flags(0x0800_0000);
            }
            let output = compiler
                .output()
                .expect("The existing Rust toolchain must compile the Codex deadline fixture");
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            program
        })
        .as_path()
}

async fn deadline_codex(
    mode: &str,
    cancel: &CancellationToken,
    activity: Option<ActivitySink>,
) -> Result<AgentReply, String> {
    let program = deadline_codex_fixture();
    let directory = program.parent().unwrap();
    execute(
        program,
        Kind::Codex,
        Access::Chat,
        directory,
        &directory.join("unused-reply"),
        Plan {
            args: vec![mode.into()],
            input: "synthetic Codex turn".into(),
        },
        cancel,
        Duration::from_secs(2),
        activity,
        vec![],
    )
    .await
}

async fn fixture(
    mode: &str,
    idle: Duration,
    cancel: &CancellationToken,
    activity: Option<ActivitySink>,
) -> Result<String, String> {
    let program = native_fixture();
    let dir = program.parent().unwrap();
    execute(
        program,
        Kind::ClaudeCode,
        Access::Chat,
        dir,
        &dir.join("unused-reply"),
        Plan {
            args: vec![mode.into()],
            input: "synthetic turn".into(),
        },
        cancel,
        idle,
        activity,
        vec![],
    )
    .await
    .map(|reply| reply.text)
}

#[tokio::test]
async fn an_empty_claude_prompt_is_rejected_before_process_launch() {
    let missing = std::env::temp_dir().join(format!(
        "consilium-missing-claude-fixture-{}",
        uuid::Uuid::new_v4()
    ));
    let result = execute(
        &missing,
        Kind::ClaudeCode,
        Access::Chat,
        std::env::temp_dir().as_path(),
        &missing.with_extension("reply"),
        Plan {
            args: vec![],
            input: String::new(),
        },
        &CancellationToken::new(),
        FIXTURE_IDLE,
        None,
        vec![],
    )
    .await;
    let error = match result {
        Ok(_) => panic!("an empty prompt must fail before process launch"),
        Err(error) => error,
    };
    assert_eq!(error, "Claude Code CLI received an empty prompt");
}

#[tokio::test]
async fn tool_progress_renews_the_deadline_without_a_ui_sink() {
    let reply = fixture("progress", FIXTURE_IDLE, &CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(reply, "finished");
}

#[tokio::test]
async fn large_tool_results_still_renew_the_deadline() {
    let reply = fixture(
        "large-progress",
        FIXTURE_IDLE,
        &CancellationToken::new(),
        None,
    )
    .await
    .unwrap();
    assert_eq!(reply, "finished");
}

#[tokio::test]
async fn stderr_between_stdout_chunks_does_not_break_progress() {
    let reply = fixture(
        "split-progress",
        FIXTURE_IDLE,
        &CancellationToken::new(),
        None,
    )
    .await
    .unwrap();
    assert_eq!(reply, "finished");
}

#[tokio::test]
async fn a_completed_claude_result_survives_a_cli_shutdown_hang() {
    // Compile the fixture first so a cold rustc run on a loaded machine is not timed.
    native_fixture();
    let started = std::time::Instant::now();
    let reply = fixture("result-hang", FIXTURE_IDLE, &CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(reply, "finished");
    assert!(started.elapsed() < FIXTURE_IDLE);
}

#[tokio::test]
async fn a_denied_claude_read_discards_the_command_box() {
    let error = fixture("read-denied", FIXTURE_IDLE, &CancellationToken::new(), None)
        .await
        .expect_err("a denied Read must not produce reply text");
    assert_eq!(
        error,
        format!("{CLAUDE_TOOL_DENIED} Access mode is Chat. Denied tools include Read.")
    );
}

#[tokio::test]
async fn raw_output_does_not_keep_a_stalled_turn_alive() {
    let error = tokio::time::timeout(
        Duration::from_secs(20),
        fixture("noise", FIXTURE_IDLE, &CancellationToken::new(), None),
    )
    .await
    .expect("raw output must not renew the deadline")
    .unwrap_err();
    assert_eq!(
        error,
        "no activity for 5 seconds; no provider activity received"
    );
}

#[test]
fn continuous_progress_still_reaches_the_total_runtime_cap() {
    let started = std::time::Instant::now();
    let mut watchdog = RunDeadline::new(started, FIXTURE_IDLE);
    let total = FIXTURE_IDLE.saturating_mul(4);

    // Advance the watchdog explicitly instead of waiting twenty wall-clock seconds. The native
    // fixture tests above cover streamed progress; this assertion covers the independent total
    // runtime cap without racing a slow CI runner against real process and timer scheduling.
    for elapsed in 1..total.as_secs() {
        let now = started + Duration::from_secs(elapsed);
        watchdog.progress(now, "Checking tool result");
        assert_eq!(
            watchdog.remaining(now),
            Duration::from_secs((total.as_secs() - elapsed).min(FIXTURE_IDLE.as_secs()))
        );
    }

    let capped = started + total;
    assert_eq!(watchdog.remaining(capped), Duration::ZERO);
    assert_eq!(
        watchdog.message(capped),
        "no answer within 20 seconds total runtime; last activity: Checking tool result"
    );
}

#[tokio::test]
async fn stop_still_ends_an_active_turn() {
    let cancel = CancellationToken::new();
    let on_progress = cancel.clone();
    let sink: ActivitySink = Arc::new(move |_| on_progress.cancel());
    let error = fixture("continuous", FIXTURE_IDLE, &cancel, Some(sink))
        .await
        .unwrap_err();
    assert_eq!(error, "stopped");
}

#[tokio::test]
async fn total_limit_preserves_a_completed_codex_message_as_inert_unfinished_text() {
    let reply = deadline_codex("message", &CancellationToken::new(), None)
        .await
        .unwrap();
    assert!(
        reply.text.starts_with(
            "[Unfinished Codex message preserved after the turn timed out: no answer within 8 seconds total runtime"
        ),
        "{}",
        reply.text
    );
    assert!(reply.text.contains("> Status before timeout."));
    assert!(reply.text.contains("> TASK: done #7"));
    assert!(reply.text.contains("> REQUEST: Approve unsafe action?"));
    assert!(reply.text.contains("> ```bash\n> echo unsafe\n> ```"));
    assert!(crate::tasks::task_lines(&reply.text).is_empty());
    assert!(crate::store::requests_in(&reply.text).is_empty());
    assert!(crate::runcmd::fenced_blocks(&reply.text).is_empty());
}

#[tokio::test]
async fn total_limit_without_a_completed_codex_message_keeps_the_error() {
    let error = deadline_codex("no-message", &CancellationToken::new(), None)
        .await
        .unwrap_err();
    assert_eq!(
        error,
        "no answer within 8 seconds total runtime; last activity: Reasoning"
    );
}

#[tokio::test]
async fn stop_discards_a_completed_codex_message() {
    let cancel = CancellationToken::new();
    let cancel_on_message = cancel.clone();
    let sink: ActivitySink = Arc::new(move |activity| {
        if activity.label == "Writing report" {
            cancel_on_message.cancel();
        }
    });
    let error = deadline_codex("stop", &cancel, Some(sink))
        .await
        .unwrap_err();
    assert_eq!(error, "stopped");
}

async fn large_claude_prompt(is_error: bool) -> Result<AgentReply, String> {
    let system = "Glass 🧊 \"quoted\" C:\\synthetic\\path\r\n".repeat(4096);
    let prompt = format!(
        "{}\nfixture-{}",
        "Transcript 🐧 with quotes \" and newlines\r\n".repeat(8192),
        if is_error { "error" } else { "ok" }
    );
    assert!(system.encode_utf16().count() > 32_767);
    assert!(prompt.encode_utf16().count() > 32_767);
    run_at_with_usage(
        native_fixture(),
        Kind::ClaudeCode,
        Access::Chat,
        None,
        &system,
        &prompt,
        &crate::attach::Files::default(),
        &CancellationToken::new(),
        Duration::from_secs(20),
        None,
        vec![],
        Some("fixture-model"),
    )
    .await
}

#[tokio::test]
async fn claude_large_system_file_and_stdin_survive_native_launch_and_are_cleaned() {
    let reply = large_claude_prompt(false).await.unwrap();
    let file = Path::new(&reply.text);
    assert_eq!(file.file_name().unwrap(), "system-prompt.txt");
    assert!(
        !file.parent().unwrap().exists(),
        "remove the per-run file and folder after success"
    );
}

#[tokio::test]
async fn claude_system_file_is_cleaned_after_a_provider_error() {
    let error = large_claude_prompt(true)
        .await
        .map(|reply| reply.text)
        .unwrap_err();
    let file = Path::new(&error);
    assert_eq!(file.file_name().unwrap(), "system-prompt.txt");
    assert!(
        !file.parent().unwrap().exists(),
        "remove the per-run file and folder after failure"
    );
}
