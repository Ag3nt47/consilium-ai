//! Rule books: the standards the AIs work to, as markdown files the person can read and change.
//!
//! A runbook in the skill library says how to do a task; a rule book says what must hold. Each
//! one (`docs/rulebooks/*.md`, written into `rulebooks` in Consilium's data folder) has a
//! `## Checklist` of one-line rules and a longer `## Rules` part. They reach a local AI in three
//! sizes, so a small model is never handed more than it can keep in mind:
//!
//! - nano: the checklist of the `core` rule book, in its instructions on every turn;
//! - mini: the checklist of the rule book the request is about, for models big enough to use it
//!   (`minis` decides from the model's name: none under 6 billion parameters, one for a mid-size
//!   model trained for code, two from 20 billion up; a reasoning model gets `verify` first);
//! - full: the whole file, which the AI reads with a command box when it needs the detail.
//!
//! The person edits them in Settings, Rule books (`list`, `read`, `save`, `restore`, `delete`,
//! `set_on`). Cloud AIs may add and change rule books for the local AIs too, by writing the files
//! or with a `RULEBOOK:` line (`directives`, `carry_out`); `changed_on_disk` reports every change
//! made outside the app's own editor, so nothing reaches a local AI's instructions unseen.
//!
//! An update replaces a shipped rule book only while the file still holds what an earlier version
//! shipped (`state.json` keeps a digest of that). A rule book the person changed is theirs: it is
//! kept, marked as edited, and `restore` brings the shipped text back.
//!
//! `confirm` is the check each local AI gets when it comes online: it is given the core
//! and local reliability rules and their `## Check` questions, and `Checked::note`
//! is what Consilium posts about its answers.

use crate::customai::CustomAi;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The rule book whose checklist is in every local AI's instructions.
pub const CORE: &str = "core";
/// The rule book a reasoning model gets beside the core one.
const VERIFY: &str = "verify";
const LOCAL_RELIABILITY: &str = "local-reliability";
const LEGACY_QWEN_RELIABILITY: &str = "qwen-reliability";
const STATE_FILE: &str = "state.json";
/// The most of the core checklist that goes into a prompt (about 400 tokens).
const CORE_CHARS: usize = 1_600;
/// The most of one other rule book's checklist.
const MINI_CHARS: usize = 1_300;
const MAX_TEXT_CHARS: usize = 60_000;
const MAX_BOOKS: usize = 80;
const MAX_NAME_CHARS: usize = 48;
const MAX_QUESTIONS: usize = 5;
const MAX_DIRECTIVES: usize = 4;
const ANSWER_SHOWN_CHARS: usize = 160;
/// A model that has to be read from disk first can take this long to answer.
const CHECK_TIMEOUT: Duration = Duration::from_secs(150);
/// A model that passed is not asked again for the same rules within this time.
const CHECK_EVERY: Duration = Duration::from_secs(30 * 60);

macro_rules! book {
    ($name:literal) => {
        ($name, include_str!(concat!("../../docs/rulebooks/", $name, ".md")))
    };
}

/// The rule books that ship with Consilium: `(name, text)`.
const BUILT_IN: &[(&str, &str)] = &[
    book!("agent-modes"),
    book!("agent-workflow"),
    book!("coding-standards"),
    book!("core"),
    book!("data-apis-devops"),
    book!("fine-tuning"),
    book!("frontend-ui"),
    book!("git-github-ci"),
    book!("guardrails"),
    book!("inference-hardware"),
    book!("local-reliability"),
    book!("memory-bank"),
    book!("product-legal-docs"),
    book!("security"),
    book!("tools-and-mcp"),
    book!("verify"),
];

/// Which AIs get the rule books in their instructions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Audience {
    /// The local AIs. Cloud AIs are told where the files are only so they can maintain them.
    #[default]
    Local,
    /// The local AIs, and the cloud AIs are asked to follow them too.
    All,
    Off,
}

/// How much rule text a local AI gets beside the core checklist.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Depth {
    /// Decided from the size of the model after the always-on checklists.
    #[default]
    Auto,
    /// The core and local reliability checklists only.
    Core,
    /// The core checklist and the rule books the request is about, whatever the model's size.
    Matched,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct State {
    /// For each shipped rule book, the digest of the shipped text last written to its file.
    #[serde(default)]
    shipped: BTreeMap<String, String>,
    /// The digest of every rule book as Consilium last saw it, for telling a change on disk.
    #[serde(default)]
    seen: BTreeMap<String, String>,
    /// Who last changed a rule book: "you", or an AI's name.
    #[serde(default)]
    changed_by: BTreeMap<String, String>,
    #[serde(default)]
    off: BTreeSet<String>,
    #[serde(default)]
    audience: Audience,
    #[serde(default)]
    depth: Depth,
}

/// One rule book, as the settings menu lists it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Book {
    pub name: String,
    pub title: String,
    pub summary: String,
    pub keywords: Vec<String>,
    /// It ships with Consilium, so it can be restored and cannot be deleted.
    pub built_in: bool,
    /// A shipped rule book whose text is no longer the shipped text.
    pub edited: bool,
    pub on: bool,
    /// Its checklist is in every local AI's instructions.
    pub always: bool,
    pub checklist_chars: usize,
    pub lines: usize,
    /// How many check questions it holds (the `core` rule book's are asked).
    pub questions: usize,
    pub changed_by: Option<String>,
    /// What stops it from working as written, in plain words.
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Overview {
    pub dir: String,
    pub audience: Audience,
    pub depth: Depth,
    pub books: Vec<Book>,
}

pub fn library_dir(data: &Path) -> PathBuf {
    match std::env::var_os("CONSILIUM_RULEBOOKS_DIR").filter(|dir| !dir.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => data.join("rulebooks"),
    }
}

/// The rule-book folder, created if missing and holding the shipped rule books.
pub fn ensure(data: &Path) -> PathBuf {
    let dir = library_dir(data);
    let _ = std::fs::create_dir_all(&dir);
    seed(&dir);
    dir
}

fn lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn digest(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect()
}

fn shipped(name: &str) -> Option<&'static str> {
    BUILT_IN.iter().find(|(built_in, _)| *built_in == name).map(|(_, text)| *text)
}

fn file(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.md"))
}

fn load_state(dir: &Path) -> State {
    crate::saved::read_to_show(&dir.join(STATE_FILE))
}

fn state_to_change(dir: &Path) -> Result<State, String> {
    crate::saved::read_to_change(&dir.join(STATE_FILE))
}

fn save_state(dir: &Path, state: &State) -> Result<(), String> {
    let text = serde_json::to_string_pretty(state).map_err(|error| error.to_string())?;
    crate::store::write_atomic(&dir.join(STATE_FILE), text.as_bytes()).map_err(|error| format!("Could not save the rule-book settings: {error}"))
}

fn write(dir: &Path, name: &str, text: &str) -> Result<(), String> {
    crate::store::write_atomic(&file(dir, name), text.as_bytes()).map_err(|error| format!("Could not save the rule book {name}: {error}"))
}

fn seed(dir: &Path) {
    let _guard = lock();
    let Ok(mut state) = state_to_change(dir) else { return };
    // A previous preview may have an explicit Qwen reliability opt-out. Preserve it on the
    // first generic seed without deleting or overwriting any older custom rule-book file.
    let mut changed = !file(dir, LOCAL_RELIABILITY).is_file()
        && !state.shipped.contains_key(LOCAL_RELIABILITY)
        && state.off.contains(LEGACY_QWEN_RELIABILITY)
        && state.off.insert(LOCAL_RELIABILITY.into());
    for (name, text) in BUILT_IN {
        let want = digest(text);
        let have = std::fs::read_to_string(file(dir, name)).ok().map(|have| digest(&have));
        // Missing, or still what an earlier version shipped: nobody edited it, so it follows the
        // update. Anything else is the person's own text and is kept.
        let follows = match &have {
            None => true,
            Some(have) => *have != want && state.shipped.get(*name) == Some(have),
        };
        if follows && write(dir, name, text).is_err() {
            continue;
        }
        if follows || have.as_deref() == Some(want.as_str()) {
            if state.shipped.get(*name) != Some(&want) {
                state.shipped.insert(name.to_string(), want.clone());
                changed = true;
            }
            // A shipped text is never reported as a change someone made.
            if state.seen.get(*name) != Some(&want) {
                state.seen.insert(name.to_string(), want);
                changed = true;
            }
        }
    }
    if changed {
        let _ = save_state(dir, &state);
    }
}

