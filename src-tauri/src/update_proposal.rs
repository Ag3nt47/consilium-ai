//! One proposed update: a single small change, made from what the project itself shows to be wrong
//! or open, tried and reviewed apart, and then followed until it is in the build that runs.
//!
//! 1. What to do comes from the project: a failing check on GitHub, an open entry of its own list,
//!    or the person's words. Consilium gathers the evidence: which checks fail in a fresh copy and
//!    how, and the last commits that touched the files the evidence names.
//! 2. One AI chooses at most six files, says in one sentence what it proposes, and writes the
//!    edits. They are tried in the copy. A failing check goes back to it with the lines that say
//!    why, at most twice.
//! 3. Another AI reviews the patch. What it finds goes back the same way.
//! 4. What passes comes back as one commit on `consilium/update-<id>`. The person reads it and is
//!    asked to merge it. From then on `outcome` says how far it is: merged, on GitHub, checked
//!    there, in a release, in the running build.
//!
//! Sending code to an AI, running the checks and merging each need the person's yes to a card with
//! the exact words. Pushing and releasing stay the person's.

use crate::candidate::{self, Council, Mind, Refused};
use crate::engine::Engine;
use crate::feature_approval::Approved;
use crate::night_copy;
use crate::restore::git;
use crate::store::{self, now_ms};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio_util::sync::CancellationToken;

pub const SWITCH: &str = "update_proposals";
pub const CHANGED: &str = "update-proposals/changed";
const FILE: &str = "update-proposals.json";
const KEPT: usize = 30;
const MOST_FILES: usize = 6;
const TITLE: usize = 200;
const DETAIL: usize = 900;
/// The first try and two repairs.
const TRIES: u32 = 3;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Source { Checks, List, You, Watch }

#[path = "proposal_watch.rs"]
mod watch;

/// What the proposal is about.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Subject {
    pub title: String,
    #[serde(default)]
    pub detail: String,
    pub source: Source,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum State { Working, Ready, Failed, Stopped, Merged }

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Tried {
    pub by: String,
    /// What went wrong. None for the one that passed.
    pub why: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Proposal {
    pub id: String,
    pub conversation: String,
    pub project: String,
    pub base: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watch_repo: Option<String>,
    pub subject: Subject,
    pub writers: Vec<String>,
    pub reviewer: Option<String>,
    pub checks: Vec<String>,
    pub state: State,
    pub started: u64,
    pub ended: Option<u64>,
    pub doing: String,
    /// The proposal in one sentence, in its writer's words.
    pub says: String,
    pub files: Vec<String>,
    /// What the checks said about the project before the change.
    pub before: String,
    pub tried: Vec<Tried>,
    /// What the checks said about the change.
    pub after: String,
    /// The reviewer's words, once it passed.
    pub review: Option<String>,
    pub why: Option<String>,
    pub commit: Option<String>,
    pub tokens: u64,
}

impl Proposal {
    fn job(&self) -> String { format!("update:{}", self.id) }
}

static FILES: Mutex<()> = Mutex::new(());
static ACTIVE: Mutex<Option<(String, CancellationToken)>> = Mutex::new(None);

/// Every proposal that is written down, for `stale_files`. One that cannot be read is an error.
pub fn owners(data: &Path) -> Result<Vec<crate::stale_files::Owner>, String> {
    let path = data.join(FILE);
    let all = crate::saved::read_json::<Vec<Proposal>>(&path).map_err(|fault| fault.of(&path))?.unwrap_or_default();
    Ok(all.into_iter().map(|one| crate::stale_files::Owner { job: one.job(), title: one.subject.title.clone(), merged: one.state == State::Merged, project: one.project.into() }).collect())
}

fn load(data: &Path) -> Result<Vec<Proposal>, String> {
    crate::saved::read_to_change(&data.join(FILE))
}

fn edit<T>(data: &Path, change: impl FnOnce(&mut Vec<Proposal>) -> Result<T, String>) -> Result<T, String> {
    let _guard = FILES.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = load(data)?;
    let out = change(&mut all)?;
    while all.len() > KEPT {
        let Some(at) = all.iter().position(|one| !matches!(one.state, State::Ready | State::Working)) else { break };
        all.remove(at);
    }
    store::write_atomic(&data.join(FILE), &serde_json::to_vec_pretty(&all).map_err(|e| e.to_string())?).map_err(|e| format!("The proposal could not be saved: {e}"))?;
    Ok(out)
}

fn active(id: &str) -> bool {
    ACTIVE.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|(running, _)| running == id)
}

