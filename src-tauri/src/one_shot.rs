//! Runs one program to its end: a command box, a Git or GitHub question, an installer step.
//!
//! A copy of this had grown in each place that runs a program, and each missed something. Here:
//! - the program leads its own process group, and a stop or a time limit ends all it started,
//!   while the program itself is still there to find them by;
//! - both pipes are read from the start, and only so much of each is kept;
//! - a program left running in the background does not hold up the one that started it;
//! - what was printed is returned however the program ended.
//!
//! Programs that stay (an AI's turn, a model server, an MCP server) have their own code.

use std::collections::VecDeque;
use std::io;
use std::process::{ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;
use tokio::sync::Notify;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

/// How long the pipes are still read after the program has ended. They close with it, unless
/// something it started keeps them open.
const PIPE_GRACE: Duration = Duration::from_secs(2);
/// Enough for any answer another program reads: a list from Git or GitHub, a status, a version.
pub(crate) const ANSWER: Keep = Keep::Whole(8 * 1024 * 1024);

/// A cut moves by at most this much to fall between two lines.
const LINE: usize = 4096;

/// How much is kept of what a program prints, for each of its two outputs.
#[derive(Clone, Copy)]
pub(crate) enum Keep {
    /// The first and the last bytes, half of the limit each; the program runs on. For a person or
    /// an AI to read.
    Ends(usize),
    /// Everything; a program that prints more is stopped, because half an answer must not be read
    /// as a whole one.
    Whole(usize),
}

pub(crate) struct Limits<'a> {
    pub time: Duration,
    pub keep: Keep,
    pub stop: Option<&'a CancellationToken>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum End {
    Exited(ExitStatus),
    OutOfTime,
    Stopped,
    TooMuch,
}

/// What one output held.
#[derive(Debug, Default)]
pub(crate) struct Printed {
    head: Vec<u8>,
    tail: Vec<u8>,
    /// Bytes between the two that were not kept.
    pub left_out: u64,
}

pub(crate) struct Finished {
    pub end: End,
    pub stdout: Printed,
    pub stderr: Printed,
}

impl Finished {
    pub fn success(&self) -> bool {
        matches!(self.end, End::Exited(status) if status.success())
    }
}

impl Printed {
    /// The output as text, with a line where a part was left out.
    pub fn text(&self) -> String {
        let mut text = String::from_utf8_lossy(&self.head).into_owned();
        if self.left_out > 0 {
            text.push_str(&format!("\n[Consilium left out {} bytes here]\n", self.left_out));
            text.push_str(&String::from_utf8_lossy(&self.tail));
        }
        text
    }

    /// The bytes as printed. Only whole with `Keep::Whole`.
    pub fn into_bytes(self) -> Vec<u8> {
        self.head
    }
}

struct Kept {
    head: Vec<u8>,
    tail: VecDeque<u8>,
    head_limit: usize,
    tail_limit: usize,
    total: u64,
}

impl Kept {
    fn new(keep: Keep) -> Self {
        let (head_limit, tail_limit) = match keep {
            Keep::Ends(limit) => (limit / 2, limit / 2),
            Keep::Whole(limit) => (limit, 0),
        };
        Kept { head: Vec::new(), tail: VecDeque::new(), head_limit, tail_limit, total: 0 }
    }

    /// Whether everything still fits.
    fn add(&mut self, chunk: &[u8]) -> bool {
        self.total += chunk.len() as u64;
        let (first, rest) = chunk.split_at(chunk.len().min(self.head_limit - self.head.len()));
        self.head.extend_from_slice(first);
        self.tail.extend(rest);
        let over = self.tail.len().saturating_sub(self.tail_limit);
        self.tail.drain(..over);
        self.total <= (self.head_limit + self.tail_limit) as u64
    }

    fn printed(self) -> Printed {
        let (mut head, mut tail) = (self.head, Vec::from(self.tail));
        if self.total == (head.len() + tail.len()) as u64 {
            head.append(&mut tail);
        } else {
            // Cut between lines when one ends near, so no letter and no key is left in halves: half a
            // key would no longer be recognised and taken out.
            let from = head.len().saturating_sub(LINE);
            if let Some(end) = head[from..].iter().rposition(|byte| *byte == b'\n') {
                head.truncate(from + end + 1);
            }
            let end = tail.iter().take(LINE).position(|byte| *byte == b'\n');
            if let Some(end) = end.filter(|end| end + 1 < tail.len()) {
                tail.drain(..=end);
            }
        }
        let left_out = self.total - (head.len() + tail.len()) as u64;
        Printed { head, tail, left_out }
    }
}

/// One output, read in the background until it closes. Once its text is taken it is still read,
/// so a program left running is not ended by a full or a closed pipe, but nothing more is kept.
struct Pipe {
    kept: Arc<Mutex<Option<Kept>>>,
    reader: JoinHandle<()>,
}

