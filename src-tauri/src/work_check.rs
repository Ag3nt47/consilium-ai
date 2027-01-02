//! Consilium checks a local model's work itself.
//!
//! A rule book can tell a model to run the project's checks before it says it is done; this makes
//! it so. When a local model reports its work finished (a `TASK: done` line, or a report with no
//! command after it changed something), Consilium runs the project's own checks in the project
//! folder, cheapest first, and stops at the first that fails:
//!
//! 1. `cheat-check`: lines in the change that silence a check instead of fixing the fault;
//! 2. types (`cargo check`, `tsc --noEmit`, `go vet`, compiling the Python files);
//! 3. lint, where the project has a `lint` script;
//! 4. tests.
//!
//! A project that wants other checks lists them in `.consilium/checks.txt`, one command a line;
//! those then replace 2 to 4. On a failure the model gets only the lines that say what failed
//! (`evidence`), once, in the same turn; "done" is held back until the checks pass. The result is
//! written into the model's message behind `MARK`, which is also how `local_focus` counts a check
//! that keeps failing towards its retry cap.
//!
//! Checks run only in a chat with Auto-run on, where the human has already let commands run
//! unattended, and never a command `runcmd::risky` would hold. A check that does not finish in
//! its time, or whose program is not installed, is named and not counted against the model.

use crate::runcmd::{self, Block};
use std::path::Path;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// How every note of a check begins, in the model's own message.
pub const MARK: &str = "[Consilium check]";
const FAILED: &str = " failed after this change, so the work is not done yet:";
const PASSED: &str = " passed: ";
const CHEAT_CHECK: &str = "cheat-check";
const FILE_CHECK: &str = "file-check";
/// The two that read the change itself. They say nothing about whether the project works.
pub fn is_consiliums_own(shown: &str) -> bool {
    [CHEAT_CHECK, FILE_CHECK].contains(&shown)
}
/// A project's own list of checks, relative to the project folder.
pub const PROJECT_CHECKS: &str = ".consilium/checks.txt";
const QUICK: Duration = Duration::from_secs(60);
const TYPES: Duration = Duration::from_secs(240);
const TESTS: Duration = Duration::from_secs(420);
const EVIDENCE_LINES: usize = 8;
const EVIDENCE_CHARS: usize = 700;
const MOST_PROJECT_CHECKS: usize = 6;

/// One check: what it is called in notes, and what runs.
#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    /// "cheats" and "files" (Consilium's own), "types", "lint", "tests", "page" or "project" (from the
    /// project's own list).
    pub kind: &'static str,
    /// The command as a person would type it; for `cheat-check`, its name.
    pub shown: String,
    pub command: String,
    pub limit: Duration,
}

impl Check {
    /// Whether it says something about the project itself, and not only about how it was changed.
    fn is_the_projects(&self) -> bool {
        !matches!(self.kind, "cheats" | "files")
    }

    fn new(kind: &'static str, command: &str, limit: Duration) -> Self {
        Self { kind, shown: command.to_string(), command: command.to_string(), limit }
    }
}

fn has(dir: &Path, file: &str) -> bool {
    dir.join(file).exists()
}

/// The scripts of a `package.json`, by name.
fn npm_scripts(dir: &Path) -> Vec<(String, String)> {
    let Ok(text) = std::fs::read_to_string(dir.join("package.json")) else { return Vec::new() };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else { return Vec::new() };
    json.get("scripts")
        .and_then(|scripts| scripts.as_object())
        .map(|scripts| scripts.iter().filter_map(|(name, body)| Some((name.clone(), body.as_str()?.to_string()))).collect())
        .unwrap_or_default()
}

/// A script that is safe to run unattended: it exists, is not npm's placeholder, and does nothing
/// the human would have to approve.
fn script<'a>(scripts: &'a [(String, String)], name: &str) -> Option<&'a str> {
    let (_, body) = scripts.iter().find(|(known, _)| known == name)?;
    (!body.contains("no test specified") && runcmd::risky(body).is_none()).then_some(body.as_str())
}

/// The project's checks in one line, so that an AI needn't look for them. Empty when none is known.
pub fn known(workspace: &Path, os: &str, library: &Path) -> String {
    let checks: Vec<String> = plan(workspace, os, library).into_iter().filter(Check::is_the_projects).map(|check| format!("`{}`", check.shown)).collect();
    if checks.is_empty() {
        return String::new();
    }
    format!("\nThis project's own checks, as Consilium found them: {}. Run the ones your change touches before you say it is done.\n", checks.join(", "))
}

const PAGE: &str = "page-check";

/// The project supplies one relative HTML filename, never shell text or a URL.
/// The bundled tool lives outside the project and may be installed under a path with spaces.
fn page_command(line: &str, os: &str, library: &Path) -> Check {
    let target = line[PAGE.len()..].trim();
    let valid = target.len() <= 400
        && target.bytes().all(|b| b.is_ascii_alphanumeric() || b"/_.- ".contains(&b))
        && target.split('/').all(|part| !part.is_empty() && !part.starts_with(['.', '-', ' ']) && !part.ends_with(['.', ' ']))
        && target.rsplit_once('.').is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("html") || ext.eq_ignore_ascii_case("htm"));
    if !valid {
        return Check { kind: "page-invalid", shown: PAGE.into(), command: "exit 2".into(), limit: QUICK };
    }
    let windows = os == "windows";
    let script = library.join("tools").join(if windows { "page-check.ps1" } else { "page-check.sh" });
    let script = script.to_string_lossy();
    let command = if windows {
        format!("& '{}' '{}'", script.replace('/', "\\").replace('\'', "''"), target)
    } else {
        format!("bash '{}' '{}'", script.replace('\'', "'\\''"), target)
    };
    Check { kind: "page", shown: format!("{PAGE} {target}"), command, limit: QUICK }
}

// A browser error can leave a partial HTML dump. The bundled tool issues its
// verdict after inspecting the page, never from a line copied out of the page.
fn page_passed(code: Option<i32>, output: &str) -> bool {
    code == Some(0) && output.trim_end().lines().next_back() == Some("RESULT: OK")
}

/// Run after any preceding build command, and check every component again here.
fn plain_page(workspace: &Path, shown: &str) -> bool {
    let Some(name) = shown.strip_prefix("page-check ") else { return false };
    let Ok(mut path) = workspace.canonicalize() else { return false };
    let mut parts = name.split('/').peekable();
    while let Some(part) = parts.next() {
        path.push(part);
        if crate::chat_workspace::plain(&path, parts.peek().is_some()).is_err() { return false; }
    }
    true
}

/// The checks for the project in `workspace`, cheapest first. `library` is the skill library,
/// which holds `cheat-check`. Empty when nothing here is known to check.
pub fn plan(workspace: &Path, os: &str, library: &Path) -> Vec<Check> {
    let mut checks = Vec::new();
    if has(workspace, ".git") {
        checks.push(Check {
            kind: "cheats",
            shown: CHEAT_CHECK.into(),
            command: crate::skills::tool_command(library, os, CHEAT_CHECK),
            limit: QUICK,
        });
        checks.push(Check::new("files", FILE_CHECK, QUICK));
    }
    if let Ok(list) = std::fs::read_to_string(workspace.join(PROJECT_CHECKS)) {
        let own: Vec<Check> = list
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#') && runcmd::risky(line).is_none())
            .take(MOST_PROJECT_CHECKS)
            .map(|line| {
                if line.split_whitespace().next() == Some(PAGE) {
                    page_command(line, os, library)
                } else {
                    Check::new("project", line, TESTS)
                }
            })
            .collect();
        if !own.is_empty() {
            checks.extend(own);
            return checks;
        }
    }
    let python = if os == "windows" { "python" } else { "python3" };
    let (mut types, mut lint, mut tests) = (Vec::new(), Vec::new(), Vec::new());
    if has(workspace, "Cargo.toml") {
        types.push(Check::new("types", "cargo check --quiet", TYPES));
        tests.push(Check::new("tests", "cargo test --quiet", TESTS));
    } else if has(workspace, "src-tauri/Cargo.toml") {
        types.push(Check::new("types", "cargo check --quiet --manifest-path src-tauri/Cargo.toml", TYPES));
    }
    if has(workspace, "package.json") {
        let scripts = npm_scripts(workspace);
        if script(&scripts, "typecheck").is_some() {
            types.push(Check::new("types", "npm run --silent typecheck", TYPES));
        } else if has(workspace, "tsconfig.json") && has(workspace, "node_modules/typescript") {
            types.push(Check::new("types", "npx --no-install tsc --noEmit", TYPES));
        }
        if script(&scripts, "lint").is_some() {
            lint.push(Check::new("lint", "npm run --silent lint", TYPES));
        }
        if script(&scripts, "test").is_some() {
            tests.push(Check::new("tests", "npm test --silent", TESTS));
        }
    }
    if has(workspace, "go.mod") {
        types.push(Check::new("types", "go vet ./...", TYPES));
        tests.push(Check::new("tests", "go test ./...", TESTS));
    }
    if has(workspace, "pyproject.toml") || has(workspace, "setup.py") || has(workspace, "pytest.ini") || has(workspace, "requirements.txt") {
        types.push(Check::new("types", &format!("{python} -m compileall -q -x \"(venv|node_modules|[.]git|[.]tox)\" ."), TYPES));
        if has(workspace, "pytest.ini") || has(workspace, "tests") || has(workspace, "test") {
            tests.push(Check::new("tests", &format!("{python} -m pytest -q -x"), TESTS));
        }
    }
    checks.extend(types);
    checks.extend(lint);
    checks.extend(tests);
    checks
}

