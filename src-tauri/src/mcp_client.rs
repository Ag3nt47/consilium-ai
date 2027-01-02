//! The protocol half of the MCP tools (see `mcp`): one server process, spoken to in JSON-RPC 2.0
//! over its standard input and output, one JSON message on each line.
//!
//! What is spoken is small on purpose: `initialize`, `notifications/initialized`, `tools/list`
//! with its paging, `tools/call`, and `notifications/cancelled` for a request given up on. A
//! server's `ping` is answered. Anything else a server asks of the client (roots, sampling,
//! elicitation) is answered with the JSON-RPC error for a method that does not exist, because
//! this client offers none of it.
//!
//! A server is somebody else's program, so nothing it sends is trusted to be small or well
//! formed: a line longer than a message may be is dropped whole, a line that is not a JSON
//! object goes to the server's log, its error output is kept as a short tail, and every wait has
//! a time limit. Nothing here decides whether a tool may be called; `mcp` does.

use serde_json::{json, Map, Value};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Child;
use tokio::sync::{mpsc, oneshot, watch};

/// The protocol version asked for. A server that speaks an older one answers with its own.
pub(crate) const PROTOCOL_VERSION: &str = "2025-11-25";
/// The versions a server may answer with. With any other, the server is stopped.
pub(crate) const SUPPORTED_VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
/// JSON-RPC's code for a method the receiver does not have.
const METHOD_NOT_FOUND: i64 = -32601;
/// Pages of `tools/list` followed for one server. A server that never stops paging is cut here.
const MAX_PAGES: usize = 32;
/// Lines of a server's log that are kept, and how much of each.
pub(crate) const MAX_LOG_LINES: usize = 40;
pub(crate) const MAX_LOG_LINE_CHARS: usize = 300;
/// The most of one line of error output that is read before the rest of it is skipped.
const MAX_ERROR_LINE_BYTES: usize = 4 * 1024;
/// Answers to a server's own requests waiting to be written. More than this are not answered.
const MAX_QUEUED: usize = 64;
/// An environment value this long or longer is masked wherever the server's text is shown or
/// passed on. A shorter one (`1`, `true`, a port number) is not a key.
pub(crate) const MASKED_FROM_CHARS: usize = 8;

/// How long each wait may take and how large one message may be. Tests use short ones.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    /// From starting the program to its answer to `initialize`.
    pub start: Duration,
    /// One page of `tools/list`.
    pub list: Duration,
    /// One `tools/call`.
    pub call: Duration,
    /// After its input is closed, how long the program has to leave before it is stopped.
    pub stop: Duration,
    /// One line of the server's output.
    pub message_bytes: usize,
}

/// The program to start and what it is given. Never a shell string.
#[derive(Debug, Clone)]
pub(crate) struct Launch {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub cwd: Option<PathBuf>,
}

/// Why a request got no result.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Failure {
    /// No answer in time. The server was told the request is cancelled.
    TimedOut,
    /// The server's process ended, or its output did, and why as far as that is known.
    Closed(String),
    /// The server answered with a JSON-RPC error. The message is the server's own words.
    Refused { code: i64, message: String },
    /// The answer was one line longer than a message may be, and was dropped.
    TooLarge,
    /// The answer was not what the protocol says it is.
    Malformed(String),
}

