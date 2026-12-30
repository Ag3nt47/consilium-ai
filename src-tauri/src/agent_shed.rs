//! The Agent Shed: specialist roles beyond the built-in four, kept for reuse.
//!
//! A role is a persona and its limits: what it is told, whether it may read or change files, which
//! memory it sees, and which kind of AI plays it. Every role in use can be given work by the
//! council, in the same way and under the same limits as the built-in ones (`agent_roster`).
//!
//! Creating, changing, retiring, bringing back and purging a role each go before the person on a
//! card and happen once after a yes. That holds for what the person starts in the window and for
//! what an AI proposes in its reply. A change is bound to the version that was there when it was
//! asked about.
//!
//! A purge takes the persona and all its versions away and leaves one line: the name, how many
//! versions there were and when it went.

use crate::agent_roster::Blueprint;
use crate::engine::Engine;
use crate::feature_approval::Approved;
use crate::file_cache::FileCache;
use crate::prompt_sections::Ask;
use crate::turn_hooks::{After, Answered};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub const SWITCH: &str = "agent_shed";
const CHANGED: &str = "agent_shed/changed";
const FENCE: &str = "agent-proposal";
const MAX_AGENTS: usize = 64;
const KEEP_VERSIONS: usize = 8;
/// Shorter than what the roster itself allows: a proposal has to be readable before it is approved.
const MAX_INSTRUCTIONS: usize = 6_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Version {
    pub version: u32,
    pub at: u64,
    pub blueprint: Blueprint,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    /// What it is for, in one line.
    pub purpose: String,
    /// `you`, or the id of the AI that proposed it.
    pub origin: String,
    pub retired: bool,
    /// The last one is in use.
    pub versions: Vec<Version>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Purged {
    pub role: String,
    pub versions: u32,
    pub at: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Shed {
    #[serde(default)]
    agents: Vec<Kept>,
    #[serde(default)]
    purged: Vec<Purged>,
}

/// A role as it is asked for.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Draft {
    pub role: String,
    pub purpose: String,
    pub instructions: String,
    #[serde(default = "balanced")]
    pub tier: String,
    #[serde(default)]
    pub tools: Vec<String>,
    #[serde(default)]
    pub memory: Vec<String>,
}

fn balanced() -> String {
    "balanced".into()
}

static SHED: FileCache<Shed> = FileCache::new();
static WRITE: Mutex<()> = Mutex::new(());

fn path(data: &Path) -> PathBuf {
    data.join("agent-shed.json")
}

fn shed(data: &Path) -> Shed {
    SHED.get(&path(data), crate::saved::read_to_show)
}

fn change<T>(data: &Path, act: impl FnOnce(&mut Shed) -> Result<T, String>) -> Result<T, String> {
    let _one = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let path = path(data);
    let mut shed: Shed = crate::saved::read_to_change(&path)?;
    let done = act(&mut shed)?;
    crate::store::write_atomic(&path, &serde_json::to_vec_pretty(&shed).map_err(|e| e.to_string())?).map_err(|e| format!("The shed could not be saved: {e}"))?;
    SHED.forget(&path);
    Ok(done)
}

impl Kept {
    fn now(&self) -> Option<&Version> {
        self.versions.last()
    }
    fn role(&self) -> &str {
        self.now().map_or("", |now| &now.blueprint.role)
    }
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

fn find<'a>(shed: &'a Shed, role: &str) -> Option<&'a Kept> {
    shed.agents.iter().find(|kept| same(kept.role(), role))
}

/// The roles in use, for the roster and for the council's own requests.
pub fn active(data: &Path) -> Vec<Blueprint> {
    if !crate::features::is_on(data, SWITCH) {
        return vec![];
    }
    shed(data).agents.iter().filter(|kept| !kept.retired).filter_map(|kept| kept.now().map(|now| now.blueprint.clone())).collect()
}

fn one_line(text: &str, most: usize) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().filter(|c| !c.is_control()).take(most).collect()
}

fn sha(text: &str) -> String {
    crate::skill_vault::sha256(text)[..16].to_string()
}

