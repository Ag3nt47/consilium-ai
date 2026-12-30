//! How a feature asks the person to allow one exact action, once.
//!
//! This is not a second approval system. The question is an ordinary `REQUEST:` card, posted by
//! Consilium itself: it stands in the chat, in the tray above the message box and in the Approval
//! Inbox, and it is answered with the same Approve and Deny. It carries `[HUMAN_ONLY]`, so Auto-run
//! and a cloud review never answer it. What this module adds is the other end: when the person
//! approves, the feature's own function is called with the action they saw.
//!
//! What holds it together:
//! - THE CARD IS THE ACTION. A feature gives the action as data and one function, `words`, that puts
//!   all of it into words. The card shows those words. When it is approved the words are made again
//!   from the saved data, and anything but the same words is refused. The mark on the card is taken
//!   from the whole action, so a field that the words leave out cannot be changed either.
//! - ONCE. Each question has its own mark, and its answer is written down on disk before anything
//!   happens. A crash or a second click cannot do it again; asking again takes a new card.
//! - HERE. Only an answer given in the app's window counts as a yes. One that came over a link, from
//!   a phone or from the terminal command (which an AI with a shell can use as well as a person)
//!   ends the question with nothing done. So does an answer a day later, or after the
//!   feature was switched off.
//!
//! To use it: a line in `ASKERS` under your lane's anchor, then `ask(engine, conversation,
//! "<feature id>", action)`. Your `approved` gets an `Approved`, which only this module can make: let
//! the function that does the work take one, and the compiler keeps every other way to it shut.
//!
//! Where the effect leaves this app (releasing a secret, opening a listener, touching another
//! program), a card is not enough: show `crate::confirm_pages` too, the system's own dialog, which
//! nothing in the window can click. That needs the window, so it is done from a command.

use crate::council::CONSILIUM;
use crate::engine::Engine;
use crate::store::Event;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const FOLDER: &str = "feature-asks";
/// The most an action may take to say. A card has to be read before it is approved.
const MAX_WORDS: usize = 1_000;
/// Questions and answers older than this are cleared away when the next one is asked.
const KEEP_MS: u64 = 7 * 24 * 60 * 60 * 1000;

/// A feature that asks.
pub struct Asker {
    /// Its id in `features::FLAGS`. Switched off, it cannot ask and an approval does nothing.
    pub feature: &'static str,
    /// The action in one line of plain words, with everything in it that matters: what is done, to
    /// what, and where. An error says why the action is not one it does.
    pub words: fn(&Value) -> Result<String, String>,
    /// Does it, once. Called on the thread that sent the answer, so it starts anything slow with
    /// `Engine::background`. It says in the chat what came of it.
    pub approved: fn(&Arc<Engine>, Approved),
    /// The person said no, or answered in a way that is not a yes. Often nothing to do.
    pub denied: fn(&Arc<Engine>, &str, &Value),
}

