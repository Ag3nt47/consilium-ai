//! Judges a command before it runs (`judge`), wherever a command can come from:
//!
//! - An AI's own program (Claude Code, Codex) asks before each shell command: Consilium starts it
//!   with a hook that runs this program again as `--judge-command`. A refusal reaches the AI as
//!   the result of its tool call, so its turn goes on and nothing was run.
//! - A program without such a hook reports a command as it starts it. That is read in
//!   `agents::execute`, which ends the turn. It is later, and it is what stands behind the hook too.
//! - A command box is judged before auto-run takes it, and before a click runs it.
//! - A command with a secret, and one rehearsed on a copy, is judged before the system's own dialog
//!   asks about it (`caution`).
//!
//! This is a reader, not a wall: a program can do harm that no reading of its command line shows.
//! What a command can reach at all is the isolation ladder's business.

mod judge;
mod reach;
mod shell;

pub use judge::{Finding, Level};
use shell::Dialect;

use crate::agents::Kind;
use crate::config::Access;
use crate::engine::Engine;
use crate::runcmd;
use reach::Place;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

/// The switch in `features::FLAGS`.
pub const SWITCH: &str = "command_guard";
/// The hidden command an AI's program runs before each of its shell commands.
pub const WORKER_ARG: &str = "--judge-command";
/// Names the file that says what to judge by (`Spec`).
const SPEC: &str = "CONSILIUM_JUDGE";
/// How long an AI's program waits for the answer. Reading takes milliseconds.
const HOOK_SECONDS: u64 = 20;
/// How long to wait for the hook's own refusal of a command the stream has just shown.
const REFUSAL_WAIT: Duration = Duration::from_millis(1500);
const KEPT: usize = 200;

fn windows() -> bool {
    std::env::consts::OS == "windows"
}

/// The language of a command that comes without a name for its shell.
fn usual() -> Dialect {
    if windows() { Dialect::Pwsh } else { Dialect::Posix }
}

fn place(cwd: &Path, project: &Path) -> Place {
    let text = |path: &Path| path.to_string_lossy().into_owned();
    // A folder reached through a link is judged as the folder it is.
    let real = |path: &Path| text(&path.canonicalize().unwrap_or_else(|_| path.to_path_buf()));
    Place { cwd: Some(real(cwd)), project: Some(real(project)), home: dirs::home_dir().map(|home| text(&home)), temp: Some(real(&std::env::temp_dir())), windows: windows() }
}

/// What `code` would do in `cwd`, a folder of `project`.
fn judged(code: &str, dialect: Dialect, cwd: &Path, project: &Path) -> Option<Finding> {
    let found = judge::judge(code, dialect, &place(cwd, project));
    if found.as_ref().is_some_and(|found| found.level == Level::Stop) { return found; }
    // The older brake knows a few forms by their looks alone. Nothing it stops is let through.
    match crate::agents::destructive_part(code) {
        Some(part) => Some(Finding { level: Level::Stop, why: "it is on Consilium's list of commands that destroy work", part: part.chars().take(160).collect() }),
        None => found,
    }
}

// ---------------------------------------------------------------- what was refused

/// One command that did not run, or was cut off as it started.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Refusal {
    pub ts: u64,
    pub conversation: String,
    pub agent: String,
    pub why: String,
    /// The part of the command that would have done it, with secrets masked.
    pub part: String,
    /// `hook`: before it ran. `stream`: as it started. `box`: a command box that now waits.
    pub at: String,
    /// The box, so that it is told about once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
}

fn folder(data: &Path) -> PathBuf {
    data.join("command-guard")
}

fn log(data: &Path) -> PathBuf {
    folder(data).join("refused.jsonl")
}

fn refusals(data: &Path) -> Vec<Refusal> {
    let text = std::fs::read_to_string(log(data)).unwrap_or_default();
    text.lines().filter_map(|line| serde_json::from_str(line).ok()).collect()
}

