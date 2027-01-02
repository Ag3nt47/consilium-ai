//! One proposed change to a project, made and tried apart from it.
//!
//! What `evolve` (many small variations, kept by measurement) and `update_proposal` (one change,
//! kept by checks and a review) have in common. An AI is asked with chat access only: it sees the
//! text it is given, has no tools and no folder, and answers with edits written out. Consilium puts
//! those edits into a copy of the project (`night_copy`), and only into the files that were agreed.
//! Nothing here touches the person's own files; a finished change comes back as a branch.
//!
//! The copy keeps the work apart. It is not a sandbox: a check or a measurement that runs there
//! runs what the AI wrote, with the person's rights. So the person approves the exact commands
//! first (`feature_approval`). A change can touch neither the lists of checks and hooks nor the
//! scripts of a package.json, so the commands stay the ones that were approved. Tests, build files
//! and other code those commands run can change like any source; the person sees the whole patch.

use crate::agents::{self, AgentReply};
use crate::config::Access;
use crate::engine::Engine;
use crate::one_shot::{self, Limits};
use crate::restore::git;
use crate::night_copy;
use crate::work_check::{Check, Verdict};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::future::Future;
use std::path::{Component, Path};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// The longest one answer is waited for.
const ANSWER: Duration = Duration::from_secs(15 * 60);
const MOST_EDITS: usize = 24;
const LARGEST_FILE: u64 = 200 * 1024;
/// All the source text one question may carry.
pub const SOURCE: usize = 90_000;

pub type Reply = Pin<Box<dyn Future<Output = Result<AgentReply, String>> + Send>>;

/// Who is asked. The tests put made-up AIs here.
pub trait Mind: Send + Sync {
    fn ask(&self, agent: &str, system: String, prompt: String, stop: CancellationToken) -> Reply;
}

/// The council's own AIs, with chat access, counted like any other answer.
pub struct Council {
    pub engine: Arc<Engine>,
    pub conversation: String,
}

impl Mind for Council {
    fn ask(&self, agent: &str, system: String, prompt: String, stop: CancellationToken) -> Reply {
        let (engine, conversation, id) = (self.engine.clone(), self.conversation.clone(), agent.to_owned());
        Box::pin(async move {
            let agent = agents::by_id(&id).ok_or("That AI is no longer in the council.")?;
            let runtime = engine.specialist_runtime();
            if crate::localpower::is_powered_off(agent.id) {
                return Err(format!("{} is switched off.", agent.name));
            }
            if let Some(why) = crate::limits::sits_out(&engine.data, &engine.store, engine.ui.as_ref(), &conversation, agent) {
                return Err(why);
            }
            let _slot = if agents::provider_of(agent).is_none() {
                crate::engine::wait_for_agent_slot(runtime.slot_dir.clone(), runtime.slot_limit, &stop).await?
            } else {
                None
            };
            let _asking = crate::auto_power::global().busy(agent.id);
            let window = match agents::provider_of(agent) {
                Some(provider) => crate::apiagent::routed_local_window(agent.id, provider).await,
                None => None,
            };
            let model = engine.config.model(agent.id);
            let files = crate::attach::Files::default();
            // Ends this answer alone when it takes too long. `stop` is what the freeze controls end.
            let this = stop.child_token();
            let work = agents::run_with_files_observed(agent, Access::Chat, None, &system, &prompt, &files, &this, None, Vec::new(), model.as_deref(), window);
            let asked = crate::live_runs::beside(&engine.data, &conversation, agent.id, &stop, work);
            let reply = match tokio::time::timeout(ANSWER, asked).await {
                Ok(reply) => reply,
                Err(_) => { this.cancel(); return Err(format!("{} gave no answer in {} minutes.", agent.name, ANSWER.as_secs() / 60)) }
            };
            match reply {
                Ok(reply) => {
                    let _ = engine.store.append_hidden_usage(&conversation, agent.id, reply.usage);
                    Ok(reply)
                }
                Err(why) => {
                    let now = crate::store::now_ms();
                    if let Some(until) = crate::bench::usage_limit(&why, now) {
                        runtime.bench.bench(agent.id, until, crate::bench::reset_reported(&why, now));
                    }
                    Err(crate::redact::scrub(&why))
                }
            }
        })
    }
}