impl Draft {
    /// The draft tidied, with its blueprint, or what is wrong with it.
    fn checked(&self) -> Result<(Draft, Blueprint), String> {
        let mut draft = Draft { role: one_line(&self.role, 81), purpose: one_line(&self.purpose, 160), instructions: self.instructions.replace("\r\n", "\n").trim().to_string(), ..self.clone() };
        for list in [&mut draft.tools, &mut draft.memory] {
            list.sort_unstable();
            list.dedup();
        }
        if draft.purpose.is_empty() {
            return Err("Say in one line what the agent is for.".into());
        }
        if draft.role.chars().count() > 40 || !draft.role.chars().all(|c| c.is_alphanumeric() || " -&/".contains(c)) {
            return Err("A role is at most 40 letters, digits, spaces and dashes, such as Release Notes Writer.".into());
        }
        if draft.instructions.chars().count() > MAX_INSTRUCTIONS {
            return Err(format!("The instructions are longer than {MAX_INSTRUCTIONS} characters. Say it shorter: they go with every task."));
        }
        let whole = format!("{}\n{}\n{}", draft.role, draft.purpose, draft.instructions);
        if crate::redact::scrub(&whole) != whole {
            return Err("It holds what looks like a password or a key. Take that out first.".into());
        }
        let blueprint = Blueprint {
            role: draft.role.clone(), model_tier: draft.tier.clone(), system_prompt: draft.instructions.clone(), tool_allowlist: draft.tools.clone(),
            voice_id: String::new(), stereo_pan: 0.0, memory_scopes: draft.memory.clone(),
        };
        crate::agent_roster::check(&blueprint)?;
        Ok((draft, blueprint))
    }
}

/// The question about one step, with everything it is bound to. `by` is `you` or an AI's id.
fn action(data: &Path, step: &str, role: &str, draft: Option<&Draft>, by: &str) -> Result<Value, String> {
    let shed = shed(data);
    let kept = find(&shed, role);
    let version = kept.and_then(Kept::now).map_or(0, |now| now.version);
    let missing = || format!("There is no agent called {} in the shed.", one_line(role, 60));
    match step {
        "create" | "update" => {
            let (draft, _) = draft.ok_or("Say what the agent is told.")?.checked()?;
            if step == "create" {
                if crate::agent_roster::built_in(&draft.role) {
                    return Err(format!("{} is one of the built-in roles. Choose another name.", draft.role));
                }
                if kept.is_some() || find(&shed, &draft.role).is_some() {
                    return Err(format!("There is an agent called {} already. Change that one instead.", draft.role));
                }
                if shed.agents.len() >= MAX_AGENTS {
                    return Err(format!("The shed holds {MAX_AGENTS} agents, which is as many as it takes. Purge one first."));
                }
            } else {
                let now = kept.ok_or_else(missing)?;
                if !same(now.role(), &draft.role) {
                    return Err("An agent keeps its name. Create another one for another role.".into());
                }
                if now.purpose == draft.purpose && now.now().is_some_and(|now| draft.checked().is_ok_and(|(_, new)| new == now.blueprint)) {
                    return Err("Nothing in it is different.".into());
                }
            }
            Ok(json!({ "do": step, "role": draft.role, "version": version, "by": by, "sha": sha(&draft.instructions), "draft": draft }))
        }
        "retire" | "restore" | "purge" => {
            let now = kept.ok_or_else(missing)?;
            if (step == "retire") == now.retired && step != "purge" {
                return Err(format!("{} is {} already.", now.role(), if now.retired { "retired" } else { "in use" }));
            }
            if step == "purge" && by != "you" {
                return Err("Only you can ask for a purge.".into());
            }
            Ok(json!({ "do": step, "role": now.role(), "version": version, "by": by }))
        }
        _ => Err("That is nothing the shed does.".into()),
    }
}

pub fn approval_words(action: &Value) -> Result<String, String> {
    let role = action["role"].as_str().filter(|role| !role.is_empty()).ok_or("No agent is named.")?;
    let version = action["version"].as_u64().ok_or("No version is named.")?;
    let by = match action["by"].as_str() { Some("you") | None => String::new(), Some(ai) => format!(", as {ai} proposed above") };
    Ok(match action["do"].as_str() {
        Some(step @ ("create" | "update")) => {
            let (draft, blueprint) = serde_json::from_value::<Draft>(action["draft"].clone()).map_err(|_| "The agent cannot be read.")?.checked()?;
            let files = if blueprint.tool_allowlist.iter().any(|tool| tool == "edit") { "may read files and change them in its own worktree" } else if blueprint.tool_allowlist.is_empty() { "may not read files" } else { "may read files" };
            let memory = if draft.memory.is_empty() { "no memory".into() } else { format!("{} memory", draft.memory.join(" and ")) };
            format!("{} the agent {role}{by}, which the council can then give work to. For: {}. It {files}, sees {memory} and is played by a {} AI. Its instructions ({} characters, checksum {}) begin \"{}\"",
                if step == "create" { "create".into() } else { format!("replace version {version} of") }, draft.purpose, draft.tier, draft.instructions.chars().count(), sha(&draft.instructions), one_line(&draft.instructions, 200))
        }
        Some("retire") => format!("retire the agent {role} (version {version}){by}. It gets no more work and can be brought back"),
        Some("restore") => format!("bring back the agent {role} (version {version}){by}, so that the council can give it work again"),
        Some("purge") => format!("purge the agent {role}: delete its instructions and all its versions from the shed for good. What already stands in the chats and in the roster stays there"),
        _ => return Err("That is nothing the shed does.".into()),
    })
}

