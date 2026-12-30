//! Repairs a fault test first: a test that fails because of it, then the change that makes the
//! test pass, and only then a branch for the person.
//!
//! The person names the fault and the one command that tells whether the project works, and
//! approves both on a card. From then on Consilium leads and the AIs only write files, in a copy
//! of the project with nowhere to push to (`night_copy`):
//!
//! 1. The command runs on the project as it is. Fails it already, that failure is the test.
//! 2. Otherwise an AI writes a test. Only test files of what it changed are kept, and the command
//!    has to FAIL with them. A test that passes shows nothing and is written again.
//! 3. An AI changes the program. Tests, and the files that decide what is tested, are put back to
//!    how they were before the command runs, so a fault cannot be repaired by weakening its test.
//! 4. The command has to pass twice, the second time with nothing in the copy but what is
//!    committed, and the change must not break a serious rule (`project_rules`). Then it is a
//!    branch that the person merges or throws away, and the copy is removed.
//!
//! The command is run by Consilium exactly as approved, only in the copy and at most as often as
//! the card says. What an AI claims to have run counts for nothing.

use crate::engine::Engine;
use crate::feature_approval::Approved;
use crate::one_answer;
use crate::project_rules::Severity;
use crate::store::now_ms;
use crate::{night_copy, runcmd, work_check};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

pub const SWITCH: &str = "repair_loop";
pub const CHANGED: &str = "repair_loop/changed";
const FILE: &str = "repairs.json";
const KEPT: usize = 30;
const MOST_TRIES: u32 = 6;
const RUN: Duration = Duration::from_secs(10 * 60);
const ANSWER: Duration = Duration::from_secs(20 * 60);
const FAULT: usize = 400;
const COMMAND: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Looking at the project as it is, or a test is being written.
    Test,
    Fix,
    /// Done and proved, on its branch.
    Ready,
    Merged,
    GaveUp,
    Stopped,
}

impl State {
    fn at_work(self) -> bool { matches!(self, Self::Test | Self::Fix) }
}

/// One run of the command, or something that was put back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub ts: u64,
    pub text: String,
    /// Whether the command passed. None for a step without a run.
    #[serde(default)]
    pub passed: Option<bool>,
    #[serde(default)]
    pub output: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Repair {
    pub id: String,
    pub project: String,
    pub fault: String,
    pub command: String,
    pub tries: u32,
    pub state: State,
    /// Where the person asked for it.
    pub home: String,
    /// Where the AIs work on it.
    #[serde(default)]
    pub conversation: Option<String>,
    pub started: u64,
    #[serde(default)]
    pub ended: Option<u64>,
    #[serde(default)]
    pub base: Option<String>,
    pub branch: String,
    pub steps: Vec<Step>,
    #[serde(default)]
    pub why: Option<String>,
    #[serde(default)]
    pub files: Vec<String>,
}

static WRITE: Mutex<()> = Mutex::new(());
static RUNNING: Mutex<Option<HashMap<String, CancellationToken>>> = Mutex::new(None);

fn edit<T>(data: &Path, change: impl FnOnce(&mut Vec<Repair>) -> T) -> Result<T, String> {
    let _one = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let path = data.join(FILE);
    let mut all: Vec<Repair> = crate::saved::read_to_change(&path)?;
    let out = change(&mut all);
    let bytes = serde_json::to_vec(&all).map_err(|e| e.to_string())?;
    crate::store::write_atomic(&path, &bytes).map_err(|e| format!("The repair could not be saved: {e}"))?;
    Ok(out)
}

fn all(data: &Path) -> Vec<Repair> {
    crate::saved::read_to_show(&data.join(FILE))
}

/// The repairs that are written down, for `stale_files`. An unreadable list is an error.
pub fn owners(data: &Path) -> Result<Vec<crate::stale_files::Owner>, String> {
    let path = data.join(FILE);
    let all = crate::saved::read_json::<Vec<Repair>>(&path).map_err(|fault| fault.of(&path))?.unwrap_or_default();
    Ok(all.into_iter().map(|one| crate::stale_files::Owner {
        merged: one.state == State::Merged || one.state == State::Ready && night_copy::merged(Path::new(&one.project), &one.id),
        job: one.id, title: one.fault, project: one.project.into(),
    }).collect())
}

