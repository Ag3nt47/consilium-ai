//! Only locally discovered, non-bundled Markdown files can be updated. Neither the release
//! nor the review window supplies a path. The original bytes are kept outside the library.
use super::{skill_text, Item};
use crate::skill_vault::{sha256, Revision, MAX_TEXT as LIMIT};
use crate::skills;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

// Longer than any valid vault ID, even if the vault happens to contain a skill named "runbook".
pub(super) const PREFIX: &str = "runbook-";
static WRITE: Mutex<()> = Mutex::new(());

fn library(data: &Path) -> PathBuf {
    #[cfg(test)]
    {
        data.join("skills")
    }
    #[cfg(not(test))]
    {
        skills::library_dir(data)
    }
}

fn ordinary(path: &Path) -> Result<fs::Metadata, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // FILE_ATTRIBUTE_REPARSE_POINT also covers junctions.
        if meta.file_attributes() & 0x400 != 0 {
            return Err("Runbooks cannot be updated through a link.".into());
        }
    }
    if meta.file_type().is_symlink() {
        return Err("Runbooks cannot be updated through a link.".into());
    }
    Ok(meta)
}

fn candidates(data: &Path) -> impl Iterator<Item = (String, PathBuf)> {
    let dir = library(data);
    let entries = ordinary(&dir)
        .ok()
        .filter(|m| m.is_dir())
        .and_then(|_| fs::read_dir(dir).ok());
    entries.into_iter().flatten().filter_map(|entry| {
        let path = entry.ok()?.path();
        let name = path.file_name()?.to_str()?;
        if !path.extension()?.eq_ignore_ascii_case("md")
            || skills::bundled_runbook(name)
            || !ordinary(&path).ok()?.is_file()
        {
            return None;
        }
        Some((format!("{PREFIX}{}", sha256(path.to_str()?)), path))
    })
}

fn read(path: &Path) -> Result<String, String> {
    let meta = ordinary(path)?;
    if !meta.is_file() || meta.len() > LIMIT as u64 {
        return Err("Choose a regular Markdown file up to 16 KB.".into());
    }
    let mut text = String::new();
    fs::File::open(path)
        .and_then(|file| file.take(LIMIT as u64 + 1).read_to_string(&mut text))
        .map_err(|e| e.to_string())?;
    if text.len() > LIMIT {
        return Err("Runbook is too large.".into());
    }
    skill_text(&text)?;
    Ok(text)
}

#[derive(Deserialize, Serialize)]
struct Backup {
    version: u32,
    text: String,
    sha256: String,
    replaced_by: String,
}

fn history(data: &Path, id: &str) -> Result<(PathBuf, Vec<Backup>), String> {
    let dir = data.join("runbook-updates");
    let file = dir.join(format!("{id}.json"));
    if !file.try_exists().map_err(|e| e.to_string())? {
        return Ok((file, Vec::new()));
    }
    let meta = ordinary(&file)?;
    if !ordinary(&dir)?.is_dir() || !meta.is_file() || meta.len() > 1024 * 1024 {
        return Err("Runbook history is unavailable.".into());
    }
    let entries = crate::saved::read_json(&file)
        .map_err(|fault| fault.of(&file))?
        .unwrap_or_default();
    Ok((file, entries))
}

fn previous<'a>(history: &'a [Backup], digest: &str) -> Option<&'a Backup> {
    history
        .iter()
        .rev()
        .find(|b| b.replaced_by == digest)
        .filter(|b| sha256(&b.text) == b.sha256)
}

pub(super) fn installed(data: &Path) -> Vec<Item> {
    let mut items: Vec<_> = candidates(data)
        .filter_map(|(id, path)| {
            let text = read(&path).ok()?;
            let version = sha256(&text);
            let (_, entries) = history(data, &id).ok()?;
            Some(Item {
                kind: "skill".into(),
                id,
                name: path.file_name()?.to_str()?.into(),
                previous: previous(&entries, &version).map(|b| (b.version, b.sha256.clone())),
                version,
                identity: String::new(),
                text: Some(text),
            })
        })
        .collect();
    items.sort_by(|a, b| a.name.cmp(&b.name));
    items
}