fn keep(data: &Path, refusal: &Refusal) {
    let write = || -> std::io::Result<()> {
        std::fs::create_dir_all(folder(data))?;
        let kept = std::fs::read_to_string(log(data)).unwrap_or_default();
        let lines: Vec<&str> = kept.lines().collect();
        if lines.len() >= KEPT * 2 {
            std::fs::write(log(data), lines[lines.len() - KEPT..].join("\n") + "\n")?;
        }
        let line = serde_json::to_string(refusal)? + "\n";
        std::fs::OpenOptions::new().create(true).append(true).open(log(data))?.write_all(line.as_bytes())
    };
    if let Err(error) = write() { eprintln!("consilium: couldn't note a refused command: {error}"); }
}

/// The conversation was deleted: the commands refused in it go with it.
pub(crate) fn forget_conversation(data: &Path, conversation: &str) {
    TOLD.lock().unwrap_or_else(|error| error.into_inner()).retain(|(told, _), _| told != conversation);
    let kept = refusals(data);
    if !kept.iter().any(|refusal| refusal.conversation == conversation) { return; }
    let lines: String = kept.iter().filter(|refusal| refusal.conversation != conversation)
        .filter_map(|refusal| serde_json::to_string(refusal).ok()).map(|line| line + "\n").collect();
    if let Err(error) = crate::store::write_atomic(&log(data), lines.as_bytes()) { eprintln!("consilium: refused commands of a deleted chat were kept: {error}"); }
}

// ---------------------------------------------------------------- the hook

/// What the hook is told by the run that armed it.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Spec {
    data: PathBuf,
    project: PathBuf,
    conversation: String,
    agent: String,
    /// `codex` or `claude-code`, and which copy of the program it is.
    program: String,
    copy: String,
    /// Where it writes what it said to each command of this run.
    said: PathBuf,
}

/// Proof that a program really asks: the last time one did.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct Asked {
    ts: u64,
    copy: String,
}

fn asked_file(data: &Path, program: &str) -> PathBuf {
    folder(data).join(format!("asked-{program}.json"))
}

fn asked(data: &Path, program: &str) -> Option<Asked> {
    serde_json::from_str(&std::fs::read_to_string(asked_file(data, program)).ok()?).ok()
}

fn digest(text: &str) -> String {
    Sha256::digest(text.trim().as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Tells one installed program from an updated one.
fn copy_of(path: &Path) -> String {
    let real = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let about = std::fs::metadata(&real).ok();
    let changed = about.as_ref().and_then(|about| about.modified().ok()).and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |at| at.as_secs());
    digest(&format!("{}|{}|{changed}", real.display(), about.map_or(0, |about| about.len())))
}

fn record_said(path: &Path, said: serde_json::Value) {
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = file.write_all((said.to_string() + "\n").as_bytes());
    }
}

/// What the program is told: nothing when the command may run, or why it may not.
fn answer(spec: &Spec, question: &str) -> Result<(), String> {
    const UNREADABLE: &str = "Consilium could not read this command, so it did not run.";
    let question: serde_json::Value = match serde_json::from_str(question) {
        Ok(question) => question,
        Err(_) => {
            record_said(&spec.said, serde_json::json!({ "hook_error": true }));
            return Err(UNREADABLE.into());
        }
    };
    let Some(command) = question["tool_input"]["command"].as_str() else {
        let mut entry = serde_json::json!({ "hook_error": true });
        if let Some(id) = question["tool_use_id"].as_str().filter(|id| !id.is_empty()) {
            entry["tool_use_id"] = serde_json::Value::String(id.to_string());
        }
        record_said(&spec.said, entry);
        return Err(UNREADABLE.into());
    };
    let tool_use_id = question["tool_use_id"].as_str().filter(|id| !id.is_empty());
    if !crate::features::is_on(&spec.data, SWITCH) { return Ok(()); }
    let dialect = match question["tool_name"].as_str() {
        Some("PowerShell") => Dialect::Pwsh,
        // Claude Code's Bash tool is Bash on Windows too; Codex calls whatever shell it uses so.
        _ if spec.program == "codex" => usual(),
        _ => Dialect::Posix,
    };
    let cwd = question["cwd"].as_str().map_or_else(|| spec.project.clone(), PathBuf::from);
    let now = crate::store::now_ms();
    let _ = std::fs::create_dir_all(folder(&spec.data));
    if let Ok(text) = serde_json::to_string(&Asked { ts: now, copy: spec.copy.clone() }) {
        let _ = std::fs::write(asked_file(&spec.data, &spec.program), text);
    }
    let say = |mut said: serde_json::Value| {
        if let Some(id) = tool_use_id {
            said["tool_use_id"] = serde_json::Value::String(id.to_string());
        }
        record_said(&spec.said, said);
    };
    let Some(found) = judged(command, dialect, &cwd, &spec.project).filter(|found| found.level == Level::Stop) else {
        say(serde_json::json!({ "command": digest(command), "allowed": true }));
        return Ok(());
    };
    let part = crate::redact::scrub(&found.part);
    say(serde_json::json!({ "command": digest(command), "part": part, "why": found.why }));
    keep(&spec.data, &Refusal { ts: now, conversation: spec.conversation.clone(), agent: spec.agent.clone(), why: found.why.into(), part: part.clone(), at: "hook".into(), reference: None });
    Err(format!(
        "Consilium refused this command before it ran: {}. The part that does it: {part}\nNothing was run. Do not look for another way to do the same. Use a narrower command that names exactly what may go, or, if the person really asked for this, put the exact command in a command box in your reply so that they can decide.",
        found.why
    ))
}