/// A character that can be shown on a line. Control characters and the invisible characters
/// that hide or reorder text are not: this text is read by the person and by AIs.
pub(crate) fn printable(character: char) -> bool {
    !character.is_control()
        && !matches!(character, '\u{00AD}' | '\u{061C}' | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
}

/// `text` as one plain line of at most `max` characters: runs of spaces, line breaks and
/// control characters become one space, invisible characters are dropped, and a cut is marked.
pub(crate) fn one_line(text: &str, max: usize) -> String {
    let mut out = String::new();
    let mut gap = false;
    // Looking a little past the cap is enough to know whether anything was cut.
    for character in text.chars().take(max.saturating_mul(4).saturating_add(64)) {
        if character.is_whitespace() || character.is_control() {
            gap = !out.is_empty();
        } else if printable(character) {
            if gap {
                out.push(' ');
                gap = false;
            }
            out.push(character);
        }
    }
    if out.chars().count() <= max {
        return out;
    }
    let cut: String = out.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", cut.trim_end())
}

/// The last lines a server wrote that were not protocol: its error output, and output lines
/// that were not JSON. Shown in Settings and nowhere else.
pub(crate) struct Log {
    lines: Mutex<VecDeque<String>>,
    /// The values of the server's environment, which may be keys. They are masked in every line.
    secrets: Vec<String>,
}

impl Log {
    pub(crate) fn new(secrets: Vec<String>) -> Self {
        Log { lines: Mutex::new(VecDeque::new()), secrets }
    }

    /// `text` with this server's environment values and anything that looks like a key masked.
    pub(crate) fn masked(&self, text: &str) -> String {
        let mut text = text.to_owned();
        for secret in self.secrets.iter().filter(|secret| secret.chars().count() >= MASKED_FROM_CHARS) {
            text = text.replace(secret.as_str(), "[masked]");
        }
        crate::redact::scrub(&text)
    }

    pub(crate) fn push(&self, line: &str) {
        let line = one_line(&self.masked(line), MAX_LOG_LINE_CHARS);
        if line.is_empty() {
            return;
        }
        let mut lines = self.lines.lock().unwrap_or_else(|e| e.into_inner());
        if lines.len() == MAX_LOG_LINES {
            lines.pop_front();
        }
        lines.push_back(line);
    }

    pub(crate) fn tail(&self) -> Vec<String> {
        self.lines.lock().unwrap_or_else(|e| e.into_inner()).iter().cloned().collect()
    }

    fn last(&self) -> Option<String> {
        self.lines.lock().unwrap_or_else(|e| e.into_inner()).back().cloned()
    }
}

/// What the server said about itself when it was greeted.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Hello {
    pub protocol: String,
    /// Its name and version, as it gives them: one plain line.
    pub server: String,
    /// Whether it says it has tools at all.
    pub tools: bool,
}

/// One page-followed listing: the tools as the server sent them, unchecked.
pub(crate) struct Listing {
    pub tools: Vec<Value>,
    /// The server had more than were asked for, or more pages than are followed.
    pub cut: bool,
}

/// A time limit in words: `10 minutes`, `20 seconds`.
pub(crate) fn duration_words(limit: Duration) -> String {
    match limit.as_secs() {
        seconds if seconds >= 120 => format!("{} minutes", seconds / 60),
        seconds if seconds >= 1 => format!("{seconds} second{}", if seconds == 1 { "" } else { "s" }),
        _ => format!("{} milliseconds", limit.as_millis()),
    }
}

type Waiting = oneshot::Sender<Result<Value, Failure>>;

/// What the reading side and the asking side share.
struct Shared {
    waiting: Mutex<HashMap<u64, Waiting>>,
    /// Why the server's output ended, once it has.
    closed: watch::Sender<Option<String>>,
    /// Counts `notifications/tools/list_changed`.
    changed: watch::Sender<u64>,
}

impl Shared {
    fn take(&self, id: u64) -> Option<Waiting> {
        self.waiting.lock().unwrap_or_else(|e| e.into_inner()).remove(&id)
    }

    /// Ends every request still waiting with `failure`.
    fn fail_all(&self, failure: &Failure) {
        let waiting: Vec<Waiting> = self.waiting.lock().unwrap_or_else(|e| e.into_inner()).drain().map(|(_, waiting)| waiting).collect();
        for waiting in waiting {
            let _ = waiting.send(Err(failure.clone()));
        }
    }
}

/// One running server.
pub(crate) struct Connection {
    shared: Arc<Shared>,
    /// Lines to write to the server. One task owns its input, so a slow server never has two
    /// writers waiting on it.
    out: mpsc::Sender<Vec<u8>>,
    next: AtomicU64,
    limits: Limits,
    child: Mutex<Option<Child>>,
    pid: Option<u32>,
    tasks: Vec<tokio::task::JoinHandle<()>>,
}

enum Line {
    Text,
    /// Longer than allowed: read to its end and dropped.
    TooLong,
    End,
}

