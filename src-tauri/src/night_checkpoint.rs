//! Where a night-shift job stands, in one small file: what whoever goes on with it has to know.
//!
//! An AI that takes a job over reads it instead of working the state out from the conversation. That
//! matters most for a model on this computer: its window holds little of what was said, and the
//! cloud AI that began the work is out of allowance and cannot be asked. The same file survives a
//! restart, an update of the app and a lost connection.
//!
//! Everything in it is read from Git, the mission and the commands that ran. Nothing in it is an
//! AI's claim.

use crate::night_copy;
use crate::night_shift::{Job, State};
use crate::restore::git;
use crate::store::{self, Event};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const FOLDER: &str = "night-checkpoints";
/// A model on this computer has to have room left to work.
const MOST: usize = 2_400;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Checkpoint {
    pub job: String,
    pub title: String,
    pub project: String,
    /// The copy the work is in.
    pub copy: String,
    /// The commit it started from, and the one it is at.
    pub base: String,
    pub commit: String,
    pub requirements: Vec<String>,
    /// The commits made so far, oldest first.
    pub steps: Vec<String>,
    /// Every file that differs from the start, and those of them that no commit holds yet.
    pub changed: Vec<String>,
    pub uncommitted: Vec<String>,
    /// Commands that failed and did not succeed since, and those that were cut off.
    pub failures: Vec<String>,
    pub cut_off: Vec<String>,
    /// What the last claim that it was finished left open, or why the last try did not count.
    pub blockers: Vec<String>,
    pub next: String,
    pub at: u64,
}

fn path(data: &Path, job: &str) -> PathBuf {
    data.join(FOLDER).join(format!("{job}.json"))
}

fn few(text: &str) -> String {
    let line = crate::redact::scrub(text).split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= 240 { line } else { format!("{}…", line.chars().take(239).collect::<String>()) }
}

/// Reads the state as it is now. None when the job has no copy.
pub fn take(data: &Path, job: &Job, events: &[Event]) -> Option<Checkpoint> {
    let (copy, base) = (job.copy.as_deref()?, job.base.as_deref()?);
    let at = Path::new(copy);
    let changed = night_copy::touched(at, base).ok()?;
    let uncommitted = night_copy::touched(at, "HEAD").unwrap_or_default();
    let steps: Vec<String> = git(at, &["log", "--reverse", "--no-merges", "--format=%s", &format!("{base}..HEAD")]).unwrap_or_default().lines().map(few).collect();
    let mission = job.conversation.as_deref().and_then(|id| crate::mission::active(data, id));
    let requirements = mission.as_ref().map(|mission| mission.done_when.clone()).filter(|all| !all.is_empty()).unwrap_or_else(|| job.done_when.clone());
    let done = crate::mission::outcomes(events, job.started.unwrap_or(0));
    let mut blockers: Vec<String> = mission.and_then(|mission| mission.report).map(|report| report.gaps).unwrap_or_default().iter().map(|gap| few(gap)).collect();
    blockers.extend(job.why.as_deref().map(few));
    let next = if !blockers.is_empty() {
        "Settle what is open below, then show it with a command.".into()
    } else if let Some(failed) = done.failed.last() {
        format!("Find out why `{failed}` fails, and mend it.")
    } else if !uncommitted.is_empty() {
        "Read the changes that are not committed (`git diff HEAD`), test them, and commit them.".into()
    } else if !changed.is_empty() {
        "Compare the commits with the requirements, do what is missing, and show each requirement with a command.".into()
    } else {
        "Nothing is changed yet. Read the files the job is about, then begin.".into()
    };
    Some(Checkpoint {
        job: job.id.clone(), title: job.title.clone(), project: job.project.clone(), copy: copy.into(), base: base.into(),
        commit: git(at, &["rev-parse", "HEAD"]).unwrap_or_default(), requirements, steps, changed, uncommitted, failures: done.failed, cut_off: done.cut_off, blockers, next, at: store::now_ms(),
    })
}

/// Takes it and keeps it. The words go into what the next AI is asked; empty when there is nothing
/// to say, which stops no job.
pub fn hand_over(data: &Path, job: &Job, events: &[Event]) -> String {
    let Some(now) = take(data, job, events) else { return String::new() };
    let text = words(&now);
    keep(data, &now);
    text
}

/// Keeps `now`, unless only the time differs from what is kept.
fn keep(data: &Path, now: &Checkpoint) {
    if read(data, &now.job).is_some_and(|known| Checkpoint { at: now.at, ..known } == *now) {
        return;
    }
    let kept = std::fs::create_dir_all(data.join(FOLDER)).map_err(|e| e.to_string())
        .and_then(|()| serde_json::to_vec_pretty(now).map_err(|e| e.to_string()))
        .and_then(|bytes| store::write_atomic(&path(data, &now.job), &bytes).map_err(|e| e.to_string()));
    if let Err(why) = kept {
        eprintln!("night shift: a checkpoint could not be saved: {why}");
    }
}

pub fn read(data: &Path, job: &str) -> Option<Checkpoint> {
    crate::saved::read_json(&path(data, job)).ok().flatten()
}

pub fn forget(data: &Path, job: &str) {
    let _ = std::fs::remove_file(path(data, job));
}

/// Removes the ones whose job is off the list or merged.
pub fn tidy(data: &Path, jobs: &[Job]) {
    for file in std::fs::read_dir(data.join(FOLDER)).into_iter().flatten().flatten() {
        let name = file.file_name().to_string_lossy().into_owned();
        let Some(id) = name.strip_suffix(".json") else { continue };
        if !jobs.iter().any(|job| job.id == id && job.state != State::Merged) {
            forget(data, id);
        }
    }
}

fn words(now: &Checkpoint) -> String {
    let mut text = format!("\n\nWHERE IT STANDS (read by Consilium from Git and the commands that ran, not from anyone's word)\nStarted from commit {}; now at {}.",
        now.base.get(..10).unwrap_or(&now.base), if now.commit == now.base { "the same one".into() } else { now.commit.get(..10).unwrap_or(&now.commit).to_owned() });
    let mut part = |title: &str, all: &[String], most: usize| {
        if all.is_empty() { return; }
        // The newest matter most, so the oldest are left out.
        let skipped = all.len().saturating_sub(most);
        let mut lines = format!("\n{title}:");
        if skipped > 0 { lines.push_str(&format!("\n- ({skipped} earlier ones left out)")); }
        for one in &all[skipped..] { lines.push_str(&format!("\n- {one}")); }
        if text.len() + lines.len() < MOST { text.push_str(&lines); } else { text.push_str(&format!("\n{title}: {}, too many to list here.", all.len())); }
    };
    part("Open", &now.blockers, 6);
    part("Required", &now.requirements, 12);
    part("Failed and not solved since", &now.failures, 4);
    part("Cut off partway, outcome unknown", &now.cut_off, 3);
    part("Committed so far", &now.steps, 10);
    part("Changed, not committed", &now.uncommitted, 20);
    text.push_str(&format!("\nNext: {}", now.next));
    text
}

#[cfg(test)]
#[path = "night_checkpoint_tests.rs"]
mod tests;
