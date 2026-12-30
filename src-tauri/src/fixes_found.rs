//! Bugs/Fixes found: what the AIs ran into and put right on the way to something else, kept in one
//! list until it is on main.
//!
//! An AI that builds one thing often has to repair another first. Such a repair used to live in a
//! branch or a copy and in one line of a long chat, and was easily lost. Now the AI names it in its
//! reply, in a `fix-found` block. From there it is Consilium's work and not the AI's:
//!
//! 1. The report is written down, and the reply is followed by a short note that says so. A bug
//!    without a fix is kept too, and the AIs are reminded of it until it is settled.
//! 2. The commit is held by a ref of its own (`refs/consilium/fixes/<id>`), so that it outlives the
//!    branch it was made on.
//! 3. With `fixes_push` on, or when the person presses the button, exactly that one commit is put on
//!    the newest main in a copy of the project (`night_copy`), the project's checks run there, and
//!    what passes is pushed to main. Never by force, and never anything else that lies on the branch.
//! 4. What cannot go by itself says why and waits for the person. Nothing leaves the list unseen.
//!
//! A reply is only what an AI wrote. It can name a commit, but not a folder outside this
//! conversation's project, except for the source of Consilium that the person chose under Updates.
//! A commit from before the conversation began, one that changes what is checked or run, and one
//! that holds a secret are never pushed.

use crate::candidate;
use crate::config::Access;
use crate::engine::Engine;
use crate::night_copy;
use crate::one_shot::{self, Limits};
use crate::own_files::JsonFile;
use crate::prompt_sections::Ask;
use crate::restore::git;
use crate::store::now_ms;
use crate::turn_hooks::{After, Answered};
use crate::work_check::{self, Verdict};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

pub const SWITCH: &str = "fixes_found";
/// Lets checked fixes go to main unasked.
pub const PUSH: &str = "fixes_push";
pub const CHANGED: &str = "fixes-found/changed";
pub const EVERY: Duration = Duration::from_secs(15);
const FENCE: &str = "fix-found";
const KEPT: usize = 400;
const TITLE: usize = 160;
const DETAIL: usize = 600;
/// More in one reply is an AI that does not stop.
const MOST: usize = 10;
/// How long until something that could not be done yet is tried again.
const AGAIN: u64 = 5 * 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// A bug nobody has fixed yet, or a fix that was not committed.
    Open,
    /// There is a commit, and it is not on main.
    Waiting,
    /// It cannot go to main by itself. `said` has the reason.
    NeedsYou,
    OnMain,
    /// The person took it off.
    Dismissed,
}

impl State {
    fn over(self) -> bool { matches!(self, State::OnMain | State::Dismissed) }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub detail: String,
    pub agent: String,
    pub conversation: String,
    pub found: u64,
    /// When the conversation began. An older commit is not work of this conversation.
    since: u64,
    pub workspace: String,
    /// The folder the AI named, if it was not the project's own.
    #[serde(default)]
    named: Option<String>,
    /// The Git project it belongs to, once that is known.
    #[serde(default)]
    pub project: Option<String>,
    /// As the AI wrote it, and in full once it was found.
    #[serde(default)]
    pub commit: Option<String>,
    /// Whether the AI that reported it may change files at all.
    may_edit: bool,
    pub state: State,
    /// Where it stands, in one sentence.
    #[serde(default)]
    pub said: String,
    /// The commit that is on main now. It differs when main had moved on.
    #[serde(default)]
    pub landed: Option<String>,
    #[serde(default)]
    pub changed: u64,
    /// Not before this.
    #[serde(default)]
    next: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct List { entries: Vec<Entry> }

static FILE: JsonFile<List> = JsonFile::new("fixes-found.json");
/// The entry that is being taken to main. One at a time: each has to begin from the newest main.
static ACTIVE: Mutex<Option<String>> = Mutex::new(None);

// ---- What an AI reports ----

#[derive(Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Report {
    title: String,
    #[serde(default)]
    detail: String,
    #[serde(default)]
    commit: Option<String>,
    #[serde(default)]
    repo: Option<String>,
}