/// Asks the first of `who` that answers, starting at `turn`. Returns who it was.
pub async fn ask_one(mind: &dyn Mind, who: &[String], turn: usize, system: &str, prompt: &str, stop: &CancellationToken) -> Result<(String, AgentReply), String> {
    let mut why = "No AI is ready to answer.".to_owned();
    for step in 0..who.len() {
        if stop.is_cancelled() {
            return Err("stopped".into());
        }
        let agent = &who[(turn + step) % who.len()];
        let this = stop.child_token();
        match mind.ask(agent, system.to_owned(), prompt.to_owned(), this.clone()).await {
            Ok(reply) => return Ok((agent.clone(), reply)),
            // The person ended this answer with the freeze controls: no other AI is asked instead.
            Err(_) if this.is_cancelled() => { stop.cancel(); return Err("stopped".into()); }
            Err(error) => why = error,
        }
    }
    Err(if stop.is_cancelled() { "stopped".into() } else { why })
}

/// One edit: `find` stands exactly once in `file` and becomes `with`. An empty `find` is a new file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Edit {
    pub file: String,
    pub find: String,
    pub with: String,
}

pub const HOW_TO_EDIT: &str = "Write each edit like this, with the marks alone on their lines:\n\
@@FILE path/of/the/file\n@@FIND\nthe exact lines that are there now\n@@WITH\nthe lines that take their place\n@@END\n\
The text after @@FIND has to stand exactly once in the file, to the letter, with its indentation: include enough lines to make it unique, and no more. \
Leave it empty only to write a file that does not exist yet. Several edits may follow each other. Nothing between the marks is explained or shortened.";

/// The edits of an answer. Text around them is ignored; one that is cut off is an error, because
/// half a change must not be tried as a whole one.
pub fn edits(text: &str) -> Result<Vec<Edit>, String> {
    enum At { Out, File, Find, With }
    let (mut at, mut all) = (At::Out, Vec::new());
    let mut now = Edit { file: String::new(), find: String::new(), with: String::new() };
    let mut file = String::new();
    for line in text.lines() {
        let mark = line.trim_end();
        at = match at {
            At::Out | At::File if mark.starts_with("@@FILE ") => {
                file = mark["@@FILE ".len()..].trim().trim_matches('`').to_owned();
                At::File
            }
            // A second edit of the same file may leave its name out.
            At::Out | At::File if mark == "@@FIND" && !file.is_empty() => {
                now = Edit { file: file.clone(), find: String::new(), with: String::new() };
                At::Find
            }
            At::Find if mark == "@@WITH" => At::With,
            At::With if mark == "@@END" => {
                all.push(std::mem::replace(&mut now, Edit { file: String::new(), find: String::new(), with: String::new() }));
                At::Out
            }
            At::Find | At::With if ["@@FIND", "@@WITH", "@@END"].contains(&mark) || mark.starts_with("@@FILE ") => {
                return Err(format!("The marks of an edit of {} are out of order.", now.file));
            }
            At::Find => { now.find.push_str(line); now.find.push('\n'); At::Find }
            At::With => { now.with.push_str(line); now.with.push('\n'); At::With }
            other => other,
        };
    }
    if matches!(at, At::Find | At::With) {
        return Err("The answer was cut off in the middle of an edit.".into());
    }
    if all.len() > MOST_EDITS {
        return Err(format!("The answer has {} edits; {MOST_EDITS} are the most for one change.", all.len()));
    }
    Ok(all)
}