/// Whether a file is a test, by the names that test runners look for.
pub fn is_test(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    let (folders, name) = path.rsplit_once('/').unwrap_or(("", &path));
    let stem = name.split('.').next().unwrap_or(name);
    folders.split('/').any(|folder| matches!(folder, "test" | "tests" | "__tests__" | "spec" | "specs" | "testing" | "testdata" | "fixtures"))
        || name.contains(".test.") || name.contains(".spec.")
        || stem.starts_with("test_") || stem.ends_with("_test") || stem.ends_with("_tests") || stem.ends_with("_spec") || stem == "tests" || stem == "conftest"
        || (name.ends_with(".java") || name.ends_with(".kt") || name.ends_with(".cs") || name.ends_with(".swift")) && (stem.ends_with("test") || stem.ends_with("tests"))
}

/// Whether a file decides what is tested and how. A repair that changes one could pass by testing less.
pub fn decides_tests(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let name = lower.rsplit('/').next().unwrap_or(&lower);
    let stem = name.split('.').next().unwrap_or(name);
    lower.starts_with(".consilium/") || lower.starts_with(".github/") || lower.starts_with(".githooks/") || lower.starts_with(".cargo/") || lower.starts_with(".config/") || lower.contains("/.cargo/")
        || matches!(name, ".gitignore" | ".gitattributes" | ".rspec" | "composer.json" | "deno.json" | "phpunit.xml" | "phpunit.xml.dist" | "setup.py" | "pytest.toml" | "sitecustomize.py" | "package.json" | "cargo.toml" | "build.rs" | "makefile" | "justfile" | "go.mod" | "pytest.ini" | "tox.ini" | "setup.cfg" | "pyproject.toml" | "noxfile.py" | ".mocharc.json" | "rakefile" | "gemfile" | "pom.xml" | "cmakelists.txt")
        || stem.starts_with("jest") || stem.starts_with("vitest") || name.starts_with("vite.config.") || name.starts_with("babel.config.") || name.starts_with("ava.config.") || stem.starts_with("karma") || stem.starts_with("playwright") || stem.starts_with("tsconfig") || name.ends_with(".gradle") || name.ends_with(".gradle.kts") || name.ends_with(".csproj")
}

/// Whether the approved command runs this file to do the testing, as `sh run-tests.sh` does. A
/// program that is only given to the command may be repaired.
fn named_in(command: &str, path: &str) -> bool {
    command.split([';', '&', '|', '(', ')']).any(|part| part.split(|c: char| c.is_whitespace() || "\"'=".contains(c)).filter(|word| !word.is_empty()).enumerate().any(|(at, word)| {
        let word = word.replace('\\', "/").to_ascii_lowercase();
        let name = word.rsplit('/').next().unwrap_or(&word);
        let tests = at == 0 || [".sh", ".bash", ".ps1", ".bat", ".cmd"].iter().any(|end| name.ends_with(end)) || name.contains("test") || name.contains("check");
        tests && word.trim_start_matches("./") == path.to_ascii_lowercase()
    }))
}

/// The test modules inside a Rust source file: from `#[cfg(test)]` before a `mod … {` to the bracket
/// that closes it at the same depth.
fn inline_tests(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.lines().collect();
    let mut found = Vec::new();
    for (at, line) in lines.iter().enumerate().filter(|(_, line)| line.trim_start().starts_with("#[cfg(test)]")) {
        let Some(head) = lines[at..].iter().take(8).position(|line| line.contains("mod ") && line.trim_end().ends_with('{')) else { continue };
        if head > 0 && lines[at + 1..at + head].iter().any(|line| !line.trim_start().starts_with("#[") && !line.trim_start().starts_with("//")) { continue; }
        let close = format!("{}}}", &line[..line.len() - line.trim_start().len()]);
        let end = lines[at + head..].iter().position(|line| line.trim_end() == close).map_or(lines.len(), |end| at + head + end + 1);
        found.push(lines[at..end].iter().map(|line| line.trim_end()).collect::<Vec<_>>().join("\n"));
    }
    found
}

