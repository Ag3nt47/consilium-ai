//! Per-model preferences are suggestions, never access grants. All prompt text
//! comes from the bundled catalogue, even if the saved profile has been edited.
use super::Profile;
use serde::Deserialize;
use std::sync::LazyLock;

const LIMIT: usize = 2;

#[derive(Deserialize)]
struct Choice {
    id: String,
    hint: String,
}

static CHOICES: LazyLock<Vec<Choice>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("ai_onboarding_choices.json"))
        .expect("bundled onboarding choices")
});

fn available(choice: &Choice) -> bool {
    if choice.id.ends_with(".md") {
        crate::skills::bundled_runbook(&choice.id)
    } else {
        crate::skills::TOOLS
            .iter()
            .any(|tool| tool.name == choice.id && tool.read_only && !tool.polls)
    }
}

pub(super) fn set(
    profile: &mut Profile,
    at: u64,
    model: &str,
    id: &str,
    on: bool,
) -> Result<(), &'static str> {
    if profile.stopped.is_some() || profile.at != at || profile.model != model {
        return Err(
            "The checked model changed or its check did not finish. Review the current results.",
        );
    }
    if !CHOICES
        .iter()
        .any(|choice| choice.id == id && available(choice))
    {
        return Err("Choose a bundled skill or read-only helper from the list.");
    }
    if !on {
        profile.preferred.retain(|item| item != id);
    } else if !profile.preferred.iter().any(|item| item == id) {
        if profile.preferred.len() >= LIMIT {
            return Err("Choose up to two. Clear one before adding another.");
        }
        profile.preferred.push(id.to_owned());
    }
    Ok(())
}

pub(super) fn prompt(profile: &Profile, tools: bool) -> String {
    if profile.stopped.is_some() || profile.preferred.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    for choice in CHOICES
        .iter()
        .filter(|choice| profile.preferred.contains(&choice.id) && available(choice))
        .filter(|choice| tools || choice.id.ends_with(".md"))
        .take(LIMIT)
    {
        if out.is_empty() {
            out.push_str("\n\nPREFER WHEN RELEVANT (usual access and approvals apply)");
        }
        out.push_str(&format!("\n- {}: {}", choice.id, choice.hint));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_two_bundled_choices_for_the_checked_model() {
        assert!(CHOICES.iter().all(available));
        let mut p = Profile {
            at: 4,
            model: "one".into(),
            ..Profile::default()
        };
        assert!(prompt(&p, true).is_empty());
        for id in [
            "edit-file",
            "ci-status",
            "sandbox-run",
            "user.md",
            "../kit-debug.md",
        ] {
            assert!(set(&mut p, 4, "one", id, true).is_err());
        }
        assert!(set(&mut p, 3, "one", "repo-status", true).is_err());
        assert!(set(&mut p, 4, "two", "repo-status", true).is_err());
        for id in ["repo-status", "repo-status", "kit-debug.md"] {
            set(&mut p, 4, "one", id, true).unwrap();
        }
        assert!(set(&mut p, 4, "one", "project-check", true).is_err());
        assert!(prompt(&p, true).contains("repo-status"));
        assert!(!prompt(&p, false).contains("repo-status"));
        assert!(prompt(&p, false).contains("Reproduce the fault"));
        set(&mut p, 4, "one", "kit-debug.md", false).unwrap();
        assert!(prompt(&p, false).is_empty());
        p.preferred.push("arbitrary instructions".into());
        assert!(!prompt(&p, true).contains("arbitrary"));
        p.stopped = Some("offline".into());
        assert!(set(&mut p, 4, "one", "project-check", true).is_err());
        assert!(prompt(&p, true).is_empty());
    }
}