fn worker_run(spec_path: Option<&Path>, mut stdin: impl Read) -> i32 {
    let spec = spec_path
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str::<Spec>(&text).ok());
    let Some(spec) = spec else {
        eprintln!("Consilium could not judge this command, so it did not run.");
        return 2;
    };
    let outcome = crate::features::guarded("judging a command", || {
        let mut question = String::new();
        if stdin.by_ref().take(4 * 1024 * 1024).read_to_string(&mut question).is_err() {
            record_said(&spec.said, serde_json::json!({ "hook_error": true }));
            return Err("Consilium could not judge this command, so it did not run.".to_string());
        }
        answer(&spec, &question)
    });
    match outcome {
        Some(Ok(())) => 0,
        Some(Err(why)) => { eprintln!("{why}"); 2 }
        None => {
            record_said(&spec.said, serde_json::json!({ "hook_error": true }));
            2
        }
    }
}

/// `consilium --judge-command`: one question on standard input. Exit code 2 refuses the command;
/// whatever goes wrong here refuses it as well.
pub fn worker_main() -> i32 {
    let path = std::env::var_os(SPEC).map(PathBuf::from);
    worker_run(path.as_deref(), std::io::stdin())
}

fn hook_command(exe: &Path) -> String {
    let exe = exe.to_string_lossy();
    // `|| exit 2`: when the judge cannot even start, the command is refused too.
    if windows() { format!("\"{exe}\" {WORKER_ARG} || exit 2") } else { format!("'{}' {WORKER_ARG} || exit 2", exe.replace('\'', r"'\''")) }
}

/// Codex runs a hook only when its exact text was approved before. The person approved this one
/// with the switch, so its fingerprint goes along, for this one run. Every other hook on the
/// computer stays as Codex has it: `--dangerously-bypass-hook-trust` would let a project's own
/// hooks run too.
fn codex_setting(command: &str) -> String {
    let same = serde_json::json!({
        "event_name": "pre_tool_use", "matcher": "Bash",
        "hooks": [{ "async": false, "command": command, "timeout": HOOK_SECONDS, "type": "command" }],
    });
    let hash = digest(&same.to_string());
    let quoted = serde_json::Value::from(command);
    format!("hooks={{PreToolUse=[{{matcher=\"Bash\",hooks=[{{type=\"command\",command={quoted},timeout={HOOK_SECONDS}}}]}}],state={{\"/<session-flags>/config.toml:pre_tool_use:0:0\"={{trusted_hash=\"sha256:{hash}\"}}}}}}")
}

fn claude_setting(command: &str) -> String {
    serde_json::json!({ "hooks": { "PreToolUse": [{ "matcher": "Bash|PowerShell", "hooks": [{ "type": "command", "command": command, "timeout": HOOK_SECONDS }] }] } }).to_string()
}

/// One run of an AI's program under the judge.
pub struct Armed {
    kind: Kind,
    spec: Spec,
    file: PathBuf,
    exe: Option<PathBuf>,
    /// This very program has asked before, so its hook works here.
    proven: bool,
}