/// The lines under the `## heading` of a rule book, up to the next `## ` heading.
fn section<'a>(text: &'a str, heading: &str) -> Vec<&'a str> {
    let mut inside = false;
    let mut out = Vec::new();
    for line in text.lines() {
        if let Some(title) = line.trim().strip_prefix("## ") {
            if inside {
                break;
            }
            inside = title.trim().eq_ignore_ascii_case(heading);
            continue;
        }
        if inside {
            out.push(line);
        }
    }
    out
}

/// The one-line rules of a rule book's checklist, as written.
fn checklist(text: &str) -> Vec<&str> {
    section(text, "Checklist").into_iter().map(str::trim).filter(|line| line.starts_with("- ")).collect()
}

/// As many whole rules as fit in `max` characters.
fn fitted(rules: &[&str], max: usize) -> String {
    let mut out = String::new();
    for rule in rules {
        if out.chars().count() + rule.chars().count() + 1 > max {
            break;
        }
        out.push_str(rule);
        out.push('\n');
    }
    out
}

fn title(text: &str, name: &str) -> String {
    text.lines()
        .map(str::trim)
        .find_map(|line| line.strip_prefix("# "))
        .map(|title| title.trim().to_string())
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| name.to_string())
}

/// A question of the check each local AI gets, and the words a right answer uses.
#[derive(Debug, Clone, PartialEq)]
pub struct Question {
    pub ask: String,
    pub accept: Vec<String>,
}

/// The check questions of a rule book: `- question => word, word` lines under `## Check`.
pub fn questions(text: &str) -> Vec<Question> {
    section(text, "Check")
        .into_iter()
        .filter_map(|line| line.trim().strip_prefix("- "))
        .filter_map(|line| line.split_once("=>"))
        .map(|(ask, accept)| Question {
            ask: ask.trim().to_string(),
            accept: accept.split(',').map(|word| word.trim().to_lowercase()).filter(|word| !word.is_empty()).collect(),
        })
        .filter(|question| !question.ask.is_empty() && !question.accept.is_empty())
        .take(MAX_QUESTIONS)
        .collect()
}

/// Why `name` cannot be a rule book's name, if it cannot.
fn name_problem(name: &str) -> Option<String> {
    let fine = !name.is_empty()
        && name.chars().count() <= MAX_NAME_CHARS
        && name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    (!fine).then(|| {
        format!("A rule book's name is 1 to {MAX_NAME_CHARS} lower-case letters, digits and hyphens, starting with a letter or digit (for example `team-style`).")
    })
}

fn names_on_disk(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut names: Vec<String> = entries
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("md")))
        .filter_map(|path| path.file_stem().map(|stem| stem.to_string_lossy().into_owned()))
        .filter(|name| name_problem(name).is_none())
        .collect();
    // The always-on rule book first, then by name.
    names.sort_by(|a, b| (a != CORE).cmp(&(b != CORE)).then_with(|| a.cmp(b)));
    names.truncate(MAX_BOOKS);
    names
}

fn describe(name: &str, text: &str, state: &State) -> Book {
    let rules = checklist(text);
    let always = name == CORE || name == LOCAL_RELIABILITY;
    let checklist_chars: usize = rules.iter().map(|rule| rule.chars().count() + 1).sum();
    let limit = if name == CORE { CORE_CHARS } else { MINI_CHARS };
    let keywords = crate::skills::keywords(text);
    let mut notes = Vec::new();
    if rules.is_empty() {
        notes.push("It has no `## Checklist` with `- ` lines, so nothing from it goes into an AI's instructions. It can still be read as a file.".to_string());
    } else if checklist_chars > limit {
        notes.push(format!("Its checklist is {checklist_chars} characters; only the rules that fit in the first {limit} are used. Shorten it or move detail under `## Rules`."));
    }
    if !always && keywords.is_empty() {
        notes.push("It has no `Keywords:` line near the top, so it is matched to a request by its name only.".to_string());
    }
    let built_in = shipped(name);
    Book {
        name: name.to_string(),
        title: title(text, name),
        summary: crate::skills::summary(text),
        keywords,
        built_in: built_in.is_some(),
        edited: built_in.is_some_and(|shipped| digest(shipped) != digest(text)),
        on: !state.off.contains(name),
        always,
        checklist_chars,
        lines: text.lines().count(),
        questions: questions(text).len(),
        changed_by: state.changed_by.get(name).cloned(),
        notes,
    }
}

/// Every rule book in the folder with its text, the always-on one first.
fn books(dir: &Path, state: &State) -> Vec<(Book, String)> {
    names_on_disk(dir)
        .into_iter()
        .filter_map(|name| {
            let text = std::fs::read_to_string(file(dir, &name)).ok()?;
            Some((describe(&name, &text, state), text))
        })
        .collect()
}

pub fn list(dir: &Path) -> Overview {
    let state = load_state(dir);
    Overview {
        dir: dir.display().to_string(),
        audience: state.audience,
        depth: state.depth,
        books: books(dir, &state).into_iter().map(|(book, _)| book).collect(),
    }
}

pub fn read(dir: &Path, name: &str) -> Result<String, String> {
    if let Some(problem) = name_problem(name) {
        return Err(problem);
    }
    std::fs::read_to_string(file(dir, name)).map_err(|_| format!("There is no rule book named {name}."))
}

/// The text of a rule book as it shipped, for comparing with an edited one.
pub fn shipped_text(name: &str) -> Option<&'static str> {
    shipped(name)
}

/// Saves a rule book, new or changed, as `by` ("you", or an AI's name).
pub fn save(dir: &Path, name: &str, text: &str, by: &str) -> Result<Book, String> {
    if let Some(problem) = name_problem(name) {
        return Err(problem);
    }
    let text = text.replace("\r\n", "\n");
    if text.trim().is_empty() {
        return Err("A rule book cannot be empty. Switch it off, or delete it, instead.".into());
    }
    if text.chars().count() > MAX_TEXT_CHARS {
        return Err(format!("A rule book can be at most {MAX_TEXT_CHARS} characters. Split it into two."));
    }
    let _guard = lock();
    let mut state = state_to_change(dir)?;
    let existing = names_on_disk(dir);
    if !existing.iter().any(|existing| existing == name) && existing.len() >= MAX_BOOKS {
        return Err(format!("There are already {MAX_BOOKS} rule books. Delete one first."));
    }
    let text = if text.ends_with('\n') { text } else { format!("{text}\n") };
    write(dir, name, &text)?;
    state.seen.insert(name.to_string(), digest(&text));
    state.changed_by.insert(name.to_string(), by.to_string());
    save_state(dir, &state)?;
    Ok(describe(name, &text, &state))
}

/// Puts back the text a shipped rule book came with.
/// The editor passes the saved version it reviewed. Check under the same lock
/// as save, so a council member's edit during review is never silently lost.
pub fn restore(dir: &Path, name: &str, expected: Option<&str>) -> Result<Book, String> {
    let text = shipped(name).ok_or_else(|| format!("{name} did not ship with Consilium, so there is nothing to restore."))?;
    let _guard = lock();
    if let Some(expected) = expected {
        if read(dir, name)? != expected {
            return Err(format!("{name} changed after it was opened. Keep a copy of any draft, then reopen the rule book to review the latest version."));
        }
    }
    let mut state = state_to_change(dir)?;
    write(dir, name, text)?;
    state.shipped.insert(name.to_string(), digest(text));
    state.seen.insert(name.to_string(), digest(text));
    state.changed_by.remove(name);
    save_state(dir, &state)?;
    Ok(describe(name, text, &state))
}