/// A file name inside the project, as Git writes it, that a proposed change may touch at all.
pub fn plain_name(file: &str) -> Result<(), String> {
    let path = Path::new(file);
    if file.is_empty() || file.contains(['\\', ':', '\0']) || file.chars().any(char::is_control) || !path.components().all(|part| matches!(part, Component::Normal(_))) {
        return Err(format!("“{file}” is not a file inside the project."));
    }
    // Names that Windows or macOS would take for another one: ".git.", "GIT~1", or with a
    // character nobody sees in the middle.
    let alias = |part: &str| part.ends_with(['.', ' ']) || part.starts_with(' ')
        || part.split_once('~').is_some_and(|(_, end)| end.starts_with(|c: char| c.is_ascii_digit()))
        || part.chars().any(|c| matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}'));
    if file.split('/').any(alias) {
        return Err(format!("“{}” is a name that not every system reads alike.", file.escape_debug()));
    }
    let lower = file.to_lowercase();
    let first = lower.split('/').next().unwrap_or_default();
    // What decides which checks run, what runs at a commit, and what runs on GitHub.
    if matches!(first, ".git" | ".githooks" | ".github" | ".husky" | ".consilium") || lower.split('/').any(|part| part == ".git") {
        return Err(format!("“{file}” decides what is checked or run, so a proposed change may not touch it."));
    }
    Ok(())
}

/// The text of a file of the copy. A link is refused: it could lead anywhere.
pub fn read(copy: &Path, file: &str) -> Result<String, String> {
    plain_name(file)?;
    let mut at = copy.to_path_buf();
    for part in Path::new(file).components() {
        at.push(part);
        if at.symlink_metadata().is_ok_and(|about| about.file_type().is_symlink()) {
            return Err(format!("“{file}” is reached through a link."));
        }
    }
    let about = at.metadata().map_err(|_| format!("There is no file “{file}”."))?;
    if !about.is_file() || about.len() > LARGEST_FILE {
        return Err(format!("“{file}” is not a file of at most {} KB.", LARGEST_FILE / 1024));
    }
    std::fs::read_to_string(&at).map_err(|_| format!("“{file}” is not text."))
}

/// Puts the edits into the copy. All are checked before the first is written, and only files in
/// `allowed` may change (any, where it is None).
pub fn apply(copy: &Path, edits: &[Edit], allowed: Option<&[String]>) -> Result<Vec<String>, String> {
    let mut files: std::collections::BTreeMap<String, String> = std::collections::BTreeMap::new();
    for edit in edits {
        plain_name(&edit.file)?;
        if allowed.is_some_and(|allowed| !allowed.contains(&edit.file)) {
            return Err(format!("It changes “{}”, which is not one of the files it was given.", edit.file));
        }
        let known = match files.get(&edit.file) {
            Some(text) => Some(text.clone()),
            None if copy.join(&edit.file).symlink_metadata().is_ok() => Some(read(copy, &edit.file)?),
            None => None,
        };
        let text = match known {
            None if edit.find.trim().is_empty() => {
                // The folder may be a link even where the file is new.
                let mut at = copy.to_path_buf();
                for part in Path::new(&edit.file).components() {
                    at.push(part);
                    if at.symlink_metadata().is_ok_and(|about| about.file_type().is_symlink()) {
                        return Err(format!("“{}” is reached through a link.", edit.file));
                    }
                }
                edit.with.clone()
            }
            None => return Err(format!("There is no file “{}” to change.", edit.file)),
            Some(_) if edit.find.trim().is_empty() => return Err(format!("“{}” exists already; an edit has to say which lines it replaces.", edit.file)),
            Some(text) => replace_once(&text, edit)?,
        };
        if text.len() as u64 > LARGEST_FILE {
            return Err(format!("“{}” would grow past {} KB.", edit.file, LARGEST_FILE / 1024));
        }
        files.insert(edit.file.clone(), text);
    }
    if files.is_empty() {
        return Err("The answer has no edit in it.".into());
    }
    for (file, text) in &files {
        // `npm test` is what these say it is, and the person approved it as it stands now.
        if file.to_lowercase().rsplit('/').next() == Some("package.json") {
            let before = if copy.join(file).exists() { read(copy, file)? } else { String::new() };
            if scripts(&before) != scripts(text) {
                return Err(format!("It changes the scripts of “{file}”, which decide what the approved commands run."));
            }
        }
    }
    for (file, text) in &files {
        let at = copy.join(file);
        if let Some(folder) = at.parent() {
            std::fs::create_dir_all(folder).map_err(|e| format!("“{file}” could not be written: {e}"))?;
        }
        std::fs::write(&at, text).map_err(|e| format!("“{file}” could not be written: {e}"))?;
    }
    Ok(files.into_keys().collect())
}

