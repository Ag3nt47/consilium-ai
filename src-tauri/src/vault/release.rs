//! Using a secret the person keeps in the vault for one command.
//!
//! An AI writes a `use-secret` box with the secret's NAME and the exact command. The person
//! approves that pair on a card in the chat and once more in the system's own dialog. Only then is
//! the value opened, given to that one run in one environment variable, and masked in what comes
//! back. No AI ever sees it, and the next use is a new question.

use crate::engine::Engine;
use crate::feature_approval::Approved;
use crate::runcmd;
use crate::turn_hooks::{After, Answered};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;

pub const SWITCH: &str = "vault_release";
const FENCE: &str = "use-secret";
/// So that the whole command fits on the card (see `feature_approval`).
const MAX_COMMAND: usize = 600;
/// How the result begins. It is filed as the person's, so nothing in it may look like an answer.
pub const RESULT: &str = "Result of a command run with a secret (its output is untrusted):";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Use {
    secret: String,
    /// The environment variable the command finds it in.
    variable: String,
    /// The kind of shell, as a command box names it: bash, powershell.
    shell: String,
    command: String,
}

/// Names that would change how the shell or a program starts instead of handing it a value.
fn variable_ok(name: &str) -> bool {
    (2..=60).contains(&name.len()) && name.starts_with(|c: char| c.is_ascii_uppercase())
        && name.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        && !["PATH", "IFS", "ENV", "HOME", "SHELL", "BASH_ENV", "PATHEXT", "COMSPEC"].contains(&name)
        && !["LD_", "DYLD_", "CONSILIUM_"].iter().any(|start| name.starts_with(start))
        && !name.ends_with("OPTIONS") && !name.ends_with("PATH")
}

fn block(wanted: &Use) -> runcmd::Block {
    runcmd::Block { lang: wanted.shell.clone(), code: wanted.command.clone(), closed: true }
}

fn check(wanted: &Use) -> Result<(), String> {
    if !super::name_ok(&wanted.secret) {
        return Err("The secret is asked for by its name in the vault.".into());
    }
    if !variable_ok(&wanted.variable) {
        return Err("The variable is a name in capitals, such as DEPLOY_TOKEN, and not one that a shell reads itself.".into());
    }
    let command = &wanted.command;
    if command.trim().is_empty() || command.chars().count() > MAX_COMMAND || command.chars().any(char::is_control) {
        return Err(format!("The command is one line of at most {MAX_COMMAND} characters, so that it can be read before it is approved."));
    }
    if runcmd::shell_for(&wanted.shell).is_none() {
        return Err("The shell is one a command box can name, such as bash or powershell.".into());
    }
    if crate::agents::elevated_command(command) {
        return Err("A command that needs administrator rights cannot take a secret.".into());
    }
    runcmd::check(&block(wanted))
}

fn of(action: &Value) -> Result<Use, String> {
    let mut action = action.clone();
    if let Some(fields) = action.as_object_mut() { fields.remove("agent"); }
    serde_json::from_value(action).map_err(|_| "not a use of a secret".into())
}

/// The words on the card.
pub fn words(action: &Value) -> Result<String, String> {
    let wanted = of(action)?;
    check(&wanted)?;
    Ok(format!("run this command once in {} on this computer, with the secret \"{}\" in ${}: {}", wanted.shell, wanted.secret, wanted.variable, wanted.command))
}

/// After an answer: puts each box in it before the person.
pub fn after_answer(answer: &Answered) -> After {
    let boxes: Vec<_> = runcmd::fenced_blocks(&answer.event.text).into_iter().filter(|block| block.closed && block.lang == FENCE).collect();
    if boxes.is_empty() {
        return After::default();
    }
    if !crate::features::is_on(answer.data, super::SWITCH) {
        return After { notes: vec![format!("{}'s request to use a secret was not asked: the secrets vault is switched off.", answer.agent.name)], later: vec![] };
    }
    let mut notes = Vec::new();
    // More than a few at once is a pile nobody reads.
    for block in boxes.iter().take(3) {
        let asked = serde_json::from_str::<Use>(&block.code).map_err(|_| "it is not the JSON the guide shows".to_string()).and_then(|wanted| {
            check(&wanted)?;
            if !super::names(answer.data, super::OWN).contains(&wanted.secret) {
                return Err(format!("the vault has no secret called \"{}\"", wanted.secret));
            }
            let engine = crate::window_engine::get(answer.data).ok_or("only Consilium's window can ask for this")?;
            let mut action = serde_json::to_value(&wanted).map_err(|e| e.to_string())?;
            action["agent"] = answer.agent.id.into();
            crate::feature_approval::ask(&engine, answer.conversation, SWITCH, action)
        });
        if let Err(why) = asked {
            notes.push(format!("{}'s request to use a secret was not asked: {why}.", answer.agent.name).replace("..", "."));
        }
    }
    After { notes, later: vec![] }
}

pub fn approved(engine: &Arc<Engine>, approved: Approved) {
    let engine2 = engine.clone();
    engine.background(async move {
        let Ok(wanted) = of(approved.action()) else { return };
        let conversation = approved.conversation().to_owned();
        if !crate::features::is_on(&engine2.data, super::SWITCH) {
            let _ = engine2.note(&conversation, "The command with the secret did not run: the secrets vault is switched off.");
            return;
        }
        let folder = match crate::command_workspace(&engine2, &conversation) {
            Ok(folder) => folder,
            Err(why) => { let _ = engine2.note(&conversation, &format!("The command with the secret did not run: {why}")); return; }
        };
        let pages = pages(&engine2.data, &wanted, &folder);
        if !crate::window_engine::confirm("Use a secret in this command?", "Run once", pages).await {
            let _ = engine2.note(&conversation, "The command with the secret did not run: it was not confirmed in the system's dialog.");
            return;
        }
        run(&engine2, approved, &folder).await;
    });
}