/// The next line of `reader` into `line`, never keeping more than `max` bytes of it.
async fn next_line<R: AsyncBufRead + Unpin>(reader: &mut R, max: usize, line: &mut Vec<u8>) -> std::io::Result<Line> {
    line.clear();
    let (mut over, mut any) = (false, false);
    loop {
        let buffer = reader.fill_buf().await?;
        if buffer.is_empty() {
            return Ok(if over { Line::TooLong } else if any { Line::Text } else { Line::End });
        }
        any = true;
        let (take, ended) = match buffer.iter().position(|byte| *byte == b'\n') {
            Some(at) => (at + 1, true),
            None => (buffer.len(), false),
        };
        if !over {
            // The line break is not part of the message.
            let kept = if ended { take - 1 } else { take };
            if line.len() + kept > max {
                over = true;
                line.clear();
            } else {
                line.extend_from_slice(&buffer[..kept]);
            }
        }
        reader.consume(take);
        if ended {
            return Ok(if over { Line::TooLong } else { Line::Text });
        }
    }
}

/// Reads the server's output until it ends, handing each answer to whoever waits for it.
async fn read_output(output: tokio::process::ChildStdout, shared: Arc<Shared>, out: mpsc::Sender<Vec<u8>>, log: Arc<Log>, max: usize) {
    let mut reader = BufReader::new(output);
    let mut line = Vec::new();
    loop {
        match next_line(&mut reader, max, &mut line).await {
            Ok(Line::Text) => {}
            Ok(Line::TooLong) => {
                // Which request the line answered cannot be read from a line that was not kept.
                log.push(&format!("[Consilium] dropped an output line longer than {max} bytes"));
                shared.fail_all(&Failure::TooLarge);
                continue;
            }
            Ok(Line::End) | Err(_) => break,
        }
        let text = String::from_utf8_lossy(&line);
        if text.trim().is_empty() {
            continue;
        }
        let Ok(Value::Object(message)) = serde_json::from_str::<Value>(text.trim()) else {
            log.push(&format!("[output, not JSON] {text}"));
            continue;
        };
        match (message.get("method").and_then(Value::as_str), message.get("id")) {
            // The server asks something of the client.
            (Some(method), Some(id)) if !id.is_null() => {
                let reply = if method == "ping" {
                    json!({ "jsonrpc": "2.0", "id": id, "result": {} })
                } else {
                    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": METHOD_NOT_FOUND, "message": "Method not found: this client offers tools only" } })
                };
                if out.try_send(framed(&reply)).is_err() {
                    log.push("[Consilium] the server asks faster than it reads; one of its requests was not answered");
                }
            }
            (Some("notifications/tools/list_changed"), _) => shared.changed.send_modify(|count| *count += 1),
            (Some("notifications/message"), _) => {
                let params = message.get("params");
                let level = params.and_then(|params| params.get("level")).and_then(Value::as_str).unwrap_or("log");
                let data = params.and_then(|params| params.get("data")).map(|data| data.as_str().map_or_else(|| data.to_string(), str::to_owned)).unwrap_or_default();
                log.push(&format!("[{}] {data}", one_line(level, 12)));
            }
            // Progress and every other notification: nothing to do.
            (Some(_), _) => {}
            (None, Some(id)) => {
                let Some(waiting) = id.as_u64().and_then(|id| shared.take(id)) else { continue };
                // A matching ID alone is not a valid reply. Do not turn a broken envelope
                // into a successful tool result or invent the server's error code/message.
                let malformed = |why: &str| Err(Failure::Malformed(why.into()));
                let answer = if message.get("jsonrpc").and_then(Value::as_str) != Some("2.0") || message.contains_key("method") {
                    malformed("an answer is not a JSON-RPC 2.0 response")
                } else {
                    match (message.get("error"), message.get("result")) {
                        (Some(_), Some(_)) => malformed("an answer with both a result and an error"),
                        (Some(error), None) => match (error.get("code").and_then(Value::as_i64), error.get("message").and_then(Value::as_str)) {
                            (Some(code), Some(message)) => Err(Failure::Refused { code, message: message.to_owned() }),
                            _ => malformed("an answer with an invalid error object"),
                        },
                        (None, Some(result)) => Ok(result.clone()),
                        (None, None) => malformed("an answer with neither a result nor an error"),
                    }
                };
                let _ = waiting.send(answer);
            }
            (None, None) => log.push(&format!("[output, not a message] {text}")),
        }
    }
    let why = log.last().map_or_else(|| "its output ended".to_owned(), |last| format!("its output ended; its last line was: {last}"));
    // Marked closed first: a request that comes in at this moment either sees the mark or is
    // among those ended just after, and never waits on a server that is gone.
    shared.closed.send_replace(Some(why.clone()));
    shared.fail_all(&Failure::Closed(why));
}