pub fn approved(engine: &Arc<Engine>, ok: Approved) {
    let said = act(engine, &ok).unwrap_or_else(|why| format!("The shed was not changed: {why}"));
    let _ = engine.note(ok.conversation(), &said);
    engine.ui.signal(CHANGED, &json!({}));
}

/// Whether the AI that is named on the card really wrote this in the chat.
fn wrote(engine: &Engine, conversation: &str, by: &str, role: &str, draft: Option<&Draft>) -> Result<bool, String> {
    Ok(engine.store.load(conversation)?.iter().filter(|event| event.sender == by).filter_map(|event| proposed(&event.text)).any(|found| match (found, draft) {
        (Ok(Proposal::Agent(found)), Some(draft)) => found.checked().is_ok_and(|(found, _)| found == *draft),
        (Ok(Proposal::Retire(found)), None) => same(&found, role),
        _ => false,
    }))
}

fn act(engine: &Engine, ok: &Approved) -> Result<String, String> {
    let data = engine.data.as_path();
    let asked = ok.action();
    let (step, role) = (asked["do"].as_str().unwrap_or(""), asked["role"].as_str().unwrap_or(""));
    let draft: Option<Draft> = serde_json::from_value(asked["draft"].clone()).ok();
    let by = asked["by"].as_str().unwrap_or("you");
    if by != "you" && !wrote(engine, ok.conversation(), by, role, draft.as_ref())? {
        return Err("the message that proposes it is not in this chat.".into());
    }
    // The same question asked again now has to be the one that was answered.
    if action(data, step, role, draft.as_ref(), by)? != *asked {
        return Err("it is not as it was when you were asked. Ask again.".into());
    }
    let at = crate::store::now_ms();
    change(data, |shed| {
        let place = shed.agents.iter().position(|kept| same(kept.role(), role));
        match (step, place) {
            ("create", None) | ("update", Some(_)) => {
                let (draft, blueprint) = draft.ok_or("it cannot be read.")?.checked()?;
                let place = place.unwrap_or_else(|| {
                    shed.agents.push(Kept { purpose: String::new(), origin: asked["by"].as_str().unwrap_or("you").into(), retired: false, versions: vec![] });
                    shed.agents.len() - 1
                });
                let kept = &mut shed.agents[place];
                let version = kept.now().map_or(0, |now| now.version) + 1;
                kept.purpose = draft.purpose;
                kept.retired = false;
                kept.versions.push(Version { version, at, blueprint });
                if kept.versions.len() > KEEP_VERSIONS { kept.versions.remove(0); }
                Ok(if version == 1 { format!("{role} is in the Agent Shed and can be given work.") } else { format!("{role} is now version {version}. Work it is doing goes on as it was started.") })
            }
            ("retire", Some(place)) => { shed.agents[place].retired = true; Ok(format!("{role} is retired and gets no more work.")) }
            ("restore", Some(place)) => { shed.agents[place].retired = false; Ok(format!("{role} is back in use.")) }
            ("purge", Some(place)) => {
                let gone = shed.agents.remove(place);
                shed.purged.push(Purged { role: gone.role().into(), versions: gone.now().map_or(0, |now| now.version), at });
                let most = shed.purged.len().saturating_sub(200);
                shed.purged.drain(..most);
                Ok(format!("{role} was purged. Only its name and the time are kept."))
            }
            _ => Err("it is not as it was when you were asked.".into()),
        }
    })
}

// ---- What the AIs are told ----