fn line(text: &str, most: usize) -> String {
    let text = crate::redact::scrub(text).split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= most { text } else { format!("{}…", text.chars().take(most - 1).collect::<String>()) }
}

fn short(commit: &str) -> &str { commit.get(..9).unwrap_or(commit) }

fn reports(text: &str) -> Vec<Result<Report, String>> {
    crate::runcmd::fenced_blocks(text).into_iter().filter(|block| block.lang == FENCE && block.closed).take(MOST).map(|block| {
        let mut report: Report = serde_json::from_str(&block.code).map_err(|e| format!("it cannot be read ({e})"))?;
        (report.title, report.detail) = (line(&report.title, TITLE), line(&report.detail, DETAIL));
        report.commit = report.commit.map(|commit| commit.trim().to_lowercase()).filter(|commit| !commit.is_empty());
        if report.title.is_empty() { return Err("it has no title".into()); }
        // Only an id: a name could mean something else tomorrow, and an option to Git.
        if report.commit.as_deref().is_some_and(|commit| !(7..=40).contains(&commit.len()) || !commit.bytes().all(|b| b.is_ascii_hexdigit())) {
            return Err(format!("“{}” does not give the id of its commit", report.title));
        }
        Ok(report)
    }).collect()
}

/// Writes down what a reply reports. Nothing else comes of the reply itself.
pub fn after_answer(answer: &Answered) -> After {
    let found = reports(&answer.event.text);
    if found.is_empty() { return After::default(); }
    let access = answer.settings.access.get(answer.agent.id).copied().unwrap_or(answer.settings.default_access);
    let new = Entry {
        id: String::new(), title: String::new(), detail: String::new(), agent: answer.agent.id.into(), conversation: answer.conversation.into(), found: now_ms(),
        since: answer.store.meta(answer.conversation).map_or_else(|_| now_ms(), |meta| meta.created), workspace: answer.workspace.unwrap_or_default().into(), named: None, project: None, commit: None,
        may_edit: matches!(access, Access::Edit | Access::Unrestricted), state: State::Open, said: String::new(), landed: None, changed: now_ms(), next: 0,
    };
    let auto = crate::features::is_on(answer.data, PUSH);
    let notes = found.into_iter().filter_map(|report| {
        let kept = report.and_then(|report| keep(answer.data, &new, report));
        match kept {
            Ok(None) => None,
            Ok(Some(entry)) => Some(match &entry.commit {
                Some(commit) if auto => format!("Bugs/Fixes found: “{}” is on the list (commit {}). Consilium checks it and takes it to main.", entry.title, short(commit)),
                Some(commit) => format!("Bugs/Fixes found: “{}” is on the list (commit {}) until it is on main.", entry.title, short(commit)),
                None => format!("Bugs/Fixes found: “{}” is on the list as open, because no commit was named.", entry.title),
            }),
            Err(why) => Some(format!("A report of {} for Bugs/Fixes found was not taken up: {why}.", answer.agent.name)),
        }
    }).collect();
    After { notes, later: vec![] }
}