/// Keeps the tail of the server's error output.
async fn read_errors(errors: tokio::process::ChildStderr, log: Arc<Log>) {
    let mut reader = BufReader::new(errors);
    let mut line = Vec::new();
    loop {
        match next_line(&mut reader, MAX_ERROR_LINE_BYTES, &mut line).await {
            Ok(Line::Text) => log.push(&String::from_utf8_lossy(&line)),
            Ok(Line::TooLong) => log.push("[Consilium] dropped a very long line of error output"),
            Ok(Line::End) | Err(_) => return,
        }
    }
}

/// Writes each queued line to the server's input. When this task ends the input is closed,
/// which is how a server is told to leave.
async fn write_input(mut input: tokio::process::ChildStdin, mut lines: mpsc::Receiver<Vec<u8>>) {
    while let Some(line) = lines.recv().await {
        if input.write_all(&line).await.is_err() || input.flush().await.is_err() {
            return;
        }
    }
}

fn framed(message: &Value) -> Vec<u8> {
    // serde_json writes no raw line break inside a value, so a message is always one line.
    let mut line = message.to_string().into_bytes();
    line.push(b'\n');
    line
}

/// The variables a server is given from Consilium's own environment, as the official client
/// library does it: enough to run, and none of the keys Consilium itself may hold in its own.
const INHERITED: [&str; 16] = [
    "HOME", "LOGNAME", "SHELL", "TERM", "USER", "APPDATA", "HOMEDRIVE", "HOMEPATH", "LOCALAPPDATA", "PROCESSOR_ARCHITECTURE",
    "SYSTEMDRIVE", "SYSTEMROOT", "TEMP", "USERNAME", "USERPROFILE", "PROGRAMFILES",
];