pub fn for_prompt(ask: &Ask) -> String {
    let shed = shed(ask.data);
    let used: Vec<String> = shed.agents.iter().filter(|kept| !kept.retired).map(|kept| format!("- {}: {}", kept.role(), kept.purpose)).collect();
    if used.is_empty() || ask.workspace.is_none() || !ask.mentions(&["specialist", "agent", "delegate"]) {
        return String::new();
    }
    let mut out = String::from("\n\nAGENT SHED\nMore specialist roles the human keeps. Use the name as \"role\" in a SPECIALIST line, under the same rules as the built-in roles.\n");
    for (at, line) in used.iter().enumerate() {
        if out.chars().count() + line.chars().count() > if ask.local { 540 } else { 1_400 } {
            out.push_str(&format!("and {} more\n", used.len() - at));
            break;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

pub fn guide() -> String {
    format!("\n\nPROPOSING AN AGENT\nWhen the human asks for a specialised agent, or the same kind of work keeps coming back, you may propose one for their Agent Shed: at most one in a reply, in one closed fence, valid JSON:\n\
```{FENCE}\n{{\"role\":\"Release Notes Writer\",\"purpose\":\"Turns merged changes into release notes\",\"instructions\":\"What it does, how, and how it checks its work.\",\"tier\":\"balanced\",\"tools\":[\"read\"],\"memory\":[\"project\"]}}\n```\n\
tier is fast (a model on this computer if there is one), balanced or frontier. tools is [], [\"read\"] or [\"read\",\"edit\"]: ask for the least that does the job. memory holds any of global, project, agent. The same role again proposes a change of it; \
{{\"retire\":\"Release Notes Writer\"}} proposes to retire it. The human reads it and decides. Do not say that it exists before they did.")
}

#[derive(Debug, PartialEq)]
enum Proposal {
    Agent(Draft),
    Retire(String),
}

fn proposed(text: &str) -> Option<Result<Proposal, String>> {
    let block = crate::runcmd::fenced_blocks(text).into_iter().find(|block| block.lang == FENCE && block.closed)?;
    let read = || -> Result<Proposal, String> {
        let json: Value = serde_json::from_str(&block.code).map_err(|e| format!("it is not valid JSON ({e})."))?;
        if let Some(role) = json["retire"].as_str() {
            return Ok(Proposal::Retire(role.into()));
        }
        serde_json::from_value(json).map(Proposal::Agent).map_err(|e| format!("{e}."))
    };
    Some(read())
}

/// A proposal in a reply goes before the person. Nothing else comes of it.
pub fn after_answer(answer: &Answered) -> After {
    let Some(found) = proposed(&answer.event.text) else { return After::default() };
    let left = found.and_then(|found| match found {
        Proposal::Retire(role) => action(answer.data, "retire", &role, None, answer.agent.id),
        Proposal::Agent(draft) => action(answer.data, if find(&shed(answer.data), &one_line(&draft.role, 81)).is_some() { "update" } else { "create" }, &one_line(&draft.role, 81), Some(&draft), answer.agent.id),
    }).and_then(|asked| crate::proposals::leave(answer.data, SWITCH, answer.conversation, asked));
    After { notes: left.err().map(|why| format!("The agent that {} proposed was not taken up: {why}", answer.agent.name)).into_iter().collect(), later: vec![] }
}

// ---- For the window ----

#[derive(Serialize)]
pub struct View {
    agents: Vec<Kept>,
    purged: Vec<Purged>,
    /// The four that come with Consilium, to start another one from.
    built_in: Vec<Blueprint>,
}

#[tauri::command]
pub async fn agent_shed_view(state: tauri::State<'_, crate::AppState>) -> Result<View, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        let Shed { mut agents, mut purged } = shed(&engine.data);
        agents.sort_by_key(|kept| kept.role().to_lowercase());
        purged.reverse();
        Ok(View { agents, purged, built_in: crate::agent_roster::offered(None) })
    }).await
}

/// Puts one step into the chat as a card. The step is done by the answer.
#[tauri::command]
pub async fn agent_shed_ask(state: tauri::State<'_, crate::AppState>, conversation: String, step: String, role: String, draft: Option<Draft>) -> Result<String, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || ask(&engine, &conversation, &step, &role, draft.as_ref())).await
}

fn ask(engine: &Engine, conversation: &str, step: &str, role: &str, draft: Option<&Draft>) -> Result<String, String> {
    if !crate::store::valid_id(conversation) {
        return Err("Open a conversation first.".into());
    }
    crate::feature_approval::ask(engine, conversation, SWITCH, action(&engine.data, step, role, draft, "you")?)
}

#[cfg(test)]
#[path = "agent_shed_tests.rs"]
mod tests;
