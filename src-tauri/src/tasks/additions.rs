//! Admission policy for TASK lines. Execution, approvals and ownership are separate.
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Additions {
    Direct,
    FollowUp,
    Hold,
}

pub(crate) fn permission(latest: Option<&str>, direct: bool, local: bool) -> Additions {
    let Some(text) = latest else { return Additions::Hold };
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase().replace('’', "'");
    if ["no new task", "do not add new task", "don't add new task", "do not add task", "don't add task"]
        .iter().any(|phrase| text.contains(phrase))
    {
        Additions::Hold
    } else if direct {
        Additions::Direct
    } else if local {
        Additions::Hold
    } else {
        Additions::FollowUp
    }
}

pub(crate) fn limit(added: usize, unfinished: usize) -> Option<&'static str> {
    if added >= 3 {
        Some("three additions already accepted from this reply")
    } else if unfinished >= 5 {
        Some("five unfinished tasks already attributed to this AI")
    } else {
        None
    }
}

// Collapse spacing and ordinary sentence punctuation, but keep identifiers, versions,
// language names (C++, C#) and paths distinct. Approximate matches are hints only.
pub(crate) fn title_key(title: &str) -> String {
    title.trim_end_matches(['.', '!', '?']).split(|c: char| c.is_whitespace() || ",;:!?()[]".contains(c))
        .filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ").to_lowercase()
}

pub(crate) fn possible_duplicate(left: &str, right: &str) -> bool {
    fn words(title: &str) -> BTreeSet<&str> {
        title.split(|c: char| !c.is_alphanumeric())
            .filter(|word| word.chars().count() >= 3 && !matches!(*word, "the" | "and" | "for" | "with" | "while" | "during"))
            .collect()
    }
    let left = words(left);
    let right = words(right);
    let common = left.intersection(&right).count();
    common >= 4 && common * 3 >= left.len().min(right.len()) * 2
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_cloud_followups_can_expand_existing_work() {
        assert_eq!(permission(Some("Fix the pager"), false, false), Additions::FollowUp);
        assert_eq!(permission(Some("Fix the pager"), true, true), Additions::Direct);
        assert_eq!(permission(Some("Fix the pager"), false, true), Additions::Hold);
        assert_eq!(permission(None, false, false), Additions::Hold);
        for text in ["NO  NEW tasks", "Do not add new tasks", "Don’t add tasks"] {
            assert_eq!(permission(Some(text), false, false), Additions::Hold);
            assert_eq!(permission(Some(text), true, false), Additions::Hold);
        }
    }

    #[test]
    fn caps_are_independent_and_exact_at_both_boundaries() {
        assert!(limit(2, 4).is_none());
        assert!(limit(3, 0).is_some());
        assert!(limit(0, 5).is_some());
        assert!(limit(1000, 1000).is_some());
    }

    #[test]
    fn retries_collapse_without_equating_versions_paths_or_languages() {
        assert_eq!(title_key("Fix:   Page Buttons!"), title_key("fix page buttons"));
        assert_ne!(title_key("Test C++"), title_key("Test C#"));
        assert_ne!(title_key("Verify v1.2"), title_key("Verify v12"));
        assert_ne!(title_key("Check a/b"), title_key("Check ab"));
    }

    #[test]
    fn the_two_real_board_titles_are_related_but_not_identical() {
        let left = title_key("Let AIs add new tasks to the board during existing work, with duplicate and flood protection");
        let right = title_key("Allow AIs to add independent board tasks while existing work is in progress");
        assert_ne!(left, right);
        assert!(possible_duplicate(&left, &right));
        assert!(!possible_duplicate(&left, &title_key("Review the board printer settings")));
    }
}