pub const ASKERS: &[Asker] = &[
    // lane: safety-exec
    // lane: deconstruct-agents
    Asker { feature: crate::deconstruct::SWITCH, words: crate::deconstruct::approval_words, approved: crate::deconstruct::approved, denied: |_, _, _| {} },
    Asker { feature: crate::skill_vault::SWITCH, words: crate::skill_vault::approval_words, approved: crate::skill_vault::approved, denied: |_, _, _| {} },
    Asker { feature: crate::tool_wrapper::SWITCH, words: crate::tool_wrapper::approval_words, approved: crate::tool_wrapper::approved, denied: |_, _, _| {} },
    Asker { feature: crate::agent_shed::SWITCH, words: crate::agent_shed::approval_words, approved: crate::agent_shed::approved, denied: |_, _, _| {} },
    // lane: routing-eval
    Asker { feature: crate::mentor::SWITCH, words: crate::mentor::words, approved: crate::mentor::approved, denied: crate::mentor::denied },
    // lane: retrieval-proofs
    // lane: mesh-storage
    // lane: bridges-vault
    Asker { feature: crate::api_clients::CALLS, words: crate::api_clients::words, approved: crate::api_clients::approved, denied: crate::api_clients::denied },
    Asker { feature: crate::vault::release::SWITCH, words: crate::vault::release::words, approved: crate::vault::release::approved, denied: crate::vault::release::denied },
    // lane: ui-browser-spatial
    Asker { feature: crate::web_agent::SWITCH, words: crate::web_agent::words, approved: crate::web_agent::approved, denied: |_, _, _| {} },
    Asker { feature: crate::web_agent::pane::SWITCH, words: crate::web_agent::pane::words, approved: crate::web_agent::pane::approved, denied: |_, _, _| {} },
    // lane: security-compliance
    Asker { feature: crate::repair_loop::SWITCH, words: crate::repair_loop::words, approved: crate::repair_loop::approved, denied: |_, _, _| {} },
    // lane: self-improvement
    Asker { feature: crate::handoff_check::SWITCH, words: crate::handoff_check::words, approved: crate::handoff_check::approved, denied: |_, _, _| {} },
    Asker { feature: crate::stale_files::SWITCH, words: crate::stale_files::words, approved: crate::stale_files::approved, denied: |_, _, _| {} },
    Asker { feature: crate::evolve::SWITCH, words: crate::evolve::words, approved: crate::evolve::approved, denied: |_, _, _| {} },
    Asker { feature: crate::update_proposal::SWITCH, words: crate::update_proposal::words, approved: crate::update_proposal::approved, denied: |_, _, _| {} },
    #[cfg(test)]
    crate::test_support::ASKER,
];

/// One action the person approved. It cannot be made anywhere else, copied or saved, so holding
/// one is the proof.
#[allow(dead_code, reason = "read by the features that ask, under their lanes")]
pub struct Approved {
    conversation: String,
    action: Value,
}

#[allow(dead_code, reason = "read by the features that ask, under their lanes")]
impl Approved {
    pub fn conversation(&self) -> &str {
        &self.conversation
    }

    /// The action as it was given to `ask`.
    pub fn action(&self) -> &Value {
        &self.action
    }
}

/// A question as it is kept in `feature-asks/<mark>.json`.
#[derive(Serialize, Deserialize)]
struct Asked {
    feature: String,
    conversation: String,
    /// The request on the card, without `REQUEST:`.
    request: String,
    action: Value,
    /// What makes the mark of this question different from that of the same one asked before.
    salt: String,
    ts: u64,
}

fn folder(data: &Path) -> PathBuf {
    data.join(FOLDER)
}

fn asker(feature: &str) -> Option<&'static Asker> {
    ASKERS.iter().find(|asker| asker.feature == feature)
}

/// A character a person can see. Control characters, line breaks and the invisible characters that
/// reorder or hide text could make a card say something else than it does.
pub(crate) fn printable(character: char) -> bool {
    !character.is_control()
        && !matches!(character, '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
}

/// The request for one action, or why it cannot be put on a card.
fn request_for(asker: &Asker, action: &Value, mark: &str) -> Result<String, String> {
    let words = (asker.words)(action)?;
    let words = words.trim();
    if words.is_empty() || words.chars().count() > MAX_WORDS || !words.chars().all(printable) {
        return Err("The action could not be asked about: it has to be one line of plain text, and not too long to read.".into());
    }
    let upper = words.to_ascii_uppercase();
    if ["ELEVATED_COMMAND_JSON:", "INSTALL_COMMAND_JSON:"].iter().any(|marker| upper.contains(marker)) {
        return Err("The action could not be asked about: administrator commands and installs have their own request.".into());
    }
    let title = crate::features::FLAGS.iter().find(|flag| flag.id == asker.feature).map_or(asker.feature, |flag| flag.title);
    let request = format!("{} {title}: {words} (once, ask {mark})", crate::prompt::HUMAN_ONLY_REQUEST_MARKER);
    // Stored text has its secrets masked, and then the card would not show what is approved.
    if crate::redact::scrub(&request) != request {
        return Err("The action could not be asked about: it holds what looks like a password or a key.".into());
    }
    Ok(request)
}

/// The mark of a question: it stands for the feature, the conversation and all of the action.
fn mark_for(feature: &str, conversation: &str, action: &Value, salt: &str) -> String {
    use sha2::Digest;
    let whole = serde_json::json!([salt, feature, conversation, action]).to_string();
    sha2::Sha256::digest(whole.as_bytes()).iter().take(6).map(|byte| format!("{byte:02x}")).collect()
}

/// The mark at the end of a request made by `request_for`.
fn mark_of(request: &str) -> Option<&str> {
    let (_, mark) = request.trim().strip_suffix(')')?.rsplit_once("(once, ask ")?;
    (mark.len() == 12 && mark.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))).then_some(mark)
}

