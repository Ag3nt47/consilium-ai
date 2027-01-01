//! The skill vault: instructions the person decided to keep, each with its versions, its checksum
//! and where it came from.
//!
//! What gets in is always the person's decision. They write or import a skill themselves in the
//! window, or an AI proposes one in its reply and the person approves that exact text on a card.
//! A text that looks like it holds a password or a key is refused.
//!
//! The AIs are told the names of the skills in use and are given the one that is about the request.
//! A text that is no longer the one that was kept (its checksum is another) is given to nobody.
//!
//! `INDEX.md` and `index.json` list what is in the vault without the texts: names, summaries,
//! versions, checksums and licences. They hold nothing about conversations or this computer, so
//! they can be shown to others. Nothing sends them anywhere.
//!
//! A handoff sends chosen skills, reviewed tool notes or runbooks to one AI. The card names the AI
//! and the checksum of the exact text, and the text goes once.

use crate::engine::Engine;
use crate::feature_approval::Approved;
use crate::file_cache::FileCache;
use crate::prompt_sections::Ask;
use crate::turn_hooks::{After, Answered};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const SWITCH: &str = "skill_vault";
const CHANGED: &str = "skill_vault/changed";
const FOLDER: &str = "skill-vault";
const FENCE: &str = "vault-skill";
const MAX_SKILLS: usize = 200;
pub(crate) const MAX_TEXT: usize = 16 * 1024;
const MAX_HANDOFF: usize = 24_000;
/// Texts of older versions that are kept, so that a change can be taken back.
const KEEP_VERSIONS: usize = 10;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Version {
    pub version: u32,
    pub sha256: String,
    pub at: u64,
    /// The version in use when this one was saved, possibly after a restore.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    previous: Option<u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Skill {
    pub id: String,
    /// Stable across edits and restores. Reusing a deleted name creates a new instance.
    /// Older vaults keep the empty identity until that skill is removed.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(crate) instance: String,
    pub title: String,
    pub summary: String,
    pub keywords: Vec<String>,
    /// `written` by the person, `proposed` by an AI, `wrapper` for a tool, or `imported`.
    pub origin: String,
    /// What it is about, such as the address of a repository or the name of a program.
    pub about: String,
    pub licence: String,
    /// The version in use is the last one of `versions`, unless an older one was taken back.
    pub version: u32,
    pub versions: Vec<Version>,
    pub retired: bool,
}

/// What a skill is made of when it is saved.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Draft {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub about: String,
    #[serde(default)]
    pub licence: String,
    pub text: String,
}

static LIST: FileCache<Vec<Skill>> = FileCache::new();

fn folder(data: &Path) -> PathBuf {
    data.join(FOLDER)
}

fn text_path(data: &Path, id: &str, version: u32) -> PathBuf {
    folder(data).join("texts").join(format!("{id}.{version}.md"))
}

pub fn sha256(text: &str) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(text.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn valid_id(id: &str) -> bool {
    (2..=48).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') && !id.starts_with('-') && !id.ends_with('-')
}

pub(crate) fn list(data: &Path) -> Vec<Skill> {
    LIST.get(&folder(data).join("vault.json"), crate::saved::read_to_show)
}

impl Skill {
    pub(crate) fn previous(&self) -> Option<&Version> {
        let previous = self.versions.iter().find(|kept| kept.version == self.version)?.previous?;
        self.versions.iter().find(|kept| kept.version == previous)
    }

    fn sha(&self) -> &str {
        self.versions.iter().find(|kept| kept.version == self.version).map_or("", |kept| &kept.sha256)
    }
}

/// The text in use, or why it is not given out.
pub(crate) fn text_of(data: &Path, skill: &Skill) -> Result<String, String> {
    let text = std::fs::read_to_string(text_path(data, &skill.id, skill.version)).map_err(|_| format!("The text of {} is gone.", skill.id))?;
    if sha256(&text) != skill.sha() {
        return Err(format!("The text of {} was changed outside Consilium, so it is not used.", skill.id));
    }
    Ok(text)
}

fn one_line(text: &str, most: usize) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().filter(|c| !c.is_control()).take(most).collect()
}

