//! Messages that are a command to Consilium itself: `/deconstruct src` and the like.
//!
//! Such a message stands in the chat like any other and wakes no AI. Consilium answers it with a
//! note. A command whose feature is switched off is an ordinary message, as it was before there
//! was a command of that name.
//!
//! Only what the person typed at this computer counts. A message from a linked computer or a phone
//! goes to the AIs. A command only looks and plans: whatever changes something asks first, with
//! `feature_approval`.

use crate::engine::Engine;
use crate::store::Event;
use std::path::Path;
use std::sync::Arc;

pub struct ChatCommand {
    pub switch: &'static str,
    /// With its slash, in lower case.
    pub name: &'static str,
    /// Answers with a note, or gives the sentence that says why not. It runs on a thread where
    /// reading files and waiting are fine.
    pub run: fn(&Arc<Engine>, &Event, &str) -> Result<(), String>,
}

pub const COMMANDS: &[ChatCommand] = &[
    ChatCommand { switch: crate::deconstruct::SWITCH, name: "/deconstruct", run: crate::deconstruct::chat_deconstruct },
    ChatCommand { switch: crate::deconstruct::SWITCH, name: "/reassemble", run: crate::deconstruct::chat_reassemble },
];

/// The text without the sentence that a persona puts in front of a message.
fn without_persona(text: &str) -> &str {
    text.strip_prefix("(Persona: ").and_then(|rest| rest.split_once(")\n\n")).map_or(text, |(_, rest)| rest)
}

/// The command `text` gives and what follows it.
pub fn find<'a>(data: &Path, text: &'a str) -> Option<(&'static ChatCommand, &'a str)> {
    let text = without_persona(text).trim();
    if !text.starts_with('/') {
        return None;
    }
    let (name, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
    COMMANDS.iter().find(|command| command.name.eq_ignore_ascii_case(name) && crate::features::is_on(data, command.switch)).map(|command| (command, rest.trim()))
}

/// Starts what `event` asks for. The answer comes as a note.
pub fn run(engine: &Arc<Engine>, event: &Event) {
    let Some((command, rest)) = find(&engine.data, &event.text) else { return };
    let (work, event, rest) = (engine.clone(), event.clone(), rest.to_string());
    let act = move || {
        let done = crate::features::guarded(command.name, || (command.run)(&work, &event, &rest)).unwrap_or_else(|| Err("It failed because of a mistake in Consilium.".into()));
        if let Err(why) = done {
            let _ = work.note(&event.conversation, &format!("{} was not done: {}", command.name, crate::deconstruct::plain(&why, 800)));
        }
    };
    // The terminal command ends with its last message, so there the answer is waited for.
    if engine.ui.is_window() { engine.background(async move { let _ = tokio::task::spawn_blocking(act).await; }) } else { act() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{played, temp};

    #[test]
    fn a_command_is_found_only_when_its_feature_is_on_and_only_at_the_start() {
        let data = temp("chat-commands");
        assert!(find(&data.0, "/deconstruct src").is_none());
        crate::features::set(&data.0, crate::deconstruct::SWITCH, true).unwrap();
        assert_eq!(find(&data.0, " /Deconstruct  src for Go ").map(|(command, rest)| (command.name, rest)), Some(("/deconstruct", "src for Go")));
        assert_eq!(find(&data.0, "(Persona: Debug. Look closely)\n\n/reassemble").map(|(command, _)| command.name), Some("/reassemble"));
        for other in ["please /deconstruct src", "/deconstructed", "/plan src", "deconstruct"] {
            assert!(find(&data.0, other).is_none(), "{other}");
        }
    }

    #[test]
    fn every_command_names_a_switch_that_exists() {
        for command in COMMANDS {
            assert!(crate::features::FLAGS.iter().any(|flag| flag.id == command.switch), "{}", command.name);
        }
    }

    #[tokio::test]
    async fn a_command_wakes_no_ai_and_an_ordinary_message_does() {
        let bench = played(r#"{"members":["claude"]}"#, |_, _| "I was asked.".into());
        crate::features::set(&bench.engine.data, crate::deconstruct::SWITCH, true).unwrap();
        let conv = bench.engine.store.create("Commands").unwrap().id;
        bench.engine.send(&conv, "/deconstruct `rm -rf old`", vec!["claude".into()], 1).unwrap();
        bench.until(|events| events.iter().any(|event| event.text.contains("deletes files"))).await;
        bench.idle(&conv).await;
        assert!(!bench.texts(&conv).iter().any(|text| text == "I was asked."));
        bench.engine.send(&conv, "What does /deconstruct do?", vec!["claude".into()], 1).unwrap();
        bench.until(|events| events.iter().any(|event| event.text == "I was asked.")).await;
    }
}