fn scripts(package: &str) -> Option<Value> {
    serde_json::from_str::<Value>(package.trim_start_matches('\u{feff}')).ok()?.get("scripts").cloned()
}

fn replace_once(text: &str, edit: &Edit) -> Result<String, String> {
    // The AI saw the file with plain line ends, and it keeps the ones it has.
    let crlf = text.contains("\r\n");
    let plain = if crlf { text.replace("\r\n", "\n") } else { text.to_owned() };
    // The last line of a file may have no line end.
    let tail = edit.find.strip_suffix('\n').unwrap_or(&edit.find);
    let (find, with) = if plain.matches(edit.find.as_str()).count() == 0 && plain.ends_with(tail) {
        (tail, edit.with.strip_suffix('\n').unwrap_or(&edit.with))
    } else {
        (edit.find.as_str(), edit.with.as_str())
    };
    // A whole line, and not the end of a longer one that happens to be the same.
    let places: Vec<usize> = plain.match_indices(find).map(|(at, _)| at).filter(|at| *at == 0 || plain.as_bytes()[at - 1] == b'\n').collect();
    let [at] = places[..] else {
        return Err(format!("The lines to replace in “{}” stand there {} times, not once.", edit.file, places.len()));
    };
    let new = format!("{}{with}{}", &plain[..at], &plain[at + find.len()..]);
    Ok(if crlf { new.replace('\n', "\r\n") } else { new })
}

/// The files as they are given to an AI. A file that holds what looks like a key is not given.
pub fn sources(copy: &Path, files: &[String]) -> Result<String, String> {
    let mut text = String::new();
    for file in files {
        let source = read(copy, file)?.replace("\r\n", "\n");
        if crate::redact::scrub(&source) != source {
            return Err(format!("“{file}” holds what looks like a password or a key, so it is not given to an AI."));
        }
        text.push_str(&format!("\n===== {file} =====\n{source}{}", if source.ends_with('\n') { "" } else { "\n" }));
    }
    if text.len() > SOURCE {
        return Err(format!("These files are {} KB together; {} KB is the most for one question. Choose fewer or smaller ones.", text.len() / 1024, SOURCE / 1024));
    }
    Ok(text)
}

/// A commit that holds the tree of `commit` as one step after `base`, however it came about.
pub fn as_one_step(copy: &Path, commit: &str, base: &str, title: &str) -> Result<String, String> {
    let tree = git(copy, &["rev-parse", "--verify", &format!("{commit}^{{tree}}")])?;
    git(copy, &["commit-tree", &tree, "-p", base, "-m", title])
}

/// What the change is, for an AI to read: at most `most` bytes, cut between two lines.
pub fn patch(copy: &Path, base: &str, commit: &str, most: usize) -> Result<String, String> {
    let text = git(copy, &["diff", "--no-ext-diff", "--no-textconv", "--no-color", "--unified=3", base, commit])?;
    if text.len() <= most {
        return Ok(text);
    }
    let end = text[..text.floor_char_boundary(most)].rfind('\n').unwrap_or(0);
    Ok(format!("{}\n[the rest of the patch is left out]", &text[..end]))
}