fn asked(data: &Path, mark: &str) -> Option<Asked> {
    serde_json::from_slice(&std::fs::read(folder(data).join(format!("{mark}.json"))).ok()?).ok()
}

/// Whether the text has an answer to one of these questions, and which.
fn question(data: &Path, conversation: &str, text: &str) -> Option<(String, Asked)> {
    let request = crate::autocontinue::decided_request(text)?;
    let mark = mark_of(request)?;
    let asked = asked(data, mark).filter(|asked| asked.conversation == conversation && asked.request == request)?;
    Some((mark.to_string(), asked))
}

/// The questions of this kind in `events` that nobody has answered, for the Approval Inbox: the
/// message, the line the request stands on, and its words.
pub(crate) fn waiting(events: &[Event], fresh_after: u64) -> Vec<(&Event, usize, &str)> {
    let answered: std::collections::HashSet<&str> = events.iter()
        .filter(|event| event.sender == "human" && event.kind == "message")
        .filter_map(|event| crate::autocontinue::decided_request(&event.text)).collect();
    events.iter().filter(|event| ours(event) && event.ts >= fresh_after)
        .flat_map(|event| event.text.lines().enumerate().filter_map(move |(line, text)| {
            Some((event, line, text.strip_prefix("REQUEST: ").filter(|request| mark_of(request).is_some())?))
        }))
        .filter(|(_, _, request)| !answered.contains(request))
        .collect()
}

/// A message Consilium itself posted on this computer.
fn ours(event: &Event) -> bool {
    event.sender == CONSILIUM && event.kind == "message" && event.via.is_none() && event.source_event.is_none()
}

/// One question at a time, so that the same action asked for twice at once still gets one card.
static ASKING: Mutex<()> = Mutex::new(());

/// Puts the action before the person as a request card in `conversation`, and returns its mark. What
/// is asked for already and not answered yet is not asked again: the same mark is returned.
#[allow(dead_code, reason = "called by the features that ask, under their lanes")]
pub fn ask(engine: &Engine, conversation: &str, feature: &str, action: Value) -> Result<String, String> {
    let asker = asker(feature).ok_or("This feature has nothing to ask for.")?;
    if !crate::features::is_on(&engine.data, feature) {
        return Err("This feature is switched off.".into());
    }
    if crate::peer_sync::is_mirror(conversation) {
        return Err("This conversation belongs to another computer. Ask there.".into());
    }
    let _one = ASKING.lock().unwrap_or_else(|e| e.into_inner());
    let now = crate::store::now_ms();
    let events = engine.store.load(conversation)?;
    for (_, _, request) in waiting(&events, now.saturating_sub(crate::prompt::STALE_REQUEST_MS)) {
        let Some(mark) = mark_of(request) else { continue };
        if asked(&engine.data, mark).is_some_and(|open| open.feature == feature && open.conversation == conversation && open.action == action) {
            return Ok(mark.to_string());
        }
    }
    let salt = uuid::Uuid::new_v4().simple().to_string();
    let mark = mark_for(feature, conversation, &action, &salt);
    // What is read back at the answer has to be the same to the letter, which a long fraction may not be.
    let kept = serde_json::from_str::<Value>(&action.to_string()).map_err(|e| e.to_string())?;
    if mark_for(feature, conversation, &kept, &salt) != mark {
        return Err("The action could not be asked about: a number in it cannot be saved exactly. Give it as text.".into());
    }
    let request = request_for(asker, &action, &mark)?;
    let dir = folder(&engine.data);
    std::fs::create_dir_all(&dir).map_err(|e| format!("The question could not be saved: {e}"))?;
    sweep(&dir, now);
    let file = dir.join(format!("{mark}.json"));
    let question = Asked { feature: feature.into(), conversation: conversation.into(), request: request.clone(), action, salt, ts: now };
    crate::link::write_private(&file, &serde_json::to_vec(&question).map_err(|e| e.to_string())?)
        .map_err(|e| format!("The question could not be saved: {e}"))?;
    let card = format!("Consilium does this itself, once, if you approve. No AI has to act on it.\n\nREQUEST: {request}");
    match engine.store.append(conversation, CONSILIUM, "message", vec![], &card) {
        Ok(event) => {
            engine.ui.event(&event);
            Ok(mark)
        }
        Err(error) => {
            let _ = std::fs::remove_file(&file);
            Err(error)
        }
    }
}

