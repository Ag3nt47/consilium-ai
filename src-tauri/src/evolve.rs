//! Better code by trial and measurement: small variations of a few chosen files, each made apart
//! from the project, checked, measured, and kept only when it measures better.
//!
//! One run: the person names the files, what they want, and a command that measures it. The AIs
//! propose changes (chat access, no tools), Consilium tries each in a copy of the project, and the
//! best ones are varied and combined for a few rounds. The winner is measured again beside the
//! start before it counts, and comes back as one commit on a branch, `consilium/evolve-<run>`.
//!
//! What the person decides: whether a run may start (one card with the exact commands, the files
//! and the AIs that get to read them) and whether the winner is merged (one card with the exact
//! commits). Both are asked through `feature_approval`, and each answer counts once.
//!
//! A run that was cut off by the end of the app is shown as stopped: what it had found so far is
//! listed, and its copy is thrown away.

use crate::candidate::{self, Council, Mind, Refused};
use crate::engine::Engine;
use crate::feature_approval::Approved;
use crate::restore::git;
use crate::store::{self, now_ms};
use crate::night_copy;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

pub const SWITCH: &str = "evolve_code";
pub const CHANGED: &str = "evolve/changed";
const FILE: &str = "evolve.json";
const KEPT: usize = 20;
const MOST_FILES: usize = 4;
const GOAL: usize = 240;
/// One measurement is made this often, and its middle value counts.
const SAMPLES: usize = 3;
/// And this often for the last comparison, turn about with the start.
const FINAL: usize = 5;
const ONE_RUN: Duration = Duration::from_secs(180);
/// How many of the best go on into the next round.
const PARENTS: usize = 2;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Reading {
    /// The number after `SCORE:` in what the command prints.
    Score,
    /// How long the command takes, in milliseconds.
    Time,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Better { Lower, Higher }

/// What the person asks for. All of it is on the card they approve.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub goal: String,
    pub files: Vec<String>,
    pub measure: String,
    pub reading: Reading,
    pub better: Better,
    pub rounds: u32,
    pub children: u32,
    pub agents: Vec<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum State { Running, Ready, NoGain, Failed, Stopped, Merged }

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Made { Start, Changed, Combined }

/// A measurement: the middle value, and how far the samples lay apart.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct Score {
    pub value: f64,
    pub spread: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Candidate {
    pub number: usize,
    pub round: u32,
    pub made: Made,
    pub parents: Vec<usize>,
    /// The AI that wrote it; empty for the start and for what Git combined by itself.
    pub by: String,
    pub idea: String,
    pub commit: String,
    pub score: Option<Score>,
    /// Why it was dropped, when it was.
    pub why: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Run {
    pub id: String,
    pub conversation: String,
    pub project: String,
    pub base: String,
    pub plan: Plan,
    pub checks: Vec<String>,
    pub state: State,
    pub started: u64,
    pub ended: Option<u64>,
    /// What it is doing now, in a few words.
    pub doing: String,
    pub why: Option<String>,
    pub candidates: Vec<Candidate>,
    pub best: Option<usize>,
    /// The last comparison: the start and the winner, measured turn about.
    pub proof: Option<(Score, Score)>,
    /// The winner as one commit on the run's branch.
    pub commit: Option<String>,
    pub tokens: u64,
}

impl Run {
    fn job(&self) -> String { format!("evolve:{}", self.id) }
}

static FILES: Mutex<()> = Mutex::new(());
/// The run at work, and the way to stop it. One at a time: two would disturb each other's measurements.
static ACTIVE: Mutex<Option<(String, CancellationToken)>> = Mutex::new(None);

/// Every run that is written down, for `stale_files`. One that cannot be read is an error.
pub fn owners(data: &Path) -> Result<Vec<crate::stale_files::Owner>, String> {
    let path = data.join(FILE);
    let all = crate::saved::read_json::<Vec<Run>>(&path).map_err(|fault| fault.of(&path))?.unwrap_or_default();
    Ok(all.into_iter().map(|one| crate::stale_files::Owner { job: one.job(), title: one.plan.goal.clone(), merged: one.state == State::Merged, project: one.project.into() }).collect())
}

fn load(data: &Path) -> Result<Vec<Run>, String> {
    crate::saved::read_to_change(&data.join(FILE))
}

fn edit<T>(data: &Path, change: impl FnOnce(&mut Vec<Run>) -> Result<T, String>) -> Result<T, String> {
    let _guard = FILES.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = load(data)?;
    let out = change(&mut all)?;
    while all.len() > KEPT {
        // The oldest whose work is not waiting for the person.
        let Some(at) = all.iter().position(|run| !matches!(run.state, State::Ready | State::Running)) else { break };
        all.remove(at);
    }
    store::write_atomic(&data.join(FILE), &serde_json::to_vec_pretty(&all).map_err(|e| e.to_string())?).map_err(|e| format!("The run could not be saved: {e}"))?;
    Ok(out)
}

fn active(id: &str) -> bool {
    ACTIVE.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|(running, _)| running == id)
}

/// Only the last explicit score counts. A broken final line must not make a
/// warm-up result or an unrelated trailing number look like a valid score.
fn printed_score(output: &str) -> Option<f64> {
    let mut lines = output.lines().rev().map(str::trim).filter(|line| !line.is_empty()).peekable();
    let last = *lines.peek()?;
    let number = match lines.find_map(|line| crate::prompt::strip_prefix_ci(line, "SCORE:")) {
        Some(raw) => raw.split_whitespace().next()?.trim_end_matches([',', ';']),
        None => last,
    };
    number.parse::<f64>().ok().filter(|value| value.is_finite())
}

fn middle(mut samples: Vec<f64>) -> Option<Score> {
    if samples.iter().any(|n| !n.is_finite()) { return None; }
    samples.sort_by(f64::total_cmp);
    let spread = samples.last()? - samples.first()?;
    if !spread.is_finite() { return None; }
    Some(Score { value: samples[samples.len() / 2], spread })
}

/// Whether `new` is better by more than the measurements waver. Two that do not waver at all are
/// compared to the letter; otherwise the difference has to be over half the spread and over 1%.
fn beats(new: Score, old: Score, better: Better) -> bool {
    let gain = match better { Better::Lower => old.value - new.value, Better::Higher => new.value - old.value };
    if new.spread == 0.0 && old.spread == 0.0 {
        return gain > 0.0;
    }
    gain > (new.spread / 2.0).max(old.spread / 2.0).max(old.value.abs() * 0.01)
}

fn valid(plan: &mut Plan) -> Result<(), String> {
    plan.goal = plan.goal.split_whitespace().collect::<Vec<_>>().join(" ");
    plan.measure = plan.measure.trim().to_owned();
    if plan.goal.is_empty() || plan.goal.chars().count() > GOAL {
        return Err(format!("Say what should get better, in at most {GOAL} characters."));
    }
    plan.files.dedup();
    if plan.files.is_empty() || plan.files.len() > MOST_FILES {
        return Err(format!("Choose one to {MOST_FILES} files that may change."));
    }
    for file in &plan.files { candidate::plain_name(file)?; }
    plan.rounds = plan.rounds.clamp(1, 6);
    plan.children = plan.children.clamp(1, 6);
    if plan.agents.is_empty() { return Err("Choose at least one AI.".into()); }
    candidate::may_run(&plan.measure)
}

/// The card's words, from the action alone.
pub fn words(action: &Value) -> Result<String, String> {
    if action["do"] == "merge" { return candidate::merge_words(action); }
    let mut plan: Plan = serde_json::from_value(action["plan"].clone()).map_err(|_| "This run cannot be read.")?;
    valid(&mut plan)?;
    let text = |name: &str| action[name].as_str().filter(|text| !text.is_empty()).ok_or_else(|| format!("no {name}"));
    let checks: Vec<&str> = action["checks"].as_array().ok_or("no checks")?.iter().filter_map(Value::as_str).collect();
    let checks = if checks.is_empty() { "no checks of the project's own".into() } else { format!("the project's checks (`{}`)", checks.join("`, `")) };
    Ok(format!(
        "try up to {} changes of {} for “{}”. {} are sent these files and write the changes. Each is tried in a copy of {} (commit {}): there `{}` and {checks} run many times, on what the AIs wrote and with your rights. {} counts, {} is better. Your own files stay as they are",
        plan.rounds * plan.children, plan.files.join(", "), plan.goal, candidate::names(&plan.agents), text("project")?, text("base")?.get(..10).unwrap_or_default(), plan.measure,
        match plan.reading { Reading::Score => "The number it prints", Reading::Time => "The time it takes" },
        match plan.better { Better::Lower => "lower", Better::Higher => "higher" },
    ))
}

/// The person said yes to a card.
pub fn approved(engine: &Arc<Engine>, ok: Approved) {
    let conversation = ok.conversation().to_owned();
    let said = if ok.action()["do"] == "merge" {
        merge(engine, &ok)
    } else {
        let mind = Arc::new(Council { engine: engine.clone(), conversation: conversation.clone() });
        begin(engine, &conversation, ok.action(), mind).map(|()| "The run has started. Its panel shows every change it tries and what each measured.".to_owned())
    };
    let _ = engine.note(&conversation, &match said { Ok(text) => text, Err(why) => format!("Nothing was done: {why}") });
}

fn merge(engine: &Arc<Engine>, ok: &Approved) -> Result<String, String> {
    candidate::merge(engine, ok)?;
    let id = ok.action()["run"].as_str().unwrap_or_default().to_owned();
    let noted = edit(&engine.data, |all| { if let Some(run) = all.iter_mut().find(|run| run.id == id) { run.state = State::Merged; } Ok(()) });
    engine.ui.signal(CHANGED, &json!({ "id": id }));
    // It is merged by now, whatever happens to the list.
    Ok(format!("Merged. Run the project once more before you share it.{}", noted.err().map(|why| format!(" The list of runs could not be brought up to date: {why}")).unwrap_or_default()))
}

/// Starts what was approved. Called by `approved` alone, and by the tests with made-up AIs.
fn begin(engine: &Arc<Engine>, conversation: &str, action: &Value, mind: Arc<dyn Mind>) -> Result<(), String> {
    let mut plan: Plan = serde_json::from_value(action["plan"].clone()).map_err(|e| e.to_string())?;
    valid(&mut plan)?;
    let text = |name: &str| action[name].as_str().unwrap_or_default().to_owned();
    let run = Run {
        id: uuid::Uuid::new_v4().simple().to_string(), conversation: conversation.into(), project: text("project"), base: text("base"), plan,
        checks: action["checks"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect(),
        state: State::Running, started: now_ms(), ended: None, doing: "Making the copy".into(), why: None,
        candidates: vec![], best: None, proof: None, commit: None, tokens: 0,
    };
    let stop = CancellationToken::new();
    {
        let mut active = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
        if active.is_some() {
            return Err("Another run is at work. Two at once would disturb each other's measurements.".into());
        }
        edit(&engine.data, |all| { all.push(run.clone()); Ok(()) })?;
        *active = Some((run.id.clone(), stop.clone()));
    }
    engine.ui.signal(CHANGED, &json!({ "id": run.id }));
    let owner = engine.clone();
    engine.background(async move {
        let id = run.id.clone();
        // Git, files and waiting for programs: on a thread that carries no messages.
        let handle = tokio::runtime::Handle::current();
        let work = owner.clone();
        let done = tokio::task::spawn_blocking(move || handle.block_on(whole(&work, run, mind, stop))).await;
        // Only a mistake in this code ends it without an answer.
        if done.is_err() {
            let _ = edit(&owner.data, |all| { if let Some(run) = all.iter_mut().find(|run| run.id == id && run.state == State::Running) { over(run, State::Failed, "Something in the run failed.".into()); } Ok(()) });
        }
        *ACTIVE.lock().unwrap_or_else(|e| e.into_inner()) = None;
        owner.ui.signal(CHANGED, &json!({ "id": id }));
    });
    Ok(())
}

fn over(run: &mut Run, state: State, why: String) {
    run.state = state;
    run.why = (!why.is_empty()).then_some(why);
    run.ended = Some(now_ms());
    run.doing.clear();
}

async fn whole(engine: &Arc<Engine>, run: Run, mind: Arc<dyn Mind>, stop: CancellationToken) {
    // Ends the watch below too, should anything in here fail.
    let _ends = stop.clone().drop_guard();
    let (job, project, conversation) = (run.job(), PathBuf::from(&run.project), run.conversation.clone());
    let watch = tokio::spawn(candidate::until_stopped(engine.clone(), SWITCH, run.started, stop.clone()));
    let mut trial = Trial { engine: engine.clone(), run, mind, stop, copy: PathBuf::new() };
    let ended = trial.go().await;
    let stopped = trial.stop.is_cancelled();
    trial.stop.cancel(); // ends the watch too, which then says why
    let said = watch.await.ok().flatten();
    let (state, why) = match ended {
        Ok(state) => (state, trial.run.why.take().unwrap_or_default()),
        Err(_) if stopped => (State::Stopped, said.unwrap_or_else(|| "You stopped it.".into())),
        Err(why) => (State::Failed, why),
    };
    over(&mut trial.run, state, why);
    trial.save();
    if let Err(why) = night_copy::remove(&engine.data, &project, &job, false) {
        eprintln!("evolve: {why}");
    }
    let _ = engine.note(&conversation, &report(&trial.run));
}

/// What the person reads in the chat when it is over.
fn report(run: &Run) -> String {
    let tried = run.candidates.iter().filter(|one| one.made != Made::Start).count();
    let measured = run.candidates.iter().filter(|one| one.made != Made::Start && one.score.is_some()).count();
    let unit = match run.plan.reading { Reading::Time => " ms", Reading::Score => "" };
    let mut text = format!("Trial and measurement, “{}”: {tried} changes tried, {measured} passed the checks and were measured.", run.plan.goal);
    match (run.state, run.proof) {
        (State::Ready, Some((start, best))) => text.push_str(&format!(
            " The best measured {}{unit} where the start measured {}{unit} (middle of {FINAL} each, turn about). It is on the branch `{}`. Look at it and merge it from the run's panel, if you want it.",
            figure(best.value), figure(start.value), night_copy::branch(&run.job()))),
        _ => text.push_str(&format!(" {}", run.why.as_deref().unwrap_or("Nothing came of it."))),
    }
    text
}

fn figure(value: f64) -> String {
    let text = if value.abs() >= 100.0 { format!("{value:.1}") } else { format!("{value:.4}") };
    if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.').to_owned() } else { text }
}

struct Trial {
    engine: Arc<Engine>,
    run: Run,
    mind: Arc<dyn Mind>,
    stop: CancellationToken,
    copy: PathBuf,
}

impl Trial {
    fn save(&self) {
        let run = self.run.clone();
        if let Err(why) = edit(&self.engine.data, |all| { if let Some(saved) = all.iter_mut().find(|saved| saved.id == run.id) { *saved = run; } Ok(()) }) {
            eprintln!("evolve: {why}");
        }
        self.engine.ui.signal(CHANGED, &json!({ "id": self.run.id }));
    }

    fn doing(&mut self, text: String) -> Result<(), String> {
        if self.stop.is_cancelled() { return Err("stopped".into()); }
        self.run.doing = text;
        self.save();
        Ok(())
    }

    async fn go(&mut self) -> Result<State, String> {
        let project = PathBuf::from(&self.run.project);
        let (copy, base) = night_copy::make(&self.engine.data, &project, &self.run.job())?;
        self.copy = copy;
        if base != self.run.base {
            return Err("The project has moved on since you approved this. Ask for it again.".into());
        }
        candidate::sources(&self.copy, &self.run.plan.files)?;
        self.doing("Checking and measuring the start".into())?;
        // Checks that fail already say nothing about a change.
        let base = self.run.base.clone();
        match candidate::check(&self.engine.data, &self.copy, None, &self.run.checks, &self.stop).await {
            Err(Refused::Not(why)) => return Err(why),
            Err(Refused::Failed { check, evidence }) => return Err(format!("`{check}` fails on the project as it is, so no change could be told apart by it: {evidence}")),
            Ok(_) => {}
        }
        night_copy::back_to(&self.copy, &base)?;
        let start = self.measure(&base, SAMPLES).await.map_err(|why| format!("The start could not be measured. {why}"))?;
        self.run.candidates.push(Candidate { number: 0, round: 0, made: Made::Start, parents: vec![], by: String::new(), idea: "The project as it is".into(), commit: base.clone(), score: Some(start), why: None });
        self.run.best = Some(0);
        self.save();
        let mut turn = 0;
        for round in 1..=self.run.plan.rounds {
            for child in 0..self.run.plan.children {
                let number = self.run.candidates.len();
                self.doing(format!("Round {round} of {}: change {} of {}", self.run.plan.rounds, child + 1, self.run.plan.children))?;
                let ranked = self.ranked();
                // One of each round joins the two best, once there are two that came about apart.
                let pair = (child == 0 && round > 1).then(|| self.apart(&ranked)).flatten();
                let made = match pair {
                    Some((one, other)) => self.combine(number, round, one, other, turn).await,
                    None => { let parent = ranked[child as usize % ranked.len().min(PARENTS)]; self.vary(number, round, parent, turn).await }
                };
                turn += 1;
                match made {
                    Ok(one) => self.run.candidates.push(one),
                    Err(why) if self.stop.is_cancelled() => return Err(why),
                    // Nobody can answer: more rounds would only repeat it.
                    Err(why) => return if self.improved() { self.finish().await } else { Err(why) },
                }
                self.run.best = self.ranked().first().copied();
                self.save();
            }
        }
        self.finish().await
    }

    fn improved(&self) -> bool { self.run.best.is_some_and(|best| best != 0) }

    /// The measured ones, best first. What only wavers around the start stands behind it.
    fn ranked(&self) -> Vec<usize> {
        let better = self.run.plan.better;
        let mut all: Vec<(usize, Score)> = self.run.candidates.iter().skip(1).filter_map(|one| Some((one.number, one.score?))).collect();
        all.sort_by(|a, b| match better { Better::Lower => a.1.value.total_cmp(&b.1.value), Better::Higher => b.1.value.total_cmp(&a.1.value) }.then(a.0.cmp(&b.0)));
        let start = self.run.candidates.first().and_then(|one| one.score);
        let (good, rest): (Vec<_>, Vec<_>) = all.into_iter().partition(|(_, score)| start.is_some_and(|start| beats(*score, start, better)));
        good.into_iter().map(|(number, _)| number).chain([0]).chain(rest.into_iter().map(|(number, _)| number)).collect()
    }

    /// The two best that beat the start and of which neither came from the other.
    fn apart(&self, ranked: &[usize]) -> Option<(usize, usize)> {
        let good: Vec<usize> = ranked.iter().copied().take_while(|number| *number != 0).take(4).collect();
        let tried = |a: usize, b: usize| self.run.candidates.iter().any(|one| one.parents.len() == 2 && one.parents.contains(&a) && one.parents.contains(&b));
        good.iter().enumerate().flat_map(|(at, a)| good[at + 1..].iter().map(move |b| (*a, *b)))
            .find(|(a, b)| !self.comes_from(*a, *b) && !self.comes_from(*b, *a) && !tried(*a, *b))
    }

    fn comes_from(&self, child: usize, parent: usize) -> bool {
        child == parent || self.run.candidates[child].parents.iter().any(|up| self.comes_from(*up, parent))
    }

    async fn vary(&mut self, number: usize, round: u32, parent: usize, turn: usize) -> Result<Candidate, String> {
        let from = self.run.candidates[parent].commit.clone();
        night_copy::back_to(&self.copy, &from)?;
        let ask = format!("{}\nPropose one change that could measure better. Try something the list above has not tried.", self.question(parent)?);
        let mut one = Candidate { number, round, made: Made::Changed, parents: vec![parent], by: String::new(), idea: String::new(), commit: from, score: None, why: None };
        self.written(&mut one, &ask, turn).await?;
        Ok(one)
    }

    /// Joins two changes: by Git where they touch different lines, by an AI where they do not.
    async fn combine(&mut self, number: usize, round: u32, a: usize, b: usize, turn: usize) -> Result<Candidate, String> {
        let (left, right) = (self.run.candidates[a].commit.clone(), self.run.candidates[b].commit.clone());
        night_copy::back_to(&self.copy, &left)?;
        let mut one = Candidate { number, round, made: Made::Combined, parents: vec![a, b], by: String::new(), idea: format!("#{a} and #{b} together"), commit: left.clone(), score: None, why: None };
        if git(&self.copy, &["merge", "--quiet", "--no-ff", "--no-gpg-sign", "-m", &one.idea, &right]).is_ok() {
            one.commit = git(&self.copy, &["rev-parse", "HEAD"])?;
            self.judge(&mut one).await?;
            return Ok(one);
        }
        let _ = git(&self.copy, &["merge", "--abort"]);
        night_copy::back_to(&self.copy, &left)?;
        let patch = candidate::patch(&self.copy, &self.run.base, &right, 30_000)?;
        let ask = format!("{}\nThe files above are #{a}. Here is the other change that measured better by itself, #{b}, as a patch against the start:\n{patch}\nWrite the edits that give #{a} what is useful in #{b} too.", self.question(a)?);
        self.written(&mut one, &ask, turn).await?;
        Ok(one)
    }

    /// Asks for the edits, tries them, and gives the AI one more go when its own check fails.
    async fn written(&mut self, one: &mut Candidate, ask: &str, turn: usize) -> Result<(), String> {
        let system = format!(
            "You improve a few source files by small steps that are measured. You have no tools: everything you need is in the message, and your answer is tried by a program. \
Keep what the code does the same for everyone who uses it, unless the goal says otherwise. Do not special-case the measurement, print a score, skip work that is needed, or touch any other file. \
Begin with one line: IDEA: <what you change and why it should help>. Then write the edits, and nothing else.\n\n{}", candidate::HOW_TO_EDIT);
        let from = one.commit.clone();
        let mut ask = ask.to_owned();
        for attempt in 0..2 {
            let (by, reply) = candidate::ask_one(self.mind.as_ref(), &self.run.plan.agents, turn, &system, &ask, &self.stop).await?;
            self.run.tokens += reply.usage.as_ref().map_or(0, |usage| usage.total_tokens);
            one.by = by;
            if let Some(idea) = reply.text.lines().find_map(|line| crate::prompt::strip_prefix_ci(line.trim(), "IDEA:")) {
                one.idea = crate::redact::scrub(idea).trim().chars().take(240).collect();
            }
            night_copy::back_to(&self.copy, &from)?;
            one.why = None;
            let tried = candidate::edits(&reply.text).and_then(|edits| candidate::apply(&self.copy, &edits, Some(&self.run.plan.files)));
            match tried {
                Ok(_) => {
                    one.commit = night_copy::commit(&self.copy, if one.idea.is_empty() { "A change to measure" } else { &one.idea })?;
                    self.judge(one).await?;
                }
                Err(why) => one.why = Some(why),
            }
            let Some(why) = one.why.clone().filter(|_| attempt == 0) else { return Ok(()) };
            if why == SAME { return Ok(()); }
            one.commit = from.clone();
            ask.push_str(&format!("\n\nYour change “{}” was tried and dropped: {why}\nThe files are again as shown above. Write corrected edits.", one.idea));
        }
        Ok(())
    }

    /// Checks and measures the commit the copy is at.
    async fn judge(&mut self, one: &mut Candidate) -> Result<(), String> {
        let tree = |commit: &str| git(&self.copy, &["rev-parse", "--verify", &format!("{commit}^{{tree}}")]);
        let mine = tree(&one.commit)?;
        if self.run.candidates.iter().any(|known| (known.score.is_some() || known.made == Made::Start) && tree(&known.commit).is_ok_and(|tree| tree == mine)) {
            one.why = Some(SAME.into());
            return Ok(());
        }
        let checked = candidate::check(&self.engine.data, &self.copy, Some(&self.run.base), &self.run.checks, &self.stop).await;
        // Whatever a check wrote, what is measured is the change.
        night_copy::back_to(&self.copy, &one.commit)?;
        match checked {
            Err(Refused::Not(why)) if self.stop.is_cancelled() => return Err(why),
            Err(Refused::Not(why)) => { one.why = Some(why); return Ok(()) }
            Err(Refused::Failed { check, evidence }) => { one.why = Some(format!("`{check}` fails: {evidence}")); return Ok(()) }
            Ok(_) => {}
        }
        match self.measure(&one.commit, SAMPLES).await {
            Ok(score) => one.score = Some(score),
            Err(why) if self.stop.is_cancelled() => return Err(why),
            Err(why) => one.why = Some(why),
        }
        night_copy::back_to(&self.copy, &one.commit)
    }

    async fn sample(&self) -> Result<f64, String> {
        let ran = candidate::run(&self.run.plan.measure, &self.copy, &self.engine.data.join("run"), ONE_RUN, &self.stop).await?;
        match ran.code {
            Some(0) => {}
            None => return Err(format!("The measurement took longer than {} minutes.", ONE_RUN.as_secs() / 60)),
            Some(code) => return Err(format!("The measurement ended with an error ({code}): {}", crate::redact::scrub(&crate::work_check::evidence(&ran.output)))),
        }
        match self.run.plan.reading {
            Reading::Time => Ok((ran.took.as_secs_f64() * 1000.0 * 10.0).round() / 10.0),
            Reading::Score => printed_score(&ran.output).ok_or_else(|| "The measurement needs a finite final “SCORE: <number>” or one number alone on its last line.".into()),
        }
    }

    async fn measure(&self, commit: &str, times: usize) -> Result<Score, String> {
        // The caller has just restored the first sample. Match the final comparison
        // on every repeat without charging the reset time to the measured program.
        let mut samples = Vec::with_capacity(times);
        for at in 0..times {
            if at > 0 { night_copy::back_to(&self.copy, commit)?; }
            samples.push(self.sample().await?);
        }
        middle(samples).ok_or_else(|| "The measurements have no finite range.".into())
    }

    /// The files as `parent` has them, the goal, and what was tried so far.
    fn question(&self, parent: usize) -> Result<String, String> {
        let plan = &self.run.plan;
        let sources = candidate::sources(&self.copy, &plan.files)?;
        let mut text = format!("Goal: {}\nMeasured by: `{}`. {} counts, and {} is better.\n", plan.goal, plan.measure,
            match plan.reading { Reading::Score => "The number it prints", Reading::Time => "The time it takes, in milliseconds," },
            match plan.better { Better::Lower => "lower", Better::Higher => "higher" });
        text.push_str("\nTried so far:\n");
        let skip = self.run.candidates.len().saturating_sub(16);
        for one in self.run.candidates.iter().filter(|one| one.number == 0 || one.number >= skip) {
            let how = match (&one.score, &one.why) {
                (Some(score), _) => format!("measured {}", figure(score.value)),
                (None, Some(why)) => format!("dropped: {}", why.chars().take(200).collect::<String>().replace('\n', " ")),
                (None, None) => "not measured".into(),
            };
            text.push_str(&format!("#{} {}: {how}\n", one.number, one.idea));
        }
        text.push_str(&format!("\nThe files as they are in #{parent}:\n{sources}"));
        Ok(text)
    }

    /// Measures the best again beside the start, and keeps it only if it still wins.
    async fn finish(&mut self) -> Result<State, String> {
        let Some(best) = self.run.best.filter(|best| *best != 0) else {
            self.run.why = Some("No change measured better than the project as it is.".into());
            return Ok(State::NoGain);
        };
        self.doing(format!("Measuring #{best} once more beside the start"))?;
        let (base, winner) = (self.run.base.clone(), self.run.candidates[best].commit.clone());
        let (mut old, mut new) = (Vec::new(), Vec::new());
        for _ in 0..FINAL {
            night_copy::back_to(&self.copy, &base)?;
            old.push(self.sample().await?);
            night_copy::back_to(&self.copy, &winner)?;
            new.push(self.sample().await?);
        }
        let (Some(old), Some(new)) = (middle(old), middle(new)) else { return Err("nothing was measured".into()) };
        self.run.proof = Some((old, new));
        if !beats(new, old, self.run.plan.better) {
            self.run.why = Some(format!("#{best} measured better once, and not when it was measured again beside the start. It was only chance, so nothing is kept."));
            return Ok(State::NoGain);
        }
        let title = format!("{}: {}", self.run.plan.goal, self.run.candidates[best].idea);
        let commit = candidate::as_one_step(&self.copy, &winner, &base, &title)?;
        night_copy::deliver(Path::new(&self.run.project), &self.copy, &self.run.job(), &commit)?;
        self.run.commit = Some(commit);
        Ok(State::Ready)
    }
}

const SAME: &str = "It is the same as one that was tried already.";

#[derive(Debug, Serialize)]
pub struct View {
    pub runs: Vec<Run>,
    pub running: Option<String>,
    pub project: Option<String>,
    /// Why nothing can be started here, if nothing can.
    pub problem: Option<String>,
    /// The AIs that can answer now, by id.
    pub ready: Vec<String>,
    pub checks: Vec<String>,
}

pub fn view(engine: &Arc<Engine>, conversation: Option<&str>) -> Result<View, String> {
    let mut runs: Vec<Run> = crate::saved::read_to_show(&engine.data.join(FILE));
    let cut_off: Vec<(String, String)> = runs.iter().filter(|run| run.state == State::Running && !active(&run.id)).map(|run| (run.job(), run.project.clone())).collect();
    if !cut_off.is_empty() {
        for (job, project) in &cut_off { let _ = night_copy::remove(&engine.data, Path::new(project), job, false); }
        runs = edit(&engine.data, |all| {
            for run in all.iter_mut().filter(|run| run.state == State::Running && !active(&run.id)) {
                over(run, State::Stopped, "Consilium was closed while it ran.".into());
            }
            Ok(all.clone())
        })?;
    }
    runs.reverse();
    let running = ACTIVE.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|(id, _)| id.clone());
    let project = conversation.ok_or("Open a conversation first.".to_owned()).and_then(|id| candidate::project_of(engine, id));
    let (project, problem) = match project { Ok(project) => (Some(project), None), Err(why) => (None, Some(why)) };
    Ok(View {
        runs, running, problem,
        ready: conversation.map(|id| candidate::ready(engine, id)).unwrap_or_default(),
        checks: project.as_deref().map(|project| candidate::check_names(&candidate::checks_of(&engine.data, Path::new(project)))).unwrap_or_default(),
        project,
    })
}

/// Puts the run before the person as a card. Returns the card's mark.
pub fn ask(engine: &Arc<Engine>, conversation: &str, mut plan: Plan) -> Result<String, String> {
    valid(&mut plan)?;
    let project = candidate::project_of(engine, conversation)?;
    let repo = Path::new(&project);
    let base = git(repo, &["rev-parse", "--verify", "HEAD"]).map_err(|_| "This project has no commit yet.")?;
    let known = candidate::ready(engine, conversation);
    if let Some(gone) = plan.agents.iter().find(|id| !known.contains(id)) {
        return Err(format!("{} cannot answer now.", crate::prompt::label(gone)));
    }
    for file in &plan.files {
        if git(repo, &["cat-file", "-e", &format!("HEAD:{file}")]).is_err() {
            return Err(format!("“{file}” is not in the project's last commit, so the copy would not have it."));
        }
        if !git(repo, &["status", "--porcelain", "--", file])?.is_empty() {
            return Err(format!("“{file}” has changes that are not committed. The copy would not have them."));
        }
    }
    candidate::sources(repo, &plan.files)?;
    let checks = candidate::check_names(&candidate::checks_of(&engine.data, repo));
    crate::feature_approval::ask(engine, conversation, SWITCH, json!({ "do": "run", "project": project, "base": base, "checks": checks, "plan": plan }))
}

fn find(engine: &Engine, id: &str) -> Result<Run, String> {
    load(&engine.data)?.into_iter().find(|run| run.id == id).ok_or_else(|| "That run is no longer kept.".into())
}

#[tauri::command]
pub async fn evolve_view(state: tauri::State<'_, crate::AppState>, conversation: Option<String>) -> Result<View, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || view(&engine, conversation.as_deref())).await
}

/// The project's files that can be chosen.
#[tauri::command]
pub async fn evolve_files(state: tauri::State<'_, crate::AppState>, conversation: String) -> Result<Vec<String>, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || candidate::tracked(Path::new(&candidate::project_of(&engine, &conversation)?))).await
}

#[tauri::command]
pub async fn evolve_ask(state: tauri::State<'_, crate::AppState>, conversation: String, plan: Plan) -> Result<String, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || ask(&engine, &conversation, plan)).await
}

#[tauri::command]
pub async fn evolve_stop(id: String) -> Result<(), String> {
    match ACTIVE.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        Some((running, stop)) if *running == id => { stop.cancel(); Ok(()) }
        _ => Err("That run is not at work.".into()),
    }
}

