//! Signal-only formatting for shell suggestions and command outcomes.

use crate::{runcmd, store::Event};

pub(crate) const COMMAND_NOTICE_PREFIX: &str = "Consilium command: ";

/// Remove shell and output fences from the phone copy, even if the closing fence is missing.
/// Other explicitly tagged code and prose stay in the message.
pub(crate) fn without_shell_output(text: &str) -> String {
    enum OpenFence {
        Runner { hidden: bool },
        Other { mark: u8, width: usize, hidden: bool },
    }

    fn hidden(lang: &str) -> bool {
        runcmd::shell_for(lang).is_some()
            || matches!(lang, "" | "text" | "plain" | "plaintext" | "output" | "stdout" | "stderr" | "log")
    }

    let mut out = String::new();
    let mut open: Option<OpenFence> = None;
    for line in text.split_inclusive('\n') {
        match open {
            Some(OpenFence::Runner { hidden }) => {
                if !hidden {
                    out.push_str(line);
                }
                if runcmd::fenced_block_end(line) {
                    open = None;
                }
            }
            Some(OpenFence::Other { mark, width, hidden }) => {
                if !hidden {
                    out.push_str(line);
                }
                let trimmed = line.trim();
                if trimmed.len() >= width && trimmed.bytes().all(|byte| byte == mark) {
                    open = None;
                }
            }
            None => {
                let trimmed = line.trim();
                if let Some(&mark @ (b'`' | b'~')) = trimmed.as_bytes().first() {
                    let width = trimmed.bytes().take_while(|&byte| byte == mark).count();
                    if width >= 3 {
                        let lang = trimmed[width..].split_whitespace().next().unwrap_or("").to_ascii_lowercase();
                        let hidden = hidden(&lang);
                        open = if mark == b'`' && width == 3 {
                            debug_assert_eq!(runcmd::fenced_block_start(trimmed).as_deref(), Some(lang.as_str()));
                            Some(OpenFence::Runner { hidden })
                        } else {
                            Some(OpenFence::Other { mark, width, hidden })
                        };
                        if hidden {
                            continue;
                        }
                    }
                }
                out.push_str(line);
            }
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CommandStatus {
    InProgress,
    Succeeded,
    Failed(i32),
    TimedOut,
    Stopped,
    Denied,
    Unknown,
}

impl CommandStatus {
    pub(crate) fn notice(self, shell: Option<runcmd::Shell>, index: usize) -> String {
        let name = match shell {
            Some(runcmd::Shell::Pwsh) => "PowerShell command",
            Some(runcmd::Shell::Cmd) => "Command Prompt command",
            Some(runcmd::Shell::Zsh) => "Zsh command",
            Some(runcmd::Shell::Posix) => "Shell command",
            None => "Command",
        };
        let number = index.saturating_add(1);
        let status = match self {
            Self::InProgress => "was accepted and is in progress",
            Self::Succeeded => "succeeded",
            Self::Failed(code) => return format!("{COMMAND_NOTICE_PREFIX}{name} {number} failed (exit {code})."),
            Self::TimedOut => "timed out",
            Self::Stopped => "stopped before completing",
            Self::Denied => "was denied",
            Self::Unknown => "has an unconfirmed outcome",
        };
        format!("{COMMAND_NOTICE_PREFIX}{name} {number} {status}.")
    }
}

/// Parse the result the command runner actually saved, never an AI's description of it.
pub(crate) fn command_outcome(event: &Event) -> Option<(&str, usize, CommandStatus)> {
    let (header, body, id, index) = result_parts(&event.text)?;
    let status = match (event.sender.as_str(), event.kind.as_str()) {
        ("human", "message") if event.via.as_deref().is_none_or(|via| !via.eq_ignore_ascii_case("signal")) => {
            native_runner_status(header, body)?
        }
        (crate::council::CONSILIUM, "system") if header == runcmd::UNKNOWN_OUTCOME && !body.contains('\n') => CommandStatus::Unknown,
        _ => return None,
    };
    Some((id, index, status))
}

/// Validates a native human command receipt before its peer provenance is accepted.
pub(crate) fn native_command_receipt_ref<'a>(sender: &str, kind: &str, text: &'a str, via: Option<&str>) -> Option<&'a str> {
    if sender != "human" || kind != "message" || via.is_some_and(|via| via.eq_ignore_ascii_case("signal")) {
        return None;
    }
    let (header, body, id, _) = result_parts(text)?;
    native_runner_status(header, body).map(|_| id)
}

fn result_parts(text: &str) -> Option<(&str, &str, &str, usize)> {
    let (header, body) = text.trim_end().split_once('\n')?;
    let reference = body.lines().last()?.strip_prefix("(command ref ")?.strip_suffix(')')?;
    let (id, index) = reference.rsplit_once('#')?;
    if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-') {
        return None;
    }
    Some((header, body, id, index.parse().ok()?))
}