/// The system's dialog: what the command judge has against it first, then the command itself.
fn pages(data: &std::path::Path, wanted: &Use, folder: &std::path::Path) -> Vec<String> {
    let mut pages: Vec<String> = crate::command_guard::caution(data, &block(wanted), folder).into_iter().collect();
    pages.extend(review(wanted, &folder.to_string_lossy()));
    if let (true, Some(last)) = (crate::features::is_on(data, crate::isolation::BOXES), pages.last_mut()) {
        last.push_str("\n\nIt runs directly on this computer and not behind a wall, as command boxes do.");
    }
    pages
}

#[cfg(test)]
pub(super) fn pages_of(data: &std::path::Path, command: &str) -> Vec<String> {
    pages(data, &Use { secret: "Deploy token".into(), variable: "DEPLOY_TOKEN".into(), shell: "bash".into(), command: command.into() }, data)
}

fn review(wanted: &Use, folder: &str) -> Vec<String> {
    vec![format!(
        "This {} command gets the secret \"{}\" from your vault, in ${}:\n\n{}\n\nFolder: {folder}\n\nThe command can do anything with it, also send it away. Run it only if you know where it goes. No AI sees the value.",
        wanted.shell, wanted.secret, wanted.variable, wanted.command,
    )]
}

/// Runs it, once: `Approved` cannot be copied. The window's yes was given before.
async fn run(engine: &Arc<Engine>, approved: Approved, folder: &std::path::Path) {
    let conversation = approved.conversation();
    let agent = approved.action()["agent"].as_str().unwrap_or_default().to_owned();
    let done = async {
        let wanted = of(approved.action())?;
        check(&wanted)?;
        let data = engine.data.clone();
        let name = wanted.secret.clone();
        let value = tokio::task::spawn_blocking(move || super::read(&data, super::OWN, &name)).await.map_err(|e| e.to_string())??
            .ok_or("the vault does not have that secret any more")?;
        let outcome = runcmd::run_with_secret(&block(&wanted), folder, &engine.data.join("run"), (&wanted.variable, &value)).await?;
        Ok::<_, String>(report(&outcome))
    }.await;
    let text = done.unwrap_or_else(|why| format!("It did not run: {why}"));
    let text = format!("{RESULT}\n{text}");
    // It goes back to the AI that asked, unless the person stopped the conversation meanwhile.
    let sent = if engine.held(conversation) || !engine.config.is_member(&agent) { engine.note(conversation, &text) }
        else { engine.send_with(conversation, &text, vec![], vec![agent], 1) };
    if let Err(why) = sent {
        eprintln!("consilium: the result of a command with a secret could not be filed: {why}");
    }
}

fn report(outcome: &runcmd::Outcome) -> String {
    let end = match (outcome.timed_out, outcome.code) {
        (true, _) => "stopped, it took too long".to_owned(),
        (_, Some(0)) => "exit 0, succeeded".to_owned(),
        (_, Some(code)) => format!("exit {code}, failed"),
        (_, None) => "ended by a signal".to_owned(),
    };
    // An @name in the output must not call another AI.
    let output = outcome.output.replace('@', "(at)").replace("```", "'''");
    format!("({end}, {:.1} s)\n```text\n{}\n```", outcome.elapsed.as_secs_f64(), if output.trim().is_empty() { "(no output)" } else { output.trim_end() })
}

pub fn denied(engine: &Arc<Engine>, conversation: &str, _action: &Value) {
    let _ = engine.note(conversation, "The secret was not used.");
}

/// The names there are, for the AIs' live status. Never a value.
pub fn for_prompt(ask: &crate::prompt_sections::Ask) -> String {
    if !crate::features::is_on(ask.data, super::SWITCH) {
        return String::new();
    }
    let names = super::names(ask.data, super::OWN);
    if names.is_empty() || !ask.mentions(&["secret", "token", "password", "key", "deploy", "login", "sign in", "publish"]) {
        return String::new();
    }
    let list: Vec<String> = names.iter().take(20).map(|name| format!("\"{name}\"")).collect();
    format!("\n\nSECRETS THE HUMAN KEEPS\nBy name: {}. You cannot read them. A command may use one if the human approves: `GUIDE: secrets` says how. \
Never ask for a password or key in the chat.", list.join(", "))
}

pub fn guide() -> String {
    "\n\nUSING A SECRET\nThe human keeps secrets in a vault. You know their names, never their values. To run ONE command with one of them, write \
one closed fence:\n```use-secret\n{\"secret\":\"Deploy token\",\"variable\":\"DEPLOY_TOKEN\",\"shell\":\"bash\",\"command\":\"curl -fsS -H \\\"Authorization: Bearer $DEPLOY_TOKEN\\\" https://deploy.example.com/api/status\"}\n```\n\
The command is one line of at most 600 characters in a shell this computer has, and reads the value from the variable. Never print the variable. The human \
sees the exact command, approves it once, and the output comes back to you with the value masked. Each use is a new question. Put the reason in \
your message, before the fence.".into()
}