impl Pipe {
    fn read(mut pipe: impl AsyncRead + Unpin + Send + 'static, keep: Keep, too_much: Arc<Notify>, from: crate::live_runs::From) -> Self {
        let kept = Arc::new(Mutex::new(Some(Kept::new(keep))));
        let shared = kept.clone();
        let stops = matches!(keep, Keep::Whole(_));
        let live = crate::live_runs::current_box();
        let reader = tokio::spawn(async move {
            let mut chunk = [0u8; 8192];
            while let Ok(read @ 1..) = pipe.read(&mut chunk).await {
                if let Some(live) = &live { live.output(from, &chunk[..read]); }
                let fits = shared.lock().unwrap().as_mut().is_none_or(|kept| kept.add(&chunk[..read]));
                if stops && !fits {
                    too_much.notify_one();
                }
            }
        });
        Pipe { kept, reader }
    }

    fn take(&self) -> Printed {
        self.kept.lock().unwrap().take().map(Kept::printed).unwrap_or_default()
    }
}

/// Runs `cmd`, giving it `input` when there is any. An error only when it could not be started or
/// followed; how it ended is in the answer. Its three streams and its process group are set here.
pub(crate) async fn run(cmd: Command, input: Option<Vec<u8>>, limits: Limits<'_>) -> io::Result<Finished> {
    run_with_permit(cmd, input, limits, || Ok(())).await
}

/// Acquire the launch permit after preparation and hold it through
/// synchronous process creation. Release it before awaiting the child.
pub(crate) async fn run_with_permit<P>(
    mut cmd: Command,
    input: Option<Vec<u8>>,
    limits: Limits<'_>,
    permit: impl FnOnce() -> io::Result<P>,
) -> io::Result<Finished> {
    cmd.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    cmd.process_group(0);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    let mut child = {
        let _permit = permit()?;
        cmd.spawn()?
    };
    let pid = child.id();
    if let Some(live) = crate::live_runs::current_box() { live.started(pid); }
    if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
        // Beside the rest: a program that never reads must not hold up its own time limit.
        tokio::spawn(async move {
            let _ = stdin.write_all(&input).await;
            let _ = stdin.shutdown().await;
        });
    }
    let too_much = Arc::new(Notify::new());
    let mut stdout = Pipe::read(child.stdout.take().expect("stdout is piped"), limits.keep, too_much.clone(), crate::live_runs::From::Out);
    let mut stderr = Pipe::read(child.stderr.take().expect("stderr is piped"), limits.keep, too_much.clone(), crate::live_runs::From::Err);
    let stopped = async {
        match limits.stop {
            Some(stop) => stop.cancelled().await,
            None => std::future::pending().await,
        }
    };
    tokio::pin!(stopped);
    let mut end = tokio::select! {
        biased;
        _ = &mut stopped => End::Stopped,
        status = child.wait() => End::Exited(status?),
        _ = too_much.notified() => End::TooMuch,
        _ = tokio::time::sleep(limits.time) => End::OutOfTime,
    };
    if !matches!(end, End::Exited(_)) {
        crate::agents::kill_tree(pid, &mut child).await;
    }
    let closed = async {
        let _ = (&mut stdout.reader).await;
        let _ = (&mut stderr.reader).await;
    };
    tokio::select! {
        biased;
        _ = closed => {}
        _ = &mut stopped, if matches!(end, End::Exited(_)) => {
            end = End::Stopped;
            // Windows finds what a program started only while that program runs.
            #[cfg(unix)]
            crate::agents::kill_tree(pid, &mut child).await;
        }
        _ = tokio::time::sleep(PIPE_GRACE) => {}
    }
    let (stdout, stderr) = (stdout.take(), stderr.take());
    if matches!(end, End::Exited(_)) && matches!(limits.keep, Keep::Whole(_)) && stdout.left_out + stderr.left_out > 0 {
        end = End::TooMuch;
    }
    Ok(Finished { end, stdout, stderr })
}

/// `run` for code that is not asynchronous. It has a thread of its own, so it may be called from
/// anywhere.
pub(crate) fn run_blocking(cmd: std::process::Command, limits: Limits<'_>) -> io::Result<Finished> {
    std::thread::scope(|scope| {
        let work = scope.spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
            let finished = runtime.block_on(run(cmd.into(), None, limits));
            // Not waited for: on Windows a pipe something else holds open is read on a thread that
            // cannot be interrupted.
            runtime.shutdown_background();
            finished
        });
        work.join().unwrap_or_else(|_| Err(io::Error::other("the program could not be followed")))
    })
}

#[cfg(test)]
#[path = "one_shot_tests.rs"]
mod tests;

#[cfg(test)]
#[tokio::test]
async fn refused_launch_permit_returns_before_spawn() {
    let unavailable = std::env::current_exe().unwrap().join("never-run");
    let result = run_with_permit(
        Command::new(unavailable),
        None,
        Limits {
            time: std::time::Duration::from_secs(1),
            keep: Keep::Ends(64),
            stop: None,
        },
        || Err::<(), _>(io::Error::new(
            io::ErrorKind::Interrupted,
            "launch refused by conversation stop",
        )),
    ).await;
    let error = result.err().expect("refused launch must fail");
    assert_eq!(error.kind(), io::ErrorKind::Interrupted);
    assert_eq!(error.to_string(), "launch refused by conversation stop");
}