/// How one run of a command ended: its exit code (None when it ran out of time), what it printed
/// and how long it took.
pub struct Ran {
    pub code: Option<i32>,
    pub output: String,
    pub took: Duration,
}

/// This computer's own, which is the one the project's checks run in too (work_check.rs).
fn shell() -> &'static str { if std::env::consts::OS == "windows" { "powershell" } else { "bash" } }

/// Runs a command line of the person's in the copy, with this computer's own shell.
pub async fn run(command: &str, copy: &Path, scratch: &Path, limit: Duration, stop: &CancellationToken) -> Result<Ran, String> {
    let block = crate::runcmd::Block { lang: shell().into(), code: command.into(), closed: true };
    let outcome = crate::runcmd::run_bounded(&block, copy, scratch, limit, stop).await?;
    Ok(Ran { code: if outcome.timed_out { None } else { outcome.code }, output: outcome.output, took: outcome.elapsed })
}

/// Whether a command may be part of such a run at all: one line, and nothing that could do
/// lasting damage, install or publish.
pub fn may_run(command: &str) -> Result<(), String> {
    let block = crate::runcmd::Block { lang: shell().into(), code: command.into(), closed: true };
    if command.trim().is_empty() || command.contains(['\n', '\r']) || command.len() > 300 {
        return Err("Give the command as one line of at most 300 characters.".into());
    }
    if crate::runcmd::local_auto_runnable(&block) {
        return Ok(());
    }
    crate::runcmd::check(&block)?;
    Err(match crate::runcmd::risky(command) {
        Some(why) => format!("This command cannot be run many times unasked: {why}."),
        None => "This command installs, publishes or needs administrator rights, so it cannot be run unasked.".into(),
    })
}

/// The tracked files of the copy, for choosing from.
pub fn tracked(copy: &Path) -> Result<Vec<String>, String> {
    let mut command = std::process::Command::new("git");
    command.current_dir(copy).args(["-c", "core.quotePath=false", "ls-files", "-z"]).env("GIT_TERMINAL_PROMPT", "0").env("GIT_OPTIONAL_LOCKS", "0");
    let out = one_shot::run_blocking(command, Limits { time: Duration::from_secs(20), keep: one_shot::ANSWER, stop: None }).map_err(|e| format!("couldn't run git: {e}"))?;
    if !out.success() {
        return Err("Git could not list the files of this project.".into());
    }
    Ok(out.stdout.text().split('\0').filter(|name| !name.is_empty() && plain_name(name).is_ok()).map(str::to_owned).collect())
}

/// Cancels `stop` when the person presses Stop all or switches the feature off, however long the
/// step is that runs then. Returns why, once `stop` is cancelled; None when somebody else did it.
pub async fn until_stopped(engine: Arc<Engine>, switch: &'static str, started: u64, stop: CancellationToken) -> Option<String> {
    loop {
        tokio::select! {
            _ = stop.cancelled() => return None,
            _ = tokio::time::sleep(Duration::from_millis(500)) => {}
        }
        let why = if crate::held::everywhere_since(engine.store.dir(), started) {
            "You pressed Stop all."
        } else if !crate::features::is_on(&engine.data, switch) {
            "The feature was switched off."
        } else {
            continue;
        };
        stop.cancel();
        return Some(why.into());
    }
}

/// The AIs that can answer now, the cloud ones first and then the models on this computer, best first.
pub fn ready(engine: &Engine, conversation: &str) -> Vec<String> {
    let config = engine.config.get();
    let priority = config.local_ai_priority();
    let mut who = engine.automatic_members(conversation, &config.members);
    // Without a ranked backup list, automatic_members does not check local power.
    // Council::ask cannot start a switched-off model, even as a second reader.
    who.retain(|id| !crate::localpower::is_powered_off(id)
        && agents::by_id(id).is_some_and(|agent| crate::limits::may_answer(&engine.data, &engine.store, conversation, agent)));
    who.sort_by_key(|id| agents::is_local_id(id).then(|| crate::task_balance::local_rank(&priority, id)));
    who
}

