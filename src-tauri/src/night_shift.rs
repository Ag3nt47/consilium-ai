//! The night shift: a list of jobs the council works through while the person is away, and the
//! loop by which a project (Consilium's own included) improves itself.
//!
//! One job at a time. It comes from the person's list, or, where they allow it, from the
//! project's own to-do list (`night_list`). Each is a mission (`mission`) in a conversation and a
//! copy of the project of its own (`night_copy`), so it ends only with proofs and passing checks.
//! Then an AI that did not claim it reviews it. What passes comes back as a branch for the person
//! to merge; what fails is tried once more with what went wrong in hand, and then set aside where
//! it can be seen. What was learned goes into every later job.
//!
//! What it never does: push, publish, touch the person's open files (unless they chose "merge",
//! and then only what was checked on exactly that commit), or go on after Stop. Commands that
//! could do lasting damage, install or publish wait for the person here whoever wrote them.
//!
//! Everything is saved as it happens in `night-shift.json`, and each step (`night_step`) looks at
//! what is there and does the next thing, so a restart in the middle of anything just goes on.

use crate::engine::Engine;
use crate::store::{now_ms, Event};
use crate::{agents, approvals, auto_run, held, mission, night_copy, night_list, saved, store};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const FILE: &str = "night-shift.json";
const LESSONS: &str = "night-lessons.jsonl";
const MINUTE: u64 = 60_000;
/// How often the next thing is looked for.
const EVERY: Duration = Duration::from_secs(20);
/// Nothing said for this long in a job that is not finished: somebody is asked to go on.
const QUIET: u64 = 6 * MINUTE;
const NUDGES: u32 = 3;
/// Times one job is begun before it is set aside.
const TRIES: u32 = 2;
/// Jobs set aside in a row that end the shift: whatever is wrong is not in the job.
const BREAKER: u32 = 3;
/// The same files a third time: the AIs are undoing each other.
const SAME_FILES: usize = 3;
const MAX_WAITING: usize = 50;
/// Jobs at work at the same time, at most: each has the whole council.
const ABREAST: u32 = 3;
/// Names of changed files that are kept for each job.
const NAMES: usize = 400;
const KEPT: usize = 60;
const LESSONS_GIVEN: usize = 8;
const LESSONS_SHOWN: usize = 40;
const TITLE: usize = 160;
const DETAIL: usize = 1_200;
const TITLE_START: &str = "Night shift: ";
const REVIEW: &str = "Night shift review";
const GOES_ON: &str = "The night shift goes on with this job. Look at what is already done here, then finish it.";
const NOBODY: &str = "No AI can work just now. The night shift goes on when one can.";

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Finish {
    /// Keep finished work as a branch for the person.
    #[default]
    Keep,
    /// Merge it into the branch the person has checked out, if everything passed and nothing moved.
    Merge,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// Start by itself each night.
    pub on: bool,
    /// Minutes after midnight, in the person's time.
    pub from: u32,
    pub until: u32,
    pub jobs: u32,
    pub tokens: u64,
    pub minutes: u32,
    /// Jobs at work at the same time.
    pub abreast: u32,
    /// Take the next open entry of the project's own to-do list when the person's list is empty.
    pub from_list: bool,
    /// With both lists empty, look for one improvement that can be measured.
    pub look: bool,
    pub finish: Finish,
    /// The person's yes to commands running unasked in the copies. Nothing starts without it.
    pub commands: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { on: false, from: 22 * 60, until: 7 * 60, jobs: 5, tokens: 2_000_000, minutes: 90, abreast: 1, from_list: false, look: false, finish: Finish::Keep, commands: false }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Waiting,
    Working,
    Reviewing,
    /// Something in it waits for the person.
    NeedsYou,
    /// Done and checked, on its branch.
    Ready,
    Merged,
    /// Given up on, for the reason in `why`.
    SetAside,
}