/// Puts a report on the list, or brings the entry it speaks of up to date. None when it says
/// nothing new.
fn keep(data: &Path, new: &Entry, report: Report) -> Result<Option<Entry>, String> {
    let named = report.repo.map(|repo| repo.trim().to_owned()).filter(|repo| !repo.is_empty());
    FILE.change(data, |list| {
        let same = |entry: &&mut Entry| entry.workspace == new.workspace && entry.title.to_lowercase() == report.title.to_lowercase();
        let is_it = |entry: &Entry, commit: &str| entry.commit.as_deref().is_some_and(|had| had.starts_with(commit) || commit.starts_with(had));
        if let Some(entry) = list.entries.iter_mut().rev().find(same) {
            let known = report.commit.as_deref().is_none_or(|commit| is_it(entry, commit));
            // It is settled, or this is the same again.
            if known && (entry.state.over() && report.commit.is_some() || !entry.state.over()) { return Ok(None); }
            if !entry.state.over() {
                if !report.detail.is_empty() { entry.detail = report.detail; }
                (entry.agent, entry.conversation, entry.since, entry.may_edit) = (new.agent.clone(), new.conversation.clone(), new.since, new.may_edit);
                (entry.commit, entry.named, entry.project) = (report.commit, named, None);
                (entry.state, entry.next, entry.changed) = (State::Waiting, 0, now_ms());
                entry.said.clear();
                return Ok(Some(entry.clone()));
            }
        }
        if list.entries.len() >= KEPT {
            // What is settled makes room. What is not never does.
            let at = list.entries.iter().position(|entry| entry.state.over()).ok_or("the list is full; settle or dismiss some of it first")?;
            list.entries.remove(at);
        }
        let entry = Entry {
            id: uuid::Uuid::new_v4().simple().to_string()[..8].into(), title: report.title, detail: report.detail,
            state: if report.commit.is_some() { State::Waiting } else { State::Open }, commit: report.commit, named, ..new.clone()
        };
        list.entries.push(entry.clone());
        Ok(Some(entry))
    })
}

// ---- What the AIs are told ----

/// The same on every turn, so it belongs to the instructions.
pub fn for_prompt(ask: &Ask) -> String {
    if ask.workspace.is_none() { return String::new(); }
    format!("\n\nBUGS/FIXES FOUND\nWhen your work makes you find or fix a fault that was not the task itself (in this project's code, or in Consilium's own), commit that fix by itself, apart from the task, and report it in your reply in one closed block for each:\n\
```{FENCE}\n{{\"title\":\"Upload retries never stop\",\"detail\":\"Cause and fix in a sentence\",\"commit\":\"<commit id>\"}}\n```\n\
Leave out \"commit\" for a fault you did not fix. Add \"repo\":\"<folder>\" when it is in another repository than the project's. Consilium keeps the list, checks each fix and follows it to main; do not push it to main yourself.")
}

/// What is still open here. It changes, so it stands after the conversation.
pub fn still_open(ask: &Ask) -> String {
    let Some(workspace) = ask.workspace else { return String::new() };
    let open: Vec<Entry> = FILE.read(ask.data).entries.into_iter().filter(|entry| entry.workspace == workspace && matches!(entry.state, State::Open | State::NeedsYou)).collect();
    if open.is_empty() { return String::new(); }
    let mut out = String::from("\n\nBUGS/FIXES FOUND, NOT SETTLED\nIf your task touches one, settle it and report it again with the same title and the new commit.\n");
    for entry in open.iter().rev().take(4) {
        out.push_str(&format!("- {}{}\n", line(&entry.title, 90), if entry.said.is_empty() { String::new() } else { format!(" ({})", line(&entry.said, 90)) }));
    }
    if open.len() > 4 { out.push_str(&format!("and {} more\n", open.len() - 4)); }
    out
}

// ---- Where it belongs, and whether it is there ----

