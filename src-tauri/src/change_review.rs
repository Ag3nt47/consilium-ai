//! Reviews every new change in the person's projects against rules written as data.
//!
//! While the switch is on, one look every half minute reads what is new in the Git projects of the
//! recent conversations: each new commit, and the work that is not committed once it has stopped
//! changing. `project_rules` says what is found. It is only reading: nothing in the project
//! changes, no command of the project runs, nothing leaves this computer and no model is asked.
//! A warning or worse is said once in the project's newest conversation, where the AIs read it too.
//!
//! What was committed before the first look is taken as known. A person can also ask for a review
//! of the open work or of the whole project at any time; that works with the switch off.

use crate::engine::Engine;
use crate::one_shot::{self, End, Keep, Limits};
use crate::project_rules::{self, File, Finding, Severity};
use crate::review_readers::Reading;
use crate::store::now_ms;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const SWITCH: &str = "change_review";
pub const CHANGED: &str = "change_review/changed";
const FILE: &str = "change-reviews.json";
/// Reviews that are kept, newest last.
const KEPT: usize = 80;
/// Commits of one project that are read in one look. A pull of more is reviewed from its end.
const COMMITS: usize = 10;
const PROJECTS: usize = 8;
/// Conversations nobody used for this long are not looked at.
const RECENT: u64 = 3 * 24 * 60 * 60 * 1000;
const DIFF: usize = 8 * 1024 * 1024;
const GIT_TIME: Duration = Duration::from_secs(30);
/// A new file larger than this is data.
const NEW_FILE: u64 = 400_000;
const NEW_FILES: usize = 300;
const WHOLE: u64 = 60 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    Commit,
    /// The work that is not committed.
    Open,
    /// Every file of the project as it is.
    Whole,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Review {
    pub id: String,
    pub project: String,
    pub name: String,
    pub what: What,
    /// The commit it is about, or the one that open work began from.
    pub commit: String,
    pub title: String,
    pub ts: u64,
    pub files: usize,
    pub added: usize,
    pub removed: usize,
    /// How many rules looked at it.
    pub rules: usize,
    pub findings: Vec<Finding>,
    /// What could not be read, in plain words. A review with an entry here is not complete.
    #[serde(default)]
    pub problems: Vec<String>,
    #[serde(default)]
    pub reading: Option<Reading>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    /// Project, then branch, then the commit it was reviewed up to.
    seen: BTreeMap<String, BTreeMap<String, String>>,
    reviews: Vec<Review>,
    /// When two AIs were last asked by themselves, for the limit of a day.
    asked: Vec<u64>,
}

static WRITE: Mutex<()> = Mutex::new(());

fn edit<T>(data: &Path, change: impl FnOnce(&mut Saved) -> T) -> Result<T, String> {
    let _one = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let path = data.join(FILE);
    let mut all: Saved = crate::saved::read_to_change(&path)?;
    let out = change(&mut all);
    let extra = all.reviews.len().saturating_sub(KEPT);
    all.reviews.drain(..extra);
    let bytes = serde_json::to_vec(&all).map_err(|e| e.to_string())?;
    crate::store::write_atomic(&path, &bytes).map_err(|e| format!("The review could not be saved: {e}"))?;
    Ok(out)
}

pub fn reviews(data: &Path) -> Vec<Review> {
    crate::saved::read_to_show::<Saved>(&data.join(FILE)).reviews
}

pub fn review(data: &Path, id: &str) -> Option<Review> {
    reviews(data).into_iter().find(|review| review.id == id)
}

/// Keeps what the two readers said with the review it is about.
pub fn set_reading(data: &Path, id: &str, reading: Reading) -> Result<(), String> {
    edit(data, |all| all.reviews.iter_mut().find(|review| review.id == id).map(|review| review.reading = Some(reading)))?
        .ok_or_else(|| "That review is no longer kept.".into())
}

/// Whether two AIs may be asked once more without a click, and if so counts it. The count is kept
/// apart from the reviews, which can be cleared.
pub fn may_ask(data: &Path, most: usize) -> bool {
    edit(data, |all| {
        all.asked.retain(|at| now_ms().saturating_sub(*at) < 24 * 60 * 60 * 1000);
        let may = all.asked.len() < most;
        if may { all.asked.push(now_ms()); }
        may
    }).unwrap_or(false)
}

