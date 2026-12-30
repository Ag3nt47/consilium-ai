//! Local update targets. Never let a release choose a destination, a signer or a skill ID.
use crate::{features, module_packages, skill_vault};
use std::path::{Path, PathBuf};

mod runbooks;

#[derive(Clone, Debug)]
pub(super) struct Item {
    pub kind: String,
    pub id: String,
    pub name: String,
    pub version: String,
    pub identity: String,
    pub text: Option<String>,
    pub previous: Option<(u32, String)>,
    // From the engine's inventory only. A review never supplies a directory.
    runbook_library: Option<PathBuf>,
}

impl Item {
    pub(super) fn update_id(&self) -> String {
        // The row ID also binds link forms, skip choices and restore approvals.
        // Modules, runbooks and vault entries predating instance IDs keep their keys.
        if self.kind == "skill" && !self.identity.is_empty() {
            format!("skill:{}:{}", self.id, self.identity)
        } else {
            format!("{}:{}", self.kind, self.id)
        }
    }
}

pub(super) fn modules(data: &Path) -> Result<Vec<Item>, String> {
    Ok(module_packages::signed_modules(&data.join("modules"))?
        .into_iter()
        .map(|(module, identity)| Item {
            kind: "module".into(),
            id: module.id,
            name: module.name,
            version: module.version,
            identity,
            text: None,
            previous: None,
            runbook_library: None,
        })
        .collect())
}

pub(super) fn skills(data: &Path, library: &Path) -> Vec<Item> {
    let mut items = Vec::new();
    if features::is_on(data, skill_vault::SWITCH) {
        for skill in skill_vault::list(data) {
            if skill.retired || !skill_vault::valid_id(&skill.id) {
                continue;
            }
            // A missing or edited text can't serve as the basis of an approval.
            let Ok(text) = skill_vault::text_of(data, &skill) else {
                continue;
            };
            items.push(Item {
                kind: "skill".into(),
                previous: skill.previous().map(|v| (v.version, v.sha256.clone())),
                id: skill.id,
                name: skill.title,
                version: skill.version.to_string(),
                identity: skill.instance,
                text: Some(text),
                runbook_library: None,
            });
        }
    }
    items.extend(runbooks::installed(data, library));
    items
}

pub(super) fn apply_module(
    data: &Path,
    item: &Item,
    package: &Path,
    expected_version: &str,
) -> Result<(), String> {
    if item.kind != "module" {
        return Err("Choose an installed module.".into());
    }
    module_packages::install_update(
        &data.join("modules"),
        package,
        &item.id,
        &item.version,
        &item.identity,
        expected_version,
    )
}

pub(super) fn skill_text(text: &str) -> Result<String, String> {
    skill_vault::checked_text(text)
}

fn revise(data: &Path, item: &Item, revision: skill_vault::Revision<'_>) -> Result<(), String> {
    let current = item
        .text
        .as_deref()
        .filter(|_| item.kind == "skill")
        .ok_or("Choose a skill.")?;
    if let Some(library) = item.runbook_library.as_ref() {
        return runbooks::revise(data, library, item, current, revision);
    }
    skill_vault::revise(
        data,
        &item.id,
        &item.identity,
        &item.version,
        current,
        revision,
    )
}

pub(super) fn apply_skill(data: &Path, item: &Item, text: &str) -> Result<(), String> {
    revise(data, item, skill_vault::Revision::Approved(text))
}