/// The repository a report is about. An AI's word alone opens no folder outside the project: the
/// one exception is the source the person chose for Consilium's own updates.
fn repo_of(data: &Path, entry: &Entry) -> Result<PathBuf, String> {
    let inside = if entry.workspace.is_empty() { vec![] } else { crate::worktree::repos(Path::new(&entry.workspace)) };
    let Some(named) = entry.named.as_deref() else {
        return match (inside.as_slice(), entry.commit.as_deref()) {
            ([], _) => Err("This conversation has no Git project.".into()),
            ([one], _) => Ok(one.clone()),
            (several, Some(commit)) => several.iter().find(|repo| full(repo, commit).is_some()).cloned().ok_or_else(|| "None of the project's repositories has this commit yet.".into()),
            _ => Err("The project holds several repositories.".into()),
        };
    };
    let whole = |path: &Path| path.canonicalize().ok();
    let folder = Path::new(&entry.workspace).join(named);
    let there = whole(&folder).ok_or("The repository that was named is not on this computer.")?;
    if let Some(repo) = inside.into_iter().find(|repo| whole(repo).as_ref() == Some(&there)) { return Ok(repo); }
    let own = crate::update_source::require(data).is_ok_and(|source| {
        night_copy::repo_of(&folder).is_ok() && [&["remote", "get-url", "--all", "origin"][..], &["remote", "get-url", "--push", "--all", "origin"][..]].iter().all(|ask| git(&folder, ask)
            .is_ok_and(|urls| !urls.is_empty() && urls.lines().all(|url| crate::offline_update::trusted_remote(url, &source))))
    });
    if own { Ok(folder) } else { Err("It is in a repository that is neither this project nor the update source you chose, so Consilium leaves it alone.".into()) }
}

/// The whole id of a commit this repository has.
fn full(repo: &Path, commit: &str) -> Option<String> {
    git(repo, &["rev-parse", "--verify", "--quiet", &format!("{commit}^{{commit}}")]).ok().filter(|id| !id.is_empty())
}

/// What the repository's main branch is called at its origin.
fn main_of(repo: &Path) -> String {
    git(repo, &["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"]).ok().and_then(|name| name.strip_prefix("origin/").map(str::to_owned)).unwrap_or_else(|| "main".into())
}

/// The commit on main that has this change, as this computer last fetched it: the commit itself,
/// or another one with the same patch when it was put on top of something else.
fn on_main(repo: &Path, commit: &str) -> Option<String> {
    let main = format!("refs/remotes/origin/{}", main_of(repo));
    if git(repo, &["merge-base", "--is-ancestor", commit, &main]).is_ok() { return Some(commit.to_owned()); }
    let marks = git(repo, &["cherry", &main, commit, &format!("{commit}^")]).ok()?;
    marks.lines().any(|mark| mark == format!("- {commit}")).then(|| commit.to_owned())
}

fn held(id: &str) -> String { format!("refs/consilium/fixes/{id}") }

fn edit(engine: &Engine, id: &str, change: impl FnOnce(&mut Entry)) -> Option<Entry> {
    let done = FILE.change(&engine.data, |list| {
        let entry = list.entries.iter_mut().find(|entry| entry.id == id).ok_or("It is no longer on the list.")?;
        let before = entry.clone();
        change(entry);
        if (entry.state, &entry.said) != (before.state, &before.said) { entry.changed = now_ms(); }
        Ok(entry.clone())
    });
    engine.ui.signal(CHANGED, &json!({ "id": id }));
    done.map_err(|why| eprintln!("bugs/fixes found: {why}")).ok()
}

/// `edit`, unless a newer commit was reported for the entry meanwhile: that one has its own way to go.
fn edit_same(engine: &Engine, was: &Entry, change: impl FnOnce(&mut Entry)) {
    edit(engine, &was.id, |entry| if entry.commit == was.commit { change(entry) });
}

fn tell(engine: &Engine, entry: &Entry, text: &str) {
    // The conversation may be gone by now. The list still says it.
    if engine.store.meta(&entry.conversation).is_ok() { let _ = engine.note(&entry.conversation, &format!("Bugs/Fixes found: {text}")); }
}

fn settled(engine: &Engine, entry: &Entry, landed: &str, said: &str) {
    if let (Some(repo), Some(commit)) = (&entry.project, &entry.commit) { let _ = git(Path::new(repo), &["update-ref", "-d", &held(&entry.id), commit]); }
    edit_same(engine, entry, |entry| (entry.state, entry.landed, entry.said) = (State::OnMain, Some(landed.into()), said.into()));
}