fn line(text: &str, most: usize) -> String {
    let text = crate::redact::scrub(text).split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= most { text } else { format!("{}…", text.chars().take(most - 1).collect::<String>()) }
}

fn read_subject(value: &Value) -> Result<Subject, String> {
    let mut subject: Subject = serde_json::from_value(value.clone()).map_err(|_| "This proposal cannot be read.")?;
    (subject.title, subject.detail) = (line(&subject.title, TITLE), line(&subject.detail, DETAIL));
    if subject.source == Source::Watch {
        subject.title = "Repair one failing check on the approved commit".into();
        subject.detail.clear();
    }
    if subject.title.is_empty() { return Err("Say what should be proposed.".into()); }
    Ok(subject)
}

/// The card's words, from the action alone. What the subject says beyond its title is only told
/// to the AIs; it decides nothing about what runs.
pub fn words(action: &Value) -> Result<String, String> {
    if action["do"] == "merge" { return candidate::merge_words(action); }
    let subject = read_subject(&action["subject"])?;
    let list = |name: &str| action[name].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect::<Vec<_>>();
    let text = |name: &str| action[name].as_str().filter(|text| !text.is_empty()).ok_or_else(|| format!("no {name}"));
    let (writers, checks) = (list("writers"), list("checks"));
    if writers.is_empty() { return Err("no AI to write it".into()); }
    let prefix = if subject.source == Source::Watch { watch::terms(action)? } else { String::new() };
    let checks = if checks.is_empty() { "no checks run, because this project has none Consilium knows".into() } else { format!("its checks (`{}`) run there up to {} times, on what the AI wrote and with your rights", checks.join("`, `"), TRIES + 1) };
    // The text under the title goes along; the list it comes from may be long, so its beginning stands here.
    let note = match subject.detail.chars().count() {
        0 => String::new(),
        size => format!(", the note “{}” ({size} characters)", line(&subject.detail, 120)),
    };
    let review = match action["reviewer"].as_str() { Some(id) => format!("{} reads the patch and reviews it", crate::prompt::label(id)), None => "no second AI is there to review it".into() };
    Ok(format!(
        "{prefix}write one small change for “{}”. {} may ask for up to {MOST_FILES} source files of {} (commit {}) and is sent them{note}, the last commits about them and what the checks say. The change is tried in a copy: {checks}. Then {review}. Your own files stay as they are",
        subject.title, candidate::names(&writers), text("project")?, text("base")?.get(..10).unwrap_or_default()))
}

pub fn approved(engine: &Arc<Engine>, ok: Approved) {
    let conversation = ok.conversation().to_owned();
    let said = if ok.action()["do"] == "merge" {
        candidate::merge(engine, &ok).map(|()| {
            let id = ok.action()["run"].as_str().unwrap_or_default();
            // It is merged by now, whatever happens to the list.
            let noted = edit(&engine.data, |all| { if let Some(one) = all.iter_mut().find(|one| one.id == id) { one.state = State::Merged; } Ok(()) });
            engine.ui.signal(CHANGED, &json!({ "id": id }));
            format!("Merged. Its panel shows when it is on GitHub, checked there and in a release.{}", noted.err().map(|why| format!(" The list could not be brought up to date: {why}")).unwrap_or_default())
        })
    } else {
        let mind = Arc::new(Council { engine: engine.clone(), conversation: conversation.clone() });
        let action = ok.action();
        read_subject(&action["subject"])
            .and_then(|subject| crate::ci::draft::validate(Path::new(action["project"].as_str().unwrap_or_default()), action["base"].as_str().unwrap_or_default(), &subject))
            .and_then(|()| begin(engine, &conversation, action, mind))
            .map(|()| if action["subject"]["source"] == "watch" {
                "Watching this commit for up to one hour. Stop it at any time in Proposed updates.".to_owned()
            } else { "The proposal is being written. Its panel shows how far it is.".to_owned() })
    };
    let _ = engine.note(&conversation, &match said { Ok(text) => text, Err(why) => format!("Nothing was done: {why}") });
}