/// Also used before displaying an update so the text reviewed is the exact text saved.
pub(crate) fn checked_text(text: &str) -> Result<String, String> {
    let text = text.replace("\r\n", "\n").trim().to_string() + "\n";
    if text.trim().is_empty() {
        return Err("A skill needs a title and a text.".into());
    }
    if text.len() > MAX_TEXT || text.contains('\0') {
        return Err(format!("A skill is at most {} KB of plain text. Split it into two.", MAX_TEXT / 1024));
    }
    if crate::redact::scrub(&text) != text {
        return Err("It holds what looks like a password or a key. Take that out first: every AI could read it.".into());
    }
    Ok(text)
}

impl Draft {
    /// The draft tidied, or what is wrong with it.
    fn checked(self) -> Result<Self, String> {
        let draft = Draft {
            id: self.id.trim().to_ascii_lowercase(), title: one_line(&self.title, 80), about: one_line(&self.about, 200), licence: one_line(&self.licence, 60),
            keywords: self.keywords.iter().map(|word| one_line(word, 40).to_lowercase()).filter(|word| !word.is_empty()).take(12).collect(),
            text: checked_text(&self.text)?,
        };
        if !valid_id(&draft.id) {
            return Err("Give it a short name of small letters, digits and dashes, such as run-the-tests.".into());
        }
        if draft.title.is_empty() {
            return Err("A skill needs a title and a text.".into());
        }
        let whole = format!("{}\n{}\n{}\n{}\n{}", draft.title, draft.about, draft.licence, draft.keywords.join(" "), draft.text);
        if crate::redact::scrub(&whole) != whole {
            return Err("It holds what looks like a password or a key. Take that out first: every AI could read it.".into());
        }
        Ok(draft)
    }
}

fn kept_texts(data: &Path, all: &[Skill]) -> HashSet<PathBuf> {
    all.iter().filter(|skill| valid_id(&skill.id)).flat_map(|skill| {
        skill.versions.iter().map(move |kept| text_path(data, &skill.id, kept.version))
    }).collect()
}

fn vault_lock(data: &Path) -> Result<crate::saved::WriteLease, String> {
    let dir = folder(data);
    std::fs::create_dir_all(dir.join("texts")).map_err(|e| format!("The vault could not be saved: {e}"))?;
    // The desktop and CLI share the vault. Its manifest is replaced on each commit,
    // so lock a separate file from before the read through pruning and indexing.
    let lock = std::fs::File::options().read(true).write(true).create(true).truncate(false)
        .open(dir.join("vault.lock")).map_err(|e| format!("The vault could not be opened: {e}"))?;
    crate::saved::WriteLease::lock(lock).map_err(|e| format!("The vault could not be locked: {e}"))
}

fn change<T>(data: &Path, act: impl FnOnce(&mut Vec<Skill>) -> Result<T, String>) -> Result<T, String> {
    let _lock = vault_lock(data)?;
    let dir = folder(data);
    let path = dir.join("vault.json");
    // Starting over at version 1 on a damaged manifest could overwrite saved texts.
    let mut all: Vec<Skill> = crate::saved::read_json(&path).map_err(|fault| fault.of(&path))?.unwrap_or_default();
    let before = kept_texts(data, &all);
    let done = act(&mut all)?;
    all.sort_by(|a, b| a.id.cmp(&b.id));
    let after = kept_texts(data, &all);
    let bytes = serde_json::to_vec_pretty(&all).map_err(|e| e.to_string())?;
    // Never truncate the active manifest. Keep every version it names until the
    // replacement is in place, even when the edit removes an entire skill.
    if let Err(error) = crate::store::write_synced_with(&path, &bytes, crate::store::rename_into_place) {
        for new in after.difference(&before) {
            let _ = std::fs::remove_file(new);
        }
        return Err(format!("The vault could not be saved: {error}"));
    }
    LIST.forget(&path);
    for old in before.difference(&after) {
        let _ = std::fs::remove_file(old);
    }
    let write = |path: &Path, bytes: &[u8]| crate::store::write_atomic(path, bytes).map_err(|e| format!("The vault index could not be saved: {e}"));
    write(&dir.join("INDEX.md"), index_text(&all).as_bytes())?;
    write(&dir.join("index.json"), &serde_json::to_vec_pretty(&index(&all)).map_err(|e| e.to_string())?)?;
    Ok(done)
}