/// One look at the list (see `background`).
pub fn step(engine: &Arc<Engine>, _first: bool) {
    for entry in FILE.read(&engine.data).entries.into_iter().filter(|entry| entry.state == State::Waiting && entry.next <= now_ms()) {
        if engine.busy(&entry.conversation) { continue; }
        let Some(entry) = find_it(engine, &entry) else { continue };
        let (Some(repo), Some(commit)) = (entry.project.as_deref().map(Path::new), entry.commit.as_deref()) else { continue };
        if let Some(landed) = on_main(repo, commit) {
            settled(engine, &entry, &landed, "It is on main.");
        } else if crate::features::is_on(&engine.data, PUSH) && !engine.held(&entry.conversation) {
            take_to_main(engine, &entry, false);
        } else {
            // Nothing to do but to look again, and nothing to tell the window.
            let _ = FILE.change(&engine.data, |list| { if let Some(kept) = list.entries.iter_mut().find(|kept| kept.id == entry.id) { kept.next = now_ms() + 60_000; } Ok(()) });
        }
    }
}

/// Finds the commit and holds on to it, so that no cleaning up of branches takes it away.
fn find_it(engine: &Engine, entry: &Entry) -> Option<Entry> {
    let known = entry.project.as_deref().zip(entry.commit.as_deref()).is_some_and(|(repo, commit)| commit.len() == 40 && full(Path::new(repo), commit).is_some());
    if known { return Some(entry.clone()); }
    let found = repo_of(&engine.data, entry).and_then(|repo| {
        let commit = full(&repo, entry.commit.as_deref().unwrap_or_default()).ok_or("The project does not have this commit yet. It may still be in an AI's own copy.")?;
        git(&repo, &["update-ref", &held(&entry.id), &commit])?;
        Ok((repo, commit))
    });
    match found {
        Ok((repo, commit)) => edit(engine, &entry.id, |entry| (entry.project, entry.commit, entry.said) = (Some(repo.to_string_lossy().into_owned()), Some(commit), "It is not on main yet.".into())),
        Err(why) => { edit(engine, &entry.id, |entry| (entry.said, entry.next) = (why, now_ms() + AGAIN)); None }
    }
}

// ---- The way to main ----

#[derive(Debug, PartialEq)]
enum End {
    Landed { commit: String, said: String },
    /// Nothing is wrong with it. It is tried again.
    Later(String),
    NeedsYou(String),
}

struct Turn;
impl Turn {
    fn take(id: &str) -> Option<Self> {
        let mut active = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
        if active.is_some() { return None; }
        *active = Some(id.into());
        Some(Self)
    }
}
impl Drop for Turn {
    fn drop(&mut self) { *ACTIVE.lock().unwrap_or_else(|e| e.into_inner()) = None; }
}

/// Runs on a thread that may wait. `asked` is the person's own press of the button.
fn take_to_main(engine: &Arc<Engine>, entry: &Entry, asked: bool) {
    let Some(turn) = Turn::take(&entry.id) else { return };
    engine.ui.signal(CHANGED, &json!({ "id": entry.id }));
    let stop = CancellationToken::new();
    let end = {
        let _ends = stop.clone().drop_guard();
        let runtime = tokio::runtime::Handle::current();
        runtime.spawn(candidate::until_stopped(engine.clone(), if asked { SWITCH } else { PUSH }, now_ms(), stop.clone()));
        let job = format!("fix:{}", entry.id);
        let repo = PathBuf::from(entry.project.as_deref().unwrap_or_default());
        // One that was cut off by the end of the app is begun anew.
        let end = night_copy::remove(&engine.data, &repo, &job, false).map(|()| runtime.block_on(deliver(engine, entry, &repo, &job, asked, &stop)));
        if let Err(why) = night_copy::remove(&engine.data, &repo, &job, false) { eprintln!("bugs/fixes found: {why}"); }
        end.unwrap_or_else(End::Later)
    };
    drop(turn);
    match end {
        End::Landed { commit, said } => {
            settled(engine, entry, &commit, &said);
            tell(engine, entry, &format!("“{}” is on main now (commit {}). {said}", entry.title, short(&commit)));
        }
        End::Later(why) => edit_same(engine, entry, |entry| (entry.state, entry.said, entry.next) = (State::Waiting, line(&why, DETAIL), now_ms() + AGAIN)),
        End::NeedsYou(why) => {
            let why = line(&why, DETAIL);
            edit_same(engine, entry, |entry| (entry.state, entry.said) = (State::NeedsYou, why.clone()));
            tell(engine, entry, &format!("“{}” did not go to main. {why} It stays on the list.", entry.title));
        }
    }
}