/// Starts what was approved. Called by `approved` alone, and by the tests with made-up AIs.
fn begin(engine: &Arc<Engine>, conversation: &str, action: &Value, mind: Arc<dyn Mind>) -> Result<(), String> {
    let list = |name: &str| action[name].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect::<Vec<_>>();
    let text = |name: &str| action[name].as_str().unwrap_or_default().to_owned();
    let subject = read_subject(&action["subject"])?;
    let watch_repo = if subject.source == Source::Watch {
        watch::terms(action)?;
        Some(text("watch_repo"))
    } else { None };
    let doing = if watch_repo.is_some() { "Waiting for GitHub checks" } else { "Making the copy" };
    let one = Proposal {
        id: uuid::Uuid::new_v4().simple().to_string(), conversation: conversation.into(), project: text("project"), base: text("base"),
        subject, watch_repo, writers: list("writers"), reviewer: action["reviewer"].as_str().map(str::to_owned), checks: list("checks"),
        state: State::Working, started: now_ms(), ended: None, doing: doing.into(), says: String::new(), files: vec![], before: String::new(),
        tried: vec![], after: String::new(), review: None, why: None, commit: None, tokens: 0,
    };
    let stop = CancellationToken::new();
    {
        let mut active = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
        if active.is_some() { return Err("Another proposal is being written.".into()); }
        edit(&engine.data, |all| { all.push(one.clone()); Ok(()) })?;
        *active = Some((one.id.clone(), stop.clone()));
    }
    engine.ui.signal(CHANGED, &json!({ "id": one.id }));
    let owner = engine.clone();
    engine.background(async move {
        let id = one.id.clone();
        let (handle, work) = (tokio::runtime::Handle::current(), owner.clone());
        let done = tokio::task::spawn_blocking(move || handle.block_on(whole(&work, one, mind, stop))).await;
        if done.is_err() {
            let _ = edit(&owner.data, |all| { if let Some(one) = all.iter_mut().find(|one| one.id == id && one.state == State::Working) { over(one, State::Failed, Some("Something in it failed.".into())); } Ok(()) });
        }
        *ACTIVE.lock().unwrap_or_else(|e| e.into_inner()) = None;
        owner.ui.signal(CHANGED, &json!({ "id": id }));
    });
    Ok(())
}

fn over(one: &mut Proposal, state: State, why: Option<String>) {
    (one.state, one.why, one.ended) = (state, why, Some(now_ms()));
    one.doing.clear();
}

async fn whole(engine: &Arc<Engine>, one: Proposal, mind: Arc<dyn Mind>, stop: CancellationToken) {
    // Ends the watch below too, should anything in here fail.
    let _ends = stop.clone().drop_guard();
    let (job, project, conversation) = (one.job(), PathBuf::from(&one.project), one.conversation.clone());
    let watch = tokio::spawn(candidate::until_stopped(engine.clone(), SWITCH, one.started, stop.clone()));
    let mut work = Work { engine: engine.clone(), one, mind, stop, copy: PathBuf::new() };
    let gate = if work.one.subject.source == Source::Watch {
        watch::wait(&work).await
    } else { Ok(()) };
    let waiting = gate.is_err();
    let ended = match gate { Ok(()) => work.go().await, Err(why) => Err(why) };
    let stopped = work.stop.is_cancelled();
    work.stop.cancel();
    let said = watch.await.ok().flatten();
    match ended {
        Ok(()) => over(&mut work.one, State::Ready, None),
        Err(_) if stopped => over(&mut work.one, State::Stopped, Some(said.unwrap_or_else(|| "You stopped it.".into()))),
        Err(why) if waiting => over(&mut work.one, State::Stopped, Some(why)),
        Err(why) => over(&mut work.one, State::Failed, Some(why)),
    }
    if work.one.state != State::Ready { work.one.commit = None; }
    work.save();
    if let Err(why) = night_copy::remove(&engine.data, &project, &job, false) {
        eprintln!("update proposal: {why}");
    }
    let one = &work.one;
    let text = match one.state {
        State::Ready => format!("Proposed update, “{}”: {} It changes {}. Checks: {}. {} It is on the branch `{}`; read it and merge it from its panel, if you want it.",
            one.subject.title, one.says, one.files.join(", "), one.after,
            one.reviewer.as_ref().filter(|_| one.review.is_some()).map_or("No second AI reviewed it.".into(), |id| format!("Reviewed by {}.", crate::prompt::label(id))), night_copy::branch(&job)),
        _ => format!("Proposed update, “{}”: {}", one.subject.title, one.why.as_deref().unwrap_or("Nothing came of it.")),
    };
    let _ = engine.note(&conversation, &text);
}

struct Work {
    engine: Arc<Engine>,
    one: Proposal,
    mind: Arc<dyn Mind>,
    stop: CancellationToken,
    copy: PathBuf,
}