pub fn names(who: &[String]) -> String {
    who.iter().map(|id| crate::prompt::label(id)).collect::<Vec<_>>().join(", ")
}

/// The one Git project the conversation works in.
pub fn project_of(engine: &Engine, conversation: &str) -> Result<String, String> {
    if crate::peer_sync::is_mirror(conversation) {
        return Err("Start this on the computer that owns this conversation.".into());
    }
    let folder = engine.store.meta(conversation)?.workspace.filter(|folder| !folder.trim().is_empty()).ok_or("Give this conversation a project folder first.")?;
    night_copy::repo_of(Path::new(&folder))?;
    Ok(folder)
}

/// The names of the checks that will run in a copy of this project. What is not committed is not
/// in the copy, so the names are compared again there (see `check`).
pub fn checks_of(data: &Path, project: &Path) -> Vec<Check> {
    crate::work_check::plan(project, std::env::consts::OS, &crate::skills::library_dir(data))
}

pub fn check_names(checks: &[Check]) -> Vec<String> {
    checks.iter().filter(|check| !crate::work_check::is_consiliums_own(&check.shown)).map(|check| check.shown.clone()).collect()
}

/// Runs the checks in the copy. With `base`, one that fails there too is not held against the
/// change; without it every failure counts. Ok with a few words when nothing failed, Err with what did.
pub async fn check(data: &Path, copy: &Path, base: Option<&str>, expected: &[String], stop: &CancellationToken) -> Result<String, Refused> {
    let checks = checks_of(data, copy);
    let names = check_names(&checks);
    // The person read a list and allowed that one. A change that adds a check would run something else.
    if names != expected {
        return Err(Refused::Not(format!("The checks of the project are not the ones you approved ({}).", if names.is_empty() { "none".into() } else { names.join(", ") })));
    }
    told(crate::work_check::run(&checks, copy, &data.join("run"), std::env::consts::OS, stop, base, |_| {}).await)
}

/// A watched repair has to pass every approved project check on its own, without
/// a baseline exemption or a skipped test being mistaken for a passing run.
fn check_all_result(verdict: Result<Verdict, String>, expected: &[String]) -> Result<String, Refused> {
    match &verdict {
        Ok(Verdict::Passed { ran, .. }) if !expected.is_empty()
            && ran.iter().filter(|name| !crate::work_check::is_consiliums_own(name)).eq(expected) => told(verdict),
        Ok(Verdict::Passed { .. } | Verdict::Nothing) => Err(Refused::Not("Some approved checks did not run.".into())),
        _ => told(verdict),
    }
}

pub async fn check_all(data: &Path, copy: &Path, expected: &[String], stop: &CancellationToken) -> Result<String, Refused> {
    let checks = checks_of(data, copy);
    if check_names(&checks) != expected || expected.is_empty() {
        return Err(Refused::Not("The approved checks have changed.".into()));
    }
    check_all_result(crate::work_check::run(&checks, copy, &data.join("run"), std::env::consts::OS, stop, None, |_| {}).await, expected)
}

fn told(verdict: Result<Verdict, String>) -> Result<String, Refused> {
    match verdict {
        Ok(Verdict::Failed { check, evidence }) => Err(Refused::Failed { check, evidence: crate::redact::scrub(&evidence) }),
        Ok(Verdict::Passed { ran, skipped, .. }) => {
            let mut text = if ran.is_empty() { "none could run".to_owned() } else { format!("{} passed", ran.join(", ")) };
            if !skipped.is_empty() { text.push_str(&format!("; not counted: {}", skipped.join(", "))); }
            Ok(text)
        }
        Ok(Verdict::Nothing) => Ok("this project has none Consilium knows how to run".into()),
        Err(why) => Err(Refused::Not(why)),
    }
}

