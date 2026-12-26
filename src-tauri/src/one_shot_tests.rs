//! The program these start is this test program itself, told by an environment variable what to
//! play, so they run the same on Windows, macOS and Linux.

use super::*;
use std::path::{Path, PathBuf};
use std::process::Command as Program;
use std::time::Instant;

const PART: &str = "CONSILIUM_ONE_SHOT_PART";
const FOLDER: &str = "CONSILIUM_ONE_SHOT_FOLDER";
/// Far longer than any of these takes, also on a busy machine.
const PLENTY: Duration = Duration::from_secs(120);

fn play(part: &str, folder: &Path) -> Program {
    let mut program = Program::new(std::env::current_exe().unwrap());
    program.args(["--exact", "one_shot::tests::the_program", "--nocapture"]).env(PART, part).env(FOLDER, folder);
    program
}

/// Not a test by itself: without a part to play it does nothing.
#[test]
#[allow(clippy::zombie_processes)] // leaving one behind is what is tried
fn the_program() {
    use std::io::{Read, Write};
    let Ok(part) = std::env::var(PART) else { return };
    let folder = PathBuf::from(std::env::var(FOLDER).unwrap());
    let sleep = |seconds| std::thread::sleep(Duration::from_secs(seconds));
    let mark = |name: &str| std::fs::write(folder.join(name), "").unwrap();
    match part.as_str() {
        "endless" => {
            // Some 64 MB and then silence: were the limit ever lost, the test would fail and not take
            // the computer's memory with it.
            let line = [b"a line that is printed without end\n".as_slice(); 200].concat();
            for _ in 0..9_000 {
                let _ = std::io::stdout().write_all(&line);
            }
            sleep(200);
        }
        "starts another" => {
            println!("printed before the end");
            play("lives on", &folder).spawn().unwrap();
            sleep(60);
        }
        "lives on" => {
            mark("started");
            sleep(4);
            mark("survived");
        }
        "leaves one behind" => {
            play("holds the pipe", &folder).spawn().unwrap();
            println!("printed before the end");
            std::process::exit(3);
        }
        "holds the pipe" => sleep(40),
        "leaves a talker" => {
            play("talks on", &folder).spawn().unwrap();
        }
        "talks on" => {
            // Longer than the pipes are waited for; a closed one would stop it here.
            for _ in 0..50 {
                std::io::stdout().write_all(b"still here\n").unwrap();
                std::thread::sleep(Duration::from_millis(100));
            }
            mark("finished talking");
        }
        "answers" => {
            let mut asked = String::new();
            std::io::stdin().read_to_string(&mut asked).unwrap();
            println!("asked: {asked}");
        }
        other => panic!("no part called {other}"),
    }
    std::process::exit(0);
}

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        let folder = std::env::temp_dir().join(format!("consilium-one-shot-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        Folder(folder)
    }

    async fn appears(&self, name: &str) -> bool {
        let started = Instant::now();
        while !self.0.join(name).exists() {
            if started.elapsed() > PLENTY {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        true
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn limits(time: Duration, keep: Keep) -> Limits<'static> {
    Limits { time, keep, stop: None }
}

/// N2.
#[tokio::test]
async fn an_endless_printer_fills_no_more_than_its_limit() {
    let folder = Folder::new();
    let done = run(play("endless", &folder.0).into(), None, limits(Duration::from_secs(6), Keep::Ends(64 * 1024))).await.unwrap();
    assert_eq!(done.end, End::OutOfTime);
    assert!(done.stdout.left_out > 0);
    assert!(done.stdout.head.len() + done.stdout.tail.len() <= 64 * 1024);
    let text = done.stdout.text();
    assert!(text.contains(&format!("\n[Consilium left out {} bytes here]\na line", done.stdout.left_out)), "cut between two lines");
}

/// N2: half of an answer that another program reads is no answer.
#[tokio::test]
async fn a_program_that_prints_more_than_an_answer_is_stopped_at_once() {
    let folder = Folder::new();
    let started = Instant::now();
    let done = run(play("endless", &folder.0).into(), None, limits(PLENTY, Keep::Whole(64 * 1024))).await.unwrap();
    assert_eq!(done.end, End::TooMuch);
    assert!(!done.success() && started.elapsed() < PLENTY);
}

/// N4 and N14. On Windows this is the test that the tree is ended before its parent.
#[tokio::test]
async fn a_stop_ends_what_the_program_started_and_keeps_what_it_printed() {
    let folder = Folder::new();
    let stop = CancellationToken::new();
    let work = run(play("starts another", &folder.0).into(), None, Limits { time: PLENTY, keep: ANSWER, stop: Some(&stop) });
    let stopper = async {
        assert!(folder.appears("started").await);
        stop.cancel();
    };
    let (done, ()) = tokio::join!(work, stopper);
    let done = done.unwrap();
    assert_eq!(done.end, End::Stopped);
    assert!(done.stdout.text().contains("printed before the end"));
    tokio::time::sleep(Duration::from_secs(6)).await;
    assert!(!folder.0.join("survived").exists(), "what it started lived on");
}

/// N3 and N11.
#[test]
fn a_program_left_behind_does_not_hold_up_the_one_that_ended() {
    let folder = Folder::new();
    let started = Instant::now();
    let done = run_blocking(play("leaves one behind", &folder.0), limits(PLENTY, ANSWER)).unwrap();
    assert!(started.elapsed() < Duration::from_secs(30), "took {:?}", started.elapsed());
    assert!(matches!(done.end, End::Exited(status) if status.code() == Some(3)), "{:?}", done.end);
    assert!(done.stdout.text().contains("printed before the end"));
}

/// N3: the program left behind is not ended by what is done with its output.
#[tokio::test]
async fn a_program_left_behind_can_go_on_printing() {
    let folder = Folder::new();
    let done = run(play("leaves a talker", &folder.0).into(), None, limits(PLENTY, ANSWER)).await.unwrap();
    assert!(done.success());
    assert!(!folder.0.join("finished talking").exists(), "it was waited for");
    assert!(folder.appears("finished talking").await);
}

#[tokio::test]
async fn a_program_is_given_its_input() {
    let folder = Folder::new();
    let done = run(play("answers", &folder.0).into(), Some(b"a question".to_vec()), limits(PLENTY, ANSWER)).await.unwrap();
    assert!(done.success() && done.stdout.text().contains("asked: a question"), "{}", done.stdout.text());
}

#[test]
fn a_program_that_is_not_there_is_an_error() {
    assert!(run_blocking(Program::new("consilium-no-such-program"), limits(PLENTY, ANSWER)).is_err());
}

#[test]
fn what_is_kept_is_whole_up_to_the_limit_and_cut_between_lines_past_it() {
    let print = |keep, chunks: &[&[u8]]| {
        let mut kept = Kept::new(keep);
        let fits = chunks.iter().map(|chunk| kept.add(chunk)).last().unwrap();
        (fits, kept.printed())
    };
    let (fits, all) = print(Keep::Ends(10), &[b"12345", b"67890"]);
    assert!(fits && all.left_out == 0);
    assert_eq!(all.text(), "1234567890");
    let (fits, cut) = print(Keep::Ends(16), &[b"one\ntwo\nthree\nfo", "ur\ngröße\n".as_bytes()]);
    assert!(!fits);
    assert_eq!(cut.text(), "one\ntwo\n\n[Consilium left out 11 bytes here]\ngröße\n");
    let (fits, more) = print(Keep::Whole(4), &[b"12345"]);
    assert!(!fits && more.left_out == 1);
}

/// The harness asks a program its version; one that will not stop talking is not waited for.
#[cfg(unix)]
#[test]
fn a_question_with_a_small_limit_ends_an_endless_answer() {
    let started = Instant::now();
    let why = crate::ci::capped_run_with_timeout(Path::new("sh"), &std::env::temp_dir(), &["-c", "yes | head -c 64000000; sleep 200"], PLENTY, Keep::Whole(64 * 1024)).unwrap_err();
    assert_eq!(why, "the answer was far too large");
    assert!(started.elapsed() < PLENTY);
}

/// N2, as the person and the AI see it in a command box.
#[cfg(unix)]
#[tokio::test]
async fn a_command_box_that_prints_without_end_says_what_was_not_kept() {
    let folder = Folder::new();
    let block = crate::runcmd::fenced_blocks("```bash\necho first\nyes 'more and more' | head -c 64000000\nsleep 200\n```").remove(0);
    let done = crate::runcmd::run_bounded(&block, &folder.0, &folder.0.join("scratch"), Duration::from_secs(8), &CancellationToken::new()).await.unwrap();
    assert!(done.timed_out && done.code.is_none());
    assert!(done.output.starts_with("first\nmore and more"));
    assert!(done.output.ends_with("bytes between them were not kept]"), "{}", &done.output[done.output.len() - 200..]);
    assert!(done.output.len() < 20_000);
}