const WRITER: &str = "You propose one small update to a project. You have no tools: everything you need is in the messages, and your answers are read by a program. \
Work from the evidence, not from taste. Make the smallest change that settles the matter, keep the project's own style, add or change a test when there is a place for one, and never weaken or skip a check.";

impl Work {
    fn save(&self) {
        let one = self.one.clone();
        if let Err(why) = edit(&self.engine.data, |all| { if let Some(saved) = all.iter_mut().find(|saved| saved.id == one.id) { *saved = one; } Ok(()) }) {
            eprintln!("update proposal: {why}");
        }
        self.engine.ui.signal(CHANGED, &json!({ "id": self.one.id }));
    }

    fn doing(&mut self, text: &str) -> Result<(), String> {
        if self.stop.is_cancelled() { return Err("stopped".into()); }
        self.one.doing = text.into();
        self.save();
        Ok(())
    }

    async fn ask(&mut self, who: &[String], system: &str, prompt: &str) -> Result<(String, String), String> {
        let (by, reply) = candidate::ask_one(self.mind.as_ref(), who, 0, system, prompt, &self.stop).await?;
        self.one.tokens += reply.usage.as_ref().map_or(0, |usage| usage.total_tokens);
        Ok((by, reply.text))
    }

    async fn go(&mut self) -> Result<(), String> {
        self.doing("Making the copy")?;
        let project = PathBuf::from(&self.one.project);
        let (copy, base) = night_copy::make(&self.engine.data, &project, &self.one.job())?;
        self.copy = copy;
        if base != self.one.base {
            return Err("The project has moved on since you approved this. Ask for it again.".into());
        }
        self.doing("Running the checks on the project as it is")?;
        let failing = match candidate::check(&self.engine.data, &self.copy, None, &self.one.checks, &self.stop).await {
            Ok(said) => { self.one.before = said; None }
            Err(Refused::Failed { check, evidence }) => { self.one.before = format!("`{check}` fails: {evidence}"); Some(check) }
            Err(Refused::Not(why)) => return Err(why),
        };
        night_copy::back_to(&self.copy, &base)?;
        if matches!(self.one.subject.source, Source::Checks | Source::Watch) && failing.is_none() && !self.one.checks.is_empty() {
            return Err("The checks pass on this computer, so there is nothing here to show the fault with. It may only happen on GitHub's other systems.".into());
        }
        if self.one.subject.source == Source::Watch {
            if !failing.as_ref().is_some_and(|name| self.one.checks.contains(name)) {
                return Err("No approved project check reproduced this failure.".into());
            }
            watch::recheck(self)?;
        }
        self.doing("Choosing the files")?;
        let mut asked = self.evidence()?;
        let writers = self.one.writers.clone();
        let (by, answer) = self.ask(&writers, WRITER, &format!("{asked}\n\nAnswer with two lines and nothing else:\nFILES: <up to {MOST_FILES} files you need to read or change, separated by commas; a new file may be named too>\nPROPOSAL: <one sentence: what you will change, and why it settles this>")).await?;
        let known = candidate::tracked(&self.copy)?;
        let (files, says) = chosen(&answer, &known)?;
        (self.one.files, self.one.says) = (files, says);
        let present: Vec<String> = self.one.files.iter().filter(|file| known.contains(file)).cloned().collect();
        asked.push_str(&format!("\n\nYou proposed: {}\n{}\nThe files:\n{}", self.one.says, self.history(&present), candidate::sources(&self.copy, &present)?));
        // The one that chose goes on; the others stand in when it cannot.
        let mut who = writers;
        if let Some(at) = who.iter().position(|id| *id == by) { who.rotate_left(at); }
        let mut said = String::new();
        for attempt in 1..=TRIES {
            self.doing(&if attempt == 1 { "Writing the change".to_owned() } else { format!("Repairing it ({} of {})", attempt - 1, TRIES - 1) })?;
            let (by, answer) = self.ask(&who, &format!("{WRITER}\n\n{}", candidate::HOW_TO_EDIT), &format!("{asked}{said}\n\nWrite the edits now, and nothing else.")).await?;
            match self.attempt(&answer, failing.as_deref()).await? {
                None => { self.one.tried.push(Tried { by, why: None }); return self.deliver(); }
                Some(why) => {
                    self.one.tried.push(Tried { by, why: Some(why.clone()) });
                    self.save();
                    said = format!("\n\nYour last edits were tried and did not pass: {why}\nThe files are again as shown above. This is what you wrote:\n{}", crate::redact::scrub(&answer).chars().take(20_000).collect::<String>());
                }
            }
        }
        Err(format!("It did not pass after {TRIES} tries. The last time: {}", self.one.tried.last().and_then(|tried| tried.why.as_deref()).unwrap_or_default()))
    }