impl Connection {
    /// Starts the program and greets it. The process is stopped again if the greeting fails.
    pub(crate) async fn start(launch: &Launch, limits: Limits, log: Arc<Log>) -> Result<(Connection, Hello), String> {
        // The same start every AI's own program gets: its own process group (or no console
        // window on Windows), the person's current search path, and an end when it is dropped.
        let mut command = crate::agents::command(&launch.program);
        let path = command.as_std().get_envs().find(|(name, _)| *name == "PATH").and_then(|(_, value)| value.map(ToOwned::to_owned));
        command.env_clear();
        for name in INHERITED {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        if let Some(path) = path.or_else(|| std::env::var_os("PATH")) {
            command.env("PATH", path);
        }
        command.envs(launch.env.iter().map(|(name, value)| (name, value)));
        command.args(&launch.args).stdin(Stdio::piped());
        if let Some(cwd) = &launch.cwd {
            command.current_dir(cwd);
        }
        let shown = launch.program.file_name().map_or_else(|| launch.program.display().to_string(), |name| name.to_string_lossy().into_owned());
        let mut child = command.spawn().map_err(|error| format!("couldn't start `{}`: {}", one_line(&shown, 80), one_line(&error.to_string(), 160)))?;
        let (Some(input), Some(output), Some(errors)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
            let _ = child.start_kill();
            return Err("couldn't open the program's input and output".into());
        };
        let shared = Arc::new(Shared { waiting: Mutex::new(HashMap::new()), closed: watch::channel(None).0, changed: watch::channel(0).0 });
        let (out, lines) = mpsc::channel(MAX_QUEUED);
        let tasks = vec![
            tokio::spawn(write_input(input, lines)),
            tokio::spawn(read_output(output, shared.clone(), out.clone(), log.clone(), limits.message_bytes)),
            tokio::spawn(read_errors(errors, log.clone())),
        ];
        let pid = child.id();
        let connection = Connection { shared, out, next: AtomicU64::new(1), limits, child: Mutex::new(Some(child)), pid, tasks };
        match connection.greet().await {
            Ok(hello) => Ok((connection, hello)),
            Err(why) => {
                connection.stop().await;
                Err(why)
            }
        }
    }

    async fn greet(&self) -> Result<Hello, String> {
        let params = json!({
            "protocolVersion": PROTOCOL_VERSION,
            // No roots, no sampling, no elicitation: nothing is offered, so nothing is listed.
            "capabilities": {},
            "clientInfo": { "name": "consilium", "version": env!("CARGO_PKG_VERSION") },
        });
        let answer = self.request("initialize", params, self.limits.start).await.map_err(|failure| match failure {
            Failure::TimedOut => format!("it did not answer within {} of starting", duration_words(self.limits.start)),
            Failure::Closed(why) => format!("it stopped while starting: {why}"),
            Failure::Refused { message, .. } => format!("it refused the greeting: {}", one_line(&message, 160)),
            Failure::TooLarge => "its greeting was too large".to_owned(),
            Failure::Malformed(why) => format!("its greeting could not be read: {why}"),
        })?;
        let protocol = answer.get("protocolVersion").and_then(Value::as_str).unwrap_or("");
        if !SUPPORTED_VERSIONS.contains(&protocol) {
            return Err(format!("it speaks protocol version `{}`, which Consilium does not", one_line(protocol, 24)));
        }
        let info = answer.get("serverInfo");
        let part = |key: &str| info.and_then(|info| info.get(key)).and_then(Value::as_str).unwrap_or("");
        let server = one_line(&format!("{} {}", part("name"), part("version")), 80);
        let tools = answer.get("capabilities").and_then(|capabilities| capabilities.get("tools")).is_some_and(Value::is_object);
        self.notify("notifications/initialized", None).await;
        Ok(Hello { protocol: protocol.to_owned(), server, tools })
    }

    async fn notify(&self, method: &str, params: Option<Value>) {
        let mut message = Map::new();
        message.insert("jsonrpc".into(), "2.0".into());
        message.insert("method".into(), method.into());
        if let Some(params) = params {
            message.insert("params".into(), params);
        }
        // A server that has stopped reading is not waited on for a notification.
        let _ = tokio::time::timeout(Duration::from_secs(2), self.out.send(framed(&Value::Object(message)))).await;
    }

    /// Asks the server one thing and waits for its answer, for at most `limit`.
    async fn request(&self, method: &str, params: Value, limit: Duration) -> Result<Value, Failure> {
        if let Some(why) = self.shared.closed.borrow().clone() {
            return Err(Failure::Closed(why));
        }
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (answer, answered) = oneshot::channel();
        self.shared.waiting.lock().unwrap_or_else(|e| e.into_inner()).insert(id, answer);
        if let Some(why) = self.shared.closed.borrow().clone() {
            self.shared.take(id);
            return Err(Failure::Closed(why));
        }
        let line = framed(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        let asked = async {
            if self.out.send(line).await.is_err() {
                return Err(Failure::Closed("its input is closed".into()));
            }
            // The answer's sender is dropped only when the reading side has ended.
            answered.await.unwrap_or_else(|_| Err(Failure::Closed("its output ended".into())))
        };
        match tokio::time::timeout(limit, asked).await {
            Ok(result) => {
                self.shared.take(id);
                result
            }
            Err(_) => {
                self.shared.take(id);
                // The protocol says a greeting is never cancelled; the server is stopped instead.
                if method != "initialize" {
                    self.notify("notifications/cancelled", Some(json!({ "requestId": id, "reason": "timed out" }))).await;
                }
                Err(Failure::TimedOut)
            }
        }
    }

    /// The server's tools, following its pages, and no more than `most` of them.
    pub(crate) async fn list_tools(&self, most: usize) -> Result<Listing, Failure> {
        let mut tools = Vec::new();
        let mut cursors: Vec<String> = Vec::new();
        for _ in 0..MAX_PAGES {
            let params = cursors.last().map_or_else(|| json!({}), |cursor| json!({ "cursor": cursor }));
            let page = self.request("tools/list", params, self.limits.list).await?;
            let Some(listed) = page.get("tools").and_then(Value::as_array) else {
                return Err(Failure::Malformed("a tool list with no `tools` in it".into()));
            };
            for tool in listed {
                if tools.len() == most {
                    return Ok(Listing { tools, cut: true });
                }
                tools.push(tool.clone());
            }
            match page.get("nextCursor").and_then(Value::as_str).filter(|cursor| !cursor.is_empty()) {
                // A cursor seen before would go round for ever.
                Some(cursor) if !cursors.iter().any(|seen| seen == cursor) && cursor.len() <= 1024 => cursors.push(cursor.to_owned()),
                Some(_) => return Ok(Listing { tools, cut: true }),
                None => return Ok(Listing { tools, cut: false }),
            }
        }
        Ok(Listing { tools, cut: true })
    }

    /// Calls one tool. The result is the server's `tools/call` result, unchecked.
    pub(crate) async fn call_tool(&self, name: &str, arguments: &Map<String, Value>) -> Result<Value, Failure> {
        self.request("tools/call", json!({ "name": name, "arguments": arguments }), self.limits.call).await
    }

    /// Why the server's output ended, when it has.
    pub(crate) fn ended(&self) -> Option<String> {
        self.shared.closed.borrow().clone()
    }

    /// Resolves when the server's output has ended, with why.
    pub(crate) async fn closed(&self) -> String {
        let mut closed = self.shared.closed.subscribe();
        loop {
            if let Some(why) = closed.borrow_and_update().clone() {
                return why;
            }
            if closed.changed().await.is_err() {
                return "its output ended".into();
            }
        }
    }

    /// Resolves each time the server says its tool list has changed since `seen`, with the new count.
    pub(crate) async fn tools_changed(&self, seen: u64) -> u64 {
        let mut changed = self.shared.changed.subscribe();
        loop {
            let now = *changed.borrow_and_update();
            if now != seen {
                return now;
            }
            if changed.changed().await.is_err() {
                return std::future::pending().await;
            }
        }
    }

    /// Stops the server: its input is closed, which a well-behaved one takes as the end, and
    /// after a short wait the program and everything it started are stopped.
    pub(crate) async fn stop(&self) {
        // Ending the writer drops the server's input.
        self.tasks[0].abort();
        let child = self.child.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(mut child) = child {
            if tokio::time::timeout(self.limits.stop, child.wait()).await.is_err() {
                crate::agents::kill_tree(self.pid, &mut child).await;
            }
        }
        for task in &self.tasks {
            task.abort();
        }
        self.shared.fail_all(&Failure::Closed("it was stopped".into()));
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        // A connection let go without `stop` still leaves nothing reading or writing; the
        // program itself ends with its handle (it was started to end when dropped).
        for task in &self.tasks {
            task.abort();
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn malformed_matching_replies_fail_without_poisoning_the_next_call() {
        let executable = format!("node{}", std::env::consts::EXE_SUFFIX);
        let Some(program) = crate::searchpath::dirs().into_iter().map(|dir| dir.join(&executable)).find(|path| path.is_file()) else {
            eprintln!("skipped: node is not on the search path");
            return;
        };
        let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mcp_server.mjs");
        let launch = Launch {
            program,
            args: vec![script.to_string_lossy().into_owned(), "bad-replies".into()],
            env: vec![],
            cwd: None,
        };
        let limits = Limits {
            start: Duration::from_secs(20),
            list: Duration::from_secs(20),
            call: Duration::from_secs(20),
            stop: Duration::from_secs(2),
            message_bytes: 4 * 1024 * 1024,
        };
        let (connection, hello) = Connection::start(&launch, limits, Arc::new(Log::new(vec![]))).await.unwrap();
        assert_eq!(hello.protocol, PROTOCOL_VERSION);
        assert!(hello.tools);
        let listed = connection.list_tools(64).await.unwrap();
        assert!(!listed.cut);
        assert_eq!(listed.tools.len(), 14);
        let echo = |text: &str| json!({ "text": text }).as_object().unwrap().clone();
        let mut unexpected = Vec::new();
        for case in ["missing-version", "wrong-version", "both", "neither", "null-error", "bad-code", "bad-message", "not-a-response"] {
            let result = connection.call_tool("echo", &echo(case)).await;
            eprintln!("{case}: {result:?}");
            if !matches!(result, Err(Failure::Malformed(_))) {
                unexpected.push(case);
            }
            // A malformed reply completes only the matching request. No reconnect or retry.
            let next = connection.call_tool("echo", &echo("still working")).await.unwrap();
            assert_eq!(next, json!({ "content": [{ "type": "text", "text": "still working" }] }));
        }
        // A reply to an unknown ID is ignored; legitimate responses and errors still arrive.
        let valid = connection.call_tool("echo", &echo("unmatched-id")).await.unwrap();
        assert_eq!(valid, json!({ "content": [{ "type": "text", "text": "unmatched-id" }] }));
        assert_eq!(
            connection.call_tool("absent", &Map::new()).await,
            Err(Failure::Refused { code: -32602, message: "Unknown tool: absent".into() })
        );
        assert_eq!(connection.call_tool("fail", &Map::new()).await.unwrap()["isError"], true);
        assert!(connection.ended().is_none());
        connection.stop().await;
        assert!(unexpected.is_empty(), "accepted malformed replies: {unexpected:?}");
    }
}