/// Reads something from a repository. None of its hooks or helpers run.
pub fn git(repo: &Path, args: &[&str]) -> Result<String, String> {
    let mut command = std::process::Command::new("git");
    command.arg("-C").arg(repo)
        .args(["--literal-pathspecs", "-c", "core.quotePath=false", "-c", "core.hooksPath=/dev/null", "-c", "core.fsmonitor=false", "-c", "log.showSignature=false"]).args(args)
        .env("GIT_TERMINAL_PROMPT", "0").env("GIT_OPTIONAL_LOCKS", "0").env("LC_ALL", "C").env_remove("GIT_DIR").env_remove("GIT_INDEX_FILE").env_remove("GIT_WORK_TREE");
    let done = one_shot::run_blocking(command, Limits { time: GIT_TIME, keep: Keep::Whole(DIFF), stop: None }).map_err(|e| format!("Git could not be run: {e}"))?;
    match done.end {
        End::Exited(status) if status.success() => Ok(done.stdout.text()),
        End::Exited(_) => Err(done.stderr.text().lines().next().unwrap_or("Git gave no reason").trim().chars().take(200).collect()),
        End::TooMuch => Err(format!("it is larger than {} MB", DIFF / 1024 / 1024)),
        End::OutOfTime | End::Stopped => Err("Git took too long".into()),
    }
}

const PLAIN: [&str; 6] = ["--no-ext-diff", "--no-textconv", "--no-color", "--no-renames", "--unified=0", "--src-prefix=a/"];

/// A merge as what it brought into the branch. Otherwise Git shows it in a form of its own, or not at all.
const FIRST_PARENT: [&str; 2] = ["-m", "--first-parent"];