fn sweep(dir: &Path, now: u64) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let old = entry.metadata().and_then(|meta| meta.modified()).ok()
            .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
            .is_some_and(|at| now.saturating_sub(at.as_millis() as u64) > KEEP_MS);
        if old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Whether what the person is sending answers one of these questions. Such a message is for
/// Consilium, so no AI is woken by it.
pub(crate) fn is_answer(data: &Path, conversation: &str, text: &str) -> bool {
    question(data, conversation, text).is_some()
}

/// Acts on an answer that was just stored. Anything but a yes given here, in time, for the words
/// that are on the card, ends the question with nothing done.
pub(crate) fn answered(engine: &Arc<Engine>, answer: &Event) {
    let Some((mark, asked)) = question(&engine.data, &answer.conversation, &answer.text) else { return };
    if !claim(&engine.data, &mark, &answer.id) {
        let _ = engine.note(&answer.conversation, "That request was answered before, so nothing more was done.");
        return;
    }
    let Some(asker) = asker(&asked.feature) else {
        let _ = engine.note(&answer.conversation, "Nothing was done: this version of Consilium does not have the feature that asked.");
        return;
    };
    let said_yes = crate::prompt::strip_prefix_ci(answer.text.trim(), "Approved:").is_some();
    let problem = if !said_yes { None } else { refusal(engine, asker, &asked, &mark, answer) };
    match problem {
        None if said_yes => {
            let approved = Approved { conversation: asked.conversation, action: asked.action };
            if crate::features::guarded("an approved action", || (asker.approved)(engine, approved)).is_none() {
                let _ = engine.note(&answer.conversation, "The approved action failed and may be half done. Look at what it left before you ask for it again.");
            }
        }
        None => (asker.denied)(engine, &asked.conversation, &asked.action),
        Some(why) => {
            let _ = engine.note(&answer.conversation, &format!("Nothing was done: {why}"));
            (asker.denied)(engine, &asked.conversation, &asked.action);
        }
    }
}

/// Why a yes does not count, if it does not.
fn refusal(engine: &Engine, asker: &Asker, asked: &Asked, mark: &str, answer: &Event) -> Option<&'static str> {
    if !engine.ui.is_window() || answer.via.is_some() || answer.source_event.is_some() || answer.trigger.is_some() {
        return Some("this has to be approved in Consilium's window on this computer. Ask for it again and answer it there.");
    }
    if !crate::features::is_on(&engine.data, asker.feature) {
        return Some("the feature that asked is switched off now.");
    }
    if answer.ts.saturating_sub(asked.ts) > crate::prompt::STALE_REQUEST_MS {
        return Some("the request was more than a day old. Ask for it again if it is still wanted.");
    }
    let shown = engine.store.load(&asked.conversation).is_ok_and(|events| events.iter()
        .any(|event| ours(event) && event.seq < answer.seq && event.requests.contains(&asked.request)));
    if !shown || mark_for(&asked.feature, &asked.conversation, &asked.action, &asked.salt) != mark || request_for(asker, &asked.action, mark).ok().as_ref() != Some(&asked.request) {
        return Some("what was saved is not what the card says.");
    }
    None
}

/// Writes down that the question has its answer, before anything is done. False when it had one.
fn claim(data: &Path, mark: &str, answer: &str) -> bool {
    std::fs::OpenOptions::new().write(true).create_new(true).open(folder(data).join(format!("{mark}.answered")))
        .and_then(|mut file| file.write_all(answer.as_bytes()).and_then(|_| file.sync_all()))
        .is_ok()
}

#[path = "feature_approval_drill.rs"]
pub(crate) mod drill;

#[cfg(test)]
#[path = "feature_approval_tests.rs"]
mod tests;