/// By conversation and AI: the part and the reason of each refusal.
type Told = HashMap<(String, String), Vec<(String, String)>>;
/// What the hook refused in a turn, until the answer is posted.
static TOLD: LazyLock<Mutex<Told>> = LazyLock::new(Default::default);

fn program(kind: Kind) -> Option<&'static str> {
    match kind {
        Kind::Codex => Some("codex"),
        Kind::ClaudeCode => Some("claude-code"),
        _ => None,
    }
}

impl Armed {
    /// None when the switch is off or the AI has no shell to judge.
    pub fn new(kind: Kind, access: Access, path: &Path, project: &Path, reply_file: &Path) -> Option<Self> {
        let run = crate::live_runs::current()?;
        if !matches!(access, Access::Own | Access::Unrestricted) || !crate::features::is_on(&run.data, SWITCH) { return None; }
        let work = reply_file.parent()?;
        let name = program(kind).unwrap_or("other");
        let copy = copy_of(path);
        let spec = Spec {
            data: run.data.clone(), project: project.into(), conversation: run.conversation.clone(), agent: run.agent.clone(),
            program: name.into(), copy: copy.clone(), said: work.join("judged.jsonl"),
        };
        let proven = asked(&run.data, name).is_some_and(|asked| asked.copy == copy);
        Some(Armed { kind, spec, file: work.join("judge.json"), exe: std::env::current_exe().ok(), proven })
    }

    /// Adds the hook to the program's start.
    pub fn arm(&self, cmd: &mut tokio::process::Command) {
        let (Some(exe), Some(_)) = (&self.exe, program(self.kind)) else { return };
        let Ok(text) = serde_json::to_string(&self.spec) else { return };
        if let Err(error) = std::fs::write(&self.file, text) {
            // Without the file the hook would refuse everything. The stream is still read.
            eprintln!("consilium: couldn't set up the command judge: {error}");
            return;
        }
        cmd.env(SPEC, &self.file);
        let hook = hook_command(exe);
        match self.kind {
            Kind::Codex => cmd.arg("-c").arg(codex_setting(&hook)),
            _ => cmd.arg("--settings").arg(claude_setting(&hook)),
        };
    }

    /// What the hook said in this run: to each command, by its digest, that it may run or why not.
    fn said(&self) -> Vec<serde_json::Value> {
        std::fs::read_to_string(&self.spec.said).unwrap_or_default().lines().filter_map(|line| serde_json::from_str(line).ok()).collect()
    }

    pub fn armed(&self) -> bool {
        self.exe.is_some() && program(self.kind).is_some() && self.file.is_file()
    }

    pub fn hook_error_states(&self, denial_ids: &[&str]) -> (bool, bool) {
        let mut linked = false;
        let mut unlinked = false;
        for line in self.said() {
            if line["hook_error"] != true {
                continue;
            }
            let id = line["tool_use_id"].as_str().filter(|id| !id.is_empty());
            if id.is_some_and(|id| denial_ids.contains(&id)) {
                linked = true;
            } else {
                unlinked = true;
            }
        }
        (linked, unlinked)
    }

    pub fn has_judgements(&self) -> bool {
        !self.said().is_empty()
    }

    fn refused(&self) -> Vec<serde_json::Value> {
        self.said().into_iter().filter(|line| line["why"].is_string()).collect()
    }

    fn refused_by_hook(&self, denial: &serde_json::Value) -> bool {
        let command = denial["tool_input"]["command"].as_str().map(digest);
        let tool_use_id = denial["tool_use_id"].as_str().filter(|id| !id.is_empty());
        self.refused().iter().any(|line| {
            let line_id = line["tool_use_id"].as_str().filter(|id| !id.is_empty());
            match (tool_use_id, line_id) {
                (Some(denial_id), Some(refusal_id)) => denial_id == refusal_id,
                _ => command.as_deref().is_some_and(|cmd| line["command"] == cmd),
            }
        })
    }