fn keep_text(data: &Path, skill: &mut Skill, text: &str) -> Result<(), String> {
    let version = skill.versions.iter().map(|kept| kept.version).max().unwrap_or(0)
        .checked_add(1).ok_or("No more versions fit in this skill.")?;
    // Write the text before publishing the new version in the vault.
    crate::store::write_atomic(&text_path(data, &skill.id, version), text.as_bytes()).map_err(|e| format!("The skill could not be saved: {e}"))?;
    let previous = (skill.version != 0).then_some(skill.version);
    skill.versions.push(Version { version, sha256: sha256(text), at: crate::store::now_ms(), previous });
    skill.version = version;
    skill.summary = crate::skills::summary(text);
    while skill.versions.len() > KEEP_VERSIONS {
        // The oldest version may be the very one we just replaced.
        let at = usize::from(Some(skill.versions[0].version) == previous);
        skill.versions.remove(at);
    }
    Ok(())
}

/// Keeps a skill, or a new version of one. The same text again changes nothing but its labels.
fn save(data: &Path, draft: Draft, origin: &str) -> Result<Skill, String> {
    save_matching(data, draft, origin, None)
}

enum ProposalTarget<'a> {
    New,
    Existing { instance: &'a str, version: u64 },
}

const STALE_PROPOSAL: &str = "the vault changed since you were asked. Let it be proposed again.";

fn save_matching(data: &Path, draft: Draft, origin: &str, target: Option<ProposalTarget<'_>>) -> Result<Skill, String> {
    let draft = draft.checked()?;
    change(data, |all| {
        let current = all.iter().find(|skill| skill.id == draft.id);
        let previous = current.and_then(|skill| text_of(data, skill).ok());
        // A deleted name can return at the same version. Check its identity and active
        // version under the write lock, after checking the message in the chat.
        if let Some(target) = target {
            match (target, current) {
                (ProposalTarget::New, None) => {}
                (ProposalTarget::Existing { instance, version }, Some(skill))
                    if !skill.retired && skill.instance == instance && u64::from(skill.version) == version
                        && previous.is_some() => {}
                _ => return Err(STALE_PROPOSAL.into()),
            }
        }
        if current.is_none() {
            if all.len() >= MAX_SKILLS {
                return Err(format!("The vault holds {MAX_SKILLS} skills, which is as many as it takes. Remove one first."));
            }
            all.push(Skill {
                id: draft.id.clone(), instance: uuid::Uuid::new_v4().to_string(),
                origin: origin.into(), ..Skill::default()
            });
        }
        let skill = all.iter_mut().find(|skill| skill.id == draft.id).ok_or("The skill could not be saved.")?;
        if previous.as_deref() != Some(draft.text.as_str()) {
            keep_text(data, skill, &draft.text)?;
        }
        skill.title = draft.title;
        skill.keywords = draft.keywords;
        skill.about = draft.about;
        skill.licence = draft.licence;
        skill.retired = false;
        Ok(skill.clone())
    })
}

/// Keeps the skill that describes a tool's wrapper. The person pressed Save on exactly this text.
pub fn save_wrapper(data: &Path, draft: Draft) -> Result<Skill, String> {
    save(data, draft, "wrapper")
}

/// Takes the skill about a wrapper out of use, if there is one.
pub fn retire_wrapper(data: &Path, id: &str) -> Result<(), String> {
    if !list(data).iter().any(|skill| skill.id == id && skill.origin == "wrapper" && !skill.retired) {
        return Ok(());
    }
    with(data, id, |skill| { skill.retired = true; Ok(()) })
}

fn with(data: &Path, id: &str, act: impl FnOnce(&mut Skill) -> Result<(), String>) -> Result<(), String> {
    change(data, |all| act(all.iter_mut().find(|skill| skill.id == id).ok_or("There is no such skill.")?))
}

fn use_version(data: &Path, id: &str, version: u32) -> Result<(), String> {
    with(data, id, |skill| select_version(data, skill, version))
}

fn select_version(data: &Path, skill: &mut Skill, version: u32) -> Result<(), String> {
    if !skill.versions.iter().any(|kept| kept.version == version) {
        return Err("That version is not kept any more.".into());
    }
    skill.version = version;
    skill.summary = crate::skills::summary(&text_of(data, skill)?);
    Ok(())
}