/// What the winner changes, to read before it is merged.
#[tauri::command]
pub async fn evolve_patch(state: tauri::State<'_, crate::AppState>, id: String) -> Result<crate::night_shift::Changes, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        let run = find(&engine, &id)?;
        let commit = run.commit.as_deref().ok_or("There is no commit to review.")?;
        let (patch, cut) = night_copy::patch_at(Path::new(&run.project), None, &run.job(), &run.base, Some(commit))?;
        Ok(crate::night_shift::Changes { patch, cut })
    }).await
}

/// Asks the person to merge the winner. The card has the exact commits.
#[tauri::command]
pub async fn evolve_merge(state: tauri::State<'_, crate::AppState>, id: String) -> Result<String, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || ask_merge(&engine, &id)).await
}

fn ask_merge(engine: &Arc<Engine>, id: &str) -> Result<String, String> {
    let run = find(engine, id)?;
    let commit = run.commit.as_deref().filter(|_| run.state == State::Ready).ok_or("There is nothing to merge.")?;
    let title = format!("{} (measured, {} trials)", run.plan.goal, run.candidates.len() - 1);
    crate::feature_approval::ask(engine, &run.conversation, SWITCH, candidate::merge_action(&run.id, &run.job(), &run.project, commit, &title)?)
}

/// Takes a run off the list, and its branch with it unless somebody went on working there.
#[tauri::command]
pub async fn evolve_remove(state: tauri::State<'_, crate::AppState>, id: String) -> Result<(), String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        if active(&id) { return Err("Stop the run first.".into()); }
        let run = find(&engine, &id)?;
        candidate::forget(&engine, &run.project, &run.job(), run.commit.as_deref())?;
        edit(&engine.data, |all| { all.retain(|run| run.id != id); Ok(()) })
    }).await
}

#[cfg(test)]
#[path = "evolve_tests.rs"]
mod tests;