/// How the checks came out.
#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    /// Every check that could run passed. `skipped` names those that could not, with the reason.
    Passed { ran: Vec<String>, skipped: Vec<String>, took: Duration },
    /// The first check that failed, and the lines of its output that say what failed.
    Failed { check: String, evidence: String },
    /// There was nothing to run, or nothing could run.
    Nothing,
}

/// The lines of a failed check's output that say what failed: from the first line that names an
/// error, a few lines on; with no such line, the end of the output.
pub fn evidence(output: &str) -> String {
    let lines: Vec<&str> = output.lines().map(str::trim_end).filter(|line| !line.trim().is_empty()).collect();
    let telling = lines.iter().position(|line| {
        let line = line.to_lowercase();
        ["error", "failed", "panicked", "assert", "exception", "traceback", "not found", "cannot ", "can't ", "silences", "skips", "removed"]
            .iter()
            .any(|word| line.contains(word))
            && !line.starts_with("test result: ok")
    });
    let from = telling.unwrap_or(lines.len().saturating_sub(EVIDENCE_LINES));
    let mut shown = String::new();
    for line in lines.iter().skip(from).take(EVIDENCE_LINES) {
        if shown.chars().count() + line.chars().count() > EVIDENCE_CHARS {
            break;
        }
        // A fence in the output would end the note's own block.
        shown.push_str(&line.replace("```", "'''"));
        shown.push('\n');
    }
    if shown.trim().is_empty() {
        return lines.last().map(|line| line.chars().take(EVIDENCE_CHARS).collect()).unwrap_or_else(|| "no output".into());
    }
    shown.trim_end().to_string()
}

/// Whether the output says the check's own program is missing, which is no fault of the change.
pub(crate) fn program_missing(code: Option<i32>, output: &str) -> bool {
    // PowerShell wraps its error lines at the window's width, in the middle of a word if need be,
    // so the phrases are looked for with every space and line break taken out.
    let output: String = output.to_lowercase().split_whitespace().collect();
    code == Some(127)
        || output.contains("commandnotfound")
        || output.contains("isnotrecognizedas")
        || output.contains("nomodulenamedpytest")
        || output.contains("couldnotdetermineexecutabletorun")
}

/// The text run for one check. PowerShell ends a script file with exit 0 even when the program it
/// ran failed, so on Windows the check's own result is passed on; without this every failing check
/// would count as passed there. What the program writes as errors is printed as plain lines, so
/// the failing line reaches the model as the program wrote it, without PowerShell's own framing.
pub(crate) fn check_script(command: &str, os: &str) -> String {
    if os != "windows" {
        return command.to_string();
    }
    [
        "$global:LASTEXITCODE = 0",
        "$script:consiliumFailed = $false",
        "& {",
        command,
        "} 2>&1 | ForEach-Object {",
        // A program's own error lines are not a failure by themselves; a PowerShell error is.
        "  if ($_ -is [System.Management.Automation.ErrorRecord] -and \"$($_.FullyQualifiedErrorId)\" -notlike 'NativeCommandError*') { $script:consiliumFailed = $true }",
        "  \"$_\"",
        "}",
        "if ($LASTEXITCODE) { exit $LASTEXITCODE }",
        "if ($script:consiliumFailed) { exit 1 }",
        "exit 0",
        "",
    ]
    .join("\n")
}

/// Whether `request` asks for a check to pass (a failing test fixed, the build made green). Then a
/// check that was failing before the change is the work itself, so it still counts.
pub fn asks_for_a_passing_check(request: &str) -> bool {
    let words: Vec<String> = request.to_lowercase().split(|ch: char| !ch.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_string).collect();
    let about_result = ["pass", "passes", "passing", "failing", "fails", "failed", "failure", "failures", "green", "broken", "red"];
    let checks = ["test", "tests", "build", "check", "checks", "lint", "ci", "typecheck", "compile", "compiles"];
    words.iter().any(|word| about_result.contains(&word.as_str())) || words.windows(3).any(|near| near[0] == "fix" && near.iter().skip(1).any(|word| checks.contains(&word.as_str())))
}

/// Runs `checks` in `workspace` in order and stops at the first failure. With `before_work`, the
/// commit the work began from, a check that fails the same way there is named and not counted.
/// It has to be that commit and not the last one where the AIs commit as they go: a test they
/// broke and committed would otherwise pass for one that was broken already. `before` is told each
/// check as it starts. An error only when the turn was stopped.
pub async fn run(
    checks: &[Check],
    workspace: &Path,
    scratch: &Path,
    os: &str,
    stop: &CancellationToken,
    before_work: Option<&str>,
    before: impl FnMut(&Check),
) -> Result<Verdict, String> {
    run_with_history(checks, workspace, scratch, os, stop, before_work, before).await.map(|(verdict, _)| verdict)
}