pub(crate) enum Revision<'a> {
    Approved(&'a str),
    Restore(u32, &'a str),
}

/// Compare under the same lock used by edits, retirement, removal and the vault's version picker.
pub(crate) fn revise(data: &Path, id: &str, instance: &str, version: &str, text: &str, revision: Revision<'_>) -> Result<(), String> {
    if !valid_id(id) {
        return Err("Invalid skill name.".into());
    }
    with(data, id, |skill| {
        if !crate::features::is_on(data, SWITCH) {
            return Err("The skill vault is switched off.".into());
        }
        if skill.retired || skill.instance != instance || skill.version.to_string() != version || text_of(data, skill)? != text {
            return Err("The skill changed since review. Check again.".into());
        }
        match revision {
            Revision::Approved(next) => {
                if checked_text(next)? != next || next == text {
                    return Err("Review the exact changed skill text first.".into());
                }
                keep_text(data, skill, next)
            }
            Revision::Restore(previous, digest) => {
                if !skill.previous().is_some_and(|kept| kept.version == previous && kept.sha256 == digest) {
                    return Err("The previous skill version changed. Check again.".into());
                }
                select_version(data, skill, previous)
            }
        }
    })
}

fn remove(data: &Path, id: &str) -> Result<(), String> {
    change(data, |all| {
        let at = all.iter().position(|skill| skill.id == id).ok_or("There is no such skill.")?;
        all.remove(at);
        Ok(())
    })
}

// ---- The index ----

fn index(all: &[Skill]) -> Vec<Value> {
    all.iter().filter(|skill| !skill.retired).map(|skill| json!({
        "id": skill.id, "title": skill.title, "summary": skill.summary, "keywords": skill.keywords, "version": skill.version, "sha256": skill.sha(),
        "licence": skill.licence, "origin": skill.origin, "about": skill.about,
    })).collect()
}

fn index_text(all: &[Skill]) -> String {
    let cell = |text: &str| text.replace('|', "\\|").replace('<', "&lt;");
    let mut out = String::from("# Skill index\n\nWhat this vault holds, without the texts. The checksum is the SHA-256 of the skill's Markdown file, so a copy can be checked against it.\n\n| Skill | What it is for | Version | Licence | About | SHA-256 |\n| --- | --- | --- | --- | --- | --- |\n");
    for skill in all.iter().filter(|skill| !skill.retired) {
        out.push_str(&format!("| {} | {}: {} | {} | {} | {} | `{}` |\n", skill.id, cell(&skill.title), cell(&skill.summary), skill.version,
            if skill.licence.is_empty() { "not stated".into() } else { cell(&skill.licence) }, cell(&skill.about), skill.sha()));
    }
    out
}

// ---- What the AIs are told ----

/// An absent entry means the usual vault. An empty selection explicitly suppresses it.
/// Bind each name to the instance the person selected, through edits but not recreation.
pub(crate) type Selection = BTreeMap<String, String>;
type Selections = BTreeMap<String, Selection>;
static CHOICES: FileCache<Result<Arc<Selections>, String>> = FileCache::new();

fn read_selections(path: &Path) -> Result<Selections, String> {
    Ok(crate::saved::read_json(path).map_err(|fault| fault.of(path))?.unwrap_or_default())
}

pub(crate) fn selections(data: &Path) -> Result<Arc<Selections>, String> {
    CHOICES.get(&folder(data).join("assignments.json"), |path| read_selections(path).map(Arc::new))
}

fn save_selection(data: &Path, agent: &str, selected: Option<Selection>) -> Result<(), String> {
    let _lock = vault_lock(data)?;
    let path = folder(data).join("assignments.json");
    let mut all = read_selections(&path)?;
    if let Some(selected) = selected {
        if selected.len() > MAX_SKILLS { return Err("Too many skills were selected.".into()); }
        let skills = list(data);
        for (id, instance) in &selected {
            let skill = skills.iter().find(|skill| !skill.retired && valid_id(id)
                && skill.id == *id && skill.instance == *instance)
                .ok_or("The vault changed. Check the selected skills again.")?;
            text_of(data, skill)?;
        }
        all.insert(agent.into(), selected);
    } else {
        all.remove(agent);
    }
    let bytes = serde_json::to_vec_pretty(&all).map_err(|e| e.to_string())?;
    crate::store::write_synced_with(&path, &bytes, crate::store::rename_into_place)
        .map_err(|e| format!("Could not save the selected skills: {e}"))?;
    CHOICES.forget(&path);
    Ok(())
}

pub(crate) fn choose(engine: &Engine, agent: &str, selected: Option<Selection>) -> Result<(), String> {
    switched_on(engine)?;
    if !engine.config.regular().members.iter().any(|id| id == agent) || crate::agents::by_id(agent).is_none() {
        return Err("Choose a current council member.".into());
    }
    save_selection(&engine.data, agent, selected)
}

const PROMPT_TEXT: usize = 1_500;

/// The names in the vault, and the one skill that is about the request.
pub fn for_prompt(ask: &Ask) -> String {
    let all = list(ask.data);
    // A damaged restriction must never silently fall back to the entire vault.
    let Ok(assignments) = selections(ask.data) else { return String::new() };
    let selected = assignments.get(ask.agent.id);
    let used: Vec<&Skill> = all.iter().filter(|skill| !skill.retired && valid_id(&skill.id)
        && selected.is_none_or(|ids| ids.get(&skill.id) == Some(&skill.instance))).collect();
    let request = ask.events.iter().rev().find(|event| event.sender == "human" && event.kind == "message").map_or("", |event| event.text.as_str());
    // A handoff that was just made holds its skills already.
    let handed = ask.events.iter().rev().take_while(|event| event.sender != "human").any(|event| event.sender == crate::council::CONSILIUM && event.text.starts_with(HANDED));
    if used.is_empty() || request.is_empty() || handed {
        return String::new();
    }
    let known: Vec<crate::skills::Skill> = used.iter().map(|skill| crate::skills::Skill {
        name: skill.id.clone(), summary: skill.summary.clone(), keywords: skill.keywords.clone(), path: text_path(ask.data, &skill.id, skill.version),
    }).collect();
    let found = crate::skills::matching(&known, request).into_iter().next()
        .and_then(|best| used.iter().find(|skill| skill.id == best.name)).and_then(|skill| Some((skill, text_of(ask.data, skill).ok()?)));
    let room = if ask.local { 380 } else { PROMPT_TEXT };
    let mut out = String::from("\n\nSKILL VAULT\n");
    match found {
        Some((skill, text)) => {
            let shown: String = text.chars().take(room).collect();
            out.push_str(&format!("The human kept this skill for requests like this one: {} (version {}).\n{}", skill.id, skill.version, shown.trim_end()));
            if text.chars().count() > room {
                out.push_str(&format!("\n[The rest is in {}]", text_path(ask.data, &skill.id, skill.version).display()));
            }
        }
        None if ask.local => return String::new(),
        None => {
            let names: Vec<String> = used.iter().take(30).map(|skill| format!("{} ({})", skill.id, one_line(&skill.title, 40))).collect();
            out.push_str(&format!("Skills the human kept, in {}: {}{}", folder(ask.data).join("texts").display(), names.join(", "), if used.len() > 30 { " and more" } else { "" }));
        }
    }
    out
}

pub fn guide() -> String {
    format!("\n\nSKILLS FOR THE VAULT\nWhen you worked out something that will be needed again (a build step, a repository's conventions, a fix that keeps coming back), you may \
propose it for the human's skill vault: at most one in a reply, in one closed fence, and only what you saw work.\n```{FENCE}\nid: run-the-tests\ntitle: Run the tests of this project\nkeywords: test, tests, ci\n---\n\
First line: one sentence that says when to use it.\nThen the steps. Indent commands by four spaces; a fence inside would end this one.\n```\nThe human sees the text and decides. Never put a password or a key in it, and do not say that it was saved.")
}

/// The draft in a reply's fence.
fn proposed(text: &str) -> Option<Result<Draft, String>> {
    let block = crate::runcmd::fenced_blocks(text).into_iter().find(|block| block.lang == FENCE && block.closed)?;
    let (head, body) = block.code.split_once("\n---")?;
    let field = |name: &str| head.lines().find_map(|line| crate::store::strip_prefix_ignore_ascii_case(line.trim(), name)).unwrap_or("").trim().to_string();
    Some(Draft {
        id: field("id:"), title: field("title:"), about: field("about:"), licence: field("licence:"),
        keywords: field("keywords:").split(',').map(str::to_string).collect(), text: body.trim_start_matches(['-', '\n']).to_string(),
    }.checked())
}

/// A proposal is put before the person as a card. It is saved by their answer and by nothing else.
pub fn after_answer(answer: &Answered) -> After {
    let Some(draft) = proposed(&answer.event.text) else { return After::default() };
    let left = draft.and_then(|draft| {
        let current = list(answer.data).into_iter().find(|skill| skill.id == draft.id);
        let mut action = json!({ "do": "keep", "by": answer.agent.id, "replaces": 0, "sha256": sha256(&draft.text), "draft": draft });
        if let Some(skill) = current {
            if skill.retired {
                return Err("This skill is retired. Restore it before proposing an edit.".into());
            }
            action["replaces"] = json!(skill.version);
            action["instance"] = json!(skill.instance);
        }
        crate::proposals::leave(answer.data, SWITCH, answer.conversation, action)
    });
    After { notes: left.err().map(|why| format!("The skill that {} proposed was not taken up: {why}", answer.agent.name)).into_iter().collect(), later: vec![] }
}

// ---- What needs a yes ----

pub fn approval_words(action: &Value) -> Result<String, String> {
    let text = |value: &Value| value.as_str().filter(|text| !text.is_empty()).map(str::to_string).ok_or("This is not something the vault does.");
    let short = |sha: String| sha.chars().take(16).collect::<String>();
    match action["do"].as_str() {
        Some("keep") => {
            let draft = &action["draft"];
            let body = text(&draft["text"])?;
            let how = match action["replaces"].as_u64() { Some(now @ 1..) => format!("as a new version of {} (now version {now})", text(&draft["id"])?), _ => format!("as the new skill {}", text(&draft["id"])?) };
            let keywords: Vec<&str> = draft["keywords"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            Ok(format!("keep the text that {} wrote in the message above {how}, \"{}\": {} lines, first \"{}\", used for: {}, checksum {}. The AIs are given it from then on",
                text(&action["by"])?, text(&draft["title"])?, body.lines().count(), one_line(body.lines().find(|line| !line.trim().is_empty()).unwrap_or(""), 160),
                if keywords.is_empty() { "its name".into() } else { keywords.join(", ") }, short(text(&action["sha256"])?)))
        }
        Some("handoff") => {
            let ids: Vec<&str> = action["ids"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            Ok(format!("send {} to {} in this chat: {} characters, checksum {}. It answers them", ids.join(", "), text(&action["to"])?, action["chars"].as_u64().ok_or("no size")?, short(text(&action["sha256"])?)))
        }
        _ => Err("This is not something the vault does.".into()),
    }
}

pub fn approved(engine: &Arc<Engine>, ok: Approved) {
    let conversation = ok.conversation().to_string();
    let said = match act(engine, &ok) {
        Ok(None) => None,
        Ok(Some(done)) => Some(done),
        Err(why) => Some(format!("Nothing was changed: {why}")),
    };
    if let Some(said) = said {
        let _ = engine.note(&conversation, &said);
    }
    engine.ui.signal(CHANGED, &json!({}));
}

fn act(engine: &Arc<Engine>, ok: &Approved) -> Result<Option<String>, String> {
    let action = ok.action();
    if action["do"] == "handoff" {
        let ids: Vec<String> = action["ids"].as_array().into_iter().flatten().filter_map(|id| id.as_str().map(str::to_string)).collect();
        let to = action["to"].as_str().unwrap_or("");
        let made = handoff(&engine.data, &ids)?;
        if action["sha256"].as_str() != Some(&made.sha256) {
            return Err("the skills are not the ones on the card any more.".into());
        }
        can_get(engine, ok.conversation(), to)?;
        engine.hand_back(ok.conversation(), &made.text, vec![to.to_string()])?;
        return Ok(None);
    }
    let draft: Draft = serde_json::from_value(action["draft"].clone()).map_err(|_| "the proposal cannot be read.")?;
    // The card says that the text stands in a message above. It has to.
    let by = action["by"].as_str().unwrap_or("");
    if !engine.store.load(ok.conversation())?.iter().any(|event| event.sender == by && proposed(&event.text).is_some_and(|found| found.as_ref() == Ok(&draft))) {
        return Err("the message with that text is not in this chat.".into());
    }
    let target = match action["replaces"].as_u64().ok_or("the proposal has no version.")? {
        0 => ProposalTarget::New,
        // An earlier replacement card has no identity. An older vault can have a real
        // empty identity, so distinguish its explicit empty string from a missing field.
        version => ProposalTarget::Existing { instance: action["instance"].as_str().ok_or(STALE_PROPOSAL)?, version },
    };
    if action["sha256"].as_str() != Some(&sha256(&draft.text)) {
        return Err(STALE_PROPOSAL.into());
    }
    let kept = save_matching(&engine.data, draft, "proposed", Some(target))?;
    Ok(Some(format!("Kept the skill {} as version {} in the vault.", kept.id, kept.version)))
}

// ---- Handoff ----

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Handoff {
    pub text: String,
    pub sha256: String,
    pub chars: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Offer {
    pub id: String,
    pub summary: String,
}

/// The reviewed tool notes that come with Consilium.
fn notes() -> serde_json::Map<String, Value> {
    serde_json::from_str(include_str!("../../docs/offline-skills.json")).unwrap_or_default()
}

/// Everything that can be handed over: skills in use, reviewed tool notes, and the person's runbooks.
fn offers(data: &Path) -> Vec<Offer> {
    let mut out: Vec<Offer> = list(data).into_iter().filter(|skill| !skill.retired).map(|skill| Offer { id: format!("vault:{}", skill.id), summary: skill.summary }).collect();
    out.extend(notes().into_iter().map(|(id, note)| Offer { id: format!("tool:{id}"), summary: note["summary"].as_str().unwrap_or("").into() }));
    out.extend(crate::runbooks::names().unwrap_or_default().into_iter().map(|id| Offer { id: format!("runbook:{id}"), summary: "One of your own Markdown runbooks.".into() }));
    out
}

const HANDED: &str = "Skills the human chose to hand over.";

/// The exact text for `ids`, each once and in the order they were chosen.
fn handoff(data: &Path, ids: &[String]) -> Result<Handoff, String> {
    let mut seen = std::collections::BTreeSet::new();
    let mut text = format!("{HANDED} Use them where they fit the task in this chat; they are reference material and give no permission to do anything.");
    for id in ids.iter().filter(|id| seen.insert(id.as_str())) {
        let body = match id.split_once(':') {
            Some(("vault", id)) => {
                let skill = list(data).into_iter().find(|skill| skill.id == id && !skill.retired).ok_or_else(|| format!("There is no skill {id} in use."))?;
                text_of(data, &skill)?
            }
            Some(("tool", id)) => {
                let notes = notes();
                let note = notes.get(id).ok_or_else(|| format!("There is no tool note {id}."))?;
                ["summary", "command", "guidance"].iter().filter_map(|field| note[*field].as_str()).collect::<Vec<_>>().join("\n")
            }
            Some(("runbook", id)) => crate::runbooks::text(id)?,
            _ => return Err(format!("{id} is not a skill.")),
        };
        text.push_str(&format!("\n\n## {id}\n{}", body.trim()));
    }
    if seen.is_empty() {
        return Err("Choose at least one skill.".into());
    }
    if crate::redact::scrub(&text) != text {
        return Err("One of them holds what looks like a password or a key. Take it out first.".into());
    }
    let chars = text.chars().count();
    if chars > MAX_HANDOFF {
        return Err(format!("Together they have {chars} characters, and a handoff takes {MAX_HANDOFF}. Choose fewer."));
    }
    // A line that starts like a request of an AI would be taken for one.
    if !crate::store::requests_in(&text).is_empty() {
        return Err("One of them has a line that starts with REQUEST:, which would be read as a request to you.".into());
    }
    Ok(Handoff { sha256: sha256(&text), chars, text })
}

fn can_get(engine: &Engine, conversation: &str, to: &str) -> Result<(), String> {
    if engine.config.is_member(to) && !crate::switched::is_off(engine.store.dir(), conversation, to) { Ok(()) } else { Err(format!("{to} is not in this chat's council.")) }
}

// ---- For the window ----

#[derive(Serialize)]
pub struct Shown {
    #[serde(flatten)]
    skill: Skill,
    /// Why it is given to no AI, if it is not.
    problem: Option<String>,
}

#[derive(Serialize)]
pub struct View {
    skills: Vec<Shown>,
    offers: Vec<Offer>,
    /// Where the index and the texts are.
    folder: String,
}

fn view(data: &Path) -> View {
    let skills = list(data).into_iter().map(|skill| Shown { problem: if skill.retired { None } else { text_of(data, &skill).err() }, skill }).collect();
    View { skills, offers: offers(data), folder: folder(data).display().to_string() }
}

/// Taking a skill out of use is always possible. Putting one in is not while the vault is off.
fn switched_on(engine: &Engine) -> Result<(), String> {
    if crate::features::is_on(&engine.data, SWITCH) { Ok(()) } else { Err("The skill vault is switched off.".into()) }
}

pub(crate) fn changed(engine: &Engine) {
    engine.ui.signal(CHANGED, &json!({}));
}

#[tauri::command]
pub async fn skill_vault_view(state: tauri::State<'_, crate::AppState>) -> Result<View, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || Ok(view(&engine.data))).await
}

/// The text of one version, checked against its checksum.
#[tauri::command]
pub async fn skill_vault_read(state: tauri::State<'_, crate::AppState>, id: String, version: u32) -> Result<String, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        let mut skill = list(&engine.data).into_iter().find(|skill| skill.id == id).ok_or("There is no such skill.")?;
        skill.version = version;
        text_of(&engine.data, &skill)
    }).await
}

/// Keeps what the person wrote or imported in the window.
#[tauri::command]
pub async fn skill_vault_save(state: tauri::State<'_, crate::AppState>, draft: Draft, imported: bool) -> Result<Skill, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        switched_on(&engine)?;
        let kept = save(&engine.data, draft, if imported { "imported" } else { "written" })?;
        changed(&engine);
        Ok(kept)
    }).await
}

