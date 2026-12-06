//! Signal-only formatting. Preserve the application's existing fence semantics.

pub(crate) fn summarize_powershell(text: &str) -> String {
    let mut out = String::new();
    let mut open: Option<bool> = None;
    let mut label: Option<String> = None;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim();
        match open {
            None => {
                if let Some(rest) = trimmed.strip_prefix("```") {
                    let lang = rest.split_whitespace().next().unwrap_or("");
                    let hidden = ["powershell", "pwsh", "ps1", "ps"]
                        .iter()
                        .any(|alias| lang.eq_ignore_ascii_case(alias));
                    open = Some(hidden);
                    if hidden {
                        label = None;
                    } else {
                        out.push_str(line);
                    }
                } else {
                    out.push_str(line);
                }
            }
            Some(false) => {
                out.push_str(line);
                if trimmed == "```" {
                    open = None;
                }
            }
            Some(true) => {
                if trimmed == "```" {
                    push_summary(&mut out, label.as_deref());
                    if line.ends_with("\r\n") {
                        out.push_str("\r\n");
                    } else if line.ends_with('\n') {
                        out.push('\n');
                    }
                    open = None;
                } else if label.is_none() {
                    label = script_label(trimmed);
                }
            }
        }
    }
    if open == Some(true) {
        push_summary(&mut out, label.as_deref());
    }
    out
}

fn push_summary(out: &mut String, label: Option<&str>) {
    out.push_str("[PowerShell script");
    if let Some(label) = label {
        out.push_str(": ");
        out.push_str(label);
    }
    out.push(']');
}

// Callers redact the complete text before this character limit is applied.
fn script_label(line: &str) -> Option<String> {
    let comment = line.strip_prefix('#')?.trim();
    let (kind, value) = comment.split_once(':')?;
    if !["script", "task", "summary", "name"]
        .iter()
        .any(|key| kind.trim().eq_ignore_ascii_case(key))
    {
        return None;
    }
    let normalized = value.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.is_empty() {
        None
    } else {
        Some(normalized.chars().take(120).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_prose_results_and_other_language_blocks() {
        for text in [
            "",
            "Plain prose.\r\nREQUEST: Continue?\r\n",
            "```bash\necho hello\n```\n",
            "```python\nprint('hello')\n```\n",
            "```text\n```powershell\nGet-Date\n```\n",
        ] {
            assert_eq!(summarize_powershell(text), text);
        }
    }

    #[test]
    fn recognizes_aliases_and_preserves_line_endings() {
        for lang in ["powershell", "pwsh", "ps1", "ps", "PowerShell", "PWSH"] {
            for end in ["\n", "\r\n"] {
                let text = format!("Before{end}  ```{lang} extra{end}Get-Date{end}  ```{end}After");
                assert_eq!(
                    summarize_powershell(&text),
                    format!("Before{end}[PowerShell script]{end}After")
                );
            }
        }
    }

    #[test]
    fn uses_explicit_script_task_summary_or_name_comments() {
        for key in ["Script", "TASK", "Summary", "Name"] {
            let text = format!("```powershell\n# {key}:   Health   check\nGet-Date\n```");
            assert_eq!(
                summarize_powershell(&text),
                "[PowerShell script: Health check]"
            );
        }
    }

    #[test]
    fn bounds_labels_by_characters() {
        let label = "\u{6d4b}".repeat(200);
        let text = format!("```ps1\n# Task: {label}\nGet-Date\n```");
        assert_eq!(
            summarize_powershell(&text),
            format!("[PowerShell script: {}]", "\u{6d4b}".repeat(120))
        );
    }

    #[test]
    fn hides_unfinished_scripts_through_end_of_message() {
        assert_eq!(
            summarize_powershell("Before\n```ps1\n# Task: Check server\nGet-Date\n"),
            "Before\n[PowerShell script: Check server]"
        );
        assert_eq!(summarize_powershell("```powershell"), "[PowerShell script]");
    }

    #[test]
    fn preserves_results_and_directives_between_multiple_scripts() {
        let text = concat!(
            "TASK: take Health check\n",
            "```powershell\n# Script: scan.ps1\nGet-Item .\n```\n",
            "REQUEST: Continue?\n```text\n3 passed\n```\n",
            "```pwsh\nGet-Date\n```\nDone\n"
        );
        let expected = concat!(
            "TASK: take Health check\n",
            "[PowerShell script: scan.ps1]\n",
            "REQUEST: Continue?\n```text\n3 passed\n```\n",
            "[PowerShell script]\nDone\n"
        );
        assert_eq!(summarize_powershell(text), expected);
    }

    #[test]
    fn long_scripts_do_not_crowd_out_following_results() {
        let text = format!(
            "```powershell\n{}\n```\nResults: 42 passed.",
            "Get-Date\n".repeat(20_000)
        );
        assert_eq!(
            summarize_powershell(&text),
            "[PowerShell script]\nResults: 42 passed."
        );
    }
}