/// Puts back every Rust file in which a test module of `from` is no longer as it was.
fn keep_inline_tests(copy: &Path, from: &str, changed: &mut Vec<String>) -> Result<Vec<String>, String> {
    let mut back = Vec::new();
    for path in changed.iter().filter(|path| path.ends_with(".rs")) {
        let Ok(before) = crate::restore::git(copy, &["show", &format!("{from}:{path}")]) else { continue };
        let now = inline_tests(&std::fs::read_to_string(copy.join(path)).unwrap_or_default());
        if inline_tests(&before).iter().any(|test| !now.contains(test)) {
            crate::restore::git(copy, &["checkout", "--quiet", from, "--", path])?;
            back.push(path.clone());
        }
    }
    changed.retain(|path| !back.contains(path));
    Ok(back)
}

fn action_of(action: &Value) -> Result<(String, String, String, u32), String> {
    let text = |key: &str| action[key].as_str().map(str::to_owned).ok_or(format!("The repair has no {key}."));
    let tries = action["tries"].as_u64().filter(|tries| (1..=u64::from(MOST_TRIES)).contains(tries)).ok_or(format!("Choose between 1 and {MOST_TRIES} tries."))?;
    Ok((text("project")?, text("fault")?, text("command")?, tries as u32))
}

/// How often the command can run at most: once before, once for each try at a test, and for each try
/// at a repair once and once more to confirm it.
fn most_runs(tries: u32) -> u32 { 1 + 3 * tries }

/// The card (see `feature_approval`).
pub fn words(action: &Value) -> Result<String, String> {
    let (project, fault, command, tries) = action_of(action)?;
    check_command(&command)?;
    let only = if action["only_if_failing"] == true { " If the command passes there, nothing more is done." } else { "" };
    // The fault comes last: it can hold words that a program printed, and they must not pass for ours.
    Ok(format!("run `{command}` at most {} times in a copy of the project {}, which has only what is committed. AIs may change files in that copy. The result is a branch; your own files stay as they are.{only} The fault to repair: {fault}", most_runs(tries), crate::worktree::plain(Path::new(&project)).display()))
}

fn check_command(command: &str) -> Result<(), String> {
    if command.trim() != command || command.is_empty() || command.chars().count() > COMMAND || command.contains(['\n', '\r', '`']) {
        return Err(format!("Give one command on one line, at most {COMMAND} characters and without a back quote."));
    }
    if let Some(why) = runcmd::risky(command) {
        return Err(format!("This command cannot be used here: {why}. Choose the command that runs your tests."));
    }
    Ok(())
}

/// Puts the repair before the person. Nothing begins before the yes.
fn propose(engine: &Engine, conversation: &str, fault: &str, command: &str, tries: u32, only_if_failing: bool) -> Result<String, String> {
    let project = crate::change_review::projects_of(engine, conversation)?;
    let [project] = project.as_slice() else { return Err("This folder holds several Git projects. Choose the folder of one.".into()) };
    let workspace = engine.store.meta(conversation)?.workspace.unwrap_or_default();
    if Path::new(&workspace) != project { return Err("Choose the top folder of the Git project for this conversation.".into()); }
    let fault = fault.split_whitespace().collect::<Vec<_>>().join(" ");
    if fault.is_empty() || fault.chars().count() > FAULT { return Err(format!("Say in at most {FAULT} characters what is wrong.")); }
    crate::feature_approval::ask(engine, conversation, SWITCH, json!({ "project": project.to_string_lossy(), "fault": fault, "command": command.trim(), "tries": tries, "only_if_failing": only_if_failing }))
}