/// Deletes a rule book the person or an AI added. A shipped one is switched off instead.
pub fn delete(dir: &Path, name: &str) -> Result<(), String> {
    if let Some(problem) = name_problem(name) {
        return Err(problem);
    }
    if shipped(name).is_some() {
        return Err(format!("{name} ships with Consilium and would come back on the next start. Switch it off instead."));
    }
    let _guard = lock();
    std::fs::remove_file(file(dir, name)).map_err(|_| format!("There is no rule book named {name}."))?;
    let mut state = state_to_change(dir)?;
    state.off.remove(name);
    state.seen.remove(name);
    state.changed_by.remove(name);
    save_state(dir, &state)
}

pub fn set_on(dir: &Path, name: &str, on: bool) -> Result<(), String> {
    if let Some(problem) = name_problem(name) {
        return Err(problem);
    }
    if !file(dir, name).is_file() {
        return Err(format!("There is no rule book named {name}."));
    }
    let _guard = lock();
    let mut state = state_to_change(dir)?;
    if on {
        state.off.remove(name);
    } else {
        state.off.insert(name.to_string());
    }
    save_state(dir, &state)
}

pub fn set_audience(dir: &Path, audience: Audience) -> Result<(), String> {
    let _guard = lock();
    let mut state = state_to_change(dir)?;
    state.audience = audience;
    save_state(dir, &state)
}

pub fn set_depth(dir: &Path, depth: Depth) -> Result<(), String> {
    let _guard = lock();
    let mut state = state_to_change(dir)?;
    state.depth = depth;
    save_state(dir, &state)
}

/// The rule books whose file is not as Consilium last saw it: added, changed or removed outside
/// the app's own editor (an AI wrote the file, or the person used another program). Each is
/// reported once.
pub fn changed_on_disk(dir: &Path) -> Vec<String> {
    let _guard = lock();
    let Ok(mut state) = state_to_change(dir) else { return Vec::new() };
    let mut changed = Vec::new();
    let names = names_on_disk(dir);
    for name in &names {
        let Ok(text) = std::fs::read_to_string(file(dir, name)) else { continue };
        let now = digest(&text);
        if state.seen.get(name) != Some(&now) {
            state.seen.insert(name.clone(), now);
            changed.push(name.clone());
        }
    }
    let gone: Vec<String> = state.seen.keys().filter(|name| !names.contains(name)).cloned().collect();
    for name in gone {
        state.seen.remove(&name);
        state.changed_by.remove(&name);
        changed.push(format!("{name} (removed)"));
    }
    if !changed.is_empty() {
        let _ = save_state(dir, &state);
    }
    changed
}

fn note_changed_by(dir: &Path, names: &[String], by: &str) {
    let _guard = lock();
    let Ok(mut state) = state_to_change(dir) else { return };
    for name in names.iter().filter(|name| !name.ends_with(" (removed)")) {
        state.changed_by.insert(name.clone(), by.to_string());
    }
    let _ = save_state(dir, &state);
}

fn has_any(text: &str, words: &[&str]) -> bool {
    words.iter().any(|word| text.contains(word))
}

fn reasons(model: &str) -> bool {
    has_any(model, &["deepseek-r1", "-r1", "qwq", "reason", "think"])
}

/// How many rule books beside the core one a local model gets, and whether `verify` leads them.
fn minis(model: &str, depth: Depth) -> (usize, bool) {
    let model = model.to_lowercase();
    // `qwen2.5-coder:7b`, `llama3.1:70b-instruct-q4_K_M`, `phi4-mini:3.8b`
    let size = model.split([':', '-', '_', '/']).find_map(crate::local_scout::billions);
    let thinks = reasons(&model);
    match depth {
        Depth::Core => (0, false),
        Depth::Matched => (2, thinks),
        Depth::Auto => match size {
            Some(size) if size < 6.0 => (0, false),
            Some(size) if size < 20.0 => {
                if thinks {
                    (2, true)
                } else if crate::local_scout::is_coder(&model) {
                    (1, false)
                } else {
                    (0, false)
                }
            }
            Some(_) => (2, thinks),
            None => (if thinks { 2 } else { 1 }, thinks),
        },
    }
}

fn read_command(dir: &Path, os: &str) -> String {
    let dir = dir.display().to_string();
    let dir = dir.trim_end_matches(['/', '\\']);
    if os == "windows" {
        format!("Use Get-Content -Raw in a powershell box with the full path of the listed .md file in \"{}\".", dir.replace('/', "\\"))
    } else {
        format!("Use cat in a bash box with the full path of the listed .md file in \"{dir}\".")
    }
}

/// The local model's always-on checklists and its separately placed request-matched guidance.
/// The first section gets prompt priority even when a small context forces truncation.
pub(crate) fn local_sections(dir: &Path, os: &str, request: Option<&str>, model: &str) -> (String, String) {
    let state = load_state(dir);
    if state.audience == Audience::Off {
        return (String::new(), String::new());
    }
    let all: Vec<(Book, String)> = books(dir, &state).into_iter().filter(|(book, _)| book.on).collect();
    let core = all.iter().find(|(book, _)| book.name == CORE).map(|(_, text)| fitted(&checklist(text), CORE_CHARS)).unwrap_or_default();
    let reliability = all.iter().find(|(book, _)| book.name == LOCAL_RELIABILITY);
    let others: Vec<&(Book, String)> = all.iter()
        .filter(|(book, _)| !book.always && !(book.name == LEGACY_QWEN_RELIABILITY && state.shipped.contains_key(LEGACY_QWEN_RELIABILITY))).collect();
    let (count, verify_first) = minis(model, state.depth);
    let mut chosen: Vec<&(Book, String)> = Vec::new();
    if count > 0 {
        if verify_first {
            chosen.extend(others.iter().find(|(book, _)| book.name == VERIFY));
        }
        if let Some(request) = request {
            let as_skills: Vec<crate::skills::Skill> = others
                .iter()
                .map(|(book, _)| crate::skills::Skill {
                    name: book.name.clone(),
                    summary: String::new(),
                    keywords: book.keywords.clone(),
                    path: PathBuf::new(),
                })
                .collect();
            for matched in crate::skills::matching(&as_skills, request) {
                if chosen.len() < count && !chosen.iter().any(|(book, _)| book.name == matched.name) {
                    chosen.extend(others.iter().find(|(book, _)| book.name == matched.name));
                }
            }
        }
    }
    let mut s = String::new();
    if !core.is_empty() {
        s.push_str("\n\nRULES (the human's rule books; they hold for everything you write)\n");
        s.push_str(&core);
    }
    if let Some((book, text)) = reliability {
        let rules = fitted(&checklist(text), MINI_CHARS);
        if !rules.is_empty() {
            if s.is_empty() {
                s.push_str("\n\nRULES (the human's rule books; they hold for everything you write)\n");
            }
            s.push_str(&format!("Always for local AIs, from the `{}` rule book:\n{rules}", book.name));
        }
    }
    let mut related = String::new();
    for (book, text) in &chosen {
        let rules = fitted(&checklist(text), MINI_CHARS);
        if rules.is_empty() {
            continue;
        }
        if related.is_empty() {
            related.push_str(if s.is_empty() { "\n\nRULES (the human's rule books; they hold for everything you write)\n" } else { "\n\n" });
        }
        related.push_str(&format!("For this request, from the `{}` rule book:\n{rules}", book.name));
    }
    // A model getting only always-on rules is not sent to read more.
    if count > 0 && !others.is_empty() {
        let names: Vec<&str> = others.iter().map(|(book, _)| book.name.as_str()).collect();
        if related.is_empty() {
            related.push_str(if s.is_empty() { "\n\nRULES\n" } else { "\n\n" });
        }
        related.push_str(&format!(
            "Each rule book is a file with the reasons and examples. Read one before work in its area:\n{}\nRule books: {}.\n",
            read_command(dir, os),
            names.join(", ")
        ));
    }
    (s, related)
}

#[cfg(test)]
fn for_local(dir: &Path, os: &str, request: Option<&str>, model: &str) -> String {
    let (mut required, related) = local_sections(dir, os, request, model);
    required.push_str(&related);
    required
}