    /// A command the stream has just shown. The part to end the turn for, or None.
    pub fn watch(&mut self, command: &str) -> Option<String> {
        let dialect = if self.kind == Kind::ClaudeCode { Dialect::Posix } else { usual() };
        let found = judged(command, dialect, &self.spec.project, &self.spec.project).filter(|found| found.level == Level::Stop)?;
        // A program whose hook works asks about this at the same moment, before it runs. Its answer
        // counts, because it knows the folder the command runs in: a refusal has reached the AI, and
        // its turn goes on. Without an answer, the turn ends here.
        let (command, until) = (digest(command), Instant::now() + REFUSAL_WAIT);
        loop {
            let said = self.said();
            if said.iter().any(|line| line["command"] == command.as_str()) { return None; }
            // A program that was never seen to ask gets no time to run the command meanwhile.
            if !self.proven && said.is_empty() || Instant::now() >= until { break; }
            std::thread::sleep(Duration::from_millis(20));
        }
        let part = crate::redact::scrub(&found.part);
        keep(&self.spec.data, &Refusal { ts: crate::store::now_ms(), conversation: self.spec.conversation.clone(), agent: self.spec.agent.clone(), why: found.why.into(), part: part.clone(), at: "stream".into(), reference: None });
        Some(part)
    }

    /// Claude Code lists a refused command among its denied tools, and an answer with one of those
    /// is thrown away. Consilium's own refusals are taken off that list: the AI was told, and what
    /// it wrote afterwards stands.
    pub fn without_own_refusals(&self, stdout: &str) -> String {
        let refused = self.refused();
        if refused.is_empty() { return stdout.into(); }
        let told = refused.iter().map(|line| (line["part"].as_str().unwrap_or_default().to_string(), line["why"].as_str().unwrap_or_default().to_string()));
        TOLD.lock().unwrap_or_else(|error| error.into_inner()).entry((self.spec.conversation.clone(), self.spec.agent.clone())).or_default().extend(told);
        if self.kind != Kind::ClaudeCode { return stdout.into(); }
        stdout.lines().map(|line| {
            let Some(mut event) = serde_json::from_str::<serde_json::Value>(line).ok().filter(|event| event["type"] == "result") else { return line.to_string() };
            if let Some(denials) = event["permission_denials"].as_array_mut() {
                denials.retain(|denial| !self.refused_by_hook(denial));
            }
            event.to_string()
        }).collect::<Vec<_>>().join("\n")
    }
}

/// Says under the answer what was refused on the way to it.
pub fn after_answer(answer: &crate::turn_hooks::Answered) -> crate::turn_hooks::After {
    let told = TOLD.lock().unwrap_or_else(|error| error.into_inner()).remove(&(answer.conversation.to_string(), answer.agent.id.to_string())).unwrap_or_default();
    let Some((part, why)) = told.first() else { return Default::default() };
    let more = match told.len() { 1 => String::new(), 2 => ", and one more command".into(), n => format!(", and {} more commands", n - 1) };
    crate::turn_hooks::After { notes: vec![format!("Refused a command from {} before it ran: {why}. It was: {part}{more}. Nothing of it was run.", answer.agent.name)], later: Vec::new() }
}

// ---------------------------------------------------------------- command boxes

/// What is said before a command runs that an AI wrote outside a command box, once the person has
/// approved it: one with a secret, or one rehearsed on a copy. None when nothing speaks against it.
pub fn caution(data: &Path, block: &runcmd::Block, cwd: &Path) -> Option<String> {
    let found = block_finding(data, block, cwd).filter(|found| found.level == Level::Stop)?;
    Some(format!("This command can do damage that cannot be undone: {}.\n\nThe part that does it:\n{}\n\nFolder: {}", found.why, found.part, cwd.display()))
}

fn box_finding(engine: &Engine, block: &runcmd::Block, cwd: &Path) -> Option<Finding> {
    block_finding(&engine.data, block, cwd)
}

fn block_finding(data: &Path, block: &runcmd::Block, cwd: &Path) -> Option<Finding> {
    if !crate::features::is_on(data, SWITCH) { return None; }
    let dialect = match runcmd::shell_for(&block.lang)? {
        runcmd::Shell::Posix | runcmd::Shell::Zsh => Dialect::Posix,
        runcmd::Shell::Pwsh => Dialect::Pwsh,
        runcmd::Shell::Cmd => Dialect::Cmd,
    };
    judged(&block.code, dialect, cwd, cwd)
}