/// On failure, also return the checks which passed earlier in this run. A later
/// failure keeps the whole run red, but must not undo an individual recovery.
pub(crate) async fn run_with_history(
    checks: &[Check],
    workspace: &Path,
    scratch: &Path,
    os: &str,
    stop: &CancellationToken,
    before_work: Option<&str>,
    mut before: impl FnMut(&Check),
) -> Result<(Verdict, Vec<String>), String> {
    let lang = if os == "windows" { "powershell" } else { "bash" };
    let started = std::time::Instant::now();
    let state = state_of(checks, workspace, before_work).await;
    if let Some((ran, skipped)) = state.as_ref().and_then(passed_already) {
        return Ok((Verdict::Passed { ran, skipped, took: started.elapsed() }, Vec::new()));
    }
    let (mut ran, mut skipped) = (Vec::new(), Vec::new());
    for check in checks {
        before(check);
        if check.kind == "page-invalid" || (check.kind == "page" && !plain_page(workspace, &check.shown)) {
            return Ok((Verdict::Failed { check: check.shown.clone(),
                evidence: "Use page-check with one regular project HTML file, for example page-check site/index.html. Check the build output and avoid links or shell syntax.".into() }, ran));
        }
        if check.kind == "files" {
            match read_files(workspace, before_work, os).await {
                Some(faults) if faults.is_empty() => ran.push(check.shown.clone()),
                Some(faults) => return Ok((Verdict::Failed { check: check.shown.clone(), evidence: evidence(&faults.join("\n")) }, ran)),
                None => skipped.push(format!("`{}` (nothing to compare with)", check.shown)),
            }
            if stop.is_cancelled() { return Err("stopped".into()); }
            continue;
        }
        let command = match before_work {
            Some(base) if check.kind == "cheats" && base != LAST_COMMIT => format!("{} {base}", check.command),
            _ => check.command.clone(),
        };
        let block = Block { lang: lang.into(), code: check_script(&command, os), closed: true };
        let outcome = match runcmd::run_bounded(&block, workspace, scratch, check.limit, stop).await {
            Ok(outcome) => outcome,
            Err(why) if why == "stopped" => return Err(why),
            Err(_) => {
                skipped.push(format!("`{}` (could not be started)", check.shown));
                continue;
            }
        };
        if outcome.timed_out {
            skipped.push(format!("`{}` ({NOT_FINISHED} {} minutes)", check.shown, check.limit.as_secs() / 60));
        } else if check.kind == "page" && outcome.code == Some(0) && !page_passed(outcome.code, &outcome.output) {
            return Ok((Verdict::Failed { check: check.shown.clone(), evidence: "The page checker returned no final verdict. Check the browser and the installed page-check tool.".into() }, ran));
        } else if outcome.code == Some(0) {
            ran.push(check.shown.clone());
        } else if check.kind == "page" && outcome.code == Some(2) {
            skipped.push(format!("`{}` (page could not be checked)", check.shown));
        } else if (check.kind != "page" || outcome.code == Some(127)) && program_missing(outcome.code, &outcome.output) {
            skipped.push(format!("`{}` (its program is not installed)", check.shown));
        } else if check.kind == "cheats" && outcome.code != Some(1) {
            // Exit 2: not a Git project, or nothing to compare with.
            skipped.push(format!("`{}` (nothing to compare with)", check.shown));
        } else {
            let evidence = evidence(&outcome.output);
            // The model is answerable for what its change broke, not for what was broken already.
            if let Some(base) = before_work.filter(|_| !matches!(check.kind, "cheats" | "page")) {
                if failed_before(check, workspace, base, scratch, os, stop, &evidence).await? {
                    skipped.push(format!("`{}` ({ALREADY_FAILING})", check.shown));
                    continue;
                }
            }
            return Ok((Verdict::Failed { check: check.shown.clone(), evidence }, ran));
        }
    }
    if checks.iter().any(|check| check.kind == "page")
        && !ran.iter().any(|name| !is_consiliums_own(name)) {
        // File and cheat checks alone cannot certify the requested page.
        return Ok((Verdict::Nothing, Vec::new()));
    }
    if ran.is_empty() && !skipped.iter().any(|skipped| skipped.contains(ALREADY_FAILING)) {
        return Ok((Verdict::Nothing, Vec::new()));
    }
    // One that ran out of time may finish the next time. And if the files changed meanwhile,
    // nobody can say which of them passed.
    if state.is_some() && !ran.is_empty() && !skipped.iter().any(|skipped| skipped.contains(NOT_FINISHED)) && state_of(checks, workspace, before_work).await == state {
        let mut passes = passes().lock().unwrap_or_else(|broken| broken.into_inner());
        passes.retain(|_, pass| pass.at.elapsed() < STILL_COUNTS);
        passes.extend(state.map(|state| (state, Pass { at: std::time::Instant::now(), ran: ran.clone(), skipped: skipped.clone() })));
    }
    Ok((Verdict::Passed { ran, skipped, took: started.elapsed() }, Vec::new()))
}

/// The faults in the changed files (see `file_check`); None when there is nothing to compare with.
async fn read_files(workspace: &Path, before_work: Option<&str>, os: &str) -> Option<Vec<String>> {
    let (folder, base) = (workspace.to_path_buf(), before_work.unwrap_or(LAST_COMMIT).to_owned());
    let python = if os == "windows" { "python" } else { "python3" };
    tokio::task::spawn_blocking(move || crate::file_check::faults(&folder, &base, python)).await.ok()?.ok()
}

const NOT_FINISHED: &str = "not finished after";
/// How long a pass counts for files that have not changed since. Not for ever: what Git ignores,
/// such as installed packages, can change without the files here showing it.
const STILL_COUNTS: Duration = Duration::from_secs(30 * 60);

struct Pass {
    at: std::time::Instant,
    ran: Vec<String>,
    skipped: Vec<String>,
}

/// The project, exactly what its files hold, the commits compared with, and the commands.
type State = (std::path::PathBuf, String, String, Vec<String>);

fn passes() -> &'static std::sync::Mutex<std::collections::HashMap<State, Pass>> {
    static PASSES: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<State, Pass>>> = std::sync::OnceLock::new();
    PASSES.get_or_init(Default::default)
}

/// Only passes are remembered: a check that failed is always run again.
fn passed_already(state: &State) -> Option<(Vec<String>, Vec<String>)> {
    let passes = passes().lock().unwrap_or_else(|broken| broken.into_inner());
    passes.get(state).filter(|pass| pass.at.elapsed() < STILL_COUNTS).map(|pass| (pass.ran.clone(), pass.skipped.clone()))
}

/// None where it cannot be told (no Git, no commit yet); then the checks simply run.
async fn state_of(checks: &[Check], workspace: &Path, before_work: Option<&str>) -> Option<State> {
    // A page can change with external assets, its browser or ignored build output.
    if checks.iter().any(|c| matches!(c.kind, "page" | "page-invalid")) { return None; }
    let base = before_work.filter(|_| has(workspace, ".git"))?;
    let commits = git(workspace, &["rev-parse", "HEAD", &format!("{base}^{{commit}}")], GIT_QUICK).await.ok()?;
    let folder = workspace.to_path_buf();
    let files = tokio::task::spawn_blocking(move || crate::restore::fingerprint(&folder)).await.ok()?.ok()?;
    Some((workspace.to_path_buf(), files, commits, checks.iter().map(|check| check.command.clone()).collect()))
}

/// Work that is not committed is compared with the last commit.
pub const LAST_COMMIT: &str = "HEAD";
const ALREADY_FAILING: &str = "already failing before this change";
const GIT_QUICK: Duration = Duration::from_secs(20);
const GIT_COPY: Duration = Duration::from_secs(180);

/// What each check printed when it failed on a commit, by (project, commit, command); None when
/// it did not fail there or that could not be found out. Kept so a check is run on the commit once.
type Baselines = std::collections::HashMap<(std::path::PathBuf, String, String), Option<String>>;

fn baselines() -> &'static std::sync::Mutex<Baselines> {
    static BASELINES: std::sync::OnceLock<std::sync::Mutex<Baselines>> = std::sync::OnceLock::new();
    BASELINES.get_or_init(Default::default)
}

