//! Recovery for a report about one explicitly numbered assignment. Never infer a board
//! operation from prose, or repair the model's answer by inserting a number ourselves.
use crate::tasks::{self, Op};

pub(super) const HELD: &str = "[Consilium focus] The model could not give a clear task update. Nothing from that reply was applied. Check the board before continuing.";

/// The ordinary parser supports titles. A copied board row or a malformed number instead
/// of a task reference is different. Keep ordinary prose, valid titles and examples alone.
pub(super) fn malformed(reply: &str, acted: bool) -> bool {
    let text = reply.trim();
    if text.contains("```") || text.contains("~~~") {
        return false;
    }
    if ["END HANDOFF", "TASK: done", "TASK: blocked"].iter().any(|word| text.eq_ignore_ascii_case(word)) {
        return true;
    }
    let status = acted && text.split_once(':').is_some_and(|(key, value)| {
        key.eq_ignore_ascii_case("status") && value.split_whitespace().next()
            .is_some_and(|word| word.trim_end_matches([',', '.']).eq_ignore_ascii_case("done"))
    });
    if !status && !text.lines().any(|line| line.trim_start().get(..5).is_some_and(|key| key.eq_ignore_ascii_case("TASK:"))) {
        return false;
    }
    let ops = tasks::task_lines(text);
    if ops.is_empty() {
        return status;
    }
    ops.iter().any(|op| {
        let (Op::Done { task } | Op::Block { task, .. }) = op else { return false };
        let reference = task.trim().trim_end_matches('.');
        let numbered = reference.starts_with('#') && tasks::exact_task_number(reference).is_none_or(|id| id == 0);
        numbered || ["[doing", "[blocked", "[done", "[open]", "<#"].iter().any(|prefix| reference.starts_with(prefix))
    })
}

/// A format retry is for a report only. Do not let it introduce a command, mention,
/// delegation or different assignment. Normal board ownership and work checks still follow.
pub(super) fn safe_retry(reply: &str, id: u32) -> bool {
    if reply.trim().is_empty() || reply.contains('@') || reply.contains("```") || reply.contains("~~~") {
        return false;
    }
    let mut action = false;
    for line in reply.lines().map(str::trim) {
        let Some((key, _)) = line.split_once(':') else { continue };
        if key.eq_ignore_ascii_case("TASK") {
            if action { return false; }
            action = true;
        } else if key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            && !matches!(key, "Tests" | "Files" | "Status" | "Blocker" | "Result")
        {
            return false;
        }
    }
    let expected = format!("#{id}");
    match tasks::task_lines(reply).as_slice() {
        [] => !action,
        [Op::Done { task }] => *task == expected,
        [Op::Block { task, note: Some(why) }] => *task == expected && !why.trim().is_empty(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_broken_reports_without_treating_titles_or_examples_as_errors() {
        for text in ["Task: done [doing · Nova] Resize an icon", "TASK: done #81 [done]", "TASK: blocked #n - waiting", "TASK: done", "END HANDOFF"] {
            assert!(malformed(text, false), "{text}");
        }
        assert!(malformed("Status: done, files unchanged", true));
        assert!(!malformed("Status: done", false));
        for text in ["Done.", "TASK: done #81", "TASK: done #81.", "TASK: done Resize an icon",
            "Status: done\nTASK: done #81", "TASK: blocked #81 - no assets", "```text\nTASK: done [doing · Nova]\n```"] {
            assert!(!malformed(text, true), "{text}");
        }
    }

    #[test]
    fn a_format_retry_is_never_authority_to_run_more_work() {
        for text in ["Tests: `verify-icons` passed\nTASK: done #81", "TASK: blocked #81 - no assets", "The work is still in progress."] {
            assert!(safe_retry(text, 81), "{text}");
        }
        for text in ["", "TASK: done #82", "TASK: done #81 extra", "TASK: done #81\nTASK: done #81",
            "TASK: done #81\nTASK: unknown", "TASK: hand #81 to @nova", "TASK: blocked #81", "TASK: add Feature",
            "TASK: done #81\nREQUEST: Run another build", "BEYOND: help", "```bash\necho hi\n```", "EDIT: icon.svg"] {
            assert!(!safe_retry(text, 81), "{text}");
        }
    }
}