    /// Tries one answer. None when it passed; otherwise what its writer has to answer for.
    async fn attempt(&mut self, answer: &str, failing: Option<&str>) -> Result<Option<String>, String> {
        let base = self.one.base.clone();
        night_copy::back_to(&self.copy, &base)?;
        let written = candidate::edits(answer).and_then(|edits| candidate::apply(&self.copy, &edits, Some(&self.one.files)));
        if let Err(why) = written { return Ok(Some(why)); }
        let commit = night_copy::commit(&self.copy, &self.one.says)?;
        if commit == base { return Ok(Some("The edits change nothing.".into())); }
        self.doing("Running the checks on the change")?;
        let mut checked = if self.one.subject.source == Source::Watch {
            candidate::check_all(&self.engine.data, &self.copy, &self.one.checks, &self.stop).await
        } else {
            candidate::check(&self.engine.data, &self.copy, Some(&base), &self.one.checks, &self.stop).await
        };
        // Compared with the start, a check that failed before does not count. Here it is the work itself.
        if checked.is_ok() && failing.is_some() && self.one.subject.source == Source::Checks {
            checked = candidate::check(&self.engine.data, &self.copy, None, &self.one.checks, &self.stop).await;
        }
        night_copy::back_to(&self.copy, &commit)?;
        match checked {
            Ok(said) => self.one.after = said,
            Err(Refused::Failed { check, evidence }) => return Ok(Some(format!("`{check}` fails: {evidence}"))),
            Err(Refused::Not(why)) => return Err(why),
        }
        self.one.commit = Some(commit.clone());
        let Some(reviewer) = self.one.reviewer.clone() else { return Ok(None) };
        self.doing("Being reviewed")?;
        let patch = candidate::patch(&self.copy, &base, &commit, 60_000)?;
        let prompt = format!(
            "Another AI proposes this update.\nThe matter: {}\n{}\nIt says: {}\nChecks before: {}\nChecks after: {}\n\nThe patch:\n{}\n\nDoes it settle the matter? What breaks at the edges? Is a test only made to pass? Does it change anything it should not?\n\
End with one of these lines:\nREVIEW: pass\nREVIEW: fix\nAfter `fix`, list what must change, one a line, with the file. Only real faults, not taste.",
            self.one.subject.title, self.one.subject.detail, self.one.says, self.one.before, self.one.after, crate::redact::scrub(&patch));
        let review = self.ask(&[reviewer], "You are the second pair of eyes on a small change. You have no tools. Assume nothing that is not shown.", &prompt).await;
        match review {
            Ok((_, text)) => match crate::night_shift::verdict(&text) {
                Some((true, said)) => { self.one.review = Some(if said.is_empty() { "It passed.".into() } else { said }); Ok(None) }
                Some((false, said)) => Ok(Some(format!("The review found: {said}"))),
                // A configured reviewer must make an explicit decision; prose without a verdict
                // cannot silently turn an unreviewed patch into a proposal ready for approval.
                None => Ok(Some("The reviewer did not give an explicit pass or fix verdict.".into())),
            },
            Err(why) if self.stop.is_cancelled() => Err(why),
            // Only a proposal approved without a reviewer may skip the review.
            Err(_) => Err("The selected reviewer could not answer. Start a new proposal to try again.".into()),
        }
    }

    fn deliver(&mut self) -> Result<(), String> {
        if self.one.subject.source == Source::Watch {
            if self.one.review.is_none() { return Err("No second AI confirmed this repair.".into()); }
            watch::recheck(self)?;
        }
        let tip = self.one.commit.take().ok_or("nothing was made")?;
        let commit = candidate::as_one_step(&self.copy, &tip, &self.one.base, &self.one.says)?;
        self.one.files = git(&self.copy, &["-c", "core.quotePath=false", "diff", "--name-only", "--no-renames", &self.one.base, &commit])?.lines().map(str::to_owned).collect();
        night_copy::deliver(Path::new(&self.one.project), &self.copy, &self.one.job(), &commit)?;
        self.one.commit = Some(commit);
        Ok(())
    }