pub(super) fn restore(data: &Path, item: &Item, version: u32) -> Result<(), String> {
    let (_, digest) = item
        .previous
        .as_ref()
        .filter(|(number, _)| *number == version)
        .ok_or(super::STALE)?;
    revise(data, item, skill_vault::Revision::Restore(version, digest))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::temp;

    fn seed(data: &Path) {
        skill_vault::save_wrapper(
            data,
            skill_vault::Draft {
                id: "run-tests".into(),
                title: "Run tests".into(),
                keywords: vec!["test".into()],
                licence: "MIT".into(),
                text: "Run locally.".into(),
                ..Default::default()
            },
        )
        .unwrap();
    }

    fn current(data: &Path) -> Item {
        skills(data, &data.join("skills")).pop().unwrap()
    }

    #[test]
    fn only_the_linked_vault_instance_can_find_its_source() {
        use super::super::inventory::{Link, Settings};
        let original = temp("linked-skill");
        let replacement = temp("replacement-skill");
        for data in [&original.0, &replacement.0] {
            seed(data);
            features::set(data, skill_vault::SWITCH, true).unwrap();
        }
        let item = current(&original.0);
        let mut settings = Settings::default();
        settings.links.insert(item.update_id(), Link::default());
        apply_skill(&original.0, &item, "New instructions.\n").unwrap();
        assert!(settings
            .links
            .contains_key(&current(&original.0).update_id()));
        let mut other = current(&replacement.0);
        assert_eq!(other.id, item.id);
        assert_eq!(other.text, item.text);
        assert!(!settings.links.contains_key(&other.update_id()));
        other.identity.clear();
        assert_eq!(other.update_id(), "skill:run-tests");
    }

    #[test]
    fn approval_and_restore_require_the_reviewed_skill_and_the_vault_switch() {
        let data = temp("github-skill");
        let data = &data.0;
        seed(data);
        assert!(skills(data, &data.join("skills")).is_empty());
        features::set(data, skill_vault::SWITCH, true).unwrap();
        let first = current(data);
        let next = skill_text("Run just this test.\r\n").unwrap();
        assert_eq!(next, "Run just this test.\n");
        assert!(skill_text("").is_err());
        assert!(skill_text(&"x".repeat(16 * 1024)).is_err());
        let synthetic = format!("Use sk-{}", "a1B2c3D4".repeat(5));
        assert!(skill_text(&synthetic).is_err());
        assert!(apply_skill(data, &first, "Run just this test.").is_err());
        assert!(apply_skill(data, &first, first.text.as_deref().unwrap()).is_err());
        let mut stale = first.clone();
        stale.text = Some("Another skill.\n".into());
        assert!(apply_skill(data, &stale, &next).is_err());
        assert_eq!(current(data).version, "1");
        apply_skill(data, &first, &next).unwrap();
        assert!(apply_skill(data, &first, "Stale edit.\n").is_err());
        let second = current(data);
        assert_eq!(
            second.previous,
            Some((1, skill_vault::sha256("Run locally.\n")))
        );
        assert_eq!(second.text.as_ref(), Some(&next));
        assert_eq!(second.name, first.name);
        assert!(restore(data, &second, 2).is_err());
        features::set(data, skill_vault::SWITCH, false).unwrap();
        assert!(restore(data, &second, 1).is_err());
        assert!(apply_skill(data, &second, "Off.\n").is_err());
        features::set(data, skill_vault::SWITCH, true).unwrap();
        restore(data, &second, 1).unwrap();
        assert_eq!(current(data).text, first.text);
        let saved = &skill_vault::list(data)[0];
        assert_eq!(saved.summary, "Run locally.");
        assert_eq!(saved.licence, "MIT");
        assert_eq!(saved.versions.len(), 2);
        skill_vault::retire_wrapper(data, &first.id).unwrap();
        assert!(skills(data, &data.join("skills")).is_empty());
        assert!(apply_skill(data, &first, &next).is_err());
    }

    #[test]
    fn restore_requires_both_reviewed_texts_even_when_version_numbers_match() {
        use super::super::{inventory::Link, review_key, Entry, Local, Row};
        let data = temp("github-restore-token");
        let data = &data.0;
        seed(data);
        features::set(data, skill_vault::SWITCH, true).unwrap();
        apply_skill(data, &current(data), "Current.\n").unwrap();
        let item = current(data);
        let row = |item: Item| {
            Entry::new(
                Row {
                    id: item.id.clone(),
                    installed: item.version.clone(),
                    ..Default::default()
                },
                Local::Content(item),
                Some(Link::default()),
            )
            .row
        };
        let shown = row(item.clone());
        assert!(shown.can_restore(&row(item.clone()), 1));
        let mut active = item.clone();
        active.text = Some("Other active text.\n".into());
        let mut saved = item;
        saved.previous = Some((1, skill_vault::sha256("Other saved text.\n")));
        for fresh in [row(active), row(saved)] {
            assert!(!shown.can_restore(&fresh, 1));
            assert_ne!(shown.token, fresh.token);
            assert_ne!(review_key(&shown, "skill"), review_key(&fresh, "skill"));
        }
    }

    #[test]
    fn history_keeps_the_actual_previous_text_even_after_a_restore_and_pruning() {
        let data = temp("github-skill-history");
        let data = &data.0;
        seed(data);
        features::set(data, skill_vault::SWITCH, true).unwrap();
        for n in 2..=10 {
            apply_skill(data, &current(data), &format!("Run test {n}.\n")).unwrap();
        }
        for n in (1..10).rev() {
            restore(data, &current(data), n).unwrap();
        }
        apply_skill(data, &current(data), "New revision.\n").unwrap();
        let latest = current(data);
        assert_eq!(latest.version, "11");
        assert_eq!(
            latest.previous,
            Some((1, skill_vault::sha256("Run locally.\n")))
        );
        let path = data.join("skill-vault/texts/run-tests.1.md");
        std::fs::write(&path, "Edited elsewhere.").unwrap();
        assert!(restore(data, &latest, 1).is_err());
        assert_eq!(current(data).version, "11");
        std::fs::write(path, "Run locally.\n").unwrap();
        restore(data, &latest, 1).unwrap();
        assert_eq!(current(data).text.as_deref(), Some("Run locally.\n"));
    }
}
