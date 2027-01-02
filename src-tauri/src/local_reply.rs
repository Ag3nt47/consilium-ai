//! A reply in a fixed shape, for local models. Off unless the person turns it on.
//!
//! A small model often gets the *form* of a reply wrong: two command boxes where one was asked
//! for, a fence that never closes, a `TASK:` line in the middle of a sentence. Ollama, llama.cpp
//! and LM Studio can hold a model to a JSON schema while it writes, so with this on the model is
//! told the shape below and its server is asked to enforce it.
//!
//! What comes back is turned into the text a model would have written by hand: its answer, one
//! command box, `TASK:` lines, a `BEYOND:` line. Nothing after that knows the difference, so a
//! command in a shaped reply meets every check and approval a command box meets. This file only
//! writes text. It runs nothing and approves nothing.
//!
//! The shape is asked for exactly when the instructions sent to the model explain it (`shell_of`).
//! So nothing else has to be passed along, also not to a linked computer that runs the model.

use crate::runcmd;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

const HEADING: &str = "HOW THIS REPLY IS SENT (this replaces how a box or a TASK: or BEYOND: line is written)";
/// More lines than a reply has reason to hold; a model that loops would fill any number.
const MAX_TASK_LINES: usize = 4;
const CUT_OFF: &str = "[Consilium focus] This reply was cut off before it was complete, so no command or task change was taken from it.";
const LEFT_OUT: &str = "[Consilium focus] The command in this reply holds a line of ```, which would end its box early, so it was left out.";

/// What the model is told. The fields are named so that alphabetical order is also the order to
/// write them in: the words first, then the one thing to do.
fn guidance(shell: &str) -> String {
    format!(
        "\n\n{HEADING}: {shell}\n\
Write one JSON object and nothing else, with these four fields:\n\
- \"answer\": what you want to say, as you would write it in the chat.\n\
- \"beyond\": what the request needs that you cannot do here, or \"\".\n\
- \"command\": the one {shell} command to run next, exactly, with no ``` around it, or \"\".\n\
- \"tasks\": changes to the task board, each {{\"do\", \"task\", \"why\"}}, or [].\n\
Leave a field empty when there is nothing for it."
    )
}

/// The box a command goes in on this system.
fn shell_on(os: &str) -> &'static str {
    if os == "windows" { "powershell" } else { "bash" }
}

/// `system` with the shape explained right after the model's identity, where shortening the
/// instructions to a small window does not reach. Unchanged when these instructions teach a box
/// of another kind (a card, a picture, a tool call): the shape has no field for one.
pub fn with_shape(mut system: String, os: &str) -> String {
    if teaches_other_boxes(&system) {
        return system;
    }
    let after_identity = system.find("\n\n").unwrap_or(system.len());
    system.insert_str(after_identity, &guidance(shell_on(os)));
    system
}

/// Whether the text names a fenced box that is neither a command nor plain text.
fn teaches_other_boxes(system: &str) -> bool {
    system.split("```").skip(1).any(|after| {
        let lang: String = after.chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')).collect();
        !lang.is_empty() && lang != "text" && runcmd::shell_for(&lang.to_ascii_lowercase()).is_none()
    })
}

/// The shell the shape was explained with, or None when these instructions ask for plain text.
pub fn shell_of(system: &str) -> Option<&'static str> {
    ["bash", "powershell"].into_iter().find(|shell| system.contains(&format!("{HEADING}: {shell}\n")))
}

/// The same instructions asking for plain text, for a model or a server the shape does not suit.
pub fn without_shape(system: &str) -> String {
    match shell_of(system) {
        Some(shell) => system.replacen(&guidance(shell), "", 1),
        None => system.to_string(),
    }
}

/// The `response_format` of the request: the chat-completions field all three servers read.
pub fn response_format() -> Value {
    let text = json!({ "type": "string" });
    json!({
        "type": "json_schema",
        "json_schema": {
            "name": "reply",
            "strict": true,
            "schema": {
                "type": "object",
                "additionalProperties": false,
                "required": ["answer", "beyond", "command", "tasks"],
                "properties": {
                    "answer": text, "beyond": text, "command": text,
                    "tasks": {
                        "type": "array",
                        "maxItems": MAX_TASK_LINES,
                        "items": {
                            "type": "object",
                            "additionalProperties": false,
                            "required": ["do", "task", "why"],
                            "properties": {
                                "do": { "type": "string", "enum": ["take", "done", "blocked", "add"] },
                                "task": text, "why": text,
                            },
                        },
                    },
                },
            },
        },
    })
}

/// Servers and models that refused the shape since Consilium started, so each is asked once.
fn refused() -> &'static Mutex<HashSet<(String, String)>> {
    static REFUSED: OnceLock<Mutex<HashSet<(String, String)>>> = OnceLock::new();
    REFUSED.get_or_init(Default::default)
}