/// The person approved exactly this repair.
pub fn approved(engine: &Arc<Engine>, approved: Approved) {
    let home = approved.conversation().to_string();
    let begun = action_of(approved.action()).and_then(|(project, fault, command, tries)| {
        check_command(&command)?;
        // Only the repairs of this data folder count.
        let mine = all(&engine.data);
        let mut running = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
        if running.iter().flatten().any(|(id, _)| mine.iter().any(|repair| repair.id == *id)) { return Err("Another repair is running. Wait for it to end, then ask again.".into()); }
        let id = format!("repair-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
        let repair = Repair { branch: night_copy::branch(&id), id, project, fault, command, tries, state: State::Test, home: home.clone(), conversation: None, started: now_ms(), ended: None, base: None, steps: vec![], why: None, files: vec![] };
        let extra = edit(&engine.data, |all| {
            all.push(repair.clone());
            // The oldest that are over make room.
            let over = all.len().saturating_sub(KEPT);
            let gone: Vec<Repair> = all.iter().filter(|old| !old.state.at_work()).take(over).cloned().collect();
            all.retain(|old| !gone.iter().any(|gone| gone.id == old.id));
            gone
        })?;
        let token = CancellationToken::new();
        running.get_or_insert_default().insert(repair.id.clone(), token.clone());
        drop(running);
        for old in extra { let _ = night_copy::remove(&engine.data, Path::new(&old.project), &old.id, false); }
        Ok((repair, token, approved.action()["only_if_failing"] == true))
    });
    match begun {
        Ok((repair, stop, only_if_failing)) => {
            let work = engine.clone();
            engine.background(async move { Loop { engine: work, repair, stop, only_if_failing, ran: 0 }.run().await });
        }
        Err(why) => { let _ = engine.note(&home, &format!("The repair did not begin. {why}")); }
    }
}

struct Ran { passed: bool, missing: bool, output: String }

struct Loop {
    engine: Arc<Engine>,
    repair: Repair,
    stop: CancellationToken,
    only_if_failing: bool,
    /// How often the command ran, held to what the card said.
    ran: u32,
}

impl Drop for Loop {
    fn drop(&mut self) {
        if let Some(all) = RUNNING.lock().unwrap_or_else(|e| e.into_inner()).as_mut() { all.remove(&self.repair.id); }
    }
}

/// Git work on a thread where waiting is fine.
async fn apart<T: Send + 'static>(work: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tokio::task::spawn_blocking(work).await.map_err(|e| e.to_string())?
}

impl Loop {
    fn save(&self) {
        let repair = self.repair.clone();
        if let Err(why) = edit(&self.engine.data, |all| if let Some(old) = all.iter_mut().find(|old| old.id == repair.id) { *old = repair; }) {
            eprintln!("repair loop: {why}");
        }
        self.engine.ui.signal(CHANGED, &json!({ "id": self.repair.id }));
    }

    fn step(&mut self, text: impl Into<String>, ran: Option<&Ran>) {
        self.repair.steps.push(Step { ts: now_ms(), text: text.into(), passed: ran.map(|ran| ran.passed), output: ran.map(|ran| ran.output.clone()).unwrap_or_default() });
        self.save();
    }

    async fn run(mut self) {
        let done = self.repair_it().await;
        // The branch holds the result, so the copy with all it built has no more use. What cannot be
        // removed now goes when the person removes the repair.
        if let Some(conversation) = &self.repair.conversation { let _ = self.engine.store.set_workspace(conversation, None); }
        { let (data, project, id) = (self.engine.data.clone(), PathBuf::from(&self.repair.project), self.repair.id.clone()); let _ = apart(move || night_copy::remove(&data, &project, &id, false)).await; }
        self.repair.ended = Some(now_ms());
        let said = match done {
            Ok(()) => {
                self.repair.state = State::Ready;
                format!("The repair is ready on the branch `{}`: {}. `{}` failed before it and passes with it. Look at it in Test-first repair, then merge it or throw it away.", self.repair.branch, self.repair.fault, self.repair.command)
            }
            Err(why) => {
                self.repair.state = if self.stop.is_cancelled() || why.starts_with("You ") { State::Stopped } else { State::GaveUp };
                self.repair.why = Some(why.clone());
                format!("The repair of \"{}\" ended without a result. {why} Your project was not changed.", self.repair.fault)
            }
        };
        self.save();
        let _ = self.engine.note(&self.repair.home, &said);
    }

    fn still_on(&self) -> Result<(), String> {
        if crate::features::is_on(&self.engine.data, SWITCH) { Ok(()) } else { Err("You switched Test-first repair off.".into()) }
    }

    /// Runs the approved command in the copy.
    async fn command(&mut self, copy: &Path) -> Result<Ran, String> {
        self.still_on()?;
        self.ran += 1;
        if self.ran > most_runs(self.repair.tries) { return Err("The command ran as often as you approved.".into()); }
        let os = std::env::consts::OS;
        let block = runcmd::Block { lang: if os == "windows" { "powershell" } else { "bash" }.into(), code: work_check::check_script(&self.repair.command, os), closed: true };
        let outcome = runcmd::run_bounded(&block, copy, &self.engine.data.join("run"), RUN, &self.stop).await.map_err(|why| if why == "stopped" { "You stopped it.".to_string() } else { why })?;
        if outcome.timed_out { return Err(format!("`{}` did not end within {} minutes.", self.repair.command, RUN.as_secs() / 60)); }
        let passed = outcome.code == Some(0);
        Ok(Ran { passed, missing: !passed && work_check::program_missing(outcome.code, &outcome.output), output: if passed { String::new() } else { work_check::evidence(&outcome.output) } })
    }