#[derive(Debug, PartialEq)]
pub enum Refused {
    /// A check failed: what the change has to answer for.
    Failed { check: String, evidence: String },
    /// They could not be run as they should. No fault of the change.
    Not(String),
}

/// What a merge asks the person for: exactly this commit onto exactly that one.
pub fn merge_action(run: &str, job: &str, project: &str, commit: &str, title: &str) -> Result<Value, String> {
    let repo = night_copy::repo_of(Path::new(project))?;
    let onto = git(&repo, &["rev-parse", "HEAD"])?;
    let into = git(&repo, &["symbolic-ref", "--quiet", "--short", "HEAD"]).map_err(|_| "The project has no branch checked out.")?;
    let base = git(&repo, &["merge-base", &onto, commit])?;
    let files: Vec<String> = git(&repo, &["-c", "core.quotePath=false", "diff", "--name-only", "--no-renames", &base, commit])?.lines().map(str::to_owned).collect();
    Ok(json!({ "do": "merge", "run": run, "job": job, "project": project, "commit": commit, "onto": onto, "into": into, "files": files, "title": title }))
}

pub fn merge_words(action: &Value) -> Result<String, String> {
    let text = |name: &str| action[name].as_str().filter(|text| !text.is_empty()).ok_or_else(|| format!("no {name}"));
    let files: Vec<&str> = action["files"].as_array().ok_or("no files")?.iter().filter_map(Value::as_str).collect();
    let shown = if files.len() > 6 { format!("{} and {} more", files[..6].join(", "), files.len() - 6) } else { files.join(", ") };
    Ok(format!("merge {} (commit {}; {shown}) into the branch {} of {}, which is at commit {}", night_copy::branch(text("job")?),
        short(text("commit")?), text("into")?, text("project")?, short(text("onto")?)))
}

fn short(commit: &str) -> &str {
    commit.get(..10).unwrap_or(commit)
}

/// Merges what the person approved, if the branch and the project are still as they were then.
pub fn merge(engine: &Engine, approved: &crate::feature_approval::Approved) -> Result<(), String> {
    let action = approved.action();
    let text = |name: &str| action[name].as_str().unwrap_or_default();
    let project = Path::new(text("project"));
    let _lock = crate::project_workspace::lock_edits(&engine.data)?;
    if let Some(busy) = engine.running_ids().iter().filter_map(|id| engine.store.meta(id).ok()).find(|meta| meta.workspace.as_deref() == Some(text("project"))) {
        return Err(format!("The AIs are at work in the project in “{}”. Merge it when they are done.", busy.title));
    }
    let repo = night_copy::repo_of(project)?;
    if git(&repo, &["rev-parse", "--verify", &format!("refs/heads/{}", night_copy::branch(text("job")))]).as_deref() != Ok(text("commit")) {
        return Err("The branch is not at the commit you approved any more.".into());
    }
    if git(&repo, &["symbolic-ref", "--quiet", "--short", "HEAD"]).as_deref() != Ok(text("into")) {
        return Err("Another branch is checked out now.".into());
    }
    // Recheck immediately before merging and pass Git the approved object ID.
    night_copy::merge_at(project, text("job"), text("title"), Some(text("onto")), Some(text("commit")))
}

/// Takes a run's branch away with it, unless somebody has gone on working on that branch.
/// Returns whether the branch stays.
pub fn forget(engine: &Engine, project: &str, job: &str, commit: Option<&str>) -> Result<bool, String> {
    let project = Path::new(project);
    let at = night_copy::repo_of(project).ok().and_then(|repo| git(&repo, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{}", night_copy::branch(job))]).ok());
    let stays = at.is_some() && at.as_deref() != commit;
    night_copy::remove(&engine.data, project, job, !stays)?;
    Ok(stays)
}

#[cfg(test)]
#[path = "candidate_tests.rs"]
pub(crate) mod tests;