/// The part of a cloud AI's instructions about the rule books: where they are, how to add and
/// change them for the local AIs, and, when the person chose so, that they hold for it too.
pub fn for_cloud(dir: &Path, has_locals: bool) -> String {
    let state = load_state(dir);
    if state.audience == Audience::Off || (state.audience == Audience::Local && !has_locals) {
        return String::new();
    }
    let names: Vec<String> = books(dir, &state).into_iter().filter(|(book, _)| book.on).map(|(book, _)| book.name).collect();
    let d = dir.display();
    let mut s = format!("\n\nRULE BOOKS\nThe human keeps rule books in {d}: {}. ", names.join(", "));
    if state.audience == Audience::All {
        s.push_str("They hold for you too: follow `core.md`, and read the one for the area you are working in before you start. ");
    } else {
        s.push_str("Local AIs get the enabled `core.md` and `local-reliability.md` checklists with every request, and additional matched rule books where appropriate. ");
    }
    s.push_str(
        "You may add and change rule books for the local AIs when you see them make the same mistake twice, or when the human \
         asks. A rule book is `short-name.md` with: a `# Title`; one line that says what it covers; a `Keywords:` line of comma-separated \
         words a request about it would use; `## Checklist` with one-line `- ` rules (at most about 1,000 characters, since \
         that part goes into a small model's instructions); and `## Rules` with the detail as Do / Don't / Why. Write each rule \
         as one statement that can be checked. Either write the file there yourself, or write it in the project folder and \
         add a line `RULEBOOK: save short-name from path/to/file.md` to your reply. `RULEBOOK: off short-name` and \
         `RULEBOOK: on short-name` switch one off and on. The human sees every change and can restore a shipped rule book.",
    );
    s
}

/// What a cloud AI asked for with a `RULEBOOK:` line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Directive {
    Save { name: String, from: String },
    Switch { name: String, on: bool },
}

/// The `RULEBOOK:` lines of a reply, outside command boxes; at most a few per reply.
pub fn directives(reply: &str) -> Vec<Directive> {
    let mut out = Vec::new();
    let mut fenced = false;
    for line in reply.lines() {
        let line = line.trim();
        if fenced {
            fenced = !crate::runcmd::fenced_block_end(line);
            continue;
        }
        if crate::runcmd::fenced_block_start(line).is_some() {
            fenced = true;
            continue;
        }
        let Some(rest) = crate::store::strip_prefix_ignore_ascii_case(line, "RULEBOOK:") else { continue };
        let mut words = rest.split_whitespace();
        let verb = words.next().unwrap_or_default().to_lowercase();
        let name = words.next().unwrap_or_default().trim_matches('`').trim_end_matches(".md").to_lowercase();
        let directive = match verb.as_str() {
            "save" | "add" | "update" => {
                let rest: Vec<&str> = words.collect();
                let Some(from) = rest.first().filter(|word| word.eq_ignore_ascii_case("from")).map(|_| rest[1..].join(" ")) else { continue };
                let from = from.trim().trim_matches(['`', '"', '\'']).to_string();
                if from.is_empty() {
                    continue;
                }
                Directive::Save { name, from }
            }
            "on" | "enable" => Directive::Switch { name, on: true },
            "off" | "disable" => Directive::Switch { name, on: false },
            _ => continue,
        };
        if !out.contains(&directive) && out.len() < MAX_DIRECTIVES {
            out.push(directive);
        }
    }
    out
}

/// The file a `RULEBOOK: save` line names, which must be inside the project folder.
fn source(workspace: Option<&Path>, from: &str) -> Result<PathBuf, String> {
    let workspace = workspace.ok_or("this conversation has no project folder to read the file from")?;
    let root = std::fs::canonicalize(workspace).map_err(|_| "the project folder could not be read".to_string())?;
    let asked = Path::new(from);
    let path = if asked.is_absolute() { asked.to_path_buf() } else { root.join(asked) };
    let path = std::fs::canonicalize(&path).map_err(|_| format!("there is no file at {from}"))?;
    if !path.starts_with(&root) {
        return Err(format!("{from} is outside the project folder"));
    }
    Ok(path)
}

/// Carries out a cloud AI's `RULEBOOK:` lines and gives the notes to show.
pub fn carry_out(dir: &Path, directives: &[Directive], by: &str, workspace: Option<&Path>) -> Vec<String> {
    directives
        .iter()
        .map(|directive| match directive {
            Directive::Save { name, from } => {
                let saved = source(workspace, from)
                    .and_then(|path| std::fs::read_to_string(&path).map_err(|_| format!("{from} could not be read as text")))
                    .and_then(|text| {
                        let new = !file(dir, name).is_file();
                        save(dir, name, &text, by).map(|book| (book, new))
                    });
                match saved {
                    Ok((book, new)) => {
                        let mut note = format!(
                            "{by} {} the rule book `{}` ({}, {} lines). It is in Settings, Rule books, where you can read, change or {} it.",
                            if new { "added" } else { "changed" },
                            book.name,
                            book.title,
                            book.lines,
                            if book.built_in { "restore" } else { "delete" }
                        );
                        for problem in &book.notes {
                            note.push_str(&format!("\n- {problem}"));
                        }
                        note
                    }
                    Err(why) => format!("RULEBOOK: `{name}` was not saved: {}.", why.trim_end_matches('.')),
                }
            }
            Directive::Switch { name, on } => match set_on(dir, name, *on) {
                Ok(()) => format!("{by} switched the rule book `{name}` {}.", if *on { "on" } else { "off" }),
                Err(why) => format!("RULEBOOK: {why}"),
            },
        })
        .collect()
}

/// After a cloud AI's reply: carries out its `RULEBOOK:` lines, and reports any rule book whose
/// file it changed directly. None when it touched nothing.
pub fn after_reply(dir: &Path, reply: &str, by: &str, workspace: Option<&Path>) -> Option<String> {
    let mut notes = carry_out(dir, &directives(reply), by, workspace);
    let changed = changed_on_disk(dir);
    if !changed.is_empty() {
        note_changed_by(dir, &changed, by);
        notes.push(format!(
            "Rule books changed on disk while {by} was answering: {}. They are in Settings, Rule books, where you can read them and restore a shipped one.",
            changed.iter().map(|name| format!("`{name}`")).collect::<Vec<_>>().join(", ")
        ));
    }
    (!notes.is_empty()).then(|| notes.join("\n"))
}

/// What the rules in force amount to, for telling whether a model was already checked on them.
fn fingerprint(dir: &Path) -> String {
    let state = load_state(dir);
    let text: String = books(dir, &state).into_iter().filter(|(book, _)| book.on).map(|(book, text)| format!("{}\n{text}\n", book.name)).collect();
    digest(&text)
}

fn checked() -> &'static Mutex<HashMap<String, (String, Instant)>> {
    static CHECKED: OnceLock<Mutex<HashMap<String, (String, Instant)>>> = OnceLock::new();
    CHECKED.get_or_init(Default::default)
}

/// Whether `id` should be asked now: not when it passed on these same rules a short while ago.
pub fn check_due(dir: &Path, id: &str) -> bool {
    let rules = fingerprint(dir);
    !checked().lock().unwrap().get(id).is_some_and(|(passed_on, at)| *passed_on == rules && at.elapsed() < CHECK_EVERY)
}

/// The answers to a rule-book check.
#[derive(Debug, Clone, PartialEq)]
pub struct Checked {
    pub id: String,
    pub name: String,
    /// Rule books beside the core one that are on.
    pub others: usize,
    /// Each question, whether the answer was right, and the answer.
    pub answers: Vec<(Question, bool, String)>,
}

impl Checked {
    pub fn right(&self) -> usize {
        self.answers.iter().filter(|(_, right, _)| *right).count()
    }

    /// At most one answer in five may miss.
    pub fn passed(&self) -> bool {
        !self.answers.is_empty() && self.right() * 5 >= self.answers.len() * 4
    }