    async fn ask(&self, conversation: &str, text: &str) -> Result<(), String> {
        self.still_on()?;
        let who = one_answer::ready(&self.engine, conversation).into_iter().next().ok_or("No AI is ready to work on it.")?;
        one_answer::ask(&self.engine, conversation, &who, text, ANSWER, &self.stop).await.map(|_| ())
    }

    async fn repair_it(&mut self) -> Result<(), String> {
        let (data, project, id) = (self.engine.data.clone(), PathBuf::from(&self.repair.project), self.repair.id.clone());
        let (copy, base) = { let (data, project) = (data.clone(), project.clone()); apart(move || night_copy::make(&data, &project, &id)).await? };
        self.repair.base = Some(base.clone());
        let conversation = one_answer::conversation(&self.engine, &format!("Repair: {}", self.repair.fault.chars().take(80).collect::<String>()), Some(&copy.to_string_lossy()))?;
        self.repair.conversation = Some(conversation.clone());
        self.save();

        let before = self.command(&copy).await?;
        if before.missing { return Err(format!("`{}` could not run: its program is not installed here. {}", self.repair.command, before.output)); }
        self.step(if before.passed { "The project as it is: the command passes, so a test for the fault is needed." } else { "The project as it is: the command fails. This failure is the test." }, Some(&before));
        if before.passed && self.only_if_failing { return Err(format!("`{}` passes on what is committed, so there is nothing to repair.", self.repair.command)); }
        // What a test run leaves behind is no work of anybody.
        { let (copy, base) = (copy.clone(), base.clone()); apart(move || night_copy::back_to(&copy, &base)).await?; }

        let (red, mut failure) = if before.passed { self.write_test(&copy, &base, &conversation).await? } else { (base.clone(), before.output) };
        self.repair.state = State::Fix;
        self.save();

        let mut told = String::new();
        for turn in 1..=self.repair.tries {
            let question = format!(
                "Repair this fault: {}\n\nA test shows it. `{}` fails with:\n```text\n{failure}\n```\n{told}Change the program so that it passes. Rules for this work:\n- Change files here in this folder. Consilium runs the command itself after your answer.\n- Leave every test, and every file that decides what is tested (package.json, Cargo.toml, test settings), as it is. Consilium puts them back before it runs the command.\n- Repair the cause. Do not special-case the values in the test.\n- Do not commit, push or install anything.\nWhen the files are changed, say in two sentences what was wrong.",
                self.repair.fault, self.repair.command,
            );
            self.ask(&conversation, &question).await?;
            let (put_back, changed) = { let (copy, red, command) = (copy.clone(), red.clone(), self.repair.command.clone()); apart(move || {
                let (mut back, mut stay) = keep_only(&copy, &red, |path| !is_test(path) && !decides_tests(path) && !named_in(&command, path))?;
                back.extend(keep_inline_tests(&copy, &red, &mut stay)?);
                Ok((back, stay))
            }).await? };
            if !put_back.is_empty() { self.step(format!("Put back, because a repair may not change them: {}.", few(&put_back)), None); }
            if changed.is_empty() {
                self.step(format!("Try {turn}: no file of the program was changed."), None);
                told = "The last try left no change in a file of the program, or one that also changed its tests. Write the change into the files and leave the tests in them as they are.\n\n".into();
                continue;
            }
            let commit = { let (copy, title) = (copy.clone(), format!("Repair: {}", self.repair.fault)); apart(move || night_copy::commit(&copy, &title)).await? };
            let ran = self.command(&copy).await?;
            { let (copy, commit) = (copy.clone(), commit.clone()); apart(move || night_copy::back_to(&copy, &commit)).await?; }
            self.step(format!("Try {turn}: the command {} with the change in {}.", if ran.passed { "passes" } else { "still fails" }, few(&changed)), Some(&ran));
            if !ran.passed {
                failure = ran.output;
                told = "The last try did not repair it. What you see is the failure as it is now, with that try in the files.\n\n".into();
                continue;
            }
            let serious: Vec<_> = { let (data, copy, base, commit) = (data.clone(), copy.clone(), base.clone(), commit.clone()); apart(move || crate::change_review::between(&data, &copy, &base, &commit)).await? }
                .into_iter().filter(|finding| finding.severity == Severity::Serious).collect();
            if let Some(finding) = serious.first() {
                self.step(format!("Not accepted: {} at {}:{}.", finding.title, finding.path, finding.line), None);
                told = format!("The test passes now, but the change cannot be accepted: {} at {}:{}. {} Find another way.\n\n", finding.title, finding.path, finding.line, finding.why);
                continue;
            }
            // Without what a run or an AI left in files that Git does not know: the branch has none of it.
            { let (copy, commit) = (copy.clone(), commit.clone()); apart(move || night_copy::only_committed(&copy, &commit)).await?; }
            let again = self.command(&copy).await?;
            { let (copy, commit) = (copy.clone(), commit.clone()); apart(move || night_copy::back_to(&copy, &commit)).await?; }
            self.step(if again.passed { "Run once more with nothing but the committed files: it passes." } else { "Run once more with nothing but the committed files: it fails, so the result depends on chance or on a file that Git does not keep." }, Some(&again));
            if !again.passed {
                failure = again.output;
                told = "The command passed once and then failed with the same files. Find what depends on time, order, chance, or a file that Git ignores.\n\n".into();
                continue;
            }
            self.repair.files = { let (copy, base) = (copy.clone(), base.clone()); apart(move || night_copy::touched(&copy, &base)).await? };
            let id = self.repair.id.clone();
            return apart(move || night_copy::deliver(&project, &copy, &id, &commit)).await;
        }
        Err(format!("{} tries did not repair it. The last failure is kept with the steps.", self.repair.tries))
    }