impl State {
    fn at_work(self) -> bool { matches!(self, Self::Working | Self::Reviewing) }
    fn over(self) -> bool { matches!(self, Self::Ready | Self::Merged | Self::SetAside) }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Source { You, List, Look }

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Review {
    pub by: String,
    pub passed: bool,
    pub said: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Job {
    pub id: String,
    pub title: String,
    pub detail: String,
    pub done_when: Vec<String>,
    pub project: String,
    pub source: Source,
    /// The list entry it came from.
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub list_file: Option<String>,
    pub state: State,
    pub added: u64,
    #[serde(default)]
    pub started: Option<u64>,
    #[serde(default)]
    pub ended: Option<u64>,
    #[serde(default)]
    pub tries: u32,
    #[serde(default)]
    pub nudges: u32,
    #[serde(default)]
    pub conversation: Option<String>,
    #[serde(default)]
    pub mission: Option<String>,
    #[serde(default)]
    pub copy: Option<String>,
    #[serde(default)]
    pub base: Option<String>,
    /// The finished work.
    #[serde(default)]
    pub commit: Option<String>,
    /// Messages after this one belong to the review.
    #[serde(default)]
    pub review_from: u64,
    #[serde(default)]
    pub reviewer: Option<String>,
    /// The AI that said it was done, whose own word is no review.
    #[serde(default)]
    pub by: Option<String>,
    /// The AIs that worked on it, in the order they began.
    #[serde(default)]
    pub who: Vec<String>,
    /// Since when no AI could work on it. That time does not count as the job's.
    #[serde(default)]
    pub idle_since: Option<u64>,
    #[serde(default)]
    pub review: Option<Review>,
    /// What went wrong, or what it waits for.
    #[serde(default)]
    pub why: Option<String>,
    #[serde(default)]
    pub files: usize,
    /// Which files its finished work changes.
    #[serde(default)]
    pub names: Vec<String>,
    #[serde(default)]
    pub checks: Option<String>,
    #[serde(default)]
    pub tokens: u64,
    /// What the files looked like each time they changed, to notice going in circles.
    #[serde(default)]
    pub seen: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Shift {
    pub started: u64,
    /// None for one the person started by hand, which its limits end.
    pub until: Option<u64>,
    pub ended: Option<u64>,
    /// Why it ended, in words.
    pub why: Option<String>,
    pub done: u32,
    pub set_aside: u32,
    /// Set aside since the last one that worked.
    pub in_a_row: u32,
    pub tokens: u64,
    /// Whether it already looked for an improvement of its own.
    #[serde(default)]
    pub looked: bool,
    /// Remaining daily tokens. Set only for a shift begun by idle maintenance.
    #[serde(default)]
    pub budget: Option<u64>,
    /// No job begins any more, and why: it ends with the one it is on.
    #[serde(default)]
    pub closing: Option<String>,
}

impl Shift {
    fn allowed(&self, limit: u64) -> u64 { self.budget.map_or(limit, |budget| budget.min(limit)) }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    settings: Settings,
    /// Where it was set up: the report goes there, and its folder is the project.
    home: Option<String>,
    project: Option<String>,
    /// The person's clock, in minutes ahead of UTC, as their window last said.
    clock: i32,
    jobs: Vec<Job>,
    shift: Option<Shift>,
}

impl Saved {
    fn running(&self) -> bool { self.shift.as_ref().is_some_and(|shift| shift.ended.is_none()) }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Lesson {
    pub at: u64,
    pub project: String,
    pub job: String,
    pub text: String,
}

#[derive(Debug, Serialize)]
pub struct View {
    pub settings: Settings,
    pub home: Option<String>,
    pub project: Option<String>,
    pub jobs: Vec<Job>,
    pub shift: Option<Shift>,
    pub running: bool,
    /// What the running shift waits for, if it is waiting.
    pub waiting_for: Option<String>,
    /// For a finished job, the others that change the same files.
    pub overlaps: std::collections::HashMap<String, Vec<Overlap>>,
    pub lessons: Vec<Lesson>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Overlap {
    pub title: String,
    pub files: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct Changes {
    pub patch: String,
    /// Whether there is more than was sent.
    pub cut: bool,
}

/// What `idle_maintenance` goes by.
pub struct Work {
    pub set_up: bool,
    pub running: bool,
    pub last: Option<Shift>,
    /// The job that would come first.
    pub next: Option<String>,
    pub tokens: u64,
    pub home: Option<String>,
    pub project: Option<String>,
    pub open: Vec<Job>,
}

/// Where jobs keep files that nobody has merged yet, for `file_claims`.
pub fn places(data: &Path) -> Vec<crate::file_claims::Place> {
    saved::read_json::<Saved>(&data.join(FILE)).ok().flatten().unwrap_or_default().jobs.into_iter().filter_map(|job| {
        let ready = job.state == State::Ready;
        if !ready && !job.state.at_work() && job.state != State::NeedsYou { return None; }
        Some(crate::file_claims::Place {
            conversation: job.conversation?, title: job.title, project: job.project.into(), shared: job.list_file,
            folder: job.copy.map(PathBuf::from)?, base: job.base, files: ready.then_some(job.names),
        })
    }).collect()
}

/// Every job that is written down, for `stale_files`. One that cannot be read is an error.
pub fn owners(data: &Path) -> Result<Vec<crate::stale_files::Owner>, String> {
    let path = data.join(FILE);
    let all = saved::read_json::<Saved>(&path).map_err(|fault| fault.of(&path))?.unwrap_or_default().jobs;
    Ok(all.into_iter().map(|one| crate::stale_files::Owner { job: one.id, title: one.title, merged: one.state == State::Merged, project: one.project.into() }).collect())
}

/// The project a job's conversation works on, which is not the folder of its copy.
pub fn project_of(data: &Path, conversation: &str) -> Option<String> {
    is_job(data, conversation).then(|| saved::read_json::<Saved>(&data.join(FILE)).ok().flatten())??.jobs.into_iter()
        .find(|job| job.conversation.as_deref() == Some(conversation)).map(|job| job.project)
}

static FILES: Mutex<()> = Mutex::new(());
static CACHE: crate::file_cache::FileCache<Option<std::collections::HashSet<String>>> = crate::file_cache::FileCache::new();

fn load(data: &Path) -> Result<Saved, String> {
    saved::read_to_change(&data.join(FILE))
}

fn edit<T>(data: &Path, change: impl FnOnce(&mut Saved) -> Result<T, String>) -> Result<T, String> {
    let _guard = FILES.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = load(data)?;
    let out = change(&mut all)?;
    // The oldest finished ones go; what is still open or unmerged stays however many there are.
    while all.jobs.len() > KEPT {
        let Some(at) = all.jobs.iter().position(|job| matches!(job.state, State::Merged | State::SetAside)) else { break };
        all.jobs.remove(at);
    }
    let path = data.join(FILE);
    store::write_atomic(&path, &serde_json::to_vec_pretty(&all).map_err(|e| e.to_string())?).map_err(|e| format!("the night shift could not be saved: {e}"))?;
    CACHE.forget(&path);
    Ok(out)
}

fn edit_job<T>(data: &Path, id: &str, change: impl FnOnce(&mut Job) -> T) -> Result<T, String> {
    edit(data, |all| all.jobs.iter_mut().find(|job| job.id == id).map(change).ok_or_else(|| "That job is no longer on the list.".into()))
}

/// Whether `conversation` belongs to a night-shift job. Commands are held to the stricter rule there.
/// While the list can't be read, any conversation might, so the stricter rule holds in all of them.
pub fn is_job(data: &Path, conversation: &str) -> bool {
    CACHE.get(&data.join(FILE), |path| {
        saved::read_json::<Saved>(path).map(|all| all.unwrap_or_default().jobs.into_iter().filter_map(|job| job.conversation).collect()).ok()
    }).is_none_or(|jobs| jobs.contains(conversation))
}

fn short(text: &str, most: usize) -> String {
    // Masked before it is cut: half a key is no longer recognised as one.
    let line = crate::redact::scrub(text).split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= most { line } else { format!("{}…", line.chars().take(most - 1).collect::<String>()) }
}

pub fn lessons(data: &Path) -> Vec<Lesson> {
    std::fs::read_to_string(data.join(LESSONS)).unwrap_or_default().lines().filter_map(|line| serde_json::from_str(line).ok()).collect()
}

fn learn(data: &Path, job: &Job, text: &str) {
    let text = short(text, 240);
    if text.is_empty() || lessons(data).iter().any(|known| known.project == job.project && known.text == text) {
        return;
    }
    let lesson = Lesson { at: now_ms(), project: job.project.clone(), job: job.title.clone(), text };
    if let Ok(line) = serde_json::to_string(&lesson) {
        let path = data.join(LESSONS);
        let known = std::fs::read_to_string(&path).unwrap_or_default();
        if let Err(why) = store::write_atomic(&path, format!("{known}{line}\n").as_bytes()) {
            eprintln!("night shift: a lesson could not be saved: {why}");
        }
    }
}

/// When the night that `now` falls in began and ends, if it falls in one. `clock` is the
/// person's time in minutes ahead of UTC.
fn night(settings: &Settings, clock: i32, now: u64) -> Option<(u64, u64)> {
    const DAY: i64 = 24 * 60;
    let (from, until) = (i64::from(settings.from) % DAY, i64::from(settings.until) % DAY);
    let long = (until - from).rem_euclid(DAY);
    let minute = (now / MINUTE) as i64;
    let into = (minute + i64::from(clock) - from).rem_euclid(DAY);
    // From and until the same is a whole day.
    let long = if long == 0 { DAY } else { long };
    (into < long).then(|| (((minute - into) as u64) * MINUTE, ((minute - into + long) as u64) * MINUTE))
}

/// The files both jobs change. Every job from the project's list brings that list up to date,
/// each in its own entry, so the list itself does not count.
fn shared_files(one: &Job, other: &Job) -> Vec<String> {
    let list = [&one.list_file, &other.list_file];
    one.names.iter().filter(|name| other.names.contains(name) && !list.iter().any(|file| file.as_deref() == Some(name))).cloned().collect()
}

/// The finished jobs, not merged yet, that change files of `job` too.
fn overlaps(job: &Job, jobs: &[Job]) -> Vec<Overlap> {
    if job.state != State::Ready {
        return Vec::new();
    }
    jobs.iter().filter(|other| other.id != job.id && other.project == job.project && other.state == State::Ready)
        .map(|other| Overlap { title: other.title.clone(), files: shared_files(job, other) }).filter(|overlap| !overlap.files.is_empty()).collect()
}

/// What the other jobs have changed and nobody has merged yet, for the one that starts now.
fn taken(job: &Job, jobs: &[Job]) -> String {
    let mut text = String::new();
    for other in jobs.iter().filter(|other| other.id != job.id && other.project == job.project) {
        let now = match (&other.copy, &other.base) {
            _ if other.state == State::Ready => other.names.clone(),
            (Some(copy), Some(base)) if other.state.at_work() || other.state == State::NeedsYou => night_copy::touched(Path::new(copy), base).unwrap_or_default(),
            _ => continue,
        };
        let files: Vec<String> = now.into_iter().filter(|file| job.list_file.as_ref() != Some(file)).take(20).collect();
        if !files.is_empty() || other.state.at_work() {
            let files = if files.is_empty() { "nothing changed yet".into() } else { files.join(", ") };
            text.push_str(&format!("\n- “{}”: {files}", short(&other.title, 100)));
        }
    }
    if text.is_empty() {
        return text;
    }
    format!("\n\nOther jobs of this night shift, whose changes are not in your copy. Leave their files alone; if this job cannot be done without one, change as little of it as you can and say so.{text}")
}

fn goal(job: &Job, jobs: &[Job], lessons: &[Lesson]) -> String {
    let mut text = job.title.clone();
    if !job.detail.is_empty() {
        text.push_str(&format!("\n\n{}", job.detail));
    }
    text.push_str(
        "\n\nThis is a night-shift job. You work in a copy of the project made for it, on a branch of its own: commit here. \
There is nowhere to push to and nothing to publish. Keep to this one job. If it is too big for one go, do the smallest part that is useful \
by itself and say what is left. Read what is there before you change it, and check it as you go.",
    );
    if let Some(file) = &job.list_file {
        text.push_str(&format!(" The job is an entry in `{file}`: bring that entry up to date in the same change, and claim there only what was shown to work."));
    }
    text.push_str(&taken(job, jobs));
    if let Some(why) = &job.why {
        text.push_str(&format!("\n\nThis was tried before and did not pass: {}", short(why, 700)));
    }
    let given: Vec<&Lesson> = lessons.iter().filter(|lesson| lesson.project == job.project).collect();
    if !given.is_empty() {
        text.push_str("\n\nLearned in earlier jobs here (check before relying on it):");
        for lesson in given.iter().rev().take(LESSONS_GIVEN) {
            text.push_str(&format!("\n- {}", lesson.text));
        }
    }
    text.push_str("\n\nWhat a later job here should know goes on a line of its own: LESSON: <one sentence>.");
    text
}

fn conditions(job: &Job) -> Vec<String> {
    let mut all = job.done_when.clone();
    if all.is_empty() {
        all.push("The change is made and does what the job asks".into());
        all.push("A test or command that failed or was missing before now shows that it works".into());
    }
    if job.source == Source::Look {
        all = vec!["The fault or slow spot was shown with a command before the change".into(), "The same command shows the improvement after it".into(), "A test keeps it from coming back".into()];
    }
    if let Some(file) = &job.list_file {
        all.push(format!("The entry in {file} says what was done and what is left"));
    }
    all
}

fn own_idea(project: &str) -> Job {
    let mut job = new_job(project, "Find one improvement that can be measured, and make it",
        "Look for one real fault, slow spot, gap in the tests, or thing that is hard to use in this project. Show it with evidence first: a failing command, a measurement, or the lines at fault. \
Fix the one that helps most for its size. If nothing worth changing can be shown, change nothing and say so.", vec![], Source::Look);
    job.key = None;
    job
}

fn new_job(project: &str, title: &str, detail: &str, done_when: Vec<String>, source: Source) -> Job {
    Job {
        id: uuid::Uuid::new_v4().to_string(), title: short(title, TITLE), detail: detail.trim().chars().take(DETAIL).collect(),
        done_when: done_when.iter().map(|text| short(text, 300)).filter(|text| !text.is_empty()).take(12).collect(),
        project: project.to_owned(), source, key: None, list_file: None, state: State::Waiting, added: now_ms(), started: None, ended: None,
        tries: 0, nudges: 0, conversation: None, mission: None, copy: None, base: None, commit: None, review_from: 0, reviewer: None,
        by: None, who: vec![], idle_since: None, review: None, why: None, files: 0, names: vec![], checks: None, tokens: 0, seen: vec![],
    }
}

/// The verdict of a review, if this message gives one: passed, and what was said.
pub(crate) fn verdict(text: &str) -> Option<(bool, String)> {
    let mut fenced = false;
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let mut found = None;
    for (at, line) in lines.iter().enumerate() {
        if line.starts_with("```") {
            fenced = !fenced;
        }
        if fenced {
            continue;
        }
        if let Some(rest) = crate::prompt::strip_prefix_ci(line.trim_matches(['*', '`']), "REVIEW:") {
            let rest = rest.trim();
            let word = rest.split(|c: char| !c.is_alphanumeric()).next().unwrap_or_default().to_lowercase();
            let passed = match word.as_str() {
                // "pass or fix" repeats the question.
                "pass" | "passed" if rest[word.len()..].trim_start().chars().next().is_none_or(|next| ".,;:!-–—(".contains(next)) => true,
                "fix" => false,
                _ => continue,
            };
            let more = lines[at + 1..].iter().take(12).copied().collect::<Vec<_>>().join(" ");
            found = Some((passed, short(&format!("{} {more}", rest.get(word.len()..).unwrap_or_default().trim_start_matches([':', ' ', '.', ','])), 700)));
        }
    }
    found
}

fn tokens_of(events: &[Event]) -> u64 {
    events.iter().filter_map(|event| event.usage.as_ref()).map(|usage| usage.total_tokens).sum()
}

/// Whether at least one check of the project's own passed, by what a mission's report says.
fn says_checks_passed(checks: &str) -> bool {
    checks.split_once(" passed").is_some_and(|(passed, _)| passed.split(", ").any(|name| !crate::work_check::is_consiliums_own(name.trim_matches('`'))))
}

/// What to do about the job at work, worked out from what is there.
#[derive(PartialEq)]
enum Next { Wait, Done, Idle }

/// The AIs that did some of the work, first come first. One that only passed did none of it.
fn worked(events: &[Event]) -> Vec<String> {
    let mut who: Vec<String> = Vec::new();
    for event in events.iter().filter(|event| event.kind == "message") {
        let idle = crate::prompt::is_idle(&event.text) || crate::prompt::is_pass(&event.text);
        if !idle && agents::by_id(&event.sender).is_some() && !who.contains(&event.sender) { who.push(event.sender.clone()); }
    }
    who
}

impl Engine {
    /// Looks after the night shift for as long as Consilium runs.
    pub async fn night_shift(self: Arc<Self>) {
        loop {
            tokio::time::sleep(EVERY).await;
            let engine = self.clone();
            // Git and file work: never on the threads that carry messages.
            match tokio::task::spawn_blocking(move || engine.night_step(now_ms())).await {
                Ok(Ok(())) => {}
                Ok(Err(why)) => eprintln!("night shift: {why}"),
                Err(why) => eprintln!("night shift: {why}"),
            }
        }
    }

    /// Does the next thing there is to do, if any.
    pub(crate) fn night_step(self: &Arc<Self>, now: u64) -> Result<(), String> {
        let set_waiting = |why: Option<String>| *self.night_waiting.lock().unwrap_or_else(|e| e.into_inner()) = why;
        if !self.data.join(FILE).exists() {
            return Ok(());
        }
        let all = load(&self.data)?;
        let shift = match all.shift.clone().filter(|shift| shift.ended.is_none()) {
            Some(shift) => shift,
            None => {
                set_waiting(None);
                let Some((began, until)) = night(&all.settings, all.clock, now).filter(|_| all.settings.on) else { return Ok(()) };
                // One a night: a shift that ended, or that the person stopped, stays ended.
                if all.shift.as_ref().is_some_and(|last| last.started >= began || last.ended.is_some_and(|ended| ended >= began)) {
                    return Ok(());
                }
                return self.night_begin(Some(until), now).map(|_| ());
            }
        };
        if held::everywhere_since(self.store.dir(), shift.started) {
            return self.night_end("You pressed Stop all.");
        }
        let at_work: Vec<String> = all.jobs.iter().filter(|job| job.state.at_work()).map(|job| job.id.clone()).collect();
        let (mut moved, mut idle, mut trouble) = (false, false, None);
        for id in &at_work {
            // Read again for each: the one before may have ended the shift or used up its limits.
            let all = load(&self.data)?;
            let Some(shift) = all.shift.clone().filter(|shift| shift.ended.is_none()) else { return Ok(()) };
            let Some(job) = all.jobs.iter().find(|job| &job.id == id && job.state.at_work()).cloned() else { continue };
            // Trouble with one job must not keep the others from being looked after.
            match self.night_tend(&all, &shift, job, now) {
                Ok(next) => { moved |= next == Next::Done; idle |= next == Next::Idle; }
                Err(why) => trouble = Some(why),
            }
        }
        if let Some(why) = trouble {
            return Err(why);
        }
        let others = !at_work.is_empty();
        let all = load(&self.data)?;
        let Some(shift) = all.shift.clone().filter(|shift| shift.ended.is_none()) else { return Ok(()) };
        if others {
            set_waiting(idle.then(|| NOBODY.to_owned()));
            if idle { return Ok(()); }
            // The next one starts at the next look.
            if moved || at_work.len() >= all.settings.abreast as usize { return Ok(()); }
        }
        if let Some(why) = &shift.closing { return if others { Ok(()) } else { self.night_end(why) }; }
        // A job can finish between the idle watcher's minute checks. Let active jobs
        // finish, but check before resuming a waiting job or opening another copy.
        if shift.budget.is_some() && crate::idle_maintenance::pending_update(&self.data) {
            let why = crate::idle_maintenance::UPDATE;
            return if others { self.night_close(shift.started, why) } else { self.night_end(why) };
        }
        // Work the person was asked about, and has since answered.
        for job in all.jobs.iter().filter(|job| job.state == State::NeedsYou) {
            let Some(conversation) = &job.conversation else { continue };
            if !self.busy(conversation) && !self.night_waits_for_person(conversation, now) {
                auto_run::set(self.store.dir(), conversation, all.settings.commands)?;
                edit_job(&self.data, &job.id, |job| { job.state = State::Working; job.why = None; job.nudges = 0; job.idle_since = None; job.started = Some(now); })?;
                return Ok(());
            }
        }
        let limits = &all.settings;
        if others {
            let enough = shift.in_a_row > 0 || shift.done + shift.set_aside + at_work.len() as u32 >= limits.jobs || shift.until.is_some_and(|until| now >= until);
            let members = self.night_members(all.home.as_deref().unwrap_or_default());
            // Models on this computer would only slow each other down.
            if enough || members.iter().all(|id| agents::by_id(id).is_none_or(agents::is_local)) { return Ok(()); }
        }
        if shift.until.is_some_and(|until| now >= until) { return self.night_end("The night is over."); }
        if shift.in_a_row >= BREAKER { return self.night_end(&format!("{BREAKER} jobs in a row could not be finished, so something other than the jobs is wrong.")); }
        if shift.done + shift.set_aside >= limits.jobs { return self.night_end("It did as many jobs as you allowed."); }
        if shift.tokens >= shift.allowed(limits.tokens) { return self.night_end("It used the tokens you allowed."); }
        // The person's own work goes first.
        if let Some(busy) = self.running_ids().into_iter().find(|id| !all.jobs.iter().any(|job| job.conversation.as_deref() == Some(id))) {
            let title = self.store.meta(&busy).map(|meta| meta.title).unwrap_or_else(|_| "another conversation".into());
            if !others { set_waiting(Some(format!("The AIs are at work in “{title}”. The next job starts when they are done."))); }
            return Ok(());
        }
        if self.night_members(all.home.as_deref().unwrap_or_default()).is_empty() {
            set_waiting(Some(NOBODY.to_owned()));
            if let Some(home) = &all.home { self.night_wake(home); }
            return Ok(());
        }
        set_waiting(None);
        match self.night_next(&all, &shift, others)? {
            Some(job) => self.night_start(&all, job, now),
            None if others => Ok(()),
            None => self.night_end("There was nothing left to do."),
        }
    }

    pub fn night_begin(self: &Arc<Self>, until: Option<u64>, now: u64) -> Result<(), String> {
        self.night_begin_with_budget(until, now, None)
    }

    /// Save the daily allowance with the shift so a concurrent step can tell how it began.
    pub(crate) fn night_begin_idle(self: &Arc<Self>, budget: u64, now: u64) -> Result<(), String> {
        self.night_begin_with_budget(None, now, Some(budget))
    }

    fn night_begin_with_budget(&self, until: Option<u64>, now: u64, budget: Option<u64>) -> Result<(), String> {
        edit(&self.data, |all| {
            if all.running() {
                return Err("A night shift is already running.".into());
            }
            if !all.settings.commands {
                return Err("Allow commands to run in the night shift's copies first; without that every job would wait for you.".into());
            }
            let project = all.project.as_deref().ok_or("Choose a conversation with a project folder first.")?;
            night_copy::repo_of(Path::new(project))?;
            all.shift = Some(Shift { started: now, until, budget, ..Shift::default() });
            Ok(())
        })
    }

    /// Lets the shift that began at `started` finish the job it is on, and begin no other.
    pub(crate) fn night_close(&self, started: u64, why: &str) -> Result<(), String> {
        edit(&self.data, |all| {
            if let Some(shift) = all.shift.as_mut().filter(|shift| shift.ended.is_none() && shift.started == started && shift.closing.is_none()) { shift.closing = Some(why.to_owned()); }
            Ok(())
        })
    }

    /// Ends the shift, puts a job at work back on the list, and writes the report.
    pub(crate) fn night_end(self: &Arc<Self>, why: &str) -> Result<(), String> {
        let at = now_ms();
        let Some((all, stopped)) = edit(&self.data, |all| {
            let Some(shift) = all.shift.as_mut().filter(|shift| shift.ended.is_none()) else { return Ok(None) };
            shift.ended = Some(at);
            shift.why = Some(why.to_owned());
            let mut stopped = Vec::new();
            for job in all.jobs.iter_mut().filter(|job| job.state.at_work()) {
                job.state = State::Waiting;
                job.why = None;
                stopped.extend(job.conversation.clone());
            }
            Ok(Some((all.clone(), stopped)))
        })? else { return Ok(()) };
        for conversation in &stopped {
            self.night_quiet(conversation);
        }
        // The answer may come in the morning. The yes to commands was for the shift.
        for conversation in all.jobs.iter().filter(|job| job.state == State::NeedsYou).filter_map(|job| job.conversation.as_ref()) {
            auto_run::set(self.store.dir(), conversation, false)?;
        }
        crate::night_checkpoint::tidy(&self.data, &all.jobs);
        let shift = all.shift.as_ref().expect("just ended");
        if let Some(home) = all.home.as_deref().filter(|home| self.store.meta(home).is_ok()) {
            self.note(home, &report(shift, &all.jobs))?;
        }
        Ok(())
    }

    /// Stops the AIs in a job's conversation, and keeps them stopped.
    fn night_quiet(self: &Arc<Self>, conversation: &str) {
        if let Err(why) = auto_run::set(self.store.dir(), conversation, false) {
            eprintln!("night shift: {why}");
        }
        if let Err(why) = self.stop_by_person(conversation) {
            eprintln!("night shift: {why}");
        }
    }

    fn night_waits_for_person(&self, conversation: &str, now: u64) -> bool {
        self.store.load(conversation).is_ok_and(|events| !approvals::items(self, conversation, &events, now).is_empty())
    }

    /// The person's jobs first, then the project's list, then one idea of the council's own.
    fn night_next(self: &Arc<Self>, all: &Saved, shift: &Shift, others: bool) -> Result<Option<Job>, String> {
        if let Some(job) = all.jobs.iter().find(|job| job.state == State::Waiting) {
            return Ok(Some(job.clone()));
        }
        let Some(project) = all.project.clone() else { return Ok(None) };
        let mut job = None;
        if all.settings.from_list {
            job = self.night_listed(all, &project);
        }
        if job.is_none() && all.settings.look && !shift.looked && !others {
            let mut idea = own_idea(&project);
            idea.detail.push_str(&crate::step_times::evidence(&self.data, Path::new(&project)));
            job = Some(idea);
        }
        if let Some(job) = &job {
            edit(&self.data, |all| {
                all.jobs.push(job.clone());
                if let (Source::Look, Some(shift)) = (job.source, all.shift.as_mut()) { shift.looked = true; }
                Ok(())
            })?;
        }
        Ok(job)
    }

    /// The next open entry of the project's list that nobody has taken.
    fn night_listed(&self, all: &Saved, project: &str) -> Option<Job> {
        let elsewhere = self.night_titles_elsewhere();
        night_list::open_items(Path::new(project)).into_iter()
            .filter(|item| item.not_alone.is_none())
            // Finished, set aside or waiting to be merged: once is enough until the list changes.
            .find(|item| !all.jobs.iter().any(|job| job.project == project && job.key.as_deref() == Some(&item.key)) && !elsewhere.contains(&short(&item.title, TITLE)))
            .map(|item| {
                let mut job = new_job(project, &item.title, &item.detail, vec![], Source::List);
                (job.key, job.list_file) = (Some(item.key), Some(item.file.to_owned()));
                job
            })
    }

    /// What there is to do, without beginning any of it.
    pub(crate) fn night_work(&self, now: u64) -> Result<Work, String> {
        let all = load(&self.data)?;
        let project = all.project.clone();
        let waiting = all.jobs.iter().find(|job| job.state == State::Waiting).map(|job| job.title.clone());
        let listed = || project.as_deref().filter(|_| all.settings.from_list).and_then(|project| self.night_listed(&all, project)).map(|job| job.title);
        // One idea of its own a day is enough when nobody asked for any.
        let looked = all.jobs.iter().any(|job| job.source == Source::Look && now.saturating_sub(job.added) < 24 * 60 * MINUTE);
        let idea = || (all.settings.look && !looked && project.is_some()).then(|| "one improvement that can be measured".to_owned());
        let next = waiting.or_else(listed).or_else(idea);
        Ok(Work {
            set_up: all.settings.commands && project.is_some(), running: all.running(), last: all.shift.clone(), next, tokens: all.settings.tokens, home: all.home.clone(),
            open: all.jobs.iter().filter(|job| !matches!(job.state, State::Merged | State::SetAside)).cloned().collect(), project,
        })
    }

    /// Jobs that linked computers' night shifts took: their conversations are copied here.
    fn night_titles_elsewhere(&self) -> Vec<String> {
        self.store.list().into_iter().filter(|meta| crate::peer_sync::is_mirror(&meta.id))
            .filter_map(|meta| meta.title.split_once(TITLE_START).map(|(_, title)| title.to_owned())).collect()
    }

    /// Whether a linked computer began this entry of the shared list first. Two that begin within
    /// the seconds a conversation takes to be copied both see it, and both come to the same answer.
    fn night_taken_elsewhere(&self, job: &Job, conversation: &str) -> bool {
        if job.source != Source::List { return false; }
        let Ok(mine) = self.store.meta(conversation) else { return false };
        let entry = |title: &str| title.split_once(TITLE_START).map(|(_, title)| title.to_owned());
        // Copies keep the time the owner's conversation began, so both compare the same two times.
        entry(&mine.title).is_some() && self.store.list().into_iter()
            .any(|other| other.mirrored_at.is_some() && other.created < mine.created && mine.created - other.created < 30 * MINUTE && entry(&other.title) == entry(&mine.title))
    }

    fn night_leave_to_other(self: &Arc<Self>, job: &Job) -> Result<(), String> {
        if let Some(conversation) = &job.conversation { self.night_quiet(conversation); }
        // The other conversation may arrive late, after a night without a connection. Work that was
        // done here by then stays in its copy until the person says otherwise.
        let worked = job.copy.as_deref().zip(job.base.as_deref()).is_some_and(|(copy, base)| !night_copy::touched(Path::new(copy), base).is_ok_and(|files| files.is_empty()));
        if !worked { night_copy::remove(&self.data, Path::new(&job.project), &job.id, true)?; }
        edit_job(&self.data, &job.id, |job| {
            (job.state, job.ended) = (State::SetAside, Some(now_ms()));
            job.why = Some(if worked { "A linked computer began this entry first and is on it. What was done here is kept in its copy." } else { "A linked computer began this entry first and is on it." }.into());
            if !worked { job.copy = None; }
        })
    }

    fn night_start(self: &Arc<Self>, all: &Saved, job: Job, now: u64) -> Result<(), String> {
        let begun = (|| {
            let (copy, base) = night_copy::make(&self.data, Path::new(&job.project), &job.id)?;
            let conversation = match job.conversation.clone().filter(|id| self.store.meta(id).is_ok()) {
                Some(known) => known,
                None => self.store.create(&format!("{TITLE_START}{}", job.title))?.id,
            };
            let folder = self.store.set_workspace(&conversation, Some(&copy.to_string_lossy()))?.workspace;
            // Saved before anything runs, so a restart finds this conversation again.
            edit_job(&self.data, &job.id, |job| {
                job.state = State::Working;
                job.conversation = Some(conversation.clone());
                job.copy = folder.or_else(|| Some(copy.to_string_lossy().into_owned()));
                job.base = Some(base);
                job.started = Some(now);
                (job.nudges, job.idle_since) = (0, None);
            })?;
            Ok::<_, String>(conversation)
        })();
        match begun {
            Ok(conversation) => self.night_mission(all, &job.id, &conversation),
            Err(why) => self.night_fail(&job, &why, false),
        }
    }

    /// Starts the job's mission, or goes on with the one it has.
    fn night_mission(self: &Arc<Self>, all: &Saved, id: &str, conversation: &str) -> Result<(), String> {
        let jobs = load(&self.data)?.jobs;
        let job = jobs.iter().find(|job| job.id == id).cloned().ok_or("the job is gone")?;
        // The person's yes was given when they set the shift up. It holds in this conversation only.
        if all.settings.commands {
            auto_run::set(self.store.dir(), conversation, true)?;
        }
        self.let_go(conversation);
        if let Some(open) = mission::active(&self.data, conversation) {
            edit_job(&self.data, id, |job| job.mission = Some(open.id))?;
            let events = self.store.load(conversation).unwrap_or_default();
            return self.night_ask(conversation, &format!("{GOES_ON}{}", crate::night_checkpoint::hand_over(&self.data, &job, &events)));
        }
        // An AI the person switched off where they set this up stays off here.
        if let Some(home) = &all.home {
            for id in crate::switched::off(self.store.dir(), home) {
                crate::switched::set(self.store.dir(), conversation, &id, false)?;
            }
        }
        match self.start_mission(conversation, &goal(&job, &jobs, &lessons(&self.data)), &conditions(&job), self.night_members(conversation)) {
            Ok(view) => edit_job(&self.data, id, |job| job.mission = Some(view.id)),
            Err(why) => self.night_fail(&job, &why, false),
        }
    }

    /// Asks one AI that can answer to go on.
    fn night_ask(self: &Arc<Self>, conversation: &str, text: &str) -> Result<(), String> {
        let who = self.night_members(conversation).into_iter().next().ok_or("no AI is ready to work")?;
        self.hand_back(conversation, text, vec![who]).map(|_| ())
    }

    /// Who can work now: the cloud AIs first, then the models on this computer, best first.
    fn night_members(&self, conversation: &str) -> Vec<String> {
        let config = self.config.get();
        let priority = config.local_ai_priority();
        let mut ready = self.automatic_members(conversation, &config.members);
        ready.sort_by_key(|id| agents::is_local_id(id).then(|| crate::task_balance::local_rank(&priority, id)));
        ready
    }

    /// Nobody can work: a model on this computer that the person ranked for this is switched on.
    fn night_wake(self: &Arc<Self>, conversation: &str) {
        if self.busy(conversation) || self.held(conversation) { return; }
        let woken = self.store.load(conversation).and_then(|events| self.wake_ranked_local(conversation, &events, true));
        if let Err(why) = woken { eprintln!("night shift: {why}"); }
    }

    /// Somebody other than the AI that says it is done, and rather one that did none of the work.
    fn night_reviewer(&self, conversation: &str, by: Option<&str>, who: &[String]) -> Option<String> {
        let mut others = self.night_members(conversation);
        others.retain(|id| Some(id.as_str()) != by);
        others.iter().find(|id| !who.contains(id)).or(others.first()).cloned()
    }

    fn night_tend(self: &Arc<Self>, all: &Saved, shift: &Shift, job: Job, now: u64) -> Result<Next, String> {
        let id = job.id.clone();
        let (Some(conversation), Some(copy)) = (job.conversation.clone(), job.copy.clone().map(PathBuf::from)) else {
            return self.night_fail(&job, "It was cut off while it was being set up.", false).map(|_| Next::Done);
        };
        let Ok(events) = self.store.load(&conversation) else {
            return self.night_fail(&job, "Its conversation was deleted or could not be read.", true).map(|_| Next::Done);
        };
        // Counted as it goes, so the limit holds within a job too.
        let used = tokens_of(&events);
        if used != job.tokens {
            edit(&self.data, |all| {
                if let Some(shift) = all.shift.as_mut() { shift.tokens += used.saturating_sub(job.tokens); }
                if let Some(job) = all.jobs.iter_mut().find(|job| job.id == id) { job.tokens = used; }
                Ok(())
            })?;
        }
        if self.held(&conversation) {
            return self.night_end("You pressed Stop.").map(|_| Next::Done);
        }
        if self.night_taken_elsewhere(&job, &conversation) {
            return self.night_leave_to_other(&job).map(|_| Next::Done);
        }
        if shift.until.is_some_and(|until| now >= until) {
            return self.night_end("The night is over. The job it was on goes on next time.").map(|_| Next::Done);
        }
        if shift.tokens + used.saturating_sub(job.tokens) >= shift.allowed(all.settings.tokens) {
            return self.night_end("It used the tokens you allowed. The job it was on goes on next time.").map(|_| Next::Done);
        }
        // Usage limits end and programs start: no reason to give up on a job, or to count it as tried.
        if !self.busy(&conversation) && self.night_members(&conversation).is_empty() {
            if job.idle_since.is_none() {
                edit_job(&self.data, &id, |job| job.idle_since = Some(now))?;
            }
            self.night_wake(&conversation);
            return Ok(Next::Idle);
        }
        if let Some(since) = job.idle_since {
            edit_job(&self.data, &id, |job| {
                job.idle_since = None;
                job.started = job.started.map(|started| (started + now.saturating_sub(since)).min(now));
            })?;
            // Whoever was asked last had no allowance left, so somebody is asked now.
            if !self.busy(&conversation) && job.state == State::Working && mission::active(&self.data, &conversation).is_some()
                && !self.night_waits_for_person(&conversation, now) {
                self.night_ask(&conversation, &format!("{GOES_ON}{}", crate::night_checkpoint::hand_over(&self.data, &job, &events)))?;
            }
            return Ok(Next::Wait);
        }
        if now.saturating_sub(job.started.unwrap_or(now)) >= u64::from(all.settings.minutes) * MINUTE {
            return self.night_fail(&job, &format!("It took longer than the {} minutes you allow one job.", all.settings.minutes), false).map(|_| Next::Done);
        }
        if job.state == State::Working && self.night_in_circles(&job, &copy)? {
            return self.night_fail(&job, "The AIs kept undoing each other's changes: the same files came back a third time. It starts again from the project as it was.", true).map(|_| Next::Done);
        }
        if self.busy(&conversation) || mission::is_checking(&conversation) {
            return Ok(Next::Wait);
        }
        let quiet = events.last().is_some_and(|event| now.saturating_sub(event.ts) >= QUIET);
        if job.state == State::Reviewing {
            return self.night_reviewed(all, &job, &copy, &events, quiet);
        }
        let current = mission::list(&self.data, &conversation)?.into_iter().find(|mission| Some(&mission.id) == job.mission.as_ref());
        match current.as_ref().map(|mission| mission.state) {
            // Cut off between making the conversation and starting its mission.
            None => { self.night_mission(all, &id, &conversation)?; Ok(Next::Wait) }
            Some(mission::State::Stopped) => self.night_end("You stopped the job it was on.").map(|_| Next::Done),
            Some(mission::State::Gaps) => {
                let gaps = current.and_then(|mission| mission.report).map(|report| report.gaps.join("; ")).unwrap_or_default();
                self.night_fail(&job, &gaps, false).map(|_| Next::Done)
            }
            Some(mission::State::Finished) => {
                let report = current.and_then(|mission| mission.report).unwrap_or_default();
                self.night_finished(&job, &conversation, &copy, report, &events)?;
                Ok(Next::Wait)
            }
            Some(mission::State::Working) => {
                if self.night_waits_for_person(&conversation, now) {
                    edit_job(&self.data, &id, |job| { job.state = State::NeedsYou; job.why = Some("Something in it waits for your answer.".into()); })?;
                    return Ok(Next::Done);
                }
                if quiet {
                    if job.nudges >= NUDGES {
                        return self.night_fail(&job, "The AIs stopped answering before it was done.", false).map(|_| Next::Done);
                    }
                    edit_job(&self.data, &id, |job| job.nudges += 1)?;
                    // A failure to ask (nobody is ready) is met again at the next look, until the nudges run out.
                    if let Err(why) = self.night_ask(&conversation, "This job is not finished and nobody is working on it. Say briefly what is left, then do it, or claim the end with its proofs.") {
                        eprintln!("night shift: {why}");
                    }
                }
                Ok(Next::Wait)
            }
        }
    }

    /// Whether the files are as they already were twice before.
    fn night_in_circles(&self, job: &Job, copy: &Path) -> Result<bool, String> {
        // Files being written this moment can fail to be read; the next look sees them.
        let Ok(state) = night_copy::state(copy) else { return Ok(false) };
        if job.seen.last() == Some(&state) {
            return Ok(false);
        }
        // The files changed, so what is kept about the job is brought up to date.
        let events = job.conversation.as_deref().and_then(|id| self.store.load(id).ok()).unwrap_or_default();
        crate::night_checkpoint::hand_over(&self.data, job, &events);
        edit_job(&self.data, &job.id, |job| {
            job.seen.push(state.clone());
            if job.seen.len() > 40 { job.seen.remove(0); }
            job.seen.iter().filter(|seen| **seen == state).count() >= SAME_FILES
        })
    }

    /// The mission ended with everything shown: its work is committed and somebody else looks at it.
    fn night_finished(self: &Arc<Self>, job: &Job, conversation: &str, copy: &Path, report: mission::Report, events: &[Event]) -> Result<(), String> {
        let base = job.base.clone().unwrap_or_default();
        let commit = night_copy::commit(copy, &job.title)?;
        let mut names = night_copy::touched(copy, &base)?;
        let others = crate::file_claims::of_others(self, copy, &names.iter().filter(|name| job.list_file.as_ref() != Some(name)).cloned().collect::<Vec<_>>());
        if !others.is_empty() {
            return self.night_fail(job, &format!("It changes files that other work has: {}. Do it without them, or leave the job until that work is merged.", others.join(", ")), false);
        }
        let files = names.len();
        names.truncate(NAMES);
        self.night_lessons(job, events);
        if files == 0 {
            // An honest "nothing to change" is an answer, and not a failure of the shift.
            edit_job(&self.data, &job.id, |job| job.files = 0)?;
            return self.night_over(job, State::SetAside, Some("Nothing was changed. The conversation says why.".into()));
        }
        let who = worked(events);
        let reviewer = self.night_reviewer(conversation, report.by.as_deref(), &who);
        edit_job(&self.data, &job.id, |job| {
            job.commit = Some(commit);
            job.files = files;
            job.names = names;
            job.checks = Some(report.checks);
            job.review_from = self.store.last_seq(conversation);
            job.reviewer = reviewer.clone();
            (job.by, job.who) = (report.by, who);
            job.review = None;
            job.nudges = 0;
            job.state = State::Reviewing;
        })?;
        match reviewer {
            Some(reviewer) => self.night_ask_review(conversation, &reviewer, &job.title, &base),
            None => Ok(()),
        }
    }

    fn night_ask_review(self: &Arc<Self>, conversation: &str, reviewer: &str, title: &str, base: &str) -> Result<(), String> {
        let text = format!(
            "{REVIEW}: {title}\nAnother AI says this is done. You are the second pair of eyes; assume nothing. Look at `git diff {base} HEAD`, and at the code around it. \
Does it do what the job asks? What breaks at the edges? Is a test only made to pass? Is anything claimed that was not shown? Change no files.\n\
End with one of these lines:\nREVIEW: pass\nREVIEW: fix\nAfter `fix`, list what must change, one a line, with the file. Only real faults, not taste."
        );
        self.hand_back(conversation, &text, vec![reviewer.to_owned()]).map(|_| ())
    }

    fn night_reviewed(self: &Arc<Self>, all: &Saved, job: &Job, copy: &Path, events: &[Event], quiet: bool) -> Result<Next, String> {
        let (Some(commit), Some(conversation)) = (job.commit.as_deref(), job.conversation.as_deref()) else {
            return self.night_fail(job, "Its finished work could not be found.", true).map(|_| Next::Done);
        };
        // Another AI may have taken the reviewer's turn. Only the one whose work it is does not count.
        let said = events.iter().rev()
            .filter(|event| event.seq > job.review_from && event.kind == "message" && Some(&event.sender) != job.by.as_ref() && agents::by_id(&event.sender).is_some())
            .find_map(|event| verdict(&event.text).map(|(passed, said)| Review { by: event.sender.clone(), passed, said }));
        if said.is_none() && job.reviewer.is_some() {
            // Not waited for when the AI asked has run out since.
            let gone = job.reviewer.as_ref().is_some_and(|reviewer| !self.night_members(conversation).contains(reviewer));
            if !quiet && !gone {
                return Ok(Next::Wait);
            }
            if job.nudges == 0 {
                // The one asked first may have no allowance left.
                let reviewer = self.night_reviewer(conversation, job.by.as_deref(), &job.who);
                edit_job(&self.data, &job.id, |job| { job.nudges += 1; job.reviewer = reviewer.clone(); })?;
                if let Some(reviewer) = reviewer {
                    self.night_ask_review(conversation, &reviewer, &job.title, job.base.as_deref().unwrap_or_default())?;
                }
                return Ok(Next::Wait);
            }
        }
        // Whatever a reviewer did to the files, what was checked is what is kept.
        night_copy::back_to(copy, commit)?;
        let review = said;
        edit_job(&self.data, &job.id, |job| job.review = review.clone())?;
        if let Some(review) = review.as_ref().filter(|review| !review.passed) {
            return self.night_fail(job, &format!("The review by {} found: {}", crate::prompt::label(&review.by), review.said), false).map(|_| Next::Done);
        }
        let project = Path::new(&job.project);
        night_copy::deliver(project, copy, &job.id, commit)?;
        let mut why = if review.is_none() { Some("No second AI reviewed it.".to_owned()) } else { None };
        let mut state = State::Ready;
        if all.settings.finish == Finish::Merge && review.is_some() {
            let tried = if job.checks.as_deref().is_some_and(says_checks_passed) {
                self.night_merge_now(job, job.base.as_deref())
            } else {
                Err("None of the project's own checks ran.".into())
            };
            match tried {
                Ok(()) => state = State::Merged,
                Err(reason) => why = Some(format!("Not merged by itself: {reason}")),
            }
        }
        self.night_over(job, state, why).map(|_| Next::Done)
    }

    fn night_merge_now(&self, job: &Job, only_onto: Option<&str>) -> Result<(), String> {
        let _lock = crate::project_workspace::lock_edits(&self.data)?;
        // Files changing under AIs that are reading them lead to wrong edits.
        if let Some(busy) = self.running_ids().iter().filter_map(|id| self.store.meta(id).ok()).find(|meta| meta.workspace.as_deref() == Some(&job.project)) {
            return Err(format!("The AIs are at work in the project in “{}”.", busy.title));
        }
        let commit = job.commit.as_deref().ok_or("The finished commit is missing. Check the branch in Git.")?;
        night_copy::merge_at(Path::new(&job.project), &job.id, &format!("Night shift: {}", job.title), only_onto, Some(commit))
    }

    fn night_lessons(&self, job: &Job, events: &[Event]) {
        let mut found = 0;
        for event in events.iter().rev().filter(|event| event.kind == "message" && agents::by_id(&event.sender).is_some()) {
            for line in event.text.lines() {
                if let Some(text) = crate::prompt::strip_prefix_ci(line.trim(), "LESSON:").filter(|_| found < 3) {
                    found += 1;
                    learn(&self.data, job, text);
                }
            }
        }
    }

    /// The job ends well or for good. Its conversation goes quiet, and its copy goes away unless
    /// it holds work that is nowhere else.
    fn night_over(self: &Arc<Self>, job: &Job, state: State, why: Option<String>) -> Result<(), String> {
        let now = now_ms();
        edit(&self.data, |all| {
            let job = all.jobs.iter_mut().find(|known| known.id == job.id).ok_or("the job is gone")?;
            (job.state, job.why, job.ended) = (state, why.clone(), Some(now));
            job.seen.clear();
            let empty = job.files == 0;
            if let Some(shift) = all.shift.as_mut().filter(|shift| shift.ended.is_none()) {
                match state {
                    State::SetAside => { shift.set_aside += 1; if !empty { shift.in_a_row += 1; } }
                    _ => { shift.done += 1; shift.in_a_row = 0; }
                }
            }
            Ok(())
        })?;
        if let Some(conversation) = &job.conversation {
            let _ = auto_run::set(self.store.dir(), conversation, false);
            if self.busy(conversation) || state == State::SetAside { self.night_quiet(conversation); }
        }
        if state != State::SetAside {
            night_copy::remove(&self.data, Path::new(&job.project), &job.id, false)?;
        }
        Ok(())
    }

    /// This try failed. The job goes back on the list with the reason, or is set aside. With
    /// `afresh` the next try begins from the project instead of from what this one left.
    fn night_fail(self: &Arc<Self>, job: &Job, why: &str, afresh: bool) -> Result<(), String> {
        let why = short(why, 900);
        if let Some(conversation) = &job.conversation {
            self.night_quiet(conversation);
            if let Ok(events) = self.store.load(conversation) { self.night_lessons(job, &events); }
            // Its mission ends too, so that the next try starts a new one that knows why.
            mission::give_up(&self.data, conversation, &why)?;
        }
        learn(&self.data, job, &format!("“{}” did not pass: {why}", short(&job.title, 60)));
        let tries = edit_job(&self.data, &job.id, |job| {
            job.tries += 1;
            job.why = Some(why.clone());
            job.nudges = 0;
            (job.commit, job.reviewer, job.mission) = (None, None, None);
            job.seen.clear();
            if job.tries < TRIES { job.state = State::Waiting; }
            job.files = job.files.max(1); // something was attempted, so it counts towards the breaker
            job.tries
        })?;
        if afresh {
            night_copy::remove(&self.data, Path::new(&job.project), &job.id, false)?;
        }
        if tries >= TRIES { self.night_over(job, State::SetAside, Some(why)) } else { Ok(()) }
    }

    pub fn night_view(&self, clock: Option<i32>) -> Result<View, String> {
        let mut all = load(&self.data)?;
        if let Some(clock) = clock.filter(|clock| (-24 * 60..=24 * 60).contains(clock) && *clock != all.clock && self.data.join(FILE).exists()) {
            edit(&self.data, |all| { all.clock = clock; Ok(()) })?;
            all.clock = clock;
        }
        let running = all.running();
        // A merge outside Consilium counts only if HEAD contains the reviewed commit.
        let taken: Vec<_> = all.jobs.iter().filter(|job| job.state == State::Ready
            && job.commit.as_deref().is_some_and(|commit| night_copy::merged_commit(Path::new(&job.project), commit)))
            .map(|job| (job.id.clone(), job.commit.clone())).collect();
        if !taken.is_empty() {
            // The job may have changed while Git was running outside the file lock.
            let mark = |jobs: &mut [Job]| {
                for job in jobs {
                    if job.state == State::Ready && taken.iter().any(|(id, commit)| *id == job.id && *commit == job.commit) {
                        job.state = State::Merged;
                    }
                }
            };
            edit(&self.data, |all| { mark(&mut all.jobs); Ok(()) })?;
            mark(&mut all.jobs);
        }
        let overlaps = all.jobs.iter().map(|job| (job.id.clone(), overlaps(job, &all.jobs))).filter(|(_, with)| !with.is_empty()).collect();
        let mut lessons = lessons(&self.data);
        lessons.reverse();
        lessons.truncate(LESSONS_SHOWN);
        Ok(View {
            running, overlaps, settings: all.settings, home: all.home, project: all.project, jobs: all.jobs, shift: all.shift, lessons,
            waiting_for: running.then(|| self.night_waiting.lock().unwrap_or_else(|e| e.into_inner()).clone()).flatten(),
        })
    }

    /// Saves the settings, with `conversation`'s folder as the project.
    pub fn night_settings(&self, conversation: &str, mut settings: Settings, clock: i32) -> Result<(), String> {
        let project = self.night_project(conversation)?;
        if settings.on && !settings.commands {
            return Err("Allow commands to run in the night shift's copies first; without that every job would wait for you.".into());
        }
        settings.from %= 24 * 60;
        settings.until %= 24 * 60;
        settings.jobs = settings.jobs.clamp(1, 50);
        settings.abreast = settings.abreast.clamp(1, ABREAST);
        settings.minutes = settings.minutes.clamp(10, 12 * 60);
        settings.tokens = settings.tokens.clamp(10_000, 1_000_000_000);
        edit(&self.data, |all| {
            if all.running() && all.project.as_ref().is_some_and(|known| *known != project) {
                return Err("The night shift is at work in another project. Stop it first.".into());
            }
            (all.settings, all.home, all.project, all.clock) = (settings, Some(conversation.to_owned()), Some(project), clock);
            Ok(())
        })
    }

    fn night_project(&self, conversation: &str) -> Result<String, String> {
        if crate::peer_sync::is_mirror(conversation) {
            return Err("Set the night shift up on the computer that owns this conversation.".into());
        }
        if is_job(&self.data, conversation) {
            return Err("This is a night-shift job's own conversation. Set the shift up in the one where you work on the project.".into());
        }
        let folder = self.store.meta(conversation)?.workspace.filter(|folder| !folder.trim().is_empty()).ok_or("Give this conversation a project folder first.")?;
        night_copy::repo_of(Path::new(&folder))?;
        Ok(folder)
    }

    pub fn night_items(&self, conversation: &str) -> Result<Vec<night_list::Item>, String> {
        let project = self.night_project(conversation)?;
        let taken: Vec<String> = load(&self.data)?.jobs.into_iter().filter(|job| job.project == project).filter_map(|job| job.key).collect();
        Ok(night_list::open_items(Path::new(&project)).into_iter().filter(|item| !taken.contains(&item.key)).collect())
    }

    pub fn night_add(&self, conversation: &str, title: &str, detail: &str, done_when: Vec<String>, key: Option<String>) -> Result<(), String> {
        let project = self.night_project(conversation)?;
        if title.trim().is_empty() {
            return Err("Say what the job is.".into());
        }
        let from_list = key.and_then(|key| night_list::open_items(Path::new(&project)).into_iter().find(|item| item.key == key));
        let mut job = new_job(&project, title, detail, done_when, Source::You);
        if let Some(item) = from_list {
            (job.source, job.detail, job.key, job.list_file) = (Source::List, item.detail, Some(item.key), Some(item.file.to_owned()));
        }
        edit(&self.data, |all| {
            if all.jobs.iter().filter(|job| job.state == State::Waiting).count() >= MAX_WAITING {
                return Err(format!("There are already {MAX_WAITING} jobs waiting."));
            }
            if job.key.is_some() && all.jobs.iter().any(|known| known.project == project && known.key == job.key && !known.state.over()) {
                return Err("That entry is already on the night shift's list.".into());
            }
            if all.home.is_none() { (all.home, all.project) = (Some(conversation.to_owned()), Some(project.clone())); }
            all.jobs.push(job);
            Ok(())
        })
    }

    /// What a job changed, to look at before it is merged or thrown away.
    pub fn night_changes(&self, id: &str) -> Result<Changes, String> {
        let job = load(&self.data)?.jobs.into_iter().find(|job| job.id == id).ok_or("That job is no longer on the list.")?;
        let base = job.base.as_deref().ok_or("Nothing has been changed yet.")?;
        let expected = if job.state == State::Ready {
            Some(job.commit.as_deref().ok_or("The finished commit is missing. Check the branch in Git.")?)
        } else { None };
        let (patch, cut) = night_copy::patch_at(Path::new(&job.project), job.copy.as_deref().map(Path::new), id, base, expected)?;
        Ok(Changes { patch, cut })
    }

    /// The person takes a job off, tries it again, merges it or throws its work away.
    pub fn night_job(self: &Arc<Self>, id: &str, action: &str) -> Result<(), String> {
        let job = load(&self.data)?.jobs.into_iter().find(|job| job.id == id).ok_or("That job is no longer on the list.")?;
        if job.state.at_work() {
            return Err("The AIs are on this job now. Stop the night shift first.".into());
        }
        let project = Path::new(&job.project);
        match action {
            "merge" if job.state == State::Ready => {
                self.night_merge_now(&job, None)?;
                edit_job(&self.data, id, |job| { job.state = State::Merged; job.why = None; })
            }
            "retry" if job.state == State::SetAside => {
                night_copy::remove(&self.data, project, id, true)?;
                edit_job(&self.data, id, |job| {
                    (job.state, job.tries, job.nudges, job.ended, job.files) = (State::Waiting, 0, 0, None, 0);
                    (job.copy, job.base, job.commit, job.review, job.checks) = (None, None, None, None, None);
                })
            }
            "remove" => {
                if let Some(conversation) = &job.conversation { self.night_quiet(conversation); }
                // A merged branch's work is in the project; any other branch holds the only copy, which the person was asked about.
                night_copy::remove(&self.data, project, id, true)?;
                edit(&self.data, |all| { all.jobs.retain(|job| job.id != id); Ok(()) })
            }
            _ => Err("That can't be done with this job now.".into()),
        }
    }

    pub fn night_forget_lessons(&self) -> Result<(), String> {
        match std::fs::remove_file(self.data.join(LESSONS)) {
            Err(why) if why.kind() != std::io::ErrorKind::NotFound => Err(format!("The lessons could not be removed: {why}")),
            _ => Ok(()),
        }
    }
}

/// What the person reads in the morning.
fn report(shift: &Shift, jobs: &[Job]) -> String {
    let mine: Vec<&Job> = jobs.iter().filter(|job| job.started.is_some_and(|started| started >= shift.started)).collect();
    let mut text = format!("Night shift report: {} done, {} set aside. {}", shift.done, shift.set_aside, shift.why.as_deref().unwrap_or_default());
    for (state, heading) in [(State::Merged, "Merged"), (State::Ready, "Ready for you to merge"), (State::NeedsYou, "Waiting for your answer"), (State::SetAside, "Set aside"), (State::Waiting, "Not finished, still on the list")] {
        let found: Vec<&&Job> = mine.iter().filter(|job| job.state == state).collect();
        if found.is_empty() {
            continue;
        }
        text.push_str(&format!("\n\n**{heading}**"));
        for job in found {
            text.push_str(&format!("\n- {}", job.title));
            if matches!(state, State::Ready | State::Merged) {
                let review = job.review.as_ref().map_or("not reviewed by a second AI".into(), |review| format!("reviewed by {}", crate::prompt::label(&review.by)));
                let who = if job.who.is_empty() { String::new() } else { format!(", by {}", job.who.iter().map(|id| crate::prompt::label(id)).collect::<Vec<_>>().join(" and ")) };
                text.push_str(&format!(" ({} {}{who}, checks: {}, {review}, branch `{}`)", job.files, if job.files == 1 { "file" } else { "files" }, job.checks.as_deref().unwrap_or("none"), night_copy::branch(&job.id)));
            }
            if let Some(why) = &job.why {
                text.push_str(&format!(": {}", short(why, 300)));
            }
            for with in overlaps(job, jobs) {
                text.push_str(&format!("\n  - Changes the same files as “{}” ({}). Merge one, then try the project again before the other.", short(&with.title, 100), short(&with.files.join(", "), 200)));
            }
        }
    }
    text.push_str(&format!("\n\nTokens: {}. Nothing was pushed or published.", shift.tokens));
    text
}

/// The points a deleted conversation's job still needs are in its copy, so only the link goes.
pub fn forget_conversation(data: &Path, conversation: &str) {
    if is_job(data, conversation) {
        let _ = edit(data, |all| {
            for job in all.jobs.iter_mut().filter(|job| job.conversation.as_deref() == Some(conversation)) { job.conversation = None; }
            Ok(())
        });
    }
}

#[cfg(test)]
#[path = "night_shift_tests.rs"]
mod tests;