fn native_runner_status(header: &str, body: &str) -> Option<CommandStatus> {
    if header.starts_with(crate::autocontinue::DENIED) && !body.contains('\n') {
        Some(CommandStatus::Denied)
    } else {
        recorded_status(header, body)
    }
}

fn recorded_status(header: &str, body: &str) -> Option<CommandStatus> {
    let (_, reference) = body.strip_prefix("```text\n")?.rsplit_once("\n```\n")?;
    if !reference.starts_with("(command ref ") || reference.contains('\n') {
        return None;
    }
    let (_, summary) = header.strip_prefix(crate::autocontinue::RAN)?.rsplit_once("'s message (")?;
    let summary = summary.strip_prefix("edited by you) (").unwrap_or(summary);
    let (status, elapsed) = summary.strip_suffix("):")?.rsplit_once(", ")?;
    let elapsed = elapsed.strip_suffix(" s")?.parse::<f64>().ok()?;
    if !elapsed.is_finite() || elapsed < 0.0 {
        return None;
    }
    match status {
        "exit 0, succeeded" => Some(CommandStatus::Succeeded),
        "ended by a signal" => Some(CommandStatus::Stopped),
        status if status.strip_prefix("stopped after ")
            .and_then(|duration| duration.strip_suffix(" minutes without finishing"))
            .is_some_and(|duration| duration.parse::<u64>().is_ok()) => Some(CommandStatus::TimedOut),
        status => {
            let code = status.strip_prefix("exit ")?.strip_suffix(", failed")?.parse().ok()?;
            (code != 0).then_some(CommandStatus::Failed(code))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_supported_shells_and_results_while_preserving_prose_and_other_code() {
        for shell in ["bash", "sh", "shell", "console", "terminal", "shell-session", "zsh", "pOwErShElL", "pwsh", "ps1", "ps", "cmd", "bat", "batch", "bat-cmd"] {
            for newline in ["\n", "\r\n"] {
                let body = format!("Checking.{newline}  ```{shell} extra{newline}hidden{newline}  ```{newline}REQUEST: Continue?{newline}~~~output{newline}private result{newline}~~~{newline}```python{newline}x = 1{newline}```{newline}Done.");
                assert_eq!(without_shell_output(&body), format!("Checking.{newline}REQUEST: Continue?{newline}```python{newline}x = 1{newline}```{newline}Done."));
            }
        }
    }

    #[test]
    fn never_emits_incomplete_shell_code_or_output() {
        for suffix in ["```PowerShell", "```powershell\nprivate", "~~~cmd\nprivate\n", "````bash\nhidden\n```\nstill hidden", "```text\nprivate result", "```\nuntagged output"] {
            assert_eq!(without_shell_output(&format!("Before\n{suffix}")), "Before\n");
        }
        assert_eq!(without_shell_output("````pwsh\nprivate\n```\nstill hidden\n````\nAfter"), "After");
    }

    #[test]
    fn runnable_blocks_use_the_command_runners_exact_closing_fence() {
        let body = "Before\n```sh\nprivate one\n````\nprivate two\n```\nAfter";
        let blocks = runcmd::fenced_blocks(body);
        assert_eq!(blocks.len(), 1);
        assert!(blocks[0].closed);
        assert!(runcmd::shell_for(&blocks[0].lang).is_some());
        assert!(blocks[0].code.contains("private two"));
        assert_eq!(without_shell_output(body), "Before\nAfter");
    }
}