    /// Has a test written that fails. Returns the commit that holds it, and how it fails.
    async fn write_test(&mut self, copy: &Path, base: &str, conversation: &str) -> Result<(String, String), String> {
        let mut told = String::new();
        for turn in 1..=self.repair.tries {
            let question = format!(
                "There is a fault in this project: {}\n\n{told}First comes a test that shows it, and nothing else. Rules for this work:\n- Write the test into this folder, beside the tests that are there and in their style, so that `{}` runs it. Consilium runs the command itself after your answer, and it has to FAIL because of the fault.\n- Change only test files. Everything else is put back.\n- Test what should happen, through the program's own functions. Do not repair the fault yet.\n- Do not commit, push or install anything.\nWhen the test is written, say in one sentence what it expects.",
                self.repair.fault, self.repair.command,
            );
            self.ask(conversation, &question).await?;
            let (put_back, changed) = { let (copy, base) = (copy.to_path_buf(), base.to_string()); apart(move || keep_only(&copy, &base, |path| is_test(path) && !decides_tests(path))).await? };
            if !put_back.is_empty() { self.step(format!("Put back, because only a test was asked for: {}.", few(&put_back)), None); }
            if changed.is_empty() {
                self.step(format!("Test, try {turn}: no test file was written."), None);
                told = "The last try wrote no test file that would be found. Test files stand in a folder called tests or have test in their name.\n\n".into();
                continue;
            }
            let commit = { let copy = copy.to_path_buf(); let title = format!("Test for: {}", self.repair.fault); apart(move || night_copy::commit(&copy, &title)).await? };
            let ran = self.command(copy).await?;
            if ran.missing { return Err(format!("`{}` could not run any more: {}", self.repair.command, ran.output)); }
            self.step(format!("Test, try {turn}: the command {} with {}.", if ran.passed { "still passes" } else { "fails" }, few(&changed)), Some(&ran));
            let back = if ran.passed { base.to_string() } else { commit.clone() };
            { let copy = copy.to_path_buf(); apart(move || night_copy::back_to(&copy, &back)).await?; }
            if !ran.passed { return Ok((commit, ran.output)); }
            told = "The last test passed on the faulty program, so it does not show the fault, or the command does not run it. It was taken out again.\n\n".into();
        }
        Err(format!("{} tries gave no test that fails because of the fault. Perhaps it is described wrongly, or it is not there.", self.repair.tries))
    }
}

fn few(files: &[String]) -> String {
    let shown = files.iter().take(4).cloned().collect::<Vec<_>>().join(", ");
    if files.len() > 4 { format!("{shown} and {} more", files.len() - 4) } else { shown }
}