fn diff_args<'a>(command: &'a str, rest: &[&'a str]) -> Vec<&'a str> {
    [&[command][..], &PLAIN, &["--dst-prefix=b/"], rest].concat()
}

/// The files of a unified diff. Lines keep their text exactly; a path in quotes loses them.
pub fn parse_diff(diff: &str) -> Vec<File> {
    let name = |raw: &str, prefix: &str| {
        let raw = raw.trim_end_matches(['\r', '\t']).trim_matches('"');
        raw.strip_prefix(prefix).unwrap_or(raw).to_string()
    };
    let mut files: Vec<File> = Vec::new();
    // What a hunk still has to say, so that a changed line that looks like a header is not one.
    let (mut old_left, mut new_left, mut at) = (0usize, 0usize, 0usize);
    let mut old_name = String::new();
    for line in diff.lines() {
        if old_left > 0 || new_left > 0 {
            let Some(file) = files.last_mut() else { break };
            if let Some(text) = line.strip_prefix('+') {
                file.added.push((at, text.to_string()));
                at += 1;
                new_left = new_left.saturating_sub(1);
            } else if let Some(text) = line.strip_prefix('-') {
                file.removed.push(text.to_string());
                old_left = old_left.saturating_sub(1);
            } else if line.starts_with(' ') || line.is_empty() {
                at += 1;
                old_left = old_left.saturating_sub(1);
                new_left = new_left.saturating_sub(1);
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("diff --git ") {
            // Named here for a file without text (a picture, a mode): its real name may follow.
            let half = rest.split_once(" b/").or_else(|| rest.split_once(" \"b/")).map_or(rest, |(_, new)| new);
            files.push(File { path: half.trim_matches('"').to_string(), ..Default::default() });
        } else if let Some(raw) = line.strip_prefix("--- ") {
            old_name = name(raw, "a/");
        } else if let (Some(raw), Some(file)) = (line.strip_prefix("+++ "), files.last_mut()) {
            let new = name(raw, "b/");
            file.gone = new == "/dev/null";
            file.path = if file.gone { old_name.clone() } else { new };
        } else if let Some(hunk) = line.strip_prefix("@@ ") {
            let count = |part: Option<&str>| {
                let (start, count) = part?.get(1..)?.split_once(',').unwrap_or((part?.get(1..)?, "1"));
                Some((start.parse::<usize>().ok()?, count.parse::<usize>().ok()?))
            };
            let mut parts = hunk.split(' ');
            let (old, new) = (count(parts.next()).unwrap_or((0, 0)), count(parts.next()).unwrap_or((0, 0)));
            (old_left, new_left, at) = (old.1, new.1, new.0);
        }
    }
    files
}

/// A text file as one whose every line is new. None for data, a link and what is not there.
fn as_new(repo: &Path, path: &str) -> Option<File> {
    let full = repo.join(path);
    let meta = std::fs::symlink_metadata(&full).ok().filter(|meta| meta.is_file() && meta.len() <= NEW_FILE)?;
    let bytes = std::fs::read(&full).ok()?;
    if meta.len() > 0 && bytes.contains(&0) {
        return Some(File { path: path.into(), ..Default::default() });
    }
    let text = String::from_utf8_lossy(&bytes);
    Some(File { path: path.into(), added: text.lines().enumerate().map(|(at, line)| (at + 1, line.to_string())).collect(), ..Default::default() })
}

/// The work that is not committed: what differs from the last commit, and files Git does not know.
fn open_work(repo: &Path) -> Result<(Vec<File>, Vec<String>), String> {
    let mut files = parse_diff(&git(repo, &diff_args("diff", &["HEAD", "--"]))?);
    let new = git(repo, &["ls-files", "--others", "--exclude-standard", "-z"])?;
    let new: Vec<&str> = new.split('\0').filter(|path| !path.is_empty()).collect();
    let mut problems = Vec::new();
    if new.len() > NEW_FILES {
        problems.push(format!("Only {NEW_FILES} of {} new files were read.", new.len()));
    }
    for path in new.iter().take(NEW_FILES) {
        match as_new(repo, path) {
            Some(file) => files.push(file),
            None => problems.push(format!("{path} was not read: it is a link or too large.")),
        }
    }
    problems.truncate(12);
    Ok((files, problems))
}

fn everything(repo: &Path) -> Result<(Vec<File>, Vec<String>), String> {
    let listed = git(repo, &["ls-files", "--cached", "--others", "--exclude-standard", "-z"])?;
    let (mut files, mut left_out, mut size) = (Vec::new(), 0usize, 0u64);
    for path in listed.split('\0').filter(|path| !path.is_empty()) {
        if size > WHOLE { left_out += 1; continue; }
        match as_new(repo, path) {
            Some(file) => { size += file.added.iter().map(|(_, line)| line.len() as u64).sum::<u64>(); files.push(file); }
            None if repo.join(path).exists() => left_out += 1,
            None => {}
        }
    }
    Ok((files, if left_out > 0 { vec![format!("{left_out} files were not read: they are links or too large.")] } else { vec![] }))
}

fn name_of(repo: &Path) -> String {
    repo.file_name().map_or_else(|| repo.display().to_string(), |name| name.to_string_lossy().into_owned())
}

fn finished(data: &Path, repo: &Path, what: What, commit: String, title: String, read: Result<(Vec<File>, Vec<String>), String>) -> Review {
    let rules = project_rules::load(data, repo);
    let (files, mut problems) = read.unwrap_or_else(|why| (vec![], vec![format!("The change could not be read: {why}.")]));
    problems.extend(rules.problems.iter().cloned());
    let findings = if what == What::Whole { rules.apply_to_all(&files) } else { rules.apply(&files) };
    Review {
        id: uuid::Uuid::new_v4().simple().to_string()[..12].to_string(),
        project: repo.to_string_lossy().into_owned(), name: name_of(repo), what, commit,
        title: crate::redact::scrub(&title).chars().take(160).collect(),
        ts: now_ms(), files: files.len(), added: files.iter().map(|file| file.added.len()).sum(), removed: files.iter().map(|file| file.removed.len()).sum(),
        rules: rules.count(), findings, problems, reading: None,
    }
}

fn head(repo: &Path) -> Result<String, String> {
    git(repo, &["rev-parse", "--verify", "HEAD"]).map(|head| head.trim().to_string()).map_err(|_| "This project has no commit yet.".into())
}

fn review_commit(data: &Path, repo: &Path, commit: &str) -> Review {
    let title = git(repo, &["show", "--no-patch", "--format=%s", commit]).unwrap_or_default();
    let read = git(repo, &diff_args("show", &[&FIRST_PARENT[..], &["--format=", commit, "--"]].concat())).map(|diff| (parse_diff(&diff), vec![]));
    finished(data, repo, What::Commit, commit.into(), title.trim().into(), read)
}

fn review_open(data: &Path, repo: &Path) -> Result<Review, String> {
    let head = head(repo)?;
    Ok(finished(data, repo, What::Open, head, "Work that is not committed".into(), open_work(repo)))
}

/// What the rules say about everything between two commits. Used before work of the AIs is handed over.
pub fn between(data: &Path, repo: &Path, from: &str, to: &str) -> Result<Vec<Finding>, String> {
    let files = parse_diff(&git(repo, &diff_args("diff", &[from, to, "--"]))?);
    Ok(project_rules::load(data, repo).apply(&files))
}

/// A review of the whole project as its files are now, for the evidence pack. It is not kept.
pub fn whole(data: &Path, repo: &Path) -> Result<Review, String> {
    let head = head(repo)?;
    Ok(finished(data, repo, What::Whole, head, "The whole project".into(), everything(repo)))
}

/// A patch without the files that usually hold secrets, and how many were left out.
fn without_private(patch: &str) -> (String, usize) {
    let mut left_out = 0;
    // In a hunk every line begins with a sign, so this begins a file wherever it stands.
    let kept = format!("\n{patch}").split("\ndiff --git ").enumerate().filter(|(at, part)| {
        let private = *at > 0 && parse_diff(&format!("diff --git {part}")).first().is_some_and(|file| project_rules::private(&file.path));
        left_out += usize::from(private);
        !private
    }).map(|(_, part)| part.to_string()).collect::<Vec<_>>().join("\ndiff --git ");
    (kept.trim_start_matches('\n').to_string(), left_out)
}

/// The change a review is about, as the text of a patch for other eyes: without files that usually
/// hold secrets, which it says.
pub fn patch(review: &Review) -> Result<String, String> {
    let repo = Path::new(&review.project);
    let told = |(text, left_out): (String, usize)| if left_out > 0 && !text.trim().is_empty() { format!("(Not shown: {left_out} changed files that usually hold secrets.)\n{text}") } else { text };
    let args = ["--no-ext-diff", "--no-textconv", "--no-color", "--unified=6"];
    match review.what {
        What::Commit => git(repo, &[&["show", "--format="][..], &FIRST_PARENT, &args, &[&review.commit, "--"]].concat()).map(|text| told(without_private(&text))),
        What::Open => {
            let (mut text, mut left_out) = without_private(&git(repo, &[&["diff"][..], &args, &["HEAD", "--"]].concat())?);
            let new = git(repo, &["ls-files", "--others", "--exclude-standard", "-z"])?;
            for path in new.split('\0').filter(|path| !path.is_empty()).take(NEW_FILES) {
                if project_rules::private(path) { left_out += 1; continue; }
                let Some(file) = as_new(repo, path) else { continue };
                text.push_str(&format!("\n--- /dev/null\n+++ b/{}\n", file.path));
                for (_, line) in &file.added { text.push('+'); text.push_str(line); text.push('\n'); }
            }
            Ok(told((text, left_out)))
        }
        What::Whole => Err("A whole project is too much to read at once. Choose a commit or the open work.".into()),
    }
}

/// The repositories of a conversation's project.
pub fn projects_of(engine: &Engine, conversation: &str) -> Result<Vec<PathBuf>, String> {
    let workspace = engine.store.meta(conversation)?.workspace.ok_or("This conversation has no project folder. Choose one above the message box first.")?;
    let repos = crate::worktree::repos(Path::new(&workspace));
    if repos.is_empty() { Err("This project folder is not a Git project, so there are no changes to compare.".into()) } else { Ok(repos) }
}

/// The projects of recent conversations, each with the conversation a note about it belongs in.
fn recent(engine: &Engine, now: u64) -> Vec<(PathBuf, String)> {
    let mut found: Vec<(PathBuf, String)> = Vec::new();
    // Newest first, so the first conversation of a project is the one in use.
    let mut metas = engine.store.list();
    metas.sort_by_key(|meta| std::cmp::Reverse(meta.updated));
    for meta in metas.into_iter().take_while(|meta| now.saturating_sub(meta.updated) < RECENT) {
        let Some(workspace) = meta.workspace else { continue };
        // Copies that Consilium's own jobs work in are checked by those jobs.
        if Path::new(&workspace).starts_with(&engine.data) || crate::peer_sync::is_mirror(&meta.id) || engine.held(&meta.id) { continue; }
        for repo in crate::worktree::repos(Path::new(&workspace)) {
            if found.len() < PROJECTS && !found.iter().any(|(known, _)| *known == repo) {
                found.push((repo, meta.id.clone()));
            }
        }
    }
    found
}

/// By data folder and project.
type OpenWork = HashMap<(PathBuf, PathBuf), (u64, bool)>;

/// What the last look saw of the open work: its hash, and whether it was reviewed as it is.
static OPEN: Mutex<Option<OpenWork>> = Mutex::new(None);

fn hash_of(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// One look at every recent project (see `background`).
pub fn step(engine: &Arc<Engine>, first: bool) {
    for (repo, conversation) in recent(engine, now_ms()) {
        if let Err(why) = look(engine, &repo, &conversation, first) {
            eprintln!("change review: {}: {why}", name_of(&repo));
        }
    }
}

fn look(engine: &Arc<Engine>, repo: &Path, conversation: &str, first: bool) -> Result<(), String> {
    let Ok(now) = head(repo) else { return Ok(()) };
    let (key, branch) = (repo.to_string_lossy().into_owned(), git(repo, &["symbolic-ref", "--short", "--quiet", "HEAD"]).map(|name| name.trim().to_string()).unwrap_or_default());
    let seen = crate::saved::read_to_change::<Saved>(&engine.data.join(FILE))?.seen.remove(&key).unwrap_or_default();
    let mut fresh = Vec::new();
    // Said while it was open work, a finding is not said again when it is committed.
    let open_before: Vec<Finding> = reviews(&engine.data).into_iter().filter(|review| review.project == key && review.what == What::Open).flat_map(|review| review.findings).collect();
    let same = |a: &Finding, b: &Finding| (&a.rule, &a.path, &a.excerpt) == (&b.rule, &b.path, &b.excerpt);
    if seen.get(&branch) != Some(&now) {
        // A branch met for the first time was begun from one that is known, or it is old.
        let from = seen.get(&branch).filter(|from| git(repo, &["cat-file", "-e", &format!("{from}^{{commit}}")]).is_ok()).cloned()
            .or_else(|| seen.values().find(|head| git(repo, &["merge-base", "--is-ancestor", head, &now]).is_ok()).cloned());
        if let Some(from) = from {
            let known: HashSet<String> = reviews(&engine.data).into_iter().filter(|review| review.project == key).map(|review| review.commit).collect();
            let commits = git(repo, &["rev-list", "--no-merges", &format!("--max-count={COMMITS}"), &format!("{from}..{now}")])?;
            let mut commits: Vec<&str> = commits.lines().filter(|commit| !known.contains(*commit)).collect();
            commits.reverse();
            fresh.extend(commits.into_iter().map(|commit| review_commit(&engine.data, repo, commit)));
            let all: usize = git(repo, &["rev-list", "--no-merges", "--count", &format!("{from}..{now}")])?.trim().parse().unwrap_or(0);
            if let Some(oldest) = fresh.first_mut().filter(|_| all > COMMITS) {
                oldest.problems.push(format!("{all} commits came at once. The {} before this one were not reviewed; review the whole project to see what they left.", all - COMMITS));
            }
        }
        let (kept, branch, now) = (fresh.clone(), branch.clone(), now.clone());
        edit(&engine.data, |all| {
            all.seen.entry(key.clone()).or_default().insert(branch, now);
            all.reviews.extend(kept);
        })?;
    }
    let committed = fresh.len();
    if let Some(open) = settled(engine, repo, first)? {
        edit(&engine.data, |all| {
            all.reviews.retain(|review| !(review.project == key && review.what == What::Open));
            // No open work is nothing to list.
            if open.files > 0 { all.reviews.push(open.clone()); }
        })?;
        fresh.push(open);
    }
    if fresh.is_empty() { return Ok(()); }
    engine.ui.signal(CHANGED, &serde_json::json!({ "project": key }));
    if first { return Ok(()); }
    // Said once: a finding that was there at the last review of the open work is known.
    let new: Vec<Review> = fresh.iter().cloned().map(|mut review| { review.findings.retain(|finding| !open_before.iter().any(|old| same(old, finding))); review }).collect();
    if let Some(text) = note(&new) {
        engine.note(conversation, &text)?;
    }
    if crate::features::is_on(&engine.data, crate::review_readers::SWITCH) {
        for review in &fresh[..committed] {
            crate::review_readers::begin_by_itself(engine, review, conversation);
        }
    }
    Ok(())
}

/// A review of the open work, once it is the same at two looks: a file that is being written is
/// not worth a word yet.
fn settled(engine: &Arc<Engine>, repo: &Path, first: bool) -> Result<Option<Review>, String> {
    let state = format!("{}\0{}\0{:?}", git(repo, &["status", "--porcelain", "-z", "--untracked-files=all"])?, git(repo, &diff_args("diff", &["HEAD", "--"])).unwrap_or_default(), new_stamps(repo));
    let hash = hash_of(&state);
    let key = (engine.data.clone(), repo.to_path_buf());
    let ready = {
        let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
        let known = open.get_or_insert_default().entry(key).or_insert((hash, first));
        if known.0 != hash { *known = (hash, false); false } else { !std::mem::replace(&mut known.1, true) }
    };
    if ready { review_open(&engine.data, repo).map(Some) } else { Ok(None) }
}

/// Size and time of the files Git does not know, whose text is in no diff.
fn new_stamps(repo: &Path) -> Vec<(u64, Option<std::time::SystemTime>)> {
    git(repo, &["ls-files", "--others", "--exclude-standard", "-z"]).unwrap_or_default().split('\0').filter(|path| !path.is_empty()).take(NEW_FILES)
        .filter_map(|path| std::fs::symlink_metadata(repo.join(path)).ok()).map(|meta| (meta.len(), meta.modified().ok())).collect()
}

/// What is said in the chat about new reviews; None when nothing in them needs a word.
fn note(fresh: &[Review]) -> Option<String> {
    let bad: Vec<(&Review, &Finding)> = fresh.iter().flat_map(|review| review.findings.iter().map(move |finding| (review, finding))).filter(|(_, finding)| finding.severity >= Severity::Warning).collect();
    let (first, _) = bad.first()?;
    let where_from = if fresh.len() > 1 { format!("the new work in {}", first.name) } else if first.what == What::Open { format!("the open work in {}", first.name) } else { format!("commit {} in {}", short(&first.commit), first.name) };
    let mut text = format!("Change review found {} in {where_from}:", if bad.len() == 1 { "1 thing".to_string() } else { format!("{} things", bad.len()) });
    for (review, finding) in bad.iter().take(4) {
        let place = if finding.line > 0 { format!("{}:{}", finding.path, finding.line) } else { finding.path.clone() };
        let commit = if review.what == What::Commit && fresh.len() > 1 { format!(" ({})", short(&review.commit)) } else { String::new() };
        text.push_str(&format!("\n- {}{} at `{}`{commit}. {}", if finding.severity == Severity::Serious { "Serious: " } else { "" }, finding.title, place.replace('`', "'"), finding.why));
    }
    if bad.len() > 4 { text.push_str(&format!("\n- and {} more in Change review.", bad.len() - 4)); }
    Some(text)
}

fn short(commit: &str) -> &str {
    commit.get(..8).unwrap_or(commit)
}

#[derive(Serialize)]
pub struct RuleRow {
    #[serde(flatten)]
    rule: project_rules::Rule,
    origin: project_rules::Origin,
    on: bool,
}

#[derive(Serialize)]
pub struct View {
    /// The projects of the open conversation. Empty with `why_none`.
    projects: Vec<String>,
    why_none: Option<String>,
    /// Newest first, of every project.
    reviews: Vec<Review>,
    rules: Vec<RuleRow>,
    problems: Vec<String>,
    /// The person's own rules, as the text they edit.
    own_rules: String,
    /// The reviews two AIs are reading at this moment.
    reading: Vec<String>,
}

fn view(engine: &Engine, conversation: Option<&str>) -> View {
    let (projects, why_none) = match conversation.ok_or_else(|| "Open a conversation first.".to_string()).and_then(|id| projects_of(engine, id)) {
        Ok(projects) => (projects, None),
        Err(why) => (vec![], Some(why)),
    };
    // Without a project, only the built-in rules and the person's own.
    let rules = project_rules::load(&engine.data, projects.first().map_or(Path::new(""), PathBuf::as_path));
    let own = project_rules::own(&engine.data).unwrap_or_default();
    let mut reviews = reviews(&engine.data);
    reviews.reverse();
    View {
        projects: projects.iter().map(|path| path.to_string_lossy().into_owned()).collect(), why_none, reviews,
        rules: rules.origins.iter().map(|(rule, origin)| RuleRow { rule: rule.clone(), origin: *origin, on: *origin == project_rules::Origin::Project || !rules.off.contains(&rule.id) }).collect(),
        problems: rules.problems,
        own_rules: serde_json::to_string_pretty(&project_rules::RuleSet { version: 1, name: "My rules".into(), rules: own.rules }).unwrap_or_default(),
        reading: crate::review_readers::running(),
    }
}

/// Reviews the open work or the whole project of a conversation now, because the person asked.
fn review_now(engine: &Engine, conversation: &str, what: What) -> Result<Vec<Review>, String> {
    let mut made = Vec::new();
    for repo in projects_of(engine, conversation)? {
        let review = match what {
            What::Open => review_open(&engine.data, &repo)?,
            What::Whole => whole(&engine.data, &repo)?,
            What::Commit => { let head = head(&repo)?; review_commit(&engine.data, &repo, &head) }
        };
        made.push(review);
    }
    let kept = made.clone();
    edit(&engine.data, |all| {
        // The newest answer to the same question takes the place of the older one.
        all.reviews.retain(|old| !kept.iter().any(|new| new.project == old.project && new.what == old.what && (new.what != What::Commit || new.commit == old.commit)));
        all.reviews.extend(kept);
    })?;
    engine.ui.signal(CHANGED, &serde_json::json!({}));
    Ok(made)
}

#[tauri::command]
pub async fn change_review_view(state: tauri::State<'_, crate::AppState>, conversation: Option<String>) -> Result<View, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || Ok(view(&engine, conversation.as_deref()))).await
}

#[tauri::command]
pub async fn change_review_now(state: tauri::State<'_, crate::AppState>, conversation: String, what: What) -> Result<Vec<Review>, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || review_now(&engine, &conversation, what)).await
}

#[tauri::command]
pub async fn change_review_rule(state: tauri::State<'_, crate::AppState>, id: String, on: bool) -> Result<(), String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        project_rules::switch(&engine.data, id, on)?;
        engine.ui.signal(CHANGED, &serde_json::json!({}));
        Ok(())
    }).await
}

/// Replaces the person's own rules with `text`, which has the form of a project's rules file.
#[tauri::command]
pub async fn change_review_own_rules(state: tauri::State<'_, crate::AppState>, text: String) -> Result<(), String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        project_rules::replace_own(&engine.data, project_rules::parse(&text)?.rules)?;
        engine.ui.signal(CHANGED, &serde_json::json!({}));
        Ok(())
    }).await
}

/// Forgets every review. What was already looked at stays known, so nothing old comes back.
#[tauri::command]
pub async fn change_review_clear(state: tauri::State<'_, crate::AppState>) -> Result<(), String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        edit(&engine.data, |all| all.reviews.clear())?;
        engine.ui.signal(CHANGED, &serde_json::json!({}));
        Ok(())
    }).await
}

#[cfg(test)]
#[path = "change_review_tests.rs"]
pub(crate) mod tests;