/// Git that speaks to the origin, with the person's own sign-in and the project's own hooks.
fn origin(repo: &Path, args: &[&str], time: Duration, stop: &CancellationToken) -> Result<(), String> {
    let mut command = std::process::Command::new("git");
    command.current_dir(repo).args(args).env("GIT_TERMINAL_PROMPT", "0").env("GCM_INTERACTIVE", "never").env("LC_ALL", "C");
    if std::env::var_os("GIT_SSH_COMMAND").is_none() { command.env("GIT_SSH_COMMAND", "ssh -oBatchMode=yes"); }
    let out = one_shot::run_blocking(command, Limits { time, keep: one_shot::ANSWER, stop: Some(stop) }).map_err(|e| format!("couldn't run git: {e}"))?;
    if out.success() { return Ok(()); }
    let text = out.stderr.text();
    let said: Vec<&str> = text.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with("To ") && !line.starts_with("hint:")).collect();
    Err(if said.is_empty() { "Git gave no answer in time.".into() } else { line(&said.join(" "), 300) })
}

async fn deliver(engine: &Engine, entry: &Entry, repo: &Path, job: &str, asked: bool, stop: &CancellationToken) -> End {
    match attempt(engine, entry, repo, job, asked, stop).await {
        Ok(end) => end,
        Err(_) if stop.is_cancelled() => End::Later("It was stopped before it was pushed.".into()),
        Err(why) => End::Later(why),
    }
}