async fn git(dir: &Path, args: &[&str], limit: Duration) -> Result<String, String> {
    let (dir, args) = (dir.to_path_buf(), args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>());
    tokio::task::spawn_blocking(move || {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        crate::ci::run_with_timeout(Path::new("git"), &dir, &args, limit)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// A failure's lines with everything taken out that differs between two runs of the same
/// failure: numbers (times, counts, line numbers), the folders it ran in, and spacing.
fn failure_key(evidence: &str, folders: &[&Path]) -> String {
    let mut text = evidence.to_string();
    for folder in folders {
        let folder = folder.to_string_lossy();
        for spelled in [folder.to_string(), folder.replace('\\', "/")] {
            if spelled.len() > 3 {
                text = text.replace(&spelled, ".");
            }
        }
    }
    let mut key = String::new();
    for ch in text.to_lowercase().chars() {
        match ch {
            ch if ch.is_ascii_digit() => {
                if !key.ends_with('#') {
                    key.push('#');
                }
            }
            ch if ch.is_whitespace() => {
                if !key.ends_with(' ') {
                    key.push(' ');
                }
            }
            ch => key.push(ch),
        }
    }
    key.trim().to_string()
}

/// The folder a project's last commit is checked out into for a baseline run: one per project,
/// so a compiler's cache for it is reused.
fn baseline_copy(workspace: &Path, scratch: &Path) -> std::path::PathBuf {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    workspace.hash(&mut hasher);
    scratch.join("baseline").join(format!("{:016x}", hasher.finish()))
}

/// The check's command for the copy. A Rust project's copy builds into the project's own
/// `target` folder, so its dependencies are not compiled again.
fn baseline_command(command: &str, workspace: &Path, os: &str) -> String {
    let target = workspace.join("target");
    let shown = target.to_string_lossy();
    if !has(workspace, "Cargo.toml") || !target.is_dir() || shown.contains('\'') {
        return command.to_string();
    }
    if os == "windows" {
        format!("$env:CARGO_TARGET_DIR = '{shown}'\n{command}")
    } else {
        format!("export CARGO_TARGET_DIR='{shown}'\n{command}")
    }
}

async fn remove_copy(workspace: &Path, copy: &Path) {
    if crate::worktree::unlink_packages(copy).is_err() {
        return; // never risk the project's own packages for a folder that can stay
    }
    let _ = git(workspace, &["worktree", "remove", "--force", &copy.to_string_lossy()], GIT_QUICK).await;
    if copy.exists() {
        let _ = std::fs::remove_dir_all(copy);
    }
    let _ = git(workspace, &["worktree", "prune"], GIT_QUICK).await;
}

/// Whether `check`, which just failed with `now`, fails the same way on the commit `base`,
/// without the change. Found out by running it once in a clean copy of that commit, outside the
/// project; the project's files are not touched. False whenever that cannot be told: no Git, no
/// commit, the copy lacks something the check needs, or it fails there differently.
async fn failed_before(check: &Check, workspace: &Path, base: &str, scratch: &Path, os: &str, stop: &CancellationToken, now: &str) -> Result<bool, String> {
    if !has(workspace, ".git") {
        return Ok(false);
    }
    let Ok(head) = git(workspace, &["rev-parse", "--verify", &format!("{base}^{{commit}}")], GIT_QUICK).await else { return Ok(false) };
    let copy = baseline_copy(workspace, scratch);
    let key = (workspace.to_path_buf(), head.trim().to_string(), check.command.clone());
    let known = baselines().lock().unwrap().get(&key).cloned();
    let before = match known {
        Some(before) => before,
        None => {
            remove_copy(workspace, &copy).await;
            if let Some(parent) = copy.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if git(workspace, &["worktree", "add", "--detach", "--force", &copy.to_string_lossy(), head.trim()], GIT_COPY).await.is_err() {
                remove_copy(workspace, &copy).await;
                return Ok(false);
            }
            // Without its packages every check of a Node project would fail there, and differently.
            crate::worktree::link_packages(workspace, &copy);
            let lang = if os == "windows" { "powershell" } else { "bash" };
            let block = Block { lang: lang.into(), code: check_script(&baseline_command(&check.command, workspace, os), os), closed: true };
            let outcome = runcmd::run_bounded(&block, &copy, scratch, check.limit, stop).await;
            remove_copy(workspace, &copy).await;
            let before = match outcome {
                Err(why) if why == "stopped" => return Err(why),
                Ok(outcome) if !outcome.timed_out && outcome.code != Some(0) && !program_missing(outcome.code, &outcome.output) => {
                    Some(failure_key(&evidence(&outcome.output), &[&copy, workspace]))
                }
                _ => None,
            };
            baselines().lock().unwrap().insert(key, before.clone());
            before
        }
    };
    Ok(before.is_some_and(|before| before == failure_key(now, &[&copy, workspace])))
}

/// The note for a failed check, as it is written into the model's message.
pub fn failed_note(check: &str, evidence: &str) -> String {
    format!("{MARK} `{check}`{FAILED}\n```text\n{evidence}\n```")
}

const EARLIER: &str = " succeeded before this failure: ";

/// Keep the failure and its evidence together. The prefix is progress on this
/// failure only, never a standalone success record or permission to close a task.
pub(crate) fn failed_note_after(check: &str, evidence: &str, earlier: &[String]) -> String {
    let names = earlier.iter().filter(|name| !name.contains(['`', '\n', '\r']))
        .map(|name| format!("`{name}`")).collect::<Vec<_>>().join(", ");
    let failure = failed_note(check, evidence);
    if names.is_empty() { failure } else { format!("{MARK}{EARLIER}{names}.\n{failure}") }
}

/// The note for checks that passed; None when nothing ran.
pub fn passed_note(verdict: &Verdict) -> Option<String> {
    let Verdict::Passed { ran, skipped, took } = verdict else { return None };
    let passed = if ran.is_empty() { "nothing new failed".to_string() } else { ran.iter().map(|check| format!("`{check}`")).collect::<Vec<_>>().join(", ") };
    let mut note = format!("{MARK}{PASSED}{passed} ({} s).", took.as_secs().max(1));
    if !skipped.is_empty() {
        note.push_str(&format!(" Not counted: {}.", skipped.join(", ")));
    }
    Some(note)
}

/// `reply` with `note` under it. When the reply leaves a block open the note goes above it: under
/// it, the note would be part of that block, and closing the block could make half a command runnable.
pub fn with_note(reply: &str, note: &str) -> String {
    let reply = reply.trim_end();
    if crate::runcmd::fenced_blocks(reply).last().is_some_and(|block| !block.closed) {
        format!("{note}\n\n{reply}")
    } else {
        format!("{reply}\n\n{note}")
    }
}

/// The lines of `text` that open a check note. One inside a block is something the model or a
/// check's output quotes, and an indented one was written by a model: `apiagent::local_stops`
/// does not end a reply there.
fn note_lines(lines: &[&str]) -> Vec<usize> {
    let mut fenced = false;
    let mut found = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        if fenced {
            fenced = !crate::runcmd::fenced_block_end(line);
        } else if crate::runcmd::fenced_block_start(line).is_some() {
            fenced = true;
        } else if line.starts_with(MARK) {
            found.push(at);
        }
    }
    found
}

/// The lines after the one that opens the last check note; none without a note.
pub(crate) fn after_last_note(text: &str) -> Vec<&str> {
    let lines: Vec<&str> = text.lines().collect();
    note_lines(&lines).last().map_or(Vec::new(), |at| lines[at + 1..].to_vec())
}

/// What a message records about a check, read back from its text.
#[derive(Debug, Clone, PartialEq)]
pub enum Recorded {
    Failed { check: String, evidence: String },
    Passed,
}

/// The check notes in a message, in order.
pub fn recorded(text: &str) -> Vec<Recorded> {
    recorded_with_passes(text).map(|(note, _)| note).collect()
}

/// Individual successes in a pass note or directly before a failure. Never
/// include "Not counted" entries, which may be checks that did not run at all.
pub(crate) fn recorded_with_passes(text: &str) -> impl Iterator<Item = (Recorded, Vec<&str>)> {
    let lines: Vec<&str> = text.lines().collect();
    note_lines(&lines).into_iter().filter_map(move |at| {
        let rest = &lines[at][MARK.len()..];
        if let Some(passed) = rest.strip_prefix(PASSED) {
            let ran = passed.strip_prefix('`').and_then(|list| list.split_once("` ("))
                .map(|(names, _)| names.split("`, `").filter(|name| !name.contains('`')).collect())
                .unwrap_or_default();
            Some((Recorded::Passed, ran))
        } else {
            let check = rest.trim_start().strip_prefix('`').and_then(|rest| rest.split_once('`')).filter(|(_, after)| after.starts_with(FAILED))?.0;
            // The first line of the evidence, inside the block that follows.
            let evidence = lines.iter().skip(at + 1).map(|line| line.trim()).find(|line| !line.is_empty() && !line.starts_with("```")).unwrap_or("no output");
            let earlier = at.checked_sub(1).and_then(|line| lines[line].strip_prefix(MARK))
                .and_then(|rest| rest.strip_prefix(EARLIER)?.strip_prefix('`')?.strip_suffix("`."))
                .map(|list| list.split("`, `").filter(|name| !name.contains('`')).collect())
                .unwrap_or_default();
            Some((Recorded::Failed { check: check.to_string(), evidence: evidence.to_string() }, earlier))
        }
    })
}

/// `reply` with its `TASK: done` lines held back, so the board keeps the task open until the
/// checks pass. Lines inside a block are left alone.
pub fn hold_done(reply: &str) -> String {
    hold_done_until(reply, "the check passes", |_| true)
}

/// A proposed command cannot supply its own receipt, even if an earlier check passed.
pub(crate) fn hold_done_for_command(reply: &str) -> String {
    hold_done_until(reply, "the command has run and its result is verified", |_| true)
}

pub(crate) fn hold_done_for_handoff(reply: &str, conversations: &Path) -> Option<String> {
    use crate::tasks::{self, Op};
    let condition = "the handoff is resolved and the work is verified";
    // BEYOND skips verification altogether. An explicit transfer alone only conflicts
    // with completions for the same task, regardless of directive order.
    if crate::local_focus::says_beyond(reply) {
        return Some(hold_done_until(reply, condition, |_| true));
    }
    let ops = tasks::task_lines(reply);
    if !ops.iter().any(|op| matches!(op, Op::Done { .. })) {
        return None;
    }
    // A model can emit a completion followed by just the end of a checkpoint.
    // Without a complete packet and a matching transfer, no completion is safe to infer.
    if unresolved_checkpoint(reply, &ops) {
        return Some(hold_done_until(reply, condition, |_| true));
    }
    if !ops.iter().any(|op| matches!(op, Op::Hand { .. })) {
        return None;
    }
    let board = tasks::load_checked(conversations).ok();
    Some(hold_done_until(reply, condition, |task| {
        board.as_ref().is_none_or(|board| board.handed_off_in(task, &ops))
    }))
}

fn unresolved_checkpoint(reply: &str, ops: &[crate::tasks::Op]) -> bool {
    use crate::tasks::{self, Op};
    if !reply.contains("HANDOFF") { return false; }
    let mut fence = tasks::TaskFence::default();
    let (mut starts, mut ends) = (0, 0);
    for line in reply.lines().map(str::trim) {
        if fence.quoted(line) { continue; }
        if line.starts_with("HANDOFF #") {
            starts += 1;
        } else if line == "END HANDOFF" {
            ends += 1;
        }
    }
    if starts != ends { return true; }
    if starts == 0 { return false; }
    let packets = tasks::handoff::readable(reply);
    packets.len() != starts || packets.iter().any(|(id, _, _)| {
        !ops.iter().any(|op| matches!(op, Op::Hand { task, .. } if tasks::exact_task_number(task) == Some(*id)))
    })
}

fn hold_done_until(reply: &str, condition: &str, hold: impl Fn(&str) -> bool) -> String {
    let mut fence = crate::tasks::TaskFence::default();
    let mut out = String::with_capacity(reply.len());
    for line in reply.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if !fence.quoted(line) && trimmed.get(..5).is_some_and(|prefix| prefix.eq_ignore_ascii_case("TASK:")) {
            // Use the board parser so aliases such as "finished" cannot bypass the hold.
            if matches!(crate::tasks::task_lines(trimmed).as_slice(), [crate::tasks::Op::Done { task }] if hold(task)) {
                let ending = &line[line.trim_end_matches(['\r', '\n']).len()..];
                out.push_str(&format!("(Consilium held back \u{201c}{}\u{201d} until {condition}.){ending}", trimmed[5..].trim()));
                continue;
            }
        }
        out.push_str(line);
    }
    out
}

/// What the model is told when a check fails, for one more reply in the same turn. It is added
/// to the prompt, not to the conversation.
pub fn correction(check: &str, evidence: &str, last_try: bool) -> String {
    let mut text = format!(
        "\n\nCHECK (from Consilium, for this reply)\nYou reported the work finished, so Consilium ran the project's checks. `{check}` failed:\n```text\n{evidence}\n```\nThe work is not done. Fix the cause of exactly this: reply with ONE command box. If you have not read the file and line named above, read them first. Do not switch the check off, skip a test or delete an assertion. Do not write TASK: done in this reply."
    );
    if last_try {
        text.push_str(" This is the last try: if you cannot see the cause, write one line starting BEYOND: that names the check and its error, so a cloud AI takes it over.");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("consilium-work-check-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn shown(checks: &[Check]) -> Vec<(&'static str, String)> {
        checks.iter().map(|check| (check.kind, check.shown.clone())).collect()
    }

    #[test]
    fn a_browser_failure_or_missing_verdict_cannot_count_as_a_page_pass() {
        assert!(page_passed(Some(0), "Advice\r\nRESULT: OK\r\n"));
        for code in [Some(1), Some(2), None] {
            assert!(!page_passed(code, "RESULT: OK"));
        }
        for output in ["", "RESULT: OK\nfailed", "Title: RESULT: OK", "RESULT: PROBLEMS (1)"] {
            assert!(!page_passed(Some(0), output));
        }
    }

    #[test]
    fn a_page_check_uses_the_shipped_tool_and_only_an_explicit_html_file() {
        let folder = scratch("page");
        let library = folder.join("Lee's tools");
        std::fs::create_dir_all(folder.join(".consilium")).unwrap();
        std::fs::write(folder.join(PROJECT_CHECKS), "make site\npage-check site/My Page.html\n").unwrap();
        for os in ["linux", "macos", "windows"] {
            let checks = plan(&folder, os, &library);
            assert_eq!(checks.len(), 2);
            let page = &checks[1];
            assert_eq!(page.kind, "page");
            assert_eq!(page.shown, "page-check site/My Page.html");
            assert!(page.command.ends_with("' 'site/My Page.html'"));
            assert!(page.command.contains(if os == "windows" { "page-check.ps1" } else { "page-check.sh" }));
            assert!(page.command.contains(if os == "windows" { "Lee''s tools" } else { "Lee'\\''s tools" }));
            assert!(!plain_page(&folder, &page.shown));
        }
        std::fs::create_dir(folder.join("site")).unwrap();
        std::fs::write(folder.join("site/My Page.html"), "ok").unwrap();
        assert!(plain_page(&folder, "page-check site/My Page.html"));
        // Check the actual package link used by a temporary worktree, including
        // junctions on Windows. Neither that folder nor its targets are local HTML.
        let repo = scratch("page-source");
        std::fs::create_dir(repo.join("node_modules")).unwrap();
        std::fs::write(repo.join("node_modules/test.html"), "other project").unwrap();
        crate::worktree::link_packages(&repo, &folder);
        assert!(folder.join("node_modules/test.html").is_file());
        assert!(!plain_page(&folder, "page-check node_modules/test.html"));
        crate::worktree::unlink_packages(&folder).unwrap();
        std::fs::remove_dir_all(repo).unwrap();
        for bad in ["", "../note.html", "/tmp/f.html", "a/.git/f.html", "file:note.html", "https://host/index.html",
                    "note.html;echo x.html", "a.html && id", "x$(cmd).html", "file.txt", "my*file.html"] {
            let check = page_command(&format!("page-check {bad}"), "linux", &library);
            assert_eq!(check.kind, "page-invalid", "{bad}");
            assert_eq!(check.shown, PAGE);
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_plan_follows_the_project_and_runs_the_cheap_checks_first() {
        let library = Path::new("/srv/consilium/skills");
        let dir = scratch("plan");
        assert!(plan(&dir, "linux", library).is_empty(), "nothing known to check");

        std::fs::create_dir_all(dir.join(".git")).unwrap();
        std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
        std::fs::write(
            dir.join("package.json"),
            r#"{"scripts":{"lint":"eslint .","test":"node --test","typecheck":"tsc --noEmit","clean":"rm -rf dist"}}"#,
        )
        .unwrap();
        let checks = plan(&dir, "linux", library);
        assert_eq!(
            shown(&checks),
            vec![
                ("cheats", "cheat-check".to_string()),
                ("files", "file-check".to_string()),
                ("types", "cargo check --quiet".to_string()),
                ("types", "npm run --silent typecheck".to_string()),
                ("lint", "npm run --silent lint".to_string()),
                ("tests", "cargo test --quiet".to_string()),
                ("tests", "npm test --silent".to_string()),
            ]
        );
        assert_eq!(checks[0].command, "bash \"/srv/consilium/skills/tools/cheat-check.sh\"");
        assert!(plan(&dir, "windows", library)[0].command.ends_with("cheat-check.ps1\""));

        // npm's placeholder test and a script that deletes are never run for the human.
        std::fs::write(dir.join("package.json"), r#"{"scripts":{"test":"echo \"Error: no test specified\" && exit 1","lint":"rm -rf node_modules && eslint ."}}"#).unwrap();
        assert_eq!(shown(&plan(&dir, "linux", library)).iter().filter(|(_, shown)| shown.starts_with("npm")).count(), 0);

        // A Python project, and the name of Python on Windows.
        let py = scratch("py");
        std::fs::write(py.join("pyproject.toml"), "[project]\nname = \"x\"\n").unwrap();
        std::fs::create_dir_all(py.join("tests")).unwrap();
        assert_eq!(shown(&plan(&py, "linux", library)).iter().map(|(kind, _)| *kind).collect::<Vec<_>>(), vec!["types", "tests"]);
        assert!(plan(&py, "windows", library)[1].command.starts_with("python -m pytest"));
        assert!(plan(&py, "linux", library)[1].command.starts_with("python3 -m pytest"));

        // The project's own list replaces what would be detected; a command that deletes is left out.
        std::fs::create_dir_all(dir.join(".consilium")).unwrap();
        std::fs::write(dir.join(PROJECT_CHECKS), "# our checks\nmake lint\n\nrm -rf target\nmake test\n").unwrap();
        assert_eq!(
            shown(&plan(&dir, "linux", library)),
            vec![("cheats", "cheat-check".to_string()), ("files", "file-check".to_string()), ("project", "make lint".to_string()), ("project", "make test".to_string())]
        );
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&py);
    }

    #[test]
    fn the_evidence_is_the_lines_that_say_what_failed() {
        let output = "   Compiling pager v0.1.0\nwarning: unused variable\nerror[E0308]: mismatched types\n  --> src/pager.rs:44:20\n   |\n44 |     let last: u8 = pages;\n   |                    ^^^^^ expected `u8`, found `usize`\nerror: could not compile `pager`\n";
        let shown = evidence(output);
        assert!(shown.starts_with("error[E0308]: mismatched types\n  --> src/pager.rs:44:20"), "{shown}");
        assert!(!shown.contains("Compiling"));
        // With no line that names an error, the end of the output.
        assert_eq!(evidence("one\ntwo\nthree"), "one\ntwo\nthree");
        assert_eq!(evidence("  \n"), "no output");
        // A passing summary line is not an error, and a fence cannot end the note's block.
        assert!(evidence("test result: ok. 3 passed; 0 failed\n```\nboom: exit 3").contains("'''"));
        let long = format!("error: {}\nnext", "x".repeat(900));
        assert!(evidence(&long).chars().count() <= EVIDENCE_CHARS);
    }

    #[test]
    fn notes_are_read_back_as_they_were_written() {
        let failed = failed_note("cargo check --quiet", "error[E0308]: mismatched types\n  --> src/pager.rs:44:20");
        assert_eq!(
            recorded(&format!("{failed}\n\nI will fix line 44.\n```bash\nsed -i 's/u8/usize/' src/pager.rs\n```")),
            vec![Recorded::Failed { check: "cargo check --quiet".into(), evidence: "error[E0308]: mismatched types".into() }]
        );
        let passed = passed_note(&Verdict::Passed {
            ran: vec!["cheat-check".into(), "cargo check --quiet".into()],
            skipped: vec!["`npm test --silent` (not finished after 7 minutes)".into()],
            took: Duration::from_secs(12),
        })
        .unwrap();
        assert_eq!(passed, "[Consilium check] passed: `cheat-check`, `cargo check --quiet` (12 s). Not counted: `npm test --silent` (not finished after 7 minutes).");
        assert_eq!(recorded(&format!("Done.\n{passed}")), vec![Recorded::Passed]);
        assert_eq!(recorded_with_passes(&passed).next().unwrap().1, ["cheat-check", "cargo check --quiet"]);
        let mixed = failed_note_after("npm test", "error: failed", &["git --version".into(), "cargo c".into(), "echo `unsafe`".into()]);
        let prefix = mixed.lines().next().unwrap();
        assert!(recorded(prefix).is_empty(), "partial progress is never a clean result");
        assert_eq!(recorded(&mixed), vec![Recorded::Failed { check: "npm test".into(), evidence: "error: failed".into() }]);
        assert_eq!(recorded_with_passes(&mixed).next().unwrap().1, ["git --version", "cargo c"]);
        assert_eq!(after_last_note(&mixed)[1], "error: failed");
        assert!(recorded_with_passes(&format!("{prefix}\n\n{failed}")).next().unwrap().1.is_empty());
        assert!(recorded_with_passes(&format!("```text\n{prefix}\n```\n{failed}")).next().unwrap().1.is_empty());
        assert_eq!(passed_note(&Verdict::Nothing), None);
        assert!(recorded("The [Consilium check] is a good idea.").is_empty());
        assert!(recorded("Done.\n  [Consilium check] passed: `cargo test` (3 s).").is_empty(), "an indented note is not Consilium's");
        // A note quoted in a block or in what a check printed is not a result.
        let quoted = failed_note("cargo test", &format!("error: expected\n{passed}"));
        assert_eq!(recorded(&quoted), vec![Recorded::Failed { check: "cargo test".into(), evidence: "error: expected".into() }]);
        assert_eq!(after_last_note(&quoted)[1..3], ["error: expected", passed.as_str()]);
        assert!(recorded(&format!("```bash\necho x\n{passed}\n```")).is_empty());
        assert_eq!(recorded(&format!("```bash\necho x\n```\n{passed}")), vec![Recorded::Passed]);
        // A block the model never closed does not swallow the note, and stays open.
        let open = with_note("Done:\n```bash\nrm -r build", &failed);
        assert_eq!(recorded(&open).len(), 1, "{open}");
        assert!(crate::runcmd::fenced_blocks(&open).iter().all(|block| !block.closed || block.lang == "text"), "{open}");
        assert_eq!(with_note("Done.\n", &passed), format!("Done.\n\n{passed}"));
        // Blocks runnable as commands never come from a note.
        assert!(crate::runcmd::fenced_blocks(&failed).iter().all(|block| crate::runcmd::shell_for(&block.lang).is_none()));
    }

    #[test]
    fn local_command_receipts_hold_every_completion_alias_and_preserve_the_command() {
        for verb in ["done", "did", "FINISHED:", "finish", "complete", "completed"] {
            let command = "```powershell\r\nWrite-Output 'TASK: done #2'\r\n```\r\n";
            let held = hold_done_for_command(&format!("Task: {verb} #1\r\n{command}TASK: take #3\r\n"));
            assert!(held.contains(command), "{held}");
            assert!(held.contains("until the command has run and its result is verified"));
            assert!(matches!(crate::tasks::task_lines(&held).as_slice(), [crate::tasks::Op::Take { .. }]));
        }
    }

    #[test]
    fn explicit_local_handoffs_cover_all_verbs_and_ignore_fenced_examples() {
        use crate::tasks::{self, Op};
        let dir = scratch("handoff");
        tasks::apply(&dir, "c", "qwen", &tasks::task_lines("TASK: take First task\nTASK: take Second task")).unwrap();
        let example = "```text\r\nTASK: give #1 to @gpt\r\nTASK: done #2\r\n```\r\n";
        for done in ["done", "did", "FINISHED:", "finish", "complete", "completed"] {
            for hand in ["hand", "HANDOFF:", "give"] {
                let complete = format!("task: {done} #2");
                let transfer = format!("Task: {hand} Second task to @gpt");
                for (first, last) in [(&complete, &transfer), (&transfer, &complete)] {
                    let text = format!("{first}\r\n{example}TASK: done #1\r\n{last}");
                    let held = hold_done_for_handoff(&text, &dir).unwrap();
                    assert!(held.contains(example), "{held}");
                    let ops = tasks::task_lines(&held);
                    assert_eq!(ops.len(), 2, "{held}");
                    assert!(ops.contains(&Op::Done { task: "#1".into() }), "{held}");
                    assert!(ops.contains(&Op::Hand { task: "Second task".into(), to: "@gpt".into() }), "{held}");
                }
            }
        }
        assert!(hold_done_for_handoff(&format!("{example}TASK: done #1"), &dir).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_partial_checkpoint_cannot_close_a_local_task_even_without_a_transfer_line() {
        use crate::tasks::{self, Op};
        let dir = scratch("incomplete-handoff");
        let packet = format!("HANDOFF #81\nTask binding: {}\nRemaining steps: Find the missing assets\nEND HANDOFF", "a".repeat(32));
        for incomplete in ["END HANDOFF", "HANDOFF #81", "HANDOFF #81\nEND HANDOFF", &packet] {
            let text = format!("Task: completed #81\r\n{incomplete}");
            let held = hold_done_for_handoff(&text, &dir).unwrap();
            assert!(held.contains("held back"));
            assert!(tasks::task_lines(&held).is_empty());
        }
        for fence in ["```", "~~~"] {
            assert!(hold_done_for_handoff(&format!("{fence}text\nEND HANDOFF\n{fence}\nTASK: done #81"), &dir).is_none());
        }
        let transfer = tasks::task_lines("TASK: hand #81 to @nova");
        assert!(matches!(transfer.as_slice(), [Op::Hand { .. }]));
        assert!(!unresolved_checkpoint(&packet, &transfer));
        assert!(unresolved_checkpoint(&packet, &tasks::task_lines("TASK: hand #82 to @nova")));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn completion_checks_preserve_examples_and_hold_only_real_directives() {
        for example in [
            "~~~text\r\nTASK: done #2\r\n~~~\r\n",
            "````text\n```\nEND HANDOFF\nTASK: done #2\n````\n",
            "```bash\n```not-a-close\nTASK: done #2\n```\n",
        ] {
            let reply = format!("{example}TASK: completed #1\r\n");
            let ops = crate::tasks::task_lines(&reply);
            assert!(!unresolved_checkpoint(&reply, &ops), "{reply}");
            let held = hold_done_for_command(&reply);
            assert!(held.starts_with(example), "{held}");
            assert!(held[example.len()..].contains("held back"), "{held}");
            assert!(crate::tasks::task_lines(&held).is_empty(), "{held}");
            assert!(held.ends_with("\r\n"));
        }
    }

    #[test]
    fn done_is_held_back_outside_blocks_only() {
        let reply = "Fixed.\nTASK: done #3\n  task: DONE 4 - tests pass\nTASK: take #5\n```text\nTASK: done #9\n```";
        let held = hold_done(reply);
        assert!(crate::tasks::task_lines(&held).iter().all(|op| !matches!(op, crate::tasks::Op::Done { .. })), "{held}");
        assert_eq!(crate::tasks::task_lines(&held).len(), 1, "taking the next task still stands");
        assert!(held.contains("held back \u{201c}done #3\u{201d}") && held.contains("```text\nTASK: done #9\n```"), "{held}");
        assert_eq!(hold_done("Nothing to hold."), "Nothing to hold.");
    }

    #[test]
    fn the_same_failure_is_recognised_whatever_the_numbers_and_folders() {
        let (project, copy) = (Path::new("/work/shop"), Path::new("/data/run/baseline/00ab"));
        let now = "test pager::last_page ... FAILED\nthread 'pager::last_page' panicked at /work/shop/src/pager.rs:41:9:\nfinished in 0.52s";
        let before = "test pager::last_page ... FAILED\nthread 'pager::last_page'  panicked at /data/run/baseline/00ab/src/pager.rs:38:9:\nfinished in 12.07s";
        assert_eq!(failure_key(now, &[copy, project]), failure_key(before, &[copy, project]));
        let other = "test pager::first_page ... FAILED\nthread 'pager::first_page' panicked at /work/shop/src/pager.rs:41:9:\nfinished in 0.52s";
        assert_ne!(failure_key(now, &[copy, project]), failure_key(other, &[copy, project]));
        assert_eq!(baseline_copy(project, Path::new("/data/run")), baseline_copy(project, Path::new("/data/run")), "one copy per project");
        assert_ne!(baseline_copy(project, Path::new("/data/run")), baseline_copy(Path::new("/work/blog"), Path::new("/data/run")));
        assert_eq!(baseline_command("npm test", project, "linux"), "npm test", "only a Rust project with a target folder shares it");
        // A request to make a check pass keeps an old failure counted.
        for request in ["Fix the failing test in pager.rs", "make the check pass", "Get the build green again", "@Qwen fix the lint", "the upload is broken"] {
            assert!(asks_for_a_passing_check(request), "{request}");
        }
        for request in ["Add a last_page function to pager.rs", "Rename the password field", "Write the README", "fix the typo in the heading"] {
            assert!(!asks_for_a_passing_check(request), "{request}");
        }
    }

    /// A real Git project and real commands: a check that fails the same way on the last commit
    /// is named and not counted; one that fails only with the change still fails the work.
    #[tokio::test]
    async fn a_check_that_already_failed_before_the_change_is_not_held_against_it() {
        let os = std::env::consts::OS;
        let dir = scratch("baseline");
        let (project, run_dir) = (dir.join("project"), dir.join("run"));
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join("notes.txt"), "one\n").unwrap();
        let git_in = |args: &[&str]| {
            let out = std::process::Command::new("git").current_dir(&project).args(args).output().unwrap();
            assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8_lossy(&out.stdout).to_string()
        };
        git_in(&["init", "-q"]);
        git_in(&["add", "notes.txt"]);
        git_in(&["-c", "user.name=Consilium test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false", "commit", "-q", "-m", "start"]);
        let stop = CancellationToken::new();
        let check = |command: &str| Check::new("project", command, Duration::from_secs(180));
        // Fails on the last commit and with the change alike; fails only once a file has changed.
        let (old_failure, new_failure) = ("git show HEAD:missing.txt", "git diff --exit-code --stat");

        std::fs::write(project.join("notes.txt"), "one\ntwo\n").unwrap();
        match run(&[check(old_failure), check(new_failure)], &project, &run_dir, os, &stop, Some(LAST_COMMIT), |_| {}).await.unwrap() {
            Verdict::Failed { check, .. } => assert_eq!(check, new_failure, "the change's own failure still counts"),
            other => panic!("{other:?}"),
        }
        match run(&[check(old_failure), check("git --version")], &project, &run_dir, os, &stop, Some(LAST_COMMIT), |_| {}).await.unwrap() {
            Verdict::Passed { ran, skipped, .. } => {
                assert_eq!(ran, vec!["git --version".to_string()]);
                assert_eq!(skipped, vec![format!("`{old_failure}` (already failing before this change)")]);
            }
            other => panic!("{other:?}"),
        }
        // When the request is to make the check pass, the old failure is the work and counts.
        assert!(matches!(run(&[check(old_failure)], &project, &run_dir, os, &stop, None, |_| {}).await.unwrap(), Verdict::Failed { .. }));
        // With nothing else to run the note still says why nothing was held.
        let only = run(&[check(old_failure)], &project, &run_dir, os, &stop, Some(LAST_COMMIT), |_| {}).await.unwrap();
        let note = passed_note(&only).unwrap();
        assert!(note.starts_with("[Consilium check] passed: nothing new failed (") && note.ends_with("Not counted: `git show HEAD:missing.txt` (already failing before this change)."), "{note}");
        assert_eq!(recorded(&note), vec![Recorded::Passed]);

        // Committing a broken state does not make it an old failure: what counts is where the work began.
        let began = git_in(&["rev-parse", "HEAD"]).trim().to_string();
        let whole = "git grep -q two";
        git_in(&["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", "commit", "-q", "-am", "two"]);
        std::fs::write(project.join("notes.txt"), "one\n").unwrap();
        git_in(&["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", "commit", "-q", "-am", "broken again"]);
        let two = git_in(&["rev-parse", "HEAD~1"]).trim().to_string();
        assert!(matches!(run(&[check(whole)], &project, &run_dir, os, &stop, Some(LAST_COMMIT), |_| {}).await.unwrap(), Verdict::Passed { .. }), "against the last commit it looks old");
        assert!(matches!(run(&[check(whole)], &project, &run_dir, os, &stop, Some(&two), |_| {}).await.unwrap(), Verdict::Failed { .. }), "against the commit the work began from it is new");
        git_in(&["reset", "-q", "--soft", &began]);
        std::fs::write(project.join("notes.txt"), "one\ntwo\n").unwrap();

        // The project is as it was: its change is still there, and no copy or worktree is left.
        assert_eq!(std::fs::read_to_string(project.join("notes.txt")).unwrap(), "one\ntwo\n");
        assert!(!baseline_copy(&project, &run_dir).exists());
        assert_eq!(git_in(&["worktree", "list"]).lines().count(), 1);
        // An old failure inside an installed package, as in a Node project, is found old as well.
        let tool = project.join("node_modules").join("tool");
        std::fs::create_dir_all(&tool).unwrap();
        std::fs::write(tool.join("a.txt"), "a\n").unwrap();
        std::fs::write(tool.join("b.txt"), "b\n").unwrap();
        let packaged = "git diff --no-index --exit-code node_modules/tool/a.txt node_modules/tool/b.txt";
        assert!(matches!(run(&[check(packaged)], &project, &run_dir, os, &stop, Some(LAST_COMMIT), |_| {}).await.unwrap(), Verdict::Passed { .. }));
        assert!(tool.join("a.txt").exists() && !baseline_copy(&project, &run_dir).exists(), "the packages stay when the copy goes");
        // Outside Git nothing can be compared, so the failure counts.
        let plain = dir.join("plain");
        std::fs::create_dir_all(&plain).unwrap();
        assert!(matches!(run(&[check("git no-such-command-consilium")], &plain, &run_dir, os, &stop, Some(LAST_COMMIT), |_| {}).await.unwrap(), Verdict::Failed { .. }));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_check_stays_failed_through_powershell() {
        assert_eq!(check_script("cargo test", "linux"), "cargo test");
        assert_eq!(check_script("cargo test", "macos"), "cargo test");
        let windows = check_script("npm test", "windows");
        let lines: Vec<&str> = windows.lines().collect();
        assert!(lines[0].contains("LASTEXITCODE = 0"), "an earlier program's result is not mistaken for this one's");
        assert_eq!((lines[2], lines[3], lines[4]), ("& {", "npm test", "} 2>&1 | ForEach-Object {"), "the check itself is unchanged");
        let after = lines[5..].join("\n");
        assert!(after.contains("if ($LASTEXITCODE) { exit $LASTEXITCODE }"), "{after}");
        assert!(after.contains("if ($script:consiliumFailed) { exit 1 }") && after.ends_with("exit 0"), "{after}");
    }

    #[test]
    fn a_missing_program_is_recognised_however_its_error_is_wrapped() {
        assert!(program_missing(Some(127), ""));
        assert!(program_missing(Some(1), "bash: line 1: pytest: command not found"));
        let wrapped = "no-such-program-anywhere : The term 'no-such-program-anywhere' is not recognize\r\nd as the name of a cmdlet, function, script file, or operable program.";
        assert!(program_missing(Some(1), wrapped));
        assert!(program_missing(Some(1), "    + FullyQualifiedErrorId : CommandNotFoundException"));
        assert!(!program_missing(Some(1), "test result: FAILED. 3 passed; 1 failed"));
        assert!(!program_missing(Some(101), "error[E0425]: cannot find value `width` in this scope"));
    }

    /// Counts its runs outside the project, where they change none of its files.
    #[tokio::test]
    async fn a_pass_counts_until_a_file_changes() {
        let os = std::env::consts::OS;
        let project = crate::restore::tests::project();
        let outside = scratch("again");
        let count = outside.join("runs.txt");
        let command = if os == "windows" { format!("Add-Content -Path '{}' -Value ran", count.display()) } else { format!("echo ran >> '{}'", count.display()) };
        let checks = [Check::new("project", &command, Duration::from_secs(180))];
        let stop = CancellationToken::new();
        let again = || async {
            let verdict = run(&checks, &project.0, &outside.join("scratch"), os, &stop, Some(LAST_COMMIT), |_| {}).await.unwrap();
            assert!(matches!(&verdict, Verdict::Passed { ran, .. } if ran.len() == 1), "{verdict:?}");
            std::fs::read_to_string(&count).unwrap().lines().count()
        };
        assert_eq!((again().await, again().await), (1, 1), "the same files are not checked twice");
        std::fs::write(project.0.join("new.txt"), "one").unwrap();
        assert_eq!((again().await, again().await), (2, 2), "a new file");
        std::fs::write(project.0.join("new.txt"), "two").unwrap();
        assert_eq!(again().await, 3, "a changed file of the same size");
        std::fs::write(project.0.join("new.txt"), "one").unwrap();
        assert_eq!(again().await, 3, "back to what passed before");
        let commit = |args: &[&str]| assert!(std::process::Command::new("git").arg("-C").arg(&project.0).args(["-c", "user.name=t", "-c", "user.email=t@example.com"]).args(args).output().unwrap().status.success());
        commit(&["add", "--all"]);
        commit(&["commit", "--quiet", "-m", "New"]);
        assert_eq!(again().await, 4, "compared with another commit");

        // A failure is always looked at again: whatever was in its way may be gone.
        let fails = [Check::new("project", "git no-such-command-consilium", Duration::from_secs(180))];
        for _ in 0..2 {
            let seen = std::sync::Mutex::new(0);
            let verdict = run(&fails, &project.0, &outside.join("scratch"), os, &stop, None, |_| *seen.lock().unwrap() += 1).await.unwrap();
            assert!(matches!(verdict, Verdict::Failed { .. }) && *seen.lock().unwrap() == 1);
        }
        let _ = std::fs::remove_dir_all(outside);
    }

    /// By hand, with a project whose checks pass:
    ///   CHECK_PROJECT=/path cargo test --lib measure_a_second_check -- --ignored --nocapture
    #[tokio::test]
    #[ignore = "a measurement, not a check"]
    async fn measure_a_second_check_of_the_same_files() {
        let project = std::path::PathBuf::from(std::env::var("CHECK_PROJECT").unwrap());
        let (os, outside, stop) = (std::env::consts::OS, scratch("measure"), CancellationToken::new());
        let checks: Vec<Check> = plan(&project, os, &outside).into_iter().filter(|check| check.kind != "cheats").collect();
        for look in 1..=2 {
            let started = std::time::Instant::now();
            let verdict = run(&checks, &project, &outside.join("scratch"), os, &stop, Some(LAST_COMMIT), |_| {}).await.unwrap();
            println!("check {look}: {:.2} s, {verdict:?}", started.elapsed().as_secs_f64());
        }
        let _ = std::fs::remove_dir_all(outside);
    }

    #[tokio::test]
    async fn a_failure_preserves_only_earlier_checks_that_actually_passed() {
        let dir = scratch("earlier");
        let check = |command: &str| Check::new("project", command, Duration::from_secs(180));
        let checks = [check("git --version"), check("no-such-program-anywhere --version"),
            check("git no-such-command-consilium"), check("git status")];
        let (verdict, earlier) = run_with_history(&checks, &dir, &dir.join("scratch"), std::env::consts::OS,
            &CancellationToken::new(), None, |_| {}).await.unwrap();
        let Verdict::Failed { check, evidence } = verdict else { panic!("expected a failure") };
        assert_eq!(check, "git no-such-command-consilium");
        assert_eq!(earlier, ["git --version"]);
        let note = failed_note_after(&check, &evidence, &earlier);
        let (record, passed) = recorded_with_passes(&note).next().unwrap();
        assert_eq!(passed, ["git --version"]);
        assert!(matches!(record, Recorded::Failed { .. }));
        assert_eq!(recorded(&note), vec![record]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Runs real commands in this computer's own shell: bash here, PowerShell on Windows.
    #[tokio::test]
    async fn checks_run_in_order_and_stop_at_the_first_failure() {
        let os = std::env::consts::OS;
        let dir = scratch("run");
        let stop = CancellationToken::new();
        // A generous limit: a shell can take many seconds to start while every other test runs.
        let check = |command: &str| Check::new("project", command, Duration::from_secs(180));
        let wait = if os == "windows" { "Start-Sleep -Seconds 30" } else { "sleep 30" };
        let seen = std::sync::Mutex::new(Vec::new());

        let fails = [check("git --version"), check("git no-such-command-consilium"), check("git init never-reached")];
        let verdict = run(&fails, &dir, &dir.join("scratch"), os, &stop, Some(LAST_COMMIT), |check| seen.lock().unwrap().push(check.shown.clone())).await.unwrap();
        match verdict {
            Verdict::Failed { check, evidence } => {
                assert_eq!(check, "git no-such-command-consilium");
                assert!(evidence.contains("is not a git command"), "{evidence}");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(seen.lock().unwrap().len(), 2);
        assert!(!dir.join("never-reached").exists());

        // A check that does not finish, or whose program is missing, is named and not counted.
        let mut slow = check(wait);
        slow.limit = Duration::from_millis(500);
        let mixed = [check("git --version"), slow, check("no-such-program-anywhere --version")];
        match run(&mixed, &dir, &dir.join("scratch"), os, &stop, Some(LAST_COMMIT), |_| {}).await.unwrap() {
            Verdict::Passed { ran, skipped, .. } => {
                assert_eq!(ran, vec!["git --version".to_string()]);
                assert_eq!(skipped.len(), 2, "{skipped:?}");
                assert!(skipped[0].contains("not finished") && skipped[1].contains("not installed"), "{skipped:?}");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(run(&[check("no-such-program-anywhere")], &dir, &dir.join("scratch"), os, &stop, Some(LAST_COMMIT), |_| {}).await.unwrap(), Verdict::Nothing);
        assert_eq!(run(&[], &dir, &dir.join("scratch"), os, &stop, Some(LAST_COMMIT), |_| {}).await.unwrap(), Verdict::Nothing);

        // Stopping the turn stops the check.
        let stopping = stop.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            stopping.cancel();
        });
        let started = std::time::Instant::now();
        assert_eq!(run(&[check(wait)], &dir, &dir.join("scratch"), os, &stop, Some(LAST_COMMIT), |_| {}).await, Err("stopped".into()));
        assert!(started.elapsed() < Duration::from_secs(15));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