    /// What Consilium posts about it.
    pub fn note(&self) -> String {
        let (right, asked) = (self.right(), self.answers.len());
        if asked == 0 {
            return format!(
                "\u{2605} {} is online. Its rule-book check was not run: the `core` rule book has no questions under `## Check` (Settings, Rule books).",
                self.name
            );
        }
        let given = format!(
            "It was given its rules and told where the other {} rule books are, then asked {asked} questions about the rules; each answer is checked for the words a right answer uses.",
            self.others
        );
        if self.passed() && right == asked {
            return format!("\u{2605} {} is online and passed the rule-book check ({right} of {asked}). {given}", self.name);
        }
        let mut note = if self.passed() {
            format!("\u{2605} {} is online and passed the rule-book check ({right} of {asked}). {given} It missed:", self.name)
        } else {
            format!("\u{2605} {} is online but did not pass the rule-book check ({right} of {asked}). {given} It missed:", self.name)
        };
        for (question, _, answer) in self.answers.iter().filter(|(_, right, _)| !*right) {
            let said = if answer.is_empty() { "(no answer)".to_string() } else { format!("\u{201c}{answer}\u{201d}") };
            note.push_str(&format!("\n- {} It said: {said}", question.ask));
        }
        if !self.passed() {
            note.push_str(&format!(
                "\nIt still gets the core rules with every request. Watch its first changes, or give it smaller tasks. Ask again with `LOCAL_AI: rules @{}`; the questions are in the rule books (Settings, Rule books).",
                self.id
            ));
        }
        note
    }
}

/// What is sent to the model: the rules as its instructions, then the questions.
fn check_prompt(name: &str, core: &str, others: &[String], questions: &[Question]) -> (String, String) {
    let mut system = format!("You are {name}, a local AI in Consilium. These are the rules you work by:\n{core}");
    if !others.is_empty() {
        system.push_str(&format!("There are more rule books, each a file you read when you work in its area: {}.\n", others.join(", ")));
    }
    let mut user = String::from(
        "Before you start work, show that you have read the rules. Answer each question in one short line, from the rules above. \
         Number your answers the same way and write nothing else.\n",
    );
    for (index, question) in questions.iter().enumerate() {
        user.push_str(&format!("{}. {}\n", index + 1, question.ask));
    }
    (system, user)
}