async fn attempt(engine: &Engine, entry: &Entry, repo: &Path, job: &str, asked: bool, stop: &CancellationToken) -> Result<End, String> {
    let commit = entry.commit.as_deref().ok_or("It has no commit.")?;
    let needs = |why: &str| Ok(End::NeedsYou(why.to_owned()));
    if git(repo, &["remote", "get-url", "origin"]).is_err() { return needs("The project has no origin to push to."); }
    let (name, soon) = (main_of(repo), Duration::from_secs(120));
    let main = format!("refs/remotes/origin/{name}");
    let fetch = |stop: &CancellationToken| origin(repo, &["fetch", "--quiet", "--no-tags", "origin", &format!("+refs/heads/{name}:{main}")], soon, stop);
    fetch(stop).map_err(|why| format!("The origin could not be read: {why}"))?;
    if let Some(landed) = on_main(repo, commit) { return Ok(End::Landed { commit: landed, said: "It was there already.".into() }); }

    if !entry.may_edit && !asked { return needs("The AI that reported it may not change files, so it does not go by itself."); }
    if git(repo, &["show", "--no-patch", "--format=%P", commit])?.split_whitespace().count() != 1 { return needs("It is a merge or the first commit, not one fix by itself."); }
    // Git counts whole seconds. What the person had before is theirs to publish.
    let made: u64 = git(repo, &["show", "--no-patch", "--format=%ct", commit])?.parse().map_err(|_| "Its date cannot be read.")?;
    if made < entry.since / 1_000 { return needs("The commit is older than this conversation, so it is not a fix made here."); }

    let base = git(repo, &["rev-parse", "--verify", &main])?;
    let (copy, _) = night_copy::make(&engine.data, repo, job)?;
    git(repo, &["push", "--quiet", &crate::worktree::plain(&copy).to_string_lossy(), &format!("{base}:refs/consilium/main"), &format!("{commit}:refs/consilium/fix")])?;
    night_copy::back_to(&copy, &base)?;
    let expected = candidate::check_names(&candidate::checks_of(&engine.data, &copy));
    let scripts = |copy: &Path, files: &[String]| -> Vec<_> { files.iter().filter(|file| file.rsplit('/').next() == Some("package.json")).map(|file| std::fs::read_to_string(copy.join(file)).ok().and_then(|text| candidate::scripts(&text))).collect() };
    let files: Vec<String> = git(&copy, &["-c", "core.quotePath=false", "diff", "--name-only", "--no-renames", &format!("{commit}^"), commit])?.lines().map(str::to_owned).collect();
    let before = scripts(&copy, &files);
    // `--ff` keeps the commit as it is when main has not moved, and with it the person's own branch in step.
    if git(&copy, &["cherry-pick", "--ff", "--no-gpg-sign", commit]).is_err() {
        return needs(&format!("It does not fit on the newest {name}: it builds on other work that is not there yet, or the same lines have changed."));
    }
    let tip = git(&copy, &["rev-parse", "HEAD"])?;
    for file in &files { if let Err(why) = candidate::plain_name(file) { return needs(&why); } }
    if scripts(&copy, &files) != before { return needs("It changes the scripts of a package.json, which decide what is run."); }
    let patch = git(&copy, &["diff", "--no-ext-diff", "--no-textconv", "--no-color", &base, &tip])?;
    if crate::redact::scrub(&patch) != patch { return needs("It holds something that looks like a secret."); }

    let checks = candidate::checks_of(&engine.data, &copy);
    if candidate::check_names(&checks) != expected { return needs("It changes which checks the project has."); }
    let said = match work_check::run(&checks, &copy, &engine.data.join("run"), std::env::consts::OS, stop, Some(&base), |_| {}).await? {
        Verdict::Failed { check, evidence } => return needs(&format!("`{check}` fails on the newest {name} with it: {}", crate::redact::scrub(&evidence))),
        // A test that ran out of time or could not start is no pass. One that failed on main already
        // says nothing about the fix.
        Verdict::Passed { skipped, .. } if !asked && skipped.iter().any(|not| !not.contains(work_check::ALREADY_FAILING) && expected.iter().any(|check| not.starts_with(&format!("`{check}` ")))) => {
            return needs(&format!("Not every check could run: {}.", skipped.join(", ")));
        }
        Verdict::Passed { ran, skipped, .. } if ran.iter().any(|check| expected.contains(check)) => {
            format!("Checked first: {}{}.", ran.join(", "), if skipped.is_empty() { String::new() } else { format!("; not counted: {}", skipped.join(", ")) })
        }
        // Nothing of the project's own spoke for it. That is for the person to decide.
        _ if asked => "No check of the project could run; you pushed it yourself.".to_owned(),
        _ => return needs("No check of the project could run, so nothing shows that it works."),
    };
    if stop.is_cancelled() { return Err("stopped".into()); }

    let pushed = format!("refs/consilium/pushed/{}", entry.id);
    git(&copy, &["reset", "--quiet", "--hard", &tip])?;
    git(repo, &["fetch", "--quiet", "--no-tags", "--no-write-fetch-head", &crate::worktree::plain(&copy).to_string_lossy(), &format!("+{tip}:{pushed}")])?;
    let sent = origin(repo, &["push", "origin", &format!("{tip}:refs/heads/{name}")], Duration::from_secs(600), stop);
    let _ = git(repo, &["update-ref", "-d", &pushed]);
    let Err(why) = sent else { return Ok(End::Landed { commit: tip, said }) };
    // Ask what became of it: the answer may have been lost, or somebody else was first.
    fetch(&CancellationToken::new()).map_err(|_| format!("The push did not go through: {why}"))?;
    if git(repo, &["merge-base", "--is-ancestor", &tip, &main]).is_ok() { return Ok(End::Landed { commit: tip, said }); }
    if git(repo, &["rev-parse", "--verify", &main])? != base || stop.is_cancelled() { return Err(format!("{name} moved on while it was checked. It is tried again.")); }
    needs(&format!("The origin did not take it: {why}"))
}

