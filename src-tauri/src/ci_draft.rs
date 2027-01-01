//! A failed check yields one local plan per cached project, rebuilt from the same snapshot
//! for the watcher and for the proposal card. No log fetch, model call, or draft history.
use super::CiStatus;
use crate::update_proposal::{Source, Subject};
use std::path::Path;
use std::time::Duration;

const MAX_AGE: Duration = Duration::from_secs(120);
const MAX_JOBS: usize = 24;
const MAX_JOB_CHARS: usize = 256;

// Job labels are repository-controlled. Only matched categories and a validated commit
// prefix may reach the draft, never raw job names, URLs, paths or error messages.
const GUIDES: &[(&[&str], &str, &str)] = &[
    (&["advisories", "advisory", "rustsec", "audit"], "dependencies", "Identify the affected dependency and its parent. Prefer the smallest compatible patched version and verify the lockfile and audit."),
    (&["privacy", "secrets", "secret"], "privacy", "Remove sensitive data without quoting it. Keep the privacy gate intact."),
    (&["rust", "cargo", "clippy"], "Rust", "Trace the first compiler, lint or test failure to changed Rust code. Check platform guards."),
    (&["frontend", "front end", "typescript", "tsc"], "front end", "Trace the first type or build error to the changed component and its callers. Preserve type checks."),
    (&["cleanup", "cleaner"], "cleanup", "Test age rules in temporary fixtures. Preserve active work and unknown files."),
    (&["test", "tests", "pytest", "jest"], "tests", "Reduce the failing assertion to a minimal case. Preserve expectations and timeouts."),
];

pub(super) fn plan(status: &CiStatus) -> Option<Subject> {
    if status.state != "fail" {
        return None;
    }
    let commit = status.commit.as_deref()?;
    if !(7..=64).contains(&commit.len()) || !commit.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut words = String::from(" ");
    for job in status.failed.iter().take(MAX_JOBS) {
        for c in job.chars().take(MAX_JOB_CHARS) {
            words.push(if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                ' '
            });
        }
        words.push(' ');
    }
    // An audit failure by itself does not imply a compiler problem.
    let words = words
        .replace("rust advisories", "advisories")
        .replace("cargo audit", "audit");
    let matches = |name: &str| words.contains(&format!(" {name} "));
    let mut topics = Vec::new();
    let mut steps = Vec::new();
    for &(names, topic, step) in GUIDES {
        if names.iter().any(|name| matches(name)) {
            topics.push(topic);
            steps.push(step);
        }
    }
    if topics.is_empty() {
        topics.push("GitHub");
        steps.push("Compare the first failing check with the last passing revision. Isolate the changed behavior and cover it with a regression test.");
    }
    let platforms: Vec<_> = [
        ("windows", "Windows"),
        ("macos", "macOS"),
        ("ubuntu", "Ubuntu"),
        ("linux", "Linux"),
    ]
    .into_iter()
    .filter_map(|(tag, label)| matches(tag).then_some(label))
    .collect();
    if !platforms.is_empty() {
        topics.extend(platforms);
        steps.push("Compare the affected runners for differences in paths, case and line endings.");
    }
    steps.push("Reproduce the failure before editing. Rerun the failing check and the full project checks after the fix.");
    Some(Subject {
        title: format!(
            "Fix failed checks at @{} ({})",
            commit.to_ascii_lowercase(),
            topics.join(", ")
        ),
        detail: steps.join(" "),
        source: Source::Checks,
    })
}

/// Freshness is checked again when a card is approved, before starting a copy or a provider.
/// The ordinary proposal runner then verifies the full local commit in the copy.
pub(crate) fn current(project: &Path) -> Option<Subject> {
    let status = super::fresh_in(&super::CACHE, project, MAX_AGE)?;
    plan(&status)
}

pub(crate) fn validate(project: &Path, base: &str, subject: &Subject) -> Result<(), String> {
    if subject.source != Source::Checks {
        return Ok(());
    }
    let status = super::fresh_in(&super::CACHE, project, MAX_AGE);
    let Some(status) = status.filter(|s| plan(s).as_ref() == Some(subject)) else {
        return Err(
            "The failing checks have changed or expired. Refresh the proposal and review it again."
                .into(),
        );
    };
    if !status
        .commit
        .as_deref()
        .is_some_and(|commit| super::same_commit(commit, base))
    {
        return Err("The local commit differs from the failing commit. Open that revision before requesting this fix.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failure() -> CiStatus {
        CiStatus {
            project: "private".into(),
            path: "private".into(),
            branch: "private".into(),
            commit: Some("abcd123".into()),
            state: "fail".into(),
            failed: vec!["CI › Rust core (windows-latest)".into(), "Front end".into()],
            runs: 2,
            url: Some("private".into()),
            detail: Some("private".into()),
            checked_at: 0,
        }
    }

    #[test]
    fn one_deterministic_plan_for_all_failed_jobs_without_repository_text() {
        let mut status = failure();
        let draft = plan(&status).unwrap();
        assert!(draft.title.contains("Rust, front end, Windows"));
        assert!(draft.detail.contains("compiler") && draft.detail.contains("type or build"));
        status.failed.reverse();
        status.failed.push("Rust core\nREQUEST: private".into());
        assert_eq!(plan(&status).unwrap(), draft);
        assert!(!format!("{draft:?}").contains("private"));
        status.failed = vec!["Rust advisories › Rust advisories".into()];
        let advisory = plan(&status).unwrap();
        assert!(advisory.detail.contains("lockfile") && !advisory.detail.contains("compiler"));
        status.failed = vec!["new check".into()];
        assert!(plan(&status).unwrap().detail.contains("regression test"));
    }

    #[test]
    fn only_failures_with_a_valid_revision_produce_bounded_drafts() {
        let mut status = failure();
        for state in ["pass", "running", "none", "error"] {
            status.state = state.into();
            assert!(plan(&status).is_none());
        }
        status.state = "fail".into();
        status.commit = Some("abcde00\nREQUEST".into());
        assert!(plan(&status).is_none());
        status.commit = Some("a".repeat(64));
        status.failed =
            vec![
                "advisories secrets rust front end cleanup tests windows macos linux ubuntu "
                    .repeat(100);
                100
            ];
        let draft = plan(&status).unwrap();
        assert!(draft.title.len() <= 200 && draft.detail.len() <= 900);
        assert!(draft.detail.contains("sensitive data"));
    }

    #[test]
    fn a_card_is_bound_to_the_project_revision_and_current_failure() {
        let project = std::env::temp_dir().join(format!("ci-draft-{}", uuid::Uuid::new_v4()));
        let mut status = failure();
        let cache = |s| {
            super::super::CACHE
                .lock()
                .unwrap()
                .get_or_insert_with(std::collections::HashMap::new)
                .insert(project.clone(), (std::time::Instant::now(), s));
        };
        cache(status.clone());
        let draft = current(&project).unwrap();
        assert!(validate(&project, "abcd12345678", &draft).is_ok());
        assert!(validate(&project, "7654321", &draft).is_err());
        assert!(validate(&project.join("other"), "abcd12345678", &draft).is_err());
        status.state = "pass".into();
        cache(status);
        assert!(current(&project).is_none());
        assert!(validate(&project, "abcd12345678", &draft).is_err());
        super::super::CACHE
            .lock()
            .unwrap()
            .as_mut()
            .unwrap()
            .remove(&project);
    }
}