    /// The matter, what the checks say, the last commits, and the names of the files.
    fn evidence(&self) -> Result<String, String> {
        let one = &self.one;
        let mut text = format!("The matter: {}\n", one.subject.title);
        if !one.subject.detail.is_empty() { text.push_str(&format!("{}\n", one.subject.detail)); }
        text.push_str(&format!("\nThe project's checks, run on it as it is: {}\n", one.before));
        let log = git(&self.copy, &["log", "-8", "--no-merges", "--no-color", "--stat=100", "--format=%h %s"])?;
        text.push_str(&format!("\nThe last commits:\n{}\n", cut(&crate::redact::scrub(&log), 5_000)));
        let known = candidate::tracked(&self.copy)?;
        text.push_str(&format!("\nThe files of the project, the likeliest first:\n{}", listed(&known, &format!("{} {} {}", one.subject.title, one.subject.detail, one.before))));
        Ok(text)
    }

    /// The newest changes to exactly these files.
    fn history(&self, files: &[String]) -> String {
        if files.is_empty() { return String::new(); }
        let mut args = vec!["log", "-3", "--no-merges", "--no-color", "--no-ext-diff", "--no-textconv", "--unified=2", "-p", "--format=commit %h %s", "--"];
        args.extend(files.iter().map(String::as_str));
        git(&self.copy, &args).map(|log| format!("\nThe last changes to them:\n{}\n", cut(&crate::redact::scrub(&log), 14_000))).unwrap_or_default()
    }
}

fn cut(text: &str, most: usize) -> &str {
    if text.len() <= most { return text; }
    &text[..text[..text.floor_char_boundary(most)].rfind('\n').unwrap_or(0)]
}

/// The file names, those the evidence speaks of first, as many as fit.
fn listed(known: &[String], evidence: &str) -> String {
    let said = evidence.to_lowercase();
    let words: Vec<&str> = said.split(|c: char| !c.is_alphanumeric()).filter(|word| word.len() > 3).collect();
    let mut all: Vec<(usize, &String)> = known.iter().map(|name| {
        let lower = name.to_lowercase();
        let named = usize::from(said.contains(lower.as_str())) * 100 + usize::from(said.contains(lower.rsplit('/').next().unwrap_or(&lower))) * 20;
        (named + words.iter().filter(|word| lower.contains(**word)).count(), name)
    }).collect();
    all.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
    let mut text = String::new();
    for (at, (_, name)) in all.iter().enumerate() {
        if text.len() + name.len() > 14_000 {
            text.push_str(&format!("… and {} more", all.len() - at));
            break;
        }
        text.push_str(name);
        text.push('\n');
    }
    text
}

/// The files and the sentence of the first answer.
fn chosen(answer: &str, known: &[String]) -> Result<(Vec<String>, String), String> {
    let after = |mark: &str| answer.lines().find_map(|line| crate::prompt::strip_prefix_ci(line.trim().trim_start_matches(['*', '-', ' ']), mark)).map(|text| text.trim().trim_matches('*').trim().to_owned());
    let mut files: Vec<String> = after("FILES:").unwrap_or_default().split(',').map(|name| name.trim().trim_matches(['`', '"', '\'']).to_owned()).filter(|name| !name.is_empty()).collect();
    files.sort();
    files.dedup();
    if files.is_empty() || files.len() > MOST_FILES {
        return Err(format!("The AI named {} files; one to {MOST_FILES} are needed for one small change.", files.len()));
    }
    for file in &files { candidate::plain_name(file)?; }
    if !files.iter().any(|file| known.contains(file)) {
        return Err("None of the files the AI named is in the project.".into());
    }
    let says = line(&after("PROPOSAL:").unwrap_or_default(), 300);
    if says.is_empty() { return Err("The AI did not say what it proposes.".into()); }
    Ok((files, says))
}

/// One stage on the way to the build that runs.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Step {
    pub name: &'static str,
    /// "done", "waiting" or "failed".
    pub state: &'static str,
    pub detail: String,
}