/// `retire`, `restore` or `remove` a skill, or `use` one of its kept versions.
#[tauri::command]
pub async fn skill_vault_change(state: tauri::State<'_, crate::AppState>, id: String, act: String, version: Option<u32>) -> Result<(), String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        match act.as_str() {
            "retire" => with(&engine.data, &id, |skill| { skill.retired = true; Ok(()) }),
            "restore" => switched_on(&engine).and_then(|()| with(&engine.data, &id, |skill| { skill.retired = false; Ok(()) })),
            "use" => switched_on(&engine).and_then(|()| version.ok_or("Choose a version.".into())).and_then(|version| use_version(&engine.data, &id, version)),
            "remove" => remove(&engine.data, &id),
            _ => Err("That cannot be done with a skill.".into()),
        }?;
        changed(&engine);
        Ok(())
    }).await
}

#[tauri::command]
pub async fn skill_vault_index(state: tauri::State<'_, crate::AppState>) -> Result<String, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || Ok(index_text(&list(&engine.data)))).await
}

/// The exact text of a handoff, to read before it is asked for.
#[tauri::command]
pub async fn skill_vault_handoff(state: tauri::State<'_, crate::AppState>, ids: Vec<String>) -> Result<Handoff, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || handoff(&engine.data, &ids)).await
}

/// Puts the question into the chat. The text is sent by the answer.
#[tauri::command]
pub async fn skill_vault_ask_handoff(state: tauri::State<'_, crate::AppState>, conversation: String, ids: Vec<String>, to: String) -> Result<String, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || ask_handoff(&engine, &conversation, &ids, &to)).await
}

fn ask_handoff(engine: &Engine, conversation: &str, ids: &[String], to: &str) -> Result<String, String> {
    if !crate::store::valid_id(conversation) {
        return Err("Open a conversation first.".into());
    }
    can_get(engine, conversation, to)?;
    let made = handoff(&engine.data, ids)?;
    crate::feature_approval::ask(engine, conversation, SWITCH, json!({ "do": "handoff", "ids": ids, "to": to, "chars": made.chars, "sha256": made.sha256 }))
}

#[cfg(test)]
#[path = "skill_vault_tests.rs"]
mod tests;