/// Puts every file that differs from `from` and that `may` does not allow back to how it was
/// there. Returns the files put back and those that stay changed.
fn keep_only(copy: &Path, from: &str, may: impl Fn(&str) -> bool) -> Result<(Vec<String>, Vec<String>), String> {
    let (stay, back): (Vec<String>, Vec<String>) = night_copy::touched(copy, from)?.into_iter().partition(|path| may(path));
    for path in &back {
        // Known at `from`: as it was. New since: gone.
        if crate::restore::git(copy, &["cat-file", "-e", &format!("{from}:{path}")]).is_ok() {
            crate::restore::git(copy, &["checkout", "--quiet", from, "--", path])?;
        } else {
            let _ = crate::restore::git(copy, &["rm", "--quiet", "--cached", "--ignore-unmatch", "--", path]);
            // A repository inside the copy is listed as a folder.
            let file = copy.join(path.trim_end_matches('/'));
            let folder = file.symlink_metadata().is_ok_and(|about| about.is_dir());
            if folder { std::fs::remove_dir_all(&file) } else { std::fs::remove_file(&file) }.map_err(|e| format!("{path} could not be put back: {e}"))?;
        }
    }
    Ok((back, stay))
}

/// Offers a repair when Consilium's own check of an AI's work failed (see `turn_hooks`). It is
/// only a question, asked once a day for each command and project.
pub fn after_answer(answer: &crate::turn_hooks::Answered) -> crate::turn_hooks::After {
    let failed = work_check::recorded(&answer.event.text).into_iter().rev().find_map(|note| match note {
        work_check::Recorded::Failed { check, evidence } if !work_check::is_consiliums_own(&check) => Some((check, evidence)),
        _ => None,
    });
    if let (Some((check, evidence)), Some(workspace)) = (failed, answer.workspace) {
        let mut offers = OFFERS.lock().unwrap_or_else(|e| e.into_inner());
        offers.retain(|offer| now_ms().saturating_sub(offer.ts) < 24 * 60 * 60 * 1000);
        if !offers.iter().any(|offer| offer.project == workspace && offer.command == check) && !Path::new(workspace).starts_with(answer.data) {
            offers.push(Offer { project: workspace.into(), command: check, evidence, ts: now_ms(), conversation: answer.conversation.into(), asked: false });
        }
    }
    Default::default()
}

#[derive(Clone)]
struct Offer { project: String, command: String, evidence: String, conversation: String, ts: u64, asked: bool }
static OFFERS: Mutex<Vec<Offer>> = Mutex::new(Vec::new());

/// Asks about the offers once nobody is answering in their conversation and the work is committed
/// (see `background`).
pub fn step(engine: &Arc<Engine>, first: bool) {
    if first { settle_cut_off(engine); }
    // Looked at outside the lock: `after_answer` takes it in the middle of a turn.
    let open: Vec<Offer> = OFFERS.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|offer| !offer.asked).cloned().collect();
    for offer in open.iter().filter(|offer| engine.store.meta(&offer.conversation).is_ok() && !engine.busy(&offer.conversation)) {
        // The copy has only what is committed. Until the work is, it does not have this fault.
        if !crate::change_review::git(Path::new(&offer.project), &["status", "--porcelain"]).is_ok_and(|open| open.trim().is_empty()) { continue; }
        for known in OFFERS.lock().unwrap_or_else(|e| e.into_inner()).iter_mut().filter(|known| known.project == offer.project && known.command == offer.command) { known.asked = true; }
        let fault = format!("the check fails: {}", offer.evidence.chars().take(300).collect::<String>().replace('`', "'"));
        if let Err(why) = propose(engine, &offer.conversation, &fault, &offer.command, 3, true) { eprintln!("repair loop: {why}"); }
    }
}

/// A repair that was at work when the app closed cannot go on: its approval was for one go.
fn settle_cut_off(engine: &Engine) {
    let running: Vec<String> = RUNNING.lock().unwrap_or_else(|e| e.into_inner()).iter().flatten().map(|(id, _)| id.clone()).collect();
    if !all(&engine.data).iter().any(|repair| repair.state.at_work() && !running.contains(&repair.id)) { return; }
    let _ = edit(&engine.data, |all| for repair in all.iter_mut().filter(|repair| repair.state.at_work() && !running.contains(&repair.id)) {
        (repair.state, repair.ended, repair.why) = (State::Stopped, Some(now_ms()), Some("Consilium was closed while it was at work. Ask for it again to go on.".into()));
    });
}