/// How far a merged change is. Read from Git as it was last fetched and from the checks Consilium
/// already watches, so looking costs nothing and asks nobody.
fn outcome(one: &Proposal) -> Vec<Step> {
    let (Some(commit), Ok(repo)) = (one.commit.as_deref(), night_copy::repo_of(Path::new(&one.project))) else { return vec![] };
    let holds = |tip: &str| git(&repo, &["merge-base", "--is-ancestor", commit, tip]).is_ok();
    let step = |name, done: bool, detail: String| Step { name, state: if done { "done" } else { "waiting" }, detail };
    let merged = holds("HEAD");
    let main = git(&repo, &["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"]).unwrap_or_else(|_| "origin/main".into());
    let there = git(&repo, &["rev-parse", "--verify", "--quiet", &main]).is_ok();
    let shared = there && holds(&main);
    let mut steps = vec![
        step("Merged", merged, if merged { "It is in the branch you have open.".into() } else { "It is on its own branch.".into() }),
        step("On GitHub", shared, if shared { format!("It is in {main}.") } else if there { format!("It is not in {main}, as this computer last fetched it. Pushing is yours to do.") } else { "This project has no copy on GitHub that this computer knows of.".into() }),
    ];
    let checks = crate::ci::cached_in(Path::new(&one.project)).into_iter().find(|status| Path::new(&status.path) == repo && status.commit.as_deref().is_some_and(holds));
    steps.push(match checks {
        Some(status) if status.state == "pass" => step("Checked there", true, format!("The checks of {} passed.", status.commit.unwrap_or_default())),
        Some(status) if status.state == "fail" => Step { name: "Checked there", state: "failed", detail: format!("Failed: {}", status.failed.join(", ")) },
        Some(_) => step("Checked there", false, "The checks are running.".into()),
        None => step("Checked there", false, "Nothing is known yet.".into()),
    });
    let release = git(&repo, &["tag", "--contains", commit, "--sort=version:refname"]).unwrap_or_default().lines()
        .find(|tag| tag.trim_start_matches('v').starts_with(|c: char| c.is_ascii_digit())).map(str::to_owned);
    steps.push(step("Released", release.is_some(), release.map_or("No release this computer knows of has it.".into(), |tag| format!("{tag} is the first that has it."))));
    // Only where the project is Consilium itself does it know this commit.
    let build = crate::build_id::Build::this();
    let id = build.commit.trim_end_matches("+dirty");
    if !id.is_empty() && git(&repo, &["cat-file", "-e", &format!("{id}^{{commit}}")]).is_ok() {
        let runs = holds(id);
        steps.push(step("Running here", runs, if runs { format!("This Consilium, {}, has it.", build.label()) } else { format!("This Consilium, {}, does not have it yet.", build.label()) }));
    }
    steps
}

#[derive(Debug, Serialize)]
pub struct Shown {
    #[serde(flatten)]
    pub proposal: Proposal,
    pub outcome: Vec<Step>,
}

#[derive(Debug, Serialize)]
pub struct View {
    pub proposals: Vec<Shown>,
    pub running: Option<String>,
    pub project: Option<String>,
    pub problem: Option<String>,
    /// What could be proposed for, the most urgent first.
    pub subjects: Vec<Subject>,
    pub ready: Vec<String>,
    pub checks: Vec<String>,
}

pub fn view(engine: &Arc<Engine>, conversation: Option<&str>) -> Result<View, String> {
    let mut all: Vec<Proposal> = crate::saved::read_to_show(&engine.data.join(FILE));
    let left: Vec<(String, String)> = all.iter().filter(|one| one.state == State::Working && !active(&one.id)).map(|one| (one.job(), one.project.clone())).collect();
    if !left.is_empty() {
        for (job, project) in &left { let _ = night_copy::remove(&engine.data, Path::new(project), job, false); }
        all = edit(&engine.data, |all| {
            for one in all.iter_mut().filter(|one| one.state == State::Working && !active(&one.id)) { over(one, State::Stopped, Some("Consilium was closed while it was being written.".into())); }
            Ok(all.clone())
        })?;
    }
    all.reverse();
    let project = conversation.ok_or("Open a conversation first.".to_owned()).and_then(|id| candidate::project_of(engine, id));
    let (project, problem) = match project { Ok(project) => (Some(project), None), Err(why) => (None, Some(why)) };
    let running = ACTIVE.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|(id, _)| id.clone());
    Ok(View {
        proposals: all.into_iter().map(|proposal| Shown { outcome: if matches!(proposal.state, State::Ready | State::Merged) { outcome(&proposal) } else { vec![] }, proposal }).collect(),
        running, problem,
        subjects: project.as_deref().map(|project| subjects(Path::new(project))).unwrap_or_default(),
        ready: conversation.map(|id| candidate::ready(engine, id)).unwrap_or_default(),
        checks: project.as_deref().map(|project| candidate::check_names(&candidate::checks_of(&engine.data, Path::new(project)))).unwrap_or_default(),
        project,
    })
}

