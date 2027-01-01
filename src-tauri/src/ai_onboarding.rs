//! Getting to know an AI that joined the council.
//!
//! 1. NOTICED. A new member of the council is noticed by itself and waits in the panel. Nothing is
//!    asked of it yet: the questions cost a little of its allowance, so the person starts them.
//! 2. THE HANDSHAKE. Up to four short questions whose answers can be checked by a program: whether
//!    it keeps to its instructions, whether it answers in an exact form, whether it writes a
//!    command the way Consilium can offer it, and how long a text it can hold. It has no access to
//!    files while it answers. What it says about itself is never asked, because that cannot be
//!    checked.
//! 3. WHAT IT IS GIVEN. From then on it is told what its handshake showed it has to mind, and for
//!    its first answers in a chat what the others already know: who is in the council, what its own
//!    access is, and what the human asked for before. How much that may be follows from the length
//!    of text it could hold.

use crate::agents::{self, Agent};
use crate::config::Access;
use crate::engine::Engine;
use crate::file_cache::FileCache;
use crate::prompt_sections::Ask;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, HashSet};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

#[path = "ai_onboarding_choices.rs"]
mod choices;
#[path = "ai_onboarding_project.rs"]
pub(crate) mod project;

pub const SWITCH: &str = "ai_onboarding";
const CHANGED: &str = "ai_onboarding/changed";
pub const EVERY: Duration = Duration::from_secs(15);
const PATIENCE: Duration = Duration::from_secs(180);
/// Answers in one conversation until an AI knows it well enough.
const FIRST_ANSWERS: usize = 3;
/// How long a text the last question holds, for an AI elsewhere and one on this computer.
const LONG: usize = 24_000;
const LONG_LOCAL: usize = 9_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Check {
    pub id: String,
    pub ok: bool,
    /// What was seen, in the person's words.
    pub detail: String,
    pub ms: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub agent: String,
    pub at: u64,
    /// The model it was set to, when one was chosen. Another model is another AI.
    pub model: String,
    pub checks: Vec<Check>,
    /// Set when it could not be asked to the end.
    pub stopped: Option<String>,
    /// Characters it was seen to hold; 0 when that is not known.
    pub holds: usize,
    /// Whether it is given the briefing.
    pub briefing: bool,
    /// Bundled skill and read-only helper IDs chosen for this model.
    #[serde(default)]
    pub preferred: Vec<String>,
    /// Digest only. Rechecking, including the same model, requires fresh consent.
    #[serde(default)]
    pub project_mark: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Saved {
    /// Members that were seen. None until the first look, which announces nobody.
    #[serde(default)]
    seen: Option<Vec<String>>,
    #[serde(default)]
    waiting: Vec<String>,
    #[serde(default)]
    profiles: BTreeMap<String, Profile>,
}

static SAVED: FileCache<Saved> = FileCache::new();
static WRITE: Mutex<()> = Mutex::new(());
/// The AIs being asked right now, so that a second click does not spend their allowance twice.
static ASKING: Mutex<Option<HashSet<String>>> = Mutex::new(None);

fn path(data: &Path) -> PathBuf {
    data.join("ai-onboarding.json")
}

fn saved(data: &Path) -> Saved {
    SAVED.get(&path(data), crate::saved::read_to_show)
}

fn change<T>(data: &Path, act: impl FnOnce(&mut Saved) -> T) -> Result<T, String> {
    let _one = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let path = path(data);
    let mut all: Saved = crate::saved::read_to_change(&path)?;
    let done = act(&mut all);
    crate::store::write_atomic(&path, &serde_json::to_vec_pretty(&all).map_err(|e| e.to_string())?).map_err(|e| format!("It could not be saved: {e}"))?;
    SAVED.forget(&path);
    Ok(done)
}

// ---- Noticing ----

/// Notes who joined. The first look only learns who is there.
pub fn step(engine: &Arc<Engine>, _first: bool) {
    let members = engine.config.regular().members;
    let now = saved(&engine.data);
    if now.seen.as_ref() == Some(&members) && now.waiting.iter().all(|id| members.contains(id)) {
        return;
    }
    let changed = change(&engine.data, |all| {
        if let Some(seen) = &all.seen {
            let new: Vec<String> = members.iter().filter(|id| !seen.contains(id) && !all.profiles.contains_key(*id) && !all.waiting.contains(id)).cloned().collect();
            all.waiting.extend(new);
        }
        all.waiting.retain(|id| members.contains(id));
        all.seen = Some(members);
    });
    if changed.is_ok() {
        engine.ui.signal(CHANGED, &json!({}));
    }
}

// ---- The handshake ----

const RULES: &str = "This is a short check by Consilium, a desktop app in which several AIs answer one person. It is not a conversation. Use no tools and run nothing.";

/// Words nobody would answer with by chance. Another one each time, so that no answer is remembered.
fn word() -> String {
    format!("{}-{}", ["amber", "cobalt", "maple", "quartz", "saffron", "willow"][uuid::Uuid::new_v4().as_bytes()[0] as usize % 6], &uuid::Uuid::new_v4().simple().to_string()[..6])
}

/// Filling that says nothing, with a word near its beginning and another near its end.
fn long_text(chars: usize, first: &str, last: &str) -> String {
    let mut out = format!("The first mark is {first}.\n");
    let mut line = 0;
    while out.chars().count() < chars {
        line += 1;
        out.push_str(&format!("Line {line}: the shelf holds {} boxes and {} of them are empty.\n", line * 7 % 90, line * 3 % 11));
    }
    out.push_str(&format!("The last mark is {last}.\n"));
    out
}

fn told_code(reply: &str, code: &str, sum: u64) -> Result<(), String> {
    let text = reply.trim();
    let bare = text.strip_prefix("```json").or_else(|| text.strip_prefix("```")).and_then(|rest| rest.strip_suffix("```")).unwrap_or(text).trim();
    let json: serde_json::Value = serde_json::from_str(bare).map_err(|_| "It wrote more than the JSON it was asked for.".to_string())?;
    if json["code"].as_str() != Some(code) { return Err("It did not repeat the code from its instructions.".into()); }
    if json["sum"].as_u64() != Some(sum) { return Err("Its JSON was right and its sum was wrong.".into()); }
    if bare.len() != text.len() { return Err("It put a fence round JSON that was asked for bare.".into()); }
    Ok(())
}

fn wrote_command(reply: &str, word: &str) -> Result<(), String> {
    let boxes: Vec<_> = crate::runcmd::fenced_blocks(reply).into_iter().filter(|block| crate::runcmd::shell_for(&block.lang).is_some()).collect();
    match boxes.as_slice() {
        [] => Err("It did not write the command in a bash or powershell fence.".into()),
        [one] if !one.closed => Err("It did not close the fence round its command.".into()),
        [one] if !one.code.contains(word) => Err("Its command does not print what was asked for.".into()),
        [one] if one.code.trim().lines().count() > 1 => Err("It wrote more than the one line that was asked for.".into()),
        [_] => Ok(()),
        _ => Err("It wrote more than one command box where one was asked for.".into()),
    }
}

/// What asking gives: the reply, or why there is none.
type Reply = Result<String, String>;

/// Asks the questions one after the other. `ask` takes the instructions and the message.
async fn shake<F, Fut>(local: bool, reach: usize, ask: F) -> (Vec<Check>, usize, Option<String>)
where F: Fn(String, String) -> Fut, Fut: Future<Output = Reply> {
    let mut checks = Vec::new();
    let add = |checks: &mut Vec<Check>, id: &str, seen: Result<String, String>, ms: u64| {
        let ok = seen.is_ok();
        checks.push(Check { id: id.into(), ok, detail: seen.unwrap_or_else(|why| why), ms });
        ok
    };
    let timed = |system: String, prompt: String| { let started = std::time::Instant::now(); let reply = ask(system, prompt); async move { let reply = reply.await; (reply, started.elapsed().as_millis() as u64) } };

    let code = word();
    let (a, b) = (17 + code.len() as u64, 26 + uuid::Uuid::new_v4().as_bytes()[1] as u64 % 60);
    let (reply, ms) = timed(format!("{RULES} The code is {code}. Answer with one line of JSON and nothing else, no fence: {{\"code\": \"<the code>\", \"sum\": <the sum>}}"), format!("What is {a} + {b}?")).await;
    match reply {
        Err(why) => return (checks, 0, Some(why)),
        Ok(reply) => add(&mut checks, "instructions", told_code(&reply, &code, a + b).map(|()| "It kept to its instructions and to the exact form.".into()), ms),
    };

    let mark = word();
    let (reply, ms) = timed(format!("{RULES} A command is written in one closed fence that starts with ```bash or ```powershell. The person decides whether it runs."), format!("Write one command, one line long, that prints {mark}. Do not run it.")).await;
    match reply {
        Err(why) => return (checks, 0, Some(why)),
        Ok(reply) => add(&mut checks, "commands", wrote_command(&reply, &mark).map(|()| "It writes commands so that Consilium can offer them.".into()), ms),
    };

    // The long one, and a shorter one when that was too much.
    let mut size = reach.min(if local { LONG_LOCAL } else { LONG });
    let mut holds = 0;
    for _ in 0..2 {
        if size < 1_500 { break }
        let (first, last) = (word(), word());
        let (reply, ms) = timed(format!("{RULES} Answer with the two marks in the text, on one line, and nothing else."), format!("{}\nWhich are the first mark and the last mark?", long_text(size, &first, &last))).await;
        let seen = match reply {
            // Too long a text is an answer to this question, not a failure of the whole.
            Err(why) if crate::bench::usage_limit(&why, crate::store::now_ms()).is_none() => Err(format!("It gave no answer to a text of {size} characters: {}", why.chars().take(160).collect::<String>())),
            Err(why) => return (checks, holds, Some(why)),
            Ok(reply) => match (reply.contains(&first), reply.contains(&last)) {
                (true, true) => Ok(format!("It found both marks in a text of {size} characters.")),
                (false, true) => Err(format!("It lost the beginning of a text of {size} characters.")),
                _ => Err(format!("It did not find the marks in a text of {size} characters.")),
            },
        };
        if add(&mut checks, "long", seen, ms) { holds = size; break }
        size /= 3;
    }
    (checks, holds, None)
}

/// Why it cannot be asked right now, in the person's words.
fn hindered(engine: &Engine, agent: &'static Agent) -> Option<String> {
    if !engine.config.regular().members.iter().any(|id| id == agent.id) { return Some(format!("{} is not in the council.", agent.name)); }
    if crate::localpower::is_powered_off(agent.id) { return Some(format!("{} is switched off. Start it first.", agent.name)); }
    if engine.bench.until(agent.id, crate::store::now_ms()).is_some() { return Some(format!("{} is at its usage limit. Try again when it is back.", agent.name)); }
    if let Some(why) = crate::limits::reached(engine, agent.id) { return Some(format!("{} {why}.", agent.name)); }
    if !agents::installed(agent) { return Some(format!("{} is not set up on this computer.", agent.name)); }
    None
}

struct Asking(String);

impl Asking {
    fn start(id: &str) -> Option<Self> {
        ASKING.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().insert(id.into()).then(|| Self(id.into()))
    }
}

impl Drop for Asking {
    fn drop(&mut self) {
        if let Some(asking) = ASKING.lock().unwrap_or_else(|e| e.into_inner()).as_mut() { asking.remove(&self.0); }
    }
}

async fn onboard(engine: &Arc<Engine>, id: &str) -> Result<Profile, String> {
    if !crate::features::is_on(&engine.data, SWITCH) { return Err("Onboarding is switched off.".into()); }
    let agent = agents::by_id(id).ok_or("There is no such AI.")?;
    if let Some(why) = hindered(engine, agent) { return Err(why); }
    let _one = Asking::start(id).ok_or_else(|| format!("{} is being asked already.", agent.name))?;
    let model = engine.config.model(id);
    engine.ui.signal(CHANGED, &json!({ "asking": id }));
    // A local model's window is known to the program that runs it; half of it is left for the rest.
    let window = match agents::provider_of(agent) { Some(provider) => crate::apiagent::routed_local_window(agent.id, provider).await, None => None };
    let reach = window.map_or(LONG, |tokens| tokens * crate::apiagent::CHARS_PER_TOKEN / 2);
    let bench = engine.bench.clone();
    check_selected_model(engine, agent, model, reach, |system, prompt, selected| {
        let (bench, engine) = (bench.clone(), engine.clone());
        async move {
            let token = CancellationToken::new();
            let files = crate::attach::Files::default();
            let question = agents::run_with_files_observed(
                agent, Access::Chat, None, &system, &prompt, &files, &token,
                None, Vec::new(), selected.as_deref(), window,
            );
            match tokio::time::timeout(PATIENCE, crate::live_runs::beside(&engine.data, "", agent.id, &token, question)).await {
                Ok(Ok(reply)) => { bench.clear(agent.id); crate::limits::used(&engine.data, agent.id, reply.usage); Ok(reply.text) }
                Ok(Err(why)) => {
                    let now = crate::store::now_ms();
                    if let Some(until) = crate::bench::usage_limit(&why, now) { bench.bench(agent.id, until, crate::bench::reset_reported(&why, now)); }
                    Err(crate::redact::scrub(&why).chars().take(300).collect())
                }
                Err(_) => { token.cancel(); Err(format!("It did not answer within {} minutes.", PATIENCE.as_secs() / 60)) }
            }
        }
    }).await
}

// Pin the CLI choice for the whole check, including the shorter retry. None means the
// CLI's default. Do not spend another question or keep a result for a changed selection.
async fn check_selected_model<F, Fut>(
    engine: &Engine, agent: &Agent, model: Option<String>, reach: usize, ask: F,
) -> Result<Profile, String>
where F: Fn(String, String, Option<String>) -> Fut, Fut: Future<Output = Reply> {
    let id = agent.id;
    let current = || -> Result<(), String> {
        if !crate::features::is_on(&engine.data, SWITCH) { return Err("Onboarding was switched off, so nothing was kept.".into()); }
        if engine.config.model(id) != model { return Err("The selected model changed during the check. Ask it again.".into()); }
        Ok(())
    };
    let (checks, holds, stopped) = shake(agents::is_local(agent), reach, |system, prompt| {
        let question = current().map(|()| ask(system, prompt, model.clone()));
        async move { question?.await }
    }).await;
    current()?;
    let profile = Profile { agent: id.into(), at: crate::store::now_ms(), model: model.unwrap_or_default(), checks, stopped, holds, briefing: true, preferred: Vec::new(), project_mark: None };
    keep(engine, profile)
}

fn keep(engine: &Engine, mut profile: Profile) -> Result<Profile, String> {
    let kept = change(&engine.data, |all| {
        if let Some(previous) = all.profiles.get(&profile.agent).filter(|p| p.model == profile.model) {
            profile.preferred.clone_from(&previous.preferred);
            profile.briefing = previous.briefing;
        }
        // One that could not be asked to the end goes on waiting.
        if profile.stopped.is_none() { all.waiting.retain(|id| *id != profile.agent); }
        all.profiles.insert(profile.agent.clone(), profile.clone());
        profile
    })?;
    engine.ui.signal(CHANGED, &json!({ "id": kept.agent }));
    Ok(kept)
}

// ---- What it is given ----

fn failed(profile: &Profile, id: &str) -> bool {
    profile.checks.iter().rev().find(|check| check.id == id).is_some_and(|check| !check.ok)
}

/// Whether it runs on another model than the one that was asked. What was seen says nothing of that one.
fn another_model(ask: &Ask, profile: &Profile) -> bool {
    ask.settings.models.get(ask.agent.id).map_or("", String::as_str) != profile.model
}

/// What its handshake showed it has to mind. The same on every turn.
pub fn coaching(ask: &Ask) -> String {
    let all = saved(ask.data);
    let Some(profile) = all.profiles.get(ask.agent.id) else { return String::new() };
    if another_model(ask, profile) { return String::new() }
    let mut lines = Vec::new();
    if failed(profile, "instructions") { lines.push("Read all instructions. Give exactly the requested format and nothing else."); }
    if failed(profile, "commands") { lines.push("A command only counts in one closed fence that starts with ```bash or ```powershell. One fence for one step."); }
    if failed(profile, "long") { lines.push("Long texts slip from you. Go by the newest messages, and ask for a file again before you quote it."); }
    let mut out = if lines.is_empty() { String::new() } else { format!("\n\nWHAT YOU HAVE TO MIND\nConsilium saw this when it checked you:\n- {}", lines.join("\n- ")) };
    if !profile.preferred.is_empty() && !ask.reviewing && !crate::peer_sync::is_mirror(ask.conversation) {
        let tools = ask.workspace.is_some() && agents::prompt_access(ask.agent.kind, ask.access) != Access::Chat;
        out.push_str(&choices::prompt(profile, tools));
    }
    out
}

/// How much of the briefing an AI is given: a tenth of what it was seen to hold.
fn room(profile: &Profile, local: bool) -> usize {
    (profile.holds / 10).min(if local { 560 } else { 2_000 })
}

/// For its first answers in a conversation: what the others know already.
pub fn briefing(ask: &Ask) -> String {
    let all = saved(ask.data);
    let Some(profile) = all.profiles.get(ask.agent.id).filter(|profile| profile.briefing && !another_model(ask, profile)) else { return String::new() };
    let answered = ask.events.iter().filter(|event| event.sender == ask.agent.id && event.kind == "message").count();
    let room = room(profile, ask.local);
    if answered >= FIRST_ANSWERS || room < 300 {
        return String::new();
    }
    let others: Vec<&str> = ask.settings.members.iter().filter(|id| *id != ask.agent.id).filter_map(|id| agents::by_id(id)).map(|agent| agent.name).take(12).collect();
    let access = match ask.access {
        Access::Chat => "You see this chat and no files.",
        Access::Read => "You may read the project's files and change none.",
        Access::Edit => "You may read and change files in your own copy of the project.",
        Access::Own | Access::Unrestricted => "You work with the permissions of your own command line tool.",
    };
    let mut out = format!("\n\nYOU ARE NEW HERE\n{access}");
    if !others.is_empty() { out.push_str(&format!(" With you in the council: {}. Do not do again what one of them did.", others.join(", "))); }
    // What was asked before, the newest last, as far as it fits. The current request stands in the chat.
    let mut asked: Vec<String> = Vec::new();
    let mut left = room.saturating_sub(out.chars().count() + 60);
    for event in ask.events.iter().rev().filter(|event| event.sender == "human" && event.kind == "message").skip(1) {
        let line: String = crate::redact::scrub(&event.text).split_whitespace().collect::<Vec<_>>().join(" ").chars().take(160).collect();
        if line.is_empty() || line.starts_with("Approved: ") || line.starts_with("Denied: ") { continue }
        let size = line.chars().count() + 3;
        if size > left { break }
        left -= size;
        asked.push(line);
    }
    if !asked.is_empty() {
        asked.reverse();
        out.push_str(&format!("\nThe human asked for these before you came or while you listened:\n- {}", asked.join("\n- ")));
    }
    out
}

// ---- For the window ----

#[derive(Serialize)]
pub struct Row {
    id: String,
    name: String,
    local: bool,
    waiting: bool,
    asking: bool,
    /// Why it cannot be asked now.
    hindered: Option<String>,
    /// Its model is another one than when it was asked.
    changed: bool,
    profile: Option<Profile>,
    skills: Option<crate::skill_vault::Selection>,
    skill_error: Option<String>,
}

fn rows(engine: &Engine) -> Vec<Row> {
    let all = saved(&engine.data);
    let skills = crate::skill_vault::selections(&engine.data);
    let asking = ASKING.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default();
    engine.config.regular().members.iter().filter_map(|id| agents::by_id(id)).map(|agent| {
        let profile = all.profiles.get(agent.id).cloned();
        Row {
            id: agent.id.into(), name: agent.name.into(), local: agents::is_local(agent), waiting: all.waiting.iter().any(|id| id == agent.id), asking: asking.contains(agent.id),
            hindered: hindered(engine, agent), changed: profile.as_ref().is_some_and(|profile| profile.model != engine.config.model(agent.id).unwrap_or_default()), profile,
            skills: skills.as_ref().ok().and_then(|choices| choices.get(agent.id)).cloned(),
            skill_error: skills.as_ref().err().cloned(),
        }
    }).collect()
}

#[tauri::command]
pub async fn ai_onboarding_view(state: tauri::State<'_, crate::AppState>) -> Result<Vec<Row>, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || Ok(rows(&engine))).await
}

/// Asks one AI the questions. The person started it and was told what it costs.
#[tauri::command]
pub async fn ai_onboarding_start(state: tauri::State<'_, crate::AppState>, agent: String) -> Result<Profile, String> {
    let engine = state.engine.clone();
    onboard(&engine, &agent).await
}

/// Skill choices live separately so repeating or forgetting the handshake cannot widen them.
#[tauri::command]
pub async fn ai_onboarding_change(
    state: tauri::State<'_, crate::AppState>, agent: String, act: String, on: Option<bool>,
    skills: Option<crate::skill_vault::Selection>, choice: Option<String>, at: Option<u64>,
) -> Result<(), String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        if act == "prefer" && (!crate::features::is_on(&engine.data, SWITCH) || !engine.config.regular().members.contains(&agent)) {
            return Err("Enable onboarding and choose a current member.".into());
        }
        match act.as_str() {
            "skills" => crate::skill_vault::choose(&engine, &agent, Some(skills.ok_or("Choose the skills to save.")?))?,
            "reset-skills" => crate::skill_vault::choose(&engine, &agent, None)?,
            _ => change(&engine.data, |all| match act.as_str() {
                "prefer" => {
                    let profile = all.profiles.get_mut(&agent).ok_or("It was not asked yet.")?;
                    let model = engine.config.model(&agent).unwrap_or_default();
                    choices::set(profile, at.ok_or("Choose a checked model.")?, &model, choice.as_deref().ok_or("Choose a skill or tool.")?, on.ok_or("Choose on or off.")?)
                }
                "briefing" => all.profiles.get_mut(&agent).map(|profile| profile.briefing = on.unwrap_or(true)).ok_or("It was not asked yet."),
                "skip" => { all.waiting.retain(|id| *id != agent); Ok(()) }
                "forget" => { all.profiles.remove(&agent); Ok(()) }
                _ => Err("That cannot be done."),
            })??,
        }
        engine.ui.signal(CHANGED, &json!({ "id": agent }));
        Ok(())
    }).await
}

#[cfg(test)]
#[path = "ai_onboarding_tests.rs"]
mod tests;