pub fn was_refused(base_url: &str, model: &str) -> bool {
    refused().lock().unwrap().contains(&(base_url.to_string(), model.to_string()))
}

/// Remembers a server's refusal when the error is about the shape and not about the request.
pub fn note_refusal(base_url: &str, model: &str, error: &str) {
    let error = error.to_ascii_lowercase();
    if ["response_format", "json_schema", "schema", "grammar"].iter().any(|word| error.contains(word)) {
        refused().lock().unwrap().insert((base_url.to_string(), model.to_string()));
    }
}

/// The reply as text, from the model called `name`. `ends` are the openings of lines only an
/// invented conversation holds; a plain reply is stopped at the first one, but inside JSON a line
/// break is written `\n`, so no stop sequence can see them. Text that is not in the shape comes
/// back as it is.
pub fn to_text(reply: &str, shell: &str, name: &str, ends: &[String]) -> String {
    let body = unfenced(reply);
    if let Ok(value) = serde_json::from_str::<Value>(body) {
        return render(&value, shell, name, ends).unwrap_or_else(|| reply.to_string());
    }
    match answer_so_far(reply) {
        Some(answer) => cut_off_text(&answer, name, ends),
        None => reply.to_string(),
    }
}

/// A token limit can land on the closing brace. A complete object can have its
/// fields in any order. Read only the answer, never render the action fields.
pub(crate) fn cut_off_reply(reply: &str, name: &str, ends: &[String]) -> String {
    if let Ok(value) = serde_json::from_str::<Value>(unfenced(reply)) {
        return cut_off_text(value["answer"].as_str().unwrap_or_default(), name, ends);
    }
    cut_off_text(&answer_so_far(reply).unwrap_or_default(), name, ends)
}

/// A model can repeat commands and board actions inside `answer` itself. Quote those
/// lines before the recovered prose goes to the ordinary command and task readers.
/// Remove the model's tag first so removing it later cannot expose a directive.
fn cut_off_text(answer: &str, name: &str, ends: &[String]) -> String {
    let (answer, _) = before_invented(answer, name, ends);
    let answer = crate::apiagent::without_own_tag(name, answer);
    let mut visible = String::with_capacity(answer.len());
    for line in answer.split_inclusive('\n') {
        let start = line.trim_start();
        let directive = ["TASK:", "BEYOND:", "REQUEST:", "ADD_AI:"].iter()
            .any(|tag| crate::store::strip_prefix_ignore_ascii_case(start, tag).is_some());
        if directive || start.starts_with("```") {
            visible.push_str("> ");
        }
        visible.push_str(line);
    }
    format!("{visible}\n\n{CUT_OFF}").trim().to_string()
}

/// Only a complete generated note can pass the speaker check. A rejected command in
/// a shaped reply can still be followed by render's task lines and one final reason.
pub(crate) fn own_note(text: &str, shaped: bool) -> bool {
    let text = text.trim();
    if text == CUT_OFF || text == LEFT_OUT {
        return true;
    }
    let Some(rest) = text.strip_prefix(LEFT_OUT).and_then(|s| s.strip_prefix("\n\n")) else { return false };
    if !shaped { return false; }
    let mut lines = rest.lines().enumerate();
    while let Some((index, line)) = lines.next() {
        if let Some(reason) = line.strip_prefix("BEYOND: ") {
            return !reason.trim().is_empty() && lines.next().is_none();
        }
        let Some((verb, task)) = line.strip_prefix("TASK: ").and_then(|s| s.split_once(' ')) else { return false };
        if index >= MAX_TASK_LINES || !matches!(verb, "take" | "done" | "blocked" | "add") || task.trim().is_empty() {
            return false;
        }
    }
    true
}

#[test]
fn linked_notes_allow_only_a_shaped_omitted_commands_task_suffix() {
    let tasks = format!("{LEFT_OUT}\n\nTASK: blocked #2 - no file\nBEYOND: needs access");
    assert!(own_note(&tasks, true));
    assert!(!own_note(&tasks, false));
    assert!(!own_note(&format!("{tasks}\nTASK: done #2"), true));
    assert!(!own_note(&format!("{CUT_OFF}\n\nTASK: done #2"), true));
    assert!(!own_note(&format!("{LEFT_OUT}\n\n```bash\necho sample\n```"), true));
}

/// The answer in a reply that is still being written, for a live draft (`draft`). None until it
/// has begun, and when the reply is not in the shape.
pub fn answer_so_far(reply: &str) -> Option<String> {
    let text = reply.trim_start();
    cut_off_answer(text.strip_prefix("```json").or_else(|| text.strip_prefix("```")).unwrap_or(text).trim_start())
}