fn subjects(project: &Path) -> Vec<Subject> {
    let mut all: Vec<Subject> = crate::ci::draft::current(project).into_iter().collect();
    all.extend(crate::night_list::open_items(project).into_iter().filter(|item| item.not_alone.is_none()).take(12)
        .map(|item| Subject { title: line(&item.title, TITLE), detail: line(&item.detail, DETAIL), source: Source::List }));
    all
}

/// Puts the proposal before the person as a card. Returns the card's mark.
pub fn ask(engine: &Arc<Engine>, conversation: &str, subject: Subject, writer: &str) -> Result<String, String> {
    let subject = read_subject(&serde_json::to_value(subject).map_err(|e| e.to_string())?)?;
    let project = candidate::project_of(engine, conversation)?;
    let base = git(Path::new(&project), &["rev-parse", "--verify", "HEAD"]).map_err(|_| "This project has no commit yet.")?;
    crate::ci::draft::validate(Path::new(&project), &base, &subject)?;
    let ready = candidate::ready(engine, conversation);
    if !ready.iter().any(|id| id == writer) {
        return Err(format!("{} cannot answer now.", crate::prompt::label(writer)));
    }
    let reviewer = ready.iter().find(|id| *id != writer);
    let checks = candidate::check_names(&candidate::checks_of(&engine.data, Path::new(&project)));
    let mut action = json!({ "do": "run", "project": project, "base": base, "subject": subject, "writers": [writer], "reviewer": reviewer, "checks": checks });
    if subject.source == Source::Watch {
        action["watch_repo"] = json!(watch::origin(Path::new(&project))?);
        watch::terms(&action)?;
    }
    crate::feature_approval::ask(engine, conversation, SWITCH, action)
}

fn find(engine: &Engine, id: &str) -> Result<Proposal, String> {
    load(&engine.data)?.into_iter().find(|one| one.id == id).ok_or_else(|| "That proposal is no longer kept.".into())
}

#[tauri::command]
pub async fn update_proposal_view(state: tauri::State<'_, crate::AppState>, conversation: Option<String>) -> Result<View, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || view(&engine, conversation.as_deref())).await
}

#[tauri::command]
pub async fn update_proposal_ask(state: tauri::State<'_, crate::AppState>, conversation: String, subject: Subject, writer: String) -> Result<String, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || ask(&engine, &conversation, subject, &writer)).await
}

#[tauri::command]
pub async fn update_proposal_stop(id: String) -> Result<(), String> {
    match ACTIVE.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        Some((running, stop)) if *running == id => { stop.cancel(); Ok(()) }
        _ => Err("That proposal is not being written now.".into()),
    }
}

#[tauri::command]
pub async fn update_proposal_patch(state: tauri::State<'_, crate::AppState>, id: String) -> Result<crate::night_shift::Changes, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        let one = find(&engine, &id)?;
        let commit = one.commit.as_deref().ok_or("There is no commit to review.")?;
        let (patch, cut) = night_copy::patch_at(Path::new(&one.project), None, &one.job(), &one.base, Some(commit))?;
        Ok(crate::night_shift::Changes { patch, cut })
    }).await
}

fn ask_merge(engine: &Arc<Engine>, id: &str) -> Result<String, String> {
    let one = find(engine, id)?;
    let commit = one.commit.as_deref().filter(|_| one.state == State::Ready).ok_or("There is nothing to merge.")?;
    crate::feature_approval::ask(engine, &one.conversation, SWITCH, candidate::merge_action(&one.id, &one.job(), &one.project, commit, &one.says)?)
}

/// Asks the person to merge it. The card has the exact commits.
#[tauri::command]
pub async fn update_proposal_merge(state: tauri::State<'_, crate::AppState>, id: String) -> Result<String, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || ask_merge(&engine, &id)).await
}

/// Takes a proposal off the list, and its branch with it unless somebody went on working there.
#[tauri::command]
pub async fn update_proposal_remove(state: tauri::State<'_, crate::AppState>, id: String) -> Result<(), String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        if active(&id) { return Err("Stop it first.".into()); }
        let one = find(&engine, &id)?;
        candidate::forget(&engine, &one.project, &one.job(), one.commit.as_deref())?;
        edit(&engine.data, |all| { all.retain(|one| one.id != id); Ok(()) })
    }).await
}

#[cfg(test)]
#[path = "update_proposal_tests.rs"]
mod tests;