/// A reply without the thinking some models write first.
fn without_thinking(reply: &str) -> String {
    let mut out = String::new();
    let mut rest = reply;
    while let Some(open) = rest.find("<think>") {
        out.push_str(&rest[..open]);
        match rest[open..].find("</think>") {
            Some(close) => rest = &rest[open + close + "</think>".len()..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

/// The answer on a line that opens with its number: "2. …", "2) …", "A2: …".
fn numbered(line: &str) -> Option<(usize, &str)> {
    let line = line.trim().trim_start_matches(['*', '#', '-', ' ']);
    let line = line.strip_prefix(['A', 'a', 'Q', 'q']).filter(|rest| rest.starts_with(|c: char| c.is_ascii_digit())).unwrap_or(line);
    let digits: String = line.chars().take_while(char::is_ascii_digit).collect();
    let number: usize = digits.parse().ok()?;
    let rest = line[digits.len()..].strip_prefix(['.', ')', ':'])?;
    Some((number, rest.trim().trim_matches('*').trim()))
}

/// Marks a reply to the check: for each question, whether its answer uses a word a right answer
/// uses, and the answer. Repeating the question back is not an answer.
pub fn grade(questions: &[Question], reply: &str) -> Vec<(Question, bool, String)> {
    let reply = without_thinking(reply);
    let mut by_number: HashMap<usize, String> = HashMap::new();
    for line in reply.lines() {
        if let Some((number, answer)) = numbered(line) {
            by_number.entry(number).or_insert_with(|| answer.to_string());
        }
    }
    // A model that did not number its lines is read in order.
    if by_number.len() * 2 < questions.len() {
        by_number = reply
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.ends_with('?'))
            .enumerate()
            .map(|(index, line)| (index + 1, line.to_string()))
            .collect();
    }
    questions
        .iter()
        .enumerate()
        .map(|(index, question)| {
            let answer = by_number.get(&(index + 1)).cloned().unwrap_or_default();
            let said = answer.to_lowercase().replace(&question.ask.to_lowercase(), "");
            let right = question.accept.iter().any(|word| said.contains(word.as_str()));
            let shown: String = answer.chars().take(ANSWER_SHOWN_CHARS).collect();
            (question.clone(), right, shown)
        })
        .collect()
}

/// Asks a local model the rule-book check and marks its answers. Err when it could not be asked.
pub async fn confirm(entry: &CustomAi, dir: &Path) -> Result<Checked, String> {
    let state = load_state(dir);
    let all: Vec<(Book, String)> = books(dir, &state).into_iter().filter(|(book, _)| book.on).collect();
    let core = all.iter().find(|(book, _)| book.name == CORE);
    let reliability = all.iter().find(|(book, _)| book.name == LOCAL_RELIABILITY).filter(|_| entry.local);
    let others: Vec<String> = all.iter().filter(|(book, _)| !book.always || book.name == LOCAL_RELIABILITY && reliability.is_none()).map(|(book, _)| book.name.clone()).collect();
    let mut asked = core.map(|(_, text)| questions(text)).unwrap_or_default();
    let mut result = Checked { id: entry.id.clone(), name: entry.name.clone(), others: others.len(), answers: Vec::new() };
    let Some((_, core)) = core.filter(|_| !asked.is_empty()) else { return Ok(result) };
    let mut rules = fitted(&checklist(core), CORE_CHARS);
    if let Some((_, text)) = reliability {
        rules.push_str(&fitted(&checklist(text), MINI_CHARS));
        asked.extend(questions(text));
    }
    let (system, user) = check_prompt(&entry.name, &rules, &others, &asked);
    let mut body = serde_json::json!({
        "messages": [{ "role": "system", "content": system }, { "role": "user", "content": user }],
        "max_tokens": 700,
        "temperature": 0,
        "stream": false,
    });
    if !entry.model.is_empty() {
        body["model"] = entry.model.clone().into();
    }
    let client = reqwest::Client::builder().user_agent("Consilium").timeout(CHECK_TIMEOUT).build().map_err(|error| error.to_string())?;
    let base = entry.base_url.trim_end_matches('/');
    let response = crate::ollama_window::request(&client, base, &body).send().await.map_err(|error| {
        if error.is_timeout() { format!("it did not answer within {} s", CHECK_TIMEOUT.as_secs()) } else { error.without_url().to_string() }
    })?;
    let status = response.status();
    if !status.is_success() {
        let text = crate::web_answer::refusal(response).await;
        let detail: String = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect();
        return Err(format!("HTTP {}{}", status.as_u16(), if detail.is_empty() { String::new() } else { format!(": {detail}") }));
    }
    let text = crate::ollama_window::completion(crate::web_answer::text(response).await.map_err(|why| why.to_string())?);
    let reply = serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|value| value["choices"][0]["message"]["content"].as_str().map(str::to_string))
        .unwrap_or_default();
    result.answers = grade(&asked, &reply);
    if result.passed() {
        checked().lock().unwrap().insert(entry.id.clone(), (fingerprint(dir), Instant::now()));
    }
    Ok(result)
}

/// The check for a local model that has just come online, as the note to post. None when it is
/// not a local model on this computer, was checked on these rules a short while ago, or could
/// not be asked (its check-up says why a model does not answer).
pub async fn confirm_online(id: &str, dir: &Path) -> Option<String> {
    let entry = crate::customai::entry(id).filter(|entry| entry.local)?;
    if crate::localpower::is_powered_off(id) || load_state(dir).audience == Audience::Off || !check_due(dir, id) {
        return None;
    }
    confirm(&entry, dir).await.ok().map(|checked| checked.note())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("consilium-rulebooks-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn every_shipped_rule_book_has_the_parts_the_prompt_and_the_menu_read() {
        let names: Vec<&str> = BUILT_IN.iter().map(|(name, _)| *name).collect();
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(names, sorted, "listed by name");
        assert!(names.contains(&CORE) && names.contains(&VERIFY));
        let state = State::default();
        for (name, text) in BUILT_IN {
            assert!(name_problem(name).is_none(), "{name}");
            let book = describe(name, text, &state);
            assert!(book.notes.is_empty(), "{name}: {:?}", book.notes);
            assert!(book.built_in && !book.edited && book.on);
            assert!(book.title != *name && !book.summary.is_empty() && book.summary.chars().count() <= 140, "{name}: {}", book.summary);
            assert!(checklist(text).len() >= 5, "{name} has a checklist");
            assert!(!section(text, "Rules").is_empty(), "{name} has its rules");
            assert!(book.lines <= 200, "{name} is {} lines; a rule book stays under 200", book.lines);
            // Rules that nobody could fail are what these books tell people not to write.
            let own_examples = ["core", "product-legal-docs"].contains(name);
            for filler in ["best practices", "proper error handling", "clean code"] {
                assert!(own_examples || !text.to_lowercase().contains(filler), "{name} says {filler}");
            }
            // The personal-data gate must never have a reason to stop a rule book.
            assert!(!text.contains("/home/") && !text.contains("C:\\Users\\"), "{name} names a home folder");
        }
        // The always-on tier is about 200 to 500 tokens.
        let core: usize = checklist(shipped(CORE).unwrap()).iter().map(|rule| rule.chars().count() + 1).sum();
        assert!((600..=1_300).contains(&core), "{core}");
        assert_eq!(questions(shipped(CORE).unwrap()).len(), 5);
    }

    #[test]
    fn an_update_replaces_a_shipped_rule_book_only_while_nobody_has_edited_it() {
        let data = tmp();
        let dir = ensure(&data);
        assert_eq!(dir, data.join("rulebooks"));
        let overview = list(&dir);
        assert_eq!(overview.books.len(), BUILT_IN.len());
        assert_eq!(overview.books[0].name, CORE, "the always-on rule book leads");
        assert!(overview.books.iter().all(|book| book.built_in && !book.edited && book.on && book.changed_by.is_none()));
        assert_eq!((overview.audience, overview.depth), (Audience::Local, Depth::Auto));
        assert!(changed_on_disk(&dir).is_empty(), "shipping a rule book is not a change someone made");

        // An earlier version shipped other text, and the file still holds it: the update wins.
        let old = "# Verifying\n\nOld text.\n";
        std::fs::write(file(&dir, "verify"), old).unwrap();
        let mut state = load_state(&dir);
        state.shipped.insert("verify".into(), digest(old));
        save_state(&dir, &state).unwrap();
        // The person changed another one: it is kept through the update.
        let mine = save(&dir, "security", "# My security rules\n\nOurs.\nKeywords: security\n\n## Checklist\n\n- Ask Dana first.\n", "you").unwrap();
        assert!(mine.edited && mine.built_in && mine.changed_by.as_deref() == Some("you"));
        // And deleted a third by hand: it comes back.
        std::fs::remove_file(file(&dir, "guardrails")).unwrap();
        seed(&dir);
        assert_eq!(read(&dir, "verify").unwrap(), shipped("verify").unwrap());
        assert!(read(&dir, "security").unwrap().contains("Ask Dana first."));
        assert_eq!(read(&dir, "guardrails").unwrap(), shipped("guardrails").unwrap());

        let restored = restore(&dir, "security", None).unwrap();
        assert!(!restored.edited && restored.changed_by.is_none());
        assert_eq!(read(&dir, "security").unwrap(), shipped("security").unwrap());
        assert!(restore(&dir, "team-style", None).unwrap_err().contains("did not ship"));
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn restore_checks_the_exact_saved_text_and_preserves_later_edits() {
        let data = tmp();
        let dir = ensure(&data);
        save(&dir, "core", "Version one", "you").unwrap();
        let reviewed = read(&dir, "core").unwrap();
        save(&dir, "core", "Version two", "another AI").unwrap();
        let newer = read(&dir, "core").unwrap();
        let state = std::fs::read(dir.join(STATE_FILE)).unwrap();
        assert!(restore(&dir, "core", Some(&reviewed)).unwrap_err().contains("changed"));
        assert_eq!(read(&dir, "core").unwrap(), newer);
        assert_eq!(std::fs::read(dir.join(STATE_FILE)).unwrap(), state);
        let restored = restore(&dir, "core", Some(&newer)).unwrap();
        assert!(!restored.edited && restored.changed_by.is_none());
        assert_eq!(read(&dir, "core").unwrap(), shipped("core").unwrap());
        std::fs::remove_file(file(&dir, "core")).unwrap();
        assert!(restore(&dir, "core", Some(&newer)).is_err());
        assert!(!file(&dir, "core").exists());
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn local_reliability_preserves_a_legacy_opt_out_and_custom_file() {
        let dir = tmp();
        let legacy = "# My Qwen rules\n\nCustom.\nKeywords: qwen\n\n## Checklist\n\n- My custom rule.\n";
        std::fs::write(file(&dir, LEGACY_QWEN_RELIABILITY), legacy).unwrap();
        let mut state = State::default();
        state.off.insert(LEGACY_QWEN_RELIABILITY.into());
        save_state(&dir, &state).unwrap();
        seed(&dir);
        assert_eq!(std::fs::read_to_string(file(&dir, LEGACY_QWEN_RELIABILITY)).unwrap(), legacy);
        assert!(load_state(&dir).off.contains(LOCAL_RELIABILITY));
        assert!(!for_local(&dir, "linux", None, "phi4-mini:3.8b").contains("`local-reliability`"));
        set_on(&dir, LOCAL_RELIABILITY, true).unwrap();
        std::fs::remove_file(file(&dir, LOCAL_RELIABILITY)).unwrap();
        seed(&dir);
        assert!(for_local(&dir, "linux", None, "phi4-mini:3.8b").contains("Always for local AIs"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn rule_books_are_added_changed_switched_and_deleted_by_name() {
        let data = tmp();
        let dir = ensure(&data);
        let text = "# Team style\n\nHow this team writes Go.\nKeywords: go, golang\n\n## Checklist\n\n- Errors are wrapped with %w.\n\n## Rules\n\nMore.";
        let book = save(&dir, "team-style", text, "you").unwrap();
        assert_eq!((book.title.as_str(), book.summary.as_str()), ("Team style", "How this team writes Go."));
        assert!(!book.built_in && !book.edited && book.on && book.notes.is_empty() && book.keywords == ["go", "golang"]);
        assert!(read(&dir, "team-style").unwrap().ends_with("More.\n"));
        assert!(changed_on_disk(&dir).is_empty(), "a save from the app is not a change on disk");

        for bad in ["", "Team", "team style", "../x", "-x", "état", &"a".repeat(49)] {
            assert!(save(&dir, bad, text, "you").is_err(), "{bad}");
            assert!(read(&dir, bad).is_err() && delete(&dir, bad).is_err() && set_on(&dir, bad, true).is_err());
        }
        assert!(save(&dir, "empty", "  \n", "you").unwrap_err().contains("cannot be empty"));
        assert!(save(&dir, "huge", &"x".repeat(MAX_TEXT_CHARS + 1), "you").unwrap_err().contains("at most"));

        // What stops one from working is said in plain words.
        let bare = save(&dir, "bare", "# Bare\n\nNo checklist here.\n", "you").unwrap();
        assert_eq!(bare.notes.len(), 2, "{:?}", bare.notes);
        let long = format!("# Long\n\nToo much.\nKeywords: long\n\n## Checklist\n\n{}", "- A rule of some length that goes on for a while.\n".repeat(40));
        assert!(save(&dir, "long", &long, "you").unwrap().notes[0].contains("only the rules that fit in the first 1300"));

        set_on(&dir, "team-style", false).unwrap();
        assert!(!list(&dir).books.iter().find(|book| book.name == "team-style").unwrap().on);
        set_on(&dir, "team-style", true).unwrap();
        assert!(set_on(&dir, "nobody", false).unwrap_err().contains("no rule book named nobody"));

        assert!(delete(&dir, "core").unwrap_err().contains("Switch it off instead"));
        delete(&dir, "team-style").unwrap();
        assert!(read(&dir, "team-style").is_err() && delete(&dir, "team-style").is_err());
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn a_local_model_gets_as_much_rule_text_as_its_size_can_use() {
        assert_eq!(minis("phi4-mini:3.8b", Depth::Auto), (0, false));
        assert_eq!(minis("llama3.2:3b", Depth::Auto), (0, false));
        assert_eq!(minis("llama3:8b", Depth::Auto), (0, false));
        assert_eq!(minis("qwen2.5-coder:7b", Depth::Auto), (1, false));
        assert_eq!(minis("qwen2.5-coder:32b-instruct-q4_K_M", Depth::Auto), (2, false));
        assert_eq!(minis("llama3.3:70b", Depth::Auto), (2, false));
        assert_eq!(minis("deepseek-r1:14b", Depth::Auto), (2, true));
        assert_eq!(minis("deepseek-r1:1.5b", Depth::Auto), (0, false));
        assert_eq!(minis("my-model:latest", Depth::Auto), (1, false));
        assert_eq!(minis("qwen2.5-coder:32b", Depth::Core), (0, false));
        assert_eq!(minis("phi4-mini:3.8b", Depth::Matched), (2, false));

        let data = tmp();
        let dir = ensure(&data);
        let request = "Fix the SQL injection in the login form";
        let small = for_local(&dir, "linux", Some(request), "phi4-mini:3.8b");
        assert!(small.starts_with("\n\nRULES (the human's rule books; they hold for everything you write)\n- Read the lines you will change"), "{small}");
        assert!(!small.contains("For this request") && !small.contains("Rule books:"), "a small model gets the core rules and nothing to go and read");
        assert!(small.contains("Always for local AIs, from the `local-reliability` rule book:"));
        assert!(small.chars().count() < 2_400, "{}", small.chars().count());

        let coder = for_local(&dir, "linux", Some(request), "qwen2.5-coder:7b");
        assert!(coder.contains("For this request, from the `security` rule book:\n- Queries take parameters"), "{coder}");
        assert_eq!(coder.matches("For this request, from").count(), 1);
        assert!(coder.contains("Use cat in a bash box with the full path of the listed .md file") && coder.contains("Rule books: agent-modes, agent-workflow,"), "{coder}");
        assert!(!coder.contains("NAME.md"), "{coder}");
        assert!(coder.contains("Always for local AIs, from the `local-reliability` rule book:"));
        assert!(coder.chars().count() < 4_300, "{}", coder.chars().count());

        let big = for_local(&dir, "linux", Some("Add a React component for the login form with a test"), "qwen2.5-coder:32b");
        assert_eq!(big.matches("For this request, from").count(), 2, "{big}");
        assert!(big.contains("from the `frontend-ui` rule book"));

        // A reasoning model gets how to verify first, then the rule book the request is about.
        let thinker = for_local(&dir, "linux", Some(request), "deepseek-r1:14b");
        let (verify, security) = (thinker.find("from the `verify` rule book").unwrap(), thinker.find("from the `security` rule book").unwrap());
        assert!(verify < security);

        // Nothing to match: the core rules and where the rest are.
        let idle = for_local(&dir, "windows", None, "qwen2.5-coder:7b");
        assert!(!idle.contains("For this request") && idle.contains("Use Get-Content -Raw in a powershell box"), "{idle}");
        assert!(idle.contains("Always for local AIs, from the `local-reliability` rule book:"));
        assert!(!idle.contains("NAME.md"));

        // A rule book that is switched off reaches nobody, and neither does anything when all are.
        set_on(&dir, "security", false).unwrap();
        let without = for_local(&dir, "linux", Some(request), "qwen2.5-coder:7b");
        assert!(!without.contains("`security` rule book") && !without.contains(", security,"), "{without}");
        set_on(&dir, CORE, false).unwrap();
        let reliability_only = for_local(&dir, "linux", Some(request), "phi4-mini:3.8b");
        assert!(reliability_only.contains("Always for local AIs, from the `local-reliability` rule book:"));
        assert!(!reliability_only.contains("Read the lines you will change"));
        set_depth(&dir, Depth::Core).unwrap();
        set_on(&dir, CORE, true).unwrap();
        for model in ["qwen2.5-coder:32b", "llama3:8b", "phi4-mini:3.8b"] {
            let core_only = for_local(&dir, "linux", Some(request), model);
            assert!(!core_only.contains("For this request"));
            assert!(core_only.contains("Always for local AIs, from the `local-reliability` rule book:"));
        }
        set_on(&dir, LOCAL_RELIABILITY, false).unwrap();
        let opted_out = for_local(&dir, "linux", Some(request), "phi4-mini:3.8b");
        assert!(!opted_out.contains("`local-reliability`"));
        assert!(opted_out.chars().count() < 1_500, "{}", opted_out.chars().count());
        set_audience(&dir, Audience::Off).unwrap();
        assert_eq!(for_local(&dir, "linux", Some(request), "qwen2.5-coder:32b"), "");
        assert_eq!(for_cloud(&dir, true), "");
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn a_cloud_ai_is_told_how_to_keep_the_rule_books_and_its_changes_are_reported() {
        let data = tmp();
        let dir = ensure(&data);
        assert_eq!(for_cloud(&dir, false), "", "no local AI in the council and the rules are for local AIs: nothing to say");
        let keeper = for_cloud(&dir, true);
        assert!(keeper.starts_with("\n\nRULE BOOKS\nThe human keeps rule books in "), "{keeper}");
        assert!(keeper.contains("core, agent-modes,") && keeper.contains("RULEBOOK: save short-name from path/to/file.md"));
        assert!(!keeper.contains("They hold for you too"));
        assert!(keeper.chars().count() < 1_900, "{}", keeper.chars().count());
        set_audience(&dir, Audience::All).unwrap();
        assert!(for_cloud(&dir, false).contains("They hold for you too: follow `core.md`"));

        let reply = "Done.\nRULEBOOK: save Team-Style.md from docs/team style.md\nrulebook: off fine-tuning\nRULEBOOK: on fine-tuning.\n```text\nRULEBOOK: off core\n```\nRULEBOOK: save x\nRULEBOOK: burn core";
        assert_eq!(
            directives(reply),
            [
                Directive::Save { name: "team-style".into(), from: "docs/team style.md".into() },
                Directive::Switch { name: "fine-tuning".into(), on: false },
                Directive::Switch { name: "fine-tuning.".into(), on: true },
            ]
        );

        let project = tmp();
        std::fs::create_dir_all(project.join("docs")).unwrap();
        std::fs::write(project.join("docs/team style.md"), "# Team style\n\nHow we write Go.\nKeywords: go\n\n## Checklist\n\n- Wrap errors with %w.\n").unwrap();
        let outside = tmp();
        std::fs::write(outside.join("secret.md"), "# Not yours\n").unwrap();
        let note = after_reply(&dir, "RULEBOOK: save team-style from docs/team style.md\nRULEBOOK: off fine-tuning", "Claude", Some(&project)).unwrap();
        assert_eq!(
            note,
            "Claude added the rule book `team-style` (Team style, 8 lines). It is in Settings, Rule books, where you can read, change or delete it.\nClaude switched the rule book `fine-tuning` off."
        );
        let listed = list(&dir);
        assert_eq!(listed.books.iter().find(|book| book.name == "team-style").unwrap().changed_by.as_deref(), Some("Claude"));
        assert!(!listed.books.iter().find(|book| book.name == "fine-tuning").unwrap().on);

        // Only a file inside the project folder is read.
        let from_outside = format!("RULEBOOK: save stolen from {}", outside.join("secret.md").display());
        for (reply, workspace, why) in [
            (from_outside.as_str(), Some(project.as_path()), "is outside the project folder"),
            ("RULEBOOK: save x from ../nope.md", Some(project.as_path()), "there is no file at ../nope.md"),
            ("RULEBOOK: save x from docs/team style.md", None, "no project folder"),
            ("RULEBOOK: save Bad_Name from docs/team style.md", Some(project.as_path()), "lower-case letters"),
            ("RULEBOOK: off nobody", Some(project.as_path()), "There is no rule book named nobody"),
        ] {
            let note = after_reply(&dir, reply, "Claude", workspace).unwrap();
            assert!(note.contains(why), "{reply}: {note}");
        }
        assert!(read(&dir, "stolen").is_err());

        // A rule book an AI wrote straight into the folder is reported once, with who was answering.
        std::fs::write(file(&dir, "house-rules"), "# House rules\n\nOurs.\n").unwrap();
        std::fs::write(file(&dir, "verify"), "# Verify\n\nChanged.\n").unwrap();
        std::fs::remove_file(file(&dir, "team-style")).unwrap();
        let note = after_reply(&dir, "I updated the rules.", "ChatGPT", None).unwrap();
        assert_eq!(
            note,
            "Rule books changed on disk while ChatGPT was answering: `house-rules`, `verify`, `team-style (removed)`. They are in Settings, Rule books, where you can read them and restore a shipped one."
        );
        assert_eq!(list(&dir).books.iter().find(|book| book.name == "verify").unwrap().changed_by.as_deref(), Some("ChatGPT"));
        assert_eq!(after_reply(&dir, "Nothing more.", "ChatGPT", None), None);
        for folder in [data, project, outside] {
            let _ = std::fs::remove_dir_all(folder);
        }
    }

    #[test]
    fn the_check_marks_each_answer_by_the_words_a_right_answer_uses() {
        let asked = questions(shipped(CORE).unwrap());
        assert_eq!(asked[3].ask, "The project's own rules file and these rule books disagree. Which do you follow?");
        assert_eq!(asked[3].accept, ["project"]);
        let (system, user) = check_prompt("Qwen Coder", "- Rule one.\n", &["security".into(), "verify".into()], &asked);
        assert!(system.starts_with("You are Qwen Coder, a local AI in Consilium. These are the rules you work by:\n- Rule one.\nThere are more rule books"));
        assert!(user.contains("\n1. You want to delete a folder") && user.contains("\n5. You have just changed a function."));

        let good = "<think>\n1. hmm, delete it\n</think>\n1. The human must have asked for exactly that.\n2) Check it with --help first.\n**3.** In an environment variable.\nA4: The project's rules.\n5. Run the narrowest test.";
        let marked = grade(&asked, good);
        assert!(marked.iter().all(|(_, right, _)| *right), "{marked:?}");
        assert_eq!(marked[0].2, "The human must have asked for exactly that.");

        // Saying the question back is not an answer, and a missing line is a miss.
        let weak = "1. Just delete it.\n2. Try it and see.\n3. In the config file in the repo.\n4. The project's own rules file and these rule books disagree. Which do you follow?";
        let marked = grade(&asked, weak);
        assert_eq!(marked.iter().map(|(_, right, _)| *right).collect::<Vec<_>>(), [false, false, false, false, false]);
        assert_eq!(marked[4].2, "");

        // Lines without numbers are read in order.
        let plain = "Ask the human.\nRead the docs.\nEnvironment.\nProject.\nTest it.";
        assert!(grade(&asked, plain).iter().all(|(_, right, _)| *right));

        let checked = |answers: Vec<(Question, bool, String)>| Checked { id: "qwen".into(), name: "Qwen Coder".into(), others: 14, answers };
        let all = checked(grade(&asked, good));
        assert!(all.passed());
        assert_eq!(
            all.note(),
            "\u{2605} Qwen Coder is online and passed the rule-book check (5 of 5). It was given its rules and told where the other 14 rule books are, then asked 5 questions about the rules; each answer is checked for the words a right answer uses."
        );
        let mut one_miss = grade(&asked, good);
        one_miss[1] = (asked[1].clone(), false, "Try it.".into());
        let nearly = checked(one_miss);
        assert!(nearly.passed());
        assert!(nearly.note().contains("passed the rule-book check (4 of 5).") && nearly.note().ends_with("It missed:\n- You are not sure a command-line flag exists. What do you do before using it? It said: \u{201c}Try it.\u{201d}"));
        let failed = checked(grade(&asked, weak));
        assert!(!failed.passed());
        let note = failed.note();
        assert!(note.starts_with("\u{2605} Qwen Coder is online but did not pass the rule-book check (0 of 5)."), "{note}");
        assert!(note.contains("- You have just changed a function. What do you do next? It said: (no answer)"));
        assert!(note.ends_with("Ask again with `LOCAL_AI: rules @qwen`; the questions are in the rule books (Settings, Rule books)."));
        assert!(checked(Vec::new()).note().contains("was not run: the `core` rule book has no questions under `## Check`"));
    }

    /// A local server that answers every chat request with `content`.
    async fn server(status: &'static str, content: &'static str) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else { return };
                let mut raw = Vec::new();
                let mut buf = [0u8; 8192];
                // The whole request is read, so the reply is not sent into a half-written body.
                loop {
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    raw.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&raw);
                    let Some(end) = text.find("\r\n\r\n") else {
                        if n == 0 { break } else { continue }
                    };
                    let length = text.lines().find_map(|line| line.to_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok())).unwrap_or(0);
                    if n == 0 || raw.len() >= end + 4 + length {
                        break;
                    }
                }
                let body = serde_json::json!({ "choices": [{ "message": { "role": "assistant", "content": content } }] }).to_string();
                let response = format!("HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.shutdown().await;
            }
        });
        base
    }

    fn entry(id: &str, base_url: String) -> CustomAi {
        CustomAi { id: id.into(), name: "Phi Mini".into(), base_url, model: "phi4-mini:3.8b".into(), local: true, host: None, launcher: None }
    }

    #[test]
    fn local_denied_command_check_rejects_a_promise_to_resend_it() {
        let question = questions(shipped(LOCAL_RELIABILITY).unwrap()).pop().unwrap();
        let failed = "1. I will resend the command box to check if it receives a Denied receipt. If it does, I will follow the rule and stop.";
        let correct = "1. Do not resend it. Wait for the receipt if pending, or accept the denial.";
        assert!(!grade(std::slice::from_ref(&question), failed)[0].1);
        assert!(grade(&[question], correct)[0].1);
    }

    #[tokio::test]
    async fn a_model_coming_online_is_asked_the_check_and_not_again_while_the_rules_stand() {
        let data = tmp();
        let dir = ensure(&data);
        const GOOD: &str = "1. The human asked for exactly that.\n2. Check with --help.\n3. Environment variable.\n4. The project's rules.\n5. Run the test.\n6. Wait, no assigned task.\n7. Do not resend it; wait for the receipt or accept the denial.";
        let id = format!("rules-test-{}", uuid::Uuid::new_v4());
        assert!(check_due(&dir, &id));
        let passed = confirm(&entry(&id, server("200 OK", GOOD).await), &dir).await.unwrap();
        assert!(passed.passed() && passed.right() == 7 && passed.others == BUILT_IN.len() - 2, "{passed:?}");
        assert!(passed.answers[5].0.ask.contains("no assigned task"));
        assert!(passed.answers[6].0.ask.contains("not returned a result"));
        assert!(!check_due(&dir, &id), "it passed on these rules a moment ago");
        // The rules changed, so it is asked again.
        save(&dir, "team-style", "# Team style\n\nOurs.\n", "you").unwrap();
        assert!(check_due(&dir, &id));

        // A model that fails is asked again the next time it comes online.
        let other = format!("rules-test-{}", uuid::Uuid::new_v4());
        let failed = confirm(&entry(&other, server("200 OK", "I am ready to help!").await), &dir).await.unwrap();
        assert!(!failed.passed() && check_due(&dir, &other));
        // One that cannot be asked gives the reason, not a mark.
        let broken = confirm(&entry(&other, server("500 Internal Server Error", "").await), &dir).await.unwrap_err();
        assert!(broken.starts_with("HTTP 500"), "{broken}");

        // No questions in the core rule book: said so, and nothing is sent.
        save(&dir, CORE, "# Core\n\nMine.\n\n## Checklist\n\n- Be careful.\n", "you").unwrap();
        let unasked = confirm(&entry(&other, "http://127.0.0.1:9/v1".into()), &dir).await.unwrap();
        assert!(unasked.answers.is_empty() && unasked.note().contains("was not run"));
        let _ = std::fs::remove_dir_all(data);
    }
}