/// The JSON inside a reply that is one ```json box, as a server that ignores the schema sends it.
fn unfenced(reply: &str) -> &str {
    let text = reply.trim();
    let inside = text.strip_prefix("```json").or_else(|| text.strip_prefix("```")).and_then(|rest| rest.strip_suffix("```"));
    inside.map_or(text, str::trim)
}

/// The part of `answer` before an invented line, and whether there was one. Nothing is left of an
/// answer that opens with one, which `ends` cannot see: they all begin with a line break.
pub(crate) fn before_invented<'a>(answer: &'a str, name: &str, ends: &[String]) -> (&'a str, bool) {
    if crate::apiagent::opens_as_someone_else(name, answer) {
        return ("", true);
    }
    match ends.iter().filter_map(|end| answer.find(end.as_str())).min() {
        Some(at) => (answer[..at].trim(), true),
        None => (answer.trim(), false),
    }
}

/// One line of text: a task or a reason that spans lines could otherwise open a line of its own.
fn one_line(value: &Value) -> Option<String> {
    Some(value.as_str()?.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// None when the object is not the shape: a model may have been asked for JSON as its answer.
fn render(value: &Value, shell: &str, name: &str, ends: &[String]) -> Option<String> {
    let object = value.as_object()?;
    let answer = object.get("answer")?.as_str()?;
    let command = object.get("command")?.as_str()?;
    let (answer, invented) = before_invented(answer, name, ends);
    let mut parts = vec![answer.to_string()];
    // A model that has begun to write everyone else's lines decided the rest on what it made up.
    if !invented {
        if let Some(command) = boxed(command, shell, answer) {
            parts.push(command);
        }
        let mut lines: Vec<String> = Vec::new();
        for change in object.get("tasks").and_then(Value::as_array).into_iter().flatten().take(MAX_TASK_LINES) {
            lines.extend(task_line(change).filter(|line| !lines.contains(line) && !answer.lines().any(|said| said.trim() == line)));
        }
        let beyond = object.get("beyond").and_then(one_line).unwrap_or_default();
        if !beyond.is_empty() && !crate::local_focus::says_beyond(answer) {
            lines.push(format!("BEYOND: {beyond}"));
        }
        parts.push(lines.join("\n"));
    }
    parts.retain(|part| !part.is_empty());
    Some(parts.join("\n\n"))
}

fn task_line(change: &Value) -> Option<String> {
    let (verb, task) = (change["do"].as_str()?, one_line(&change["task"])?);
    if task.is_empty() || !["take", "done", "blocked", "add"].contains(&verb) {
        return None;
    }
    let why = one_line(&change["why"]).filter(|why| verb == "blocked" && !why.is_empty());
    Some(match why {
        Some(why) => format!("TASK: blocked {task} - {why}"),
        None => format!("TASK: {verb} {task}"),
    })
}

/// `command` in a box of its own. None when there is none, when the answer already shows it, or
/// when the box would not hold exactly this command: a line of ``` in it would end the box early
/// and run half of it.
fn boxed(command: &str, shell: &str, answer: &str) -> Option<String> {
    let command = command.replace("\r\n", "\n");
    // The model may still have put the fence in, whatever it was told.
    let fenced = runcmd::fenced_blocks(&command);
    let command = match fenced.as_slice() {
        [only] if only.closed && command.trim_start().starts_with("```") && command.trim_end().ends_with("```") => only.code.clone(),
        _ => command,
    };
    let command = command.trim();
    if command.is_empty() || runcmd::fenced_blocks(answer).iter().any(|block| block.closed && block.code.trim() == command) {
        return None;
    }
    let text = format!("```{shell}\n{command}\n```");
    match runcmd::fenced_blocks(&text).as_slice() {
        [only] if only.closed && only.code == command => Some(text),
        _ => Some(LEFT_OUT.into()),
    }
}

/// The answer in an object that stops partway, up to where it stops. None when the text is not
/// the start of the shape.
fn cut_off_answer(text: &str) -> Option<String> {
    let rest = text.strip_prefix('{')?.trim_start().strip_prefix("\"answer\"")?.trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    let mut end = rest.len();
    let mut escaped = false;
    for (at, c) in rest.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => {
                end = at;
                break;
            }
            _ => {}
        }
    }
    // It may stop inside an escape (`\`, `\u00`), so give up characters until it reads.
    let mut said = &rest[..end];
    for _ in 0..12 {
        if let Ok(answer) = serde_json::from_str::<String>(&format!("\"{said}\"")) {
            return Some(answer);
        }
        let (last, _) = said.char_indices().next_back()?;
        said = &said[..last];
    }
    None
}

#[cfg(test)]
#[path = "local_reply_tests.rs"]
mod tests;