#[derive(Serialize)]
pub struct View {
    repairs: Vec<Repair>,
    /// Commands Consilium found that check this project, the one with the tests first.
    commands: Vec<String>,
    /// Why no repair can be asked for in this conversation.
    why_not: Option<String>,
}

fn view(engine: &Engine, conversation: Option<&str>) -> View {
    settle_cut_off(engine);
    let mut repairs = all(&engine.data);
    for repair in repairs.iter_mut().filter(|repair| repair.state == State::Ready) {
        if night_copy::merged(Path::new(&repair.project), &repair.id) { repair.state = State::Merged; }
    }
    repairs.reverse();
    let project = conversation.ok_or_else(|| "Open a conversation first.".to_string()).and_then(|id| crate::change_review::projects_of(engine, id));
    let mut commands: Vec<work_check::Check> = project.as_ref().ok().and_then(|repos| repos.first()).map(|repo| work_check::plan(repo, std::env::consts::OS, Path::new(""))).unwrap_or_default();
    commands.sort_by_key(|check| check.kind != "tests" && check.kind != "project");
    View { repairs, commands: commands.into_iter().filter(|check| !work_check::is_consiliums_own(&check.shown)).map(|check| check.shown).collect(), why_not: project.err() }
}

fn find(engine: &Engine, id: &str) -> Result<Repair, String> {
    all(&engine.data).into_iter().find(|repair| repair.id == id).ok_or_else(|| "That repair is no longer kept.".into())
}

fn forget(engine: &Engine, id: &str) -> Result<(), String> {
    let repair = find(engine, id)?;
    if repair.state.at_work() { return Err("Stop it first.".into()); }
    let merged = night_copy::merged(Path::new(&repair.project), id);
    night_copy::remove(&engine.data, Path::new(&repair.project), id, !merged)?;
    edit(&engine.data, |all| all.retain(|repair| repair.id != id))?;
    engine.ui.signal(CHANGED, &json!({ "id": id }));
    Ok(())
}

fn merge(engine: &Engine, id: &str) -> Result<(), String> {
    let repair = find(engine, id)?;
    if repair.state != State::Ready { return Err("Only a finished repair can be merged.".into()); }
    night_copy::merge_as(Path::new(&repair.project), id, &format!("Repair: {}", repair.fault), None)?;
    edit(&engine.data, |all| if let Some(repair) = all.iter_mut().find(|repair| repair.id == id) { repair.state = State::Merged; })?;
    engine.ui.signal(CHANGED, &json!({ "id": id }));
    Ok(())
}

#[tauri::command]
pub async fn repair_loop_view(state: tauri::State<'_, crate::AppState>, conversation: Option<String>) -> Result<View, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || Ok(view(&engine, conversation.as_deref()))).await
}

#[tauri::command]
pub async fn repair_loop_ask(state: tauri::State<'_, crate::AppState>, conversation: String, fault: String, command: String, tries: u32) -> Result<String, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || propose(&engine, &conversation, &fault, &command, tries, false)).await
}

#[tauri::command]
pub async fn repair_loop_stop(id: String) -> Result<(), String> {
    if let Some(token) = RUNNING.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|all| all.get(&id)) { token.cancel(); }
    Ok(())
}

#[tauri::command]
pub async fn repair_loop_patch(state: tauri::State<'_, crate::AppState>, id: String) -> Result<String, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        let repair = find(&engine, &id)?;
        night_copy::patch(Path::new(&repair.project), None, &id, repair.base.as_deref().unwrap_or("HEAD")).map(|(patch, _)| crate::redact::scrub(&patch))
    }).await
}

#[tauri::command]
pub async fn repair_loop_merge(state: tauri::State<'_, crate::AppState>, id: String) -> Result<(), String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || merge(&engine, &id)).await
}

#[tauri::command]
pub async fn repair_loop_forget(state: tauri::State<'_, crate::AppState>, id: String) -> Result<(), String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || forget(&engine, &id)).await
}

#[cfg(test)]
#[path = "repair_loop_tests.rs"]
mod tests;