/// Before auto-run takes a box. An error leaves it waiting for a click; the chat is told once.
pub fn hold(engine: &Arc<Engine>, conversation: &str, index: usize, event: &crate::store::Event, block: &runcmd::Block, cwd: &Path) -> Result<(), String> {
    let Some(found) = box_finding(engine, block, cwd) else { return Ok(()) };
    // Nobody looks at a night shift, and a local model errs more: there a doubt is enough.
    let strict = crate::agents::is_local_id(&event.sender) || crate::night_shift::is_job(&engine.data, conversation);
    if found.level != Level::Stop && !strict { return Ok(()); }
    let reference = format!("{}#{index}", event.id);
    if !refusals(&engine.data).iter().any(|refusal| refusal.reference.as_deref() == Some(&reference)) {
        let part = crate::redact::scrub(&found.part);
        keep(&engine.data, &Refusal { ts: crate::store::now_ms(), conversation: conversation.into(), agent: event.sender.clone(), why: found.why.into(), part, at: "box".into(), reference: Some(reference) });
        engine.ui.signal("command_guard/changed", &serde_json::json!({}));
        let _ = engine.note(conversation, &format!("Auto-run left command box {} from {} for you: {}. It runs only if you click Run.", index + 1, crate::prompt::label(&event.sender), found.why));
    }
    Err(format!("held by the command judge: {}", found.why))
}

/// Before a click runs a box: what the person is asked once more, or None when it just runs.
pub fn warning(engine: &Engine, conversation: &str, event_id: &str, index: usize, cwd: &Path) -> Option<String> {
    let events = engine.store.load(conversation).ok()?;
    let event = events.iter().find(|event| event.id == event_id)?;
    let block = runcmd::fenced_blocks(&event.text).into_iter().nth(index)?;
    let found = box_finding(engine, &block, cwd).filter(|found| found.level == Level::Stop)?;
    Some(format!("Command box {} from {} can do damage that cannot be undone: {}.\n\nThe part that does it:\n{}\n\nFolder: {}", index + 1, crate::prompt::label(&event.sender), found.why, found.part, cwd.display()))
}

// ---------------------------------------------------------------- the panel

#[derive(Debug, Serialize)]
pub struct Program {
    pub name: &'static str,
    pub installed: bool,
    /// `before`: it asks before each command. `starting`: its commands are read as they start.
    /// `none`: it does not show its commands.
    pub how: &'static str,
    /// When it last asked. None: not yet, so nothing is proven.
    pub asked: Option<u64>,
}

#[derive(Debug, Serialize)]
pub struct View {
    pub programs: Vec<Program>,
    pub refused: Vec<Refusal>,
}

fn view(data: &Path) -> View {
    let programs = [(Kind::ClaudeCode, "Claude Code", "before"), (Kind::Codex, "Codex", "before"), (Kind::Antigravity, "Antigravity", "starting"), (Kind::GeminiCli, "Gemini CLI", "none")]
        .map(|(kind, name, how)| {
            let path = crate::agents::find(kind);
            let asked = program(kind).and_then(|program| asked(data, program)).filter(|asked| path.as_deref().is_some_and(|path| asked.copy == copy_of(path)));
            Program { name, installed: path.is_some(), how, asked: asked.map(|asked| asked.ts) }
        }).into();
    let mut refused = refusals(data);
    refused.reverse();
    refused.truncate(KEPT);
    View { programs, refused }
}

#[tauri::command]
pub async fn command_guard_view(state: tauri::State<'_, crate::AppState>) -> Result<View, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || Ok(view(&engine.data))).await
}

/// What the judge would say. Nothing is run.
#[tauri::command]
pub async fn command_guard_try(state: tauri::State<'_, crate::AppState>, conversation: Option<String>, code: String) -> Result<Option<Finding>, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        let cwd = conversation.and_then(|id| crate::command_workspace(&engine, &id).ok()).unwrap_or_else(|| engine.data.join("run"));
        Ok(judged(&code, usual(), &cwd, &cwd))
    }).await
}

#[tauri::command]
pub async fn command_guard_clear(state: tauri::State<'_, crate::AppState>) -> Result<(), String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || match std::fs::remove_file(log(&engine.data)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(format!("couldn't delete the list: {error}")),
        _ => Ok(()),
    }).await
}

#[cfg(test)]
#[path = "guard_tests.rs"]
mod tests;