// ---- The panel and the terminal ----

#[derive(Debug, Serialize)]
pub struct View {
    /// What is not settled first, then the newest.
    pub entries: Vec<Entry>,
    pub running: Option<String>,
}

pub fn view(data: &Path) -> View {
    let mut entries = FILE.read(data).entries;
    entries.sort_by_key(|entry| (entry.state.over(), std::cmp::Reverse(entry.found)));
    View { entries, running: ACTIVE.lock().unwrap_or_else(|e| e.into_inner()).clone() }
}

/// The list for `consilium fixes`.
pub fn listed(data: &Path) -> String {
    let entries = view(data).entries;
    if entries.is_empty() { return "Nothing is on the Bugs/Fixes found list.\n".into(); }
    entries.iter().map(|entry| {
        let state = match entry.state { State::Open => "open", State::Waiting => "waiting", State::NeedsYou => "needs you", State::OnMain => "on main", State::Dismissed => "dismissed" };
        let commit = entry.landed.as_deref().or(entry.commit.as_deref()).map(short).unwrap_or("-");
        format!("{}  {state:<9}  {commit:<9}  {}{}\n", entry.id, entry.title, if entry.said.is_empty() { String::new() } else { format!("\n    {}", entry.said) })
    }).collect()
}

fn find(data: &Path, id: &str) -> Result<Entry, String> {
    FILE.read(data).entries.into_iter().find(|entry| entry.id == id).ok_or_else(|| "It is no longer on the list.".into())
}

#[tauri::command]
pub async fn fixes_found_view(state: tauri::State<'_, crate::AppState>) -> Result<View, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || Ok(view(&engine.data))).await
}

/// The person's own yes for one fix. The same is checked as when it goes by itself.
#[tauri::command]
pub async fn fixes_found_push(state: tauri::State<'_, crate::AppState>, id: String) -> Result<(), String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || push_now(&engine, &id)).await
}

fn push_now(engine: &Arc<Engine>, id: &str) -> Result<(), String> {
    if !crate::features::is_on(&engine.data, SWITCH) { return Err("The Bugs/Fixes found list is switched off.".into()); }
    let entry = find(&engine.data, id)?;
    if entry.commit.is_none() || entry.state.over() { return Err("There is nothing to push.".into()); }
    if view(&engine.data).running.is_some() { return Err("Another fix is on its way. Wait until it is done.".into()); }
    let entry = find_it(engine, &entry).ok_or_else(|| find(&engine.data, id).map_or_else(|why| why, |entry| entry.said))?;
    let owner = engine.clone();
    engine.background(async move { let _ = tokio::task::spawn_blocking(move || take_to_main(&owner, &entry, true)).await; });
    Ok(())
}

/// Takes an entry off the open ones, or puts it back.
#[tauri::command]
pub async fn fixes_found_dismiss(state: tauri::State<'_, crate::AppState>, id: String, dismissed: bool) -> Result<(), String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || dismiss(&engine, &id, dismissed)).await
}

fn dismiss(engine: &Engine, id: &str, dismissed: bool) -> Result<(), String> {
    if view(&engine.data).running.as_deref() == Some(id) { return Err("It is on its way to main. Wait until that is done.".into()); }
    if find(&engine.data, id)?.state == State::OnMain { return Err("It is on main already.".into()); }
    // Its commit stays held, so that putting it back finds it again.
    edit(engine, id, |entry| {
        entry.state = if dismissed { State::Dismissed } else if entry.commit.is_some() { State::Waiting } else { State::Open };
        entry.next = 0;
        entry.said.clear();
    }).map(|_| ()).ok_or_else(|| "It could not be saved.".into())
}

#[cfg(test)]
#[path = "fixes_found_tests.rs"]
mod tests;