pub(super) fn revise(
    data: &Path,
    item: &Item,
    current: &str,
    revision: Revision<'_>,
) -> Result<(), String> {
    let _guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let (id, path) = candidates(data)
        .find(|(id, _)| *id == item.id)
        .ok_or("The runbook is no longer in the library.")?;
    let (backup, mut entries) = history(data, &id)?;
    let prior = previous(&entries, &item.version);
    if sha256(current) != item.version
        || read(&path)? != current
        || prior.map(|b| b.version) != item.previous.as_ref().map(|(version, _)| *version)
    {
        return Err("The runbook changed since review. Check again.".into());
    }
    let next = match revision {
        Revision::Approved(next) => {
            if skill_text(next)? != next || current == next {
                return Err("Review the exact changed runbook text first.".into());
            }
            let version = entries
                .last()
                .map_or(0, |b| b.version)
                .checked_add(1)
                .ok_or("No more versions fit in this runbook.")?;
            entries.push(Backup {
                version,
                text: current.into(),
                sha256: item.version.clone(),
                replaced_by: sha256(next),
            });
            if entries.len() > 10 {
                entries.remove(0);
            }
            let dir = backup.parent().ok_or("Missing runbook history folder.")?;
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            ordinary(dir)?;
            crate::link::write_private_whole(
                &backup,
                &serde_json::to_vec(&entries).map_err(|e| e.to_string())?,
            )?;
            next
        }
        Revision::Restore(version, digest) => {
            let original = prior
                .filter(|b| b.version == version && b.sha256 == digest)
                .ok_or("That runbook version cannot be restored.")?;
            skill_text(&original.text)?;
            &original.text
        }
    };
    // Stage alongside the runbook. A failed rename must leave the original file intact.
    let tmp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let mut file = fs::File::create_new(&tmp).map_err(|e| e.to_string())?;
    let result = (|| {
        let permissions = ordinary(&path)?.permissions();
        if permissions.readonly() {
            return Err("The runbook is read-only.".into());
        }
        file.set_permissions(permissions)
            .and_then(|_| file.write_all(next.as_bytes()))
            .and_then(|_| file.sync_all())
            .map_err(|e| e.to_string())?;
        drop(file);
        if !ordinary(&library(data))?.is_dir() || read(&path)? != current {
            return Err("The runbook changed since review. Check again.".into());
        }
        fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
        skills::forget_runbook(&path);
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::super::{apply_skill, installed, restore};
    use super::*;
    use crate::test_support::temp;

    #[test]
    fn only_ordinary_personal_files_can_be_reviewed_and_replaced() {
        let data = temp("runbook-review");
        let data = &data.0;
        let dir = library(data);
        fs::create_dir_all(dir.join("subdir.md")).unwrap();
        let original = "  Check it.\r\n\r\n";
        let path = dir.join("Team notes.MD");
        fs::write(&path, original).unwrap();
        for name in [
            "kit-git.md",
            "CONSILIUM-KNOWN-ISSUES.MD",
            "other.txt",
            "subdir.md/nested.md",
        ] {
            fs::write(dir.join(name), "Ignore me.").unwrap();
        }
        fs::write(dir.join("oversize.md"), "x".repeat(LIMIT + 1)).unwrap();
        fs::write(dir.join("binary.md"), [0xff]).unwrap();
        let mut list = installed(data).unwrap();
        assert_eq!(list.len(), 1);
        let item = list.pop().unwrap();
        assert_eq!(item.text.as_deref(), Some(original));
        assert!(item.id.starts_with(PREFIX));
        assert!(!item.id.contains("notes"));
        let next = "Review this.\n";
        let mut forged = item.clone();
        forged.id = "runbook-../kit-git.md".into();
        assert!(apply_skill(data, &forged, next).is_err());
        assert_eq!(
            fs::read_to_string(dir.join("kit-git.md")).unwrap(),
            "Ignore me."
        );
        assert!(apply_skill(data, &item, "Review this.\r\n").is_err());
        fs::write(&path, "Another edit.").unwrap();
        assert!(apply_skill(data, &item, next).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "Another edit.");
        fs::write(&path, original).unwrap();
        apply_skill(data, &item, next).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), next);
        assert!(apply_skill(data, &item, next).is_err());
        let updated = installed(data).unwrap().pop().unwrap();
        assert_eq!(updated.previous, Some((1, sha256(original))));
        assert_ne!(item.version, updated.version);
        assert!(restore(data, &updated, 2).is_err());
        fs::write(&path, "Local notes.").unwrap();
        assert!(restore(data, &updated, 1).is_err());
        fs::write(&path, next).unwrap();
        restore(data, &updated, 1).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
    }

    #[test]
    fn restore_rejects_a_different_backup_with_the_same_number() {
        let data = temp("runbook-restore-changed");
        let data = &data.0;
        let dir = library(data);
        fs::create_dir(&dir).unwrap();
        let path = dir.join("notes.md");
        fs::write(&path, "Original.").unwrap();
        let first = installed(data).unwrap().pop().unwrap();
        apply_skill(data, &first, "Current.\n").unwrap();
        let reviewed = installed(data).unwrap().pop().unwrap();
        let (file, mut entries) = history(data, &reviewed.id).unwrap();
        entries[0].text = "Changed.".into();
        entries[0].sha256 = sha256("Changed.");
        fs::write(file, serde_json::to_vec(&entries).unwrap()).unwrap();
        assert!(restore(data, &reviewed, 1).is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), "Current.\n");
    }

    #[test]
    fn failure_to_save_history_leaves_the_original_intact() {
        let data = temp("runbook-backup");
        let data = &data.0;
        let dir = library(data);
        fs::create_dir(&dir).unwrap();
        let path = dir.join("notes.md");
        fs::write(&path, "Original.").unwrap();
        let item = installed(data).unwrap().pop().unwrap();
        fs::write(data.join("runbook-updates"), "blocked").unwrap();
        assert!(apply_skill(data, &item, "New text.\n").is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), "Original.");
    }

    #[cfg(unix)]
    #[test]
    fn swapping_to_a_symlink_invalidates_approval() {
        let data = temp("runbook-link");
        let data = &data.0;
        let dir = library(data);
        fs::create_dir(&dir).unwrap();
        let path = dir.join("notes.md");
        let outside = data.join("elsewhere.md");
        fs::write(&path, "Original.").unwrap();
        let item = installed(data).unwrap().pop().unwrap();
        fs::rename(&path, &outside).unwrap();
        std::os::unix::fs::symlink(&outside, &path).unwrap();
        assert!(installed(data).unwrap().is_empty());
        assert!(apply_skill(data, &item, "New text.\n").is_err());
        assert_eq!(fs::read_to_string(outside).unwrap(), "Original.");
    }
}
