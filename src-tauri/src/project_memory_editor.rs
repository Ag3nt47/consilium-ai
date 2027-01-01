//! Human edits of the four existing project notes. No arbitrary file path or
//! authority root from the window, and no file or folder creation on preview.
use super::{canonical_root, lock_edits, memory_note, revision, write_if_revision, NOTE_LIMIT};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
pub struct Request {
    conversation: String,
    workspace: String,
    name: String,
    edit: Option<Edit>,
}

#[derive(Deserialize)]
struct Edit {
    root: String,
    base: String,
    content: String,
}

#[derive(Serialize)]
pub struct Note {
    root: String,
    revision: String,
    content: String,
}

const CHANGED: &str =
    "The file changed. Compare your draft with the latest version before editing again.";

fn open_or_save(
    profile: &Path,
    request: Request,
    selected: impl FnOnce(&str) -> Result<PathBuf, String>,
) -> Result<Note, String> {
    let Request {
        conversation,
        workspace,
        name,
        edit,
    } = request;
    if !crate::memory_bank::is_note(&name) {
        return Err("Choose one of the four project notes.".into());
    }
    let _lease = lock_edits(profile)?;
    let path = selected(&conversation)?;
    if path != Path::new(&workspace) {
        return Err("The conversation's project changed. Reopen project memory.".into());
    }
    let folder = canonical_root(&path)?;
    let root = folder
        .to_str()
        .ok_or("This project path cannot be shown.")?
        .to_owned();
    let mut content = memory_note(&folder, &name)
        .filter(|text| !text.contains('\0'))
        .ok_or("Could not open this note. Choose an existing UTF-8 file up to 512 KiB directly in memory/. Links are unavailable.")?;
    if let Some(edit) = edit {
        if edit.root != root {
            return Err("The project folder changed. Reopen project memory.".into());
        }
        if edit.content.len() as u64 > NOTE_LIMIT || edit.content.contains('\0') {
            return Err("Use plain text up to 512 KiB.".into());
        }
        let file = folder.join(crate::memory_bank::DIR).join(&name);
        if edit.base != revision(content.as_bytes())
            || !write_if_revision(&file, edit.content.as_bytes(), &edit.base)?
        {
            return Err(CHANGED.into());
        }
        content = edit.content;
    }
    Ok(Note {
        root,
        revision: revision(content.as_bytes()),
        content,
    })
}

#[tauri::command]
pub async fn project_memory_note(
    window: tauri::Webview,
    state: tauri::State<'_, crate::AppState>,
    request: Request,
) -> Result<Note, String> {
    if window.label() != "main" {
        return Err("Only the main window can edit project memory.".into());
    }
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        open_or_save(&engine.data, request, |conversation| {
            if crate::peer_sync::is_mirror(conversation)
                || crate::night_shift::is_job(&engine.data, conversation)
            {
                return Err("Choose a local conversation with a project folder.".into());
            }
            let assigned = match engine.store.saved_workspace(conversation)? {
                Some(folder) => Some(folder),
                None => engine.config.saved_default_workspace()?,
            };
            assigned
                .map(PathBuf::from)
                .ok_or_else(|| "Choose a project folder for this conversation first.".into())
        })
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::temp;
    use std::fs;

    fn request(folder: &Path, name: &str, previous: Option<&Note>) -> Request {
        Request {
            conversation: "chat".into(),
            workspace: folder.to_str().unwrap().into(),
            name: name.into(),
            edit: previous.map(|note| Edit {
                root: note.root.clone(),
                base: note.revision.clone(),
                content: "New draft".into(),
            }),
        }
    }

    #[test]
    fn four_notes_can_be_changed_and_stale_drafts_never_replace_new_work() {
        let data = temp("profile");
        let folder = temp("project");
        let dir = folder.0.join("memory");
        let selected = |_: &str| Ok(folder.0.clone());
        let run = |request| open_or_save(&data.0, request, selected);
        assert!(run(request(&folder.0, "projectbrief.md", None)).is_err());
        assert!(!dir.exists());
        fs::create_dir(&dir).unwrap();
        for name in [
            "projectbrief.md",
            "activeContext.md",
            "techContext.md",
            "decisionLog.md",
        ] {
            let file = dir.join(name);
            fs::write(&file, "Old").unwrap();
            let note = run(request(&folder.0, name, None)).unwrap();
            assert_eq!(note.content, "Old");
            let next = run(request(&folder.0, name, Some(&note))).unwrap();
            assert_eq!(fs::read_to_string(&file).unwrap(), "New draft");
            assert_ne!(next.revision, note.revision);
            fs::write(&file, "AI update").unwrap();
            assert!(
                matches!(run(request(&folder.0, name, Some(&next))), Err(message) if message == CHANGED)
            );
            assert_eq!(fs::read_to_string(&file).unwrap(), "AI update");
        }
    }

    #[test]
    fn changed_projects_unrelated_paths_and_oversize_notes_are_refused() {
        let data = temp("profile");
        let folder = temp("project");
        let dir = folder.0.join("memory");
        fs::create_dir(&dir).unwrap();
        let name = "techContext.md";
        let file = dir.join(name);
        fs::write(&file, "Old").unwrap();
        let run = |request| open_or_save(&data.0, request, |_| Ok(folder.0.clone()));
        for other in ["../memory/techContext.md", "other.md", ""] {
            assert!(run(request(&folder.0, other, None)).is_err());
        }
        let mut note = run(request(&folder.0, name, None)).unwrap();
        assert!(
            open_or_save(&data.0, request(&folder.0, name, Some(&note)), |_| Ok(
                dir.clone()
            ))
            .is_err()
        );
        let mut oversized = request(&folder.0, name, Some(&note));
        oversized.edit.as_mut().unwrap().content = "x".repeat(NOTE_LIMIT as usize + 1);
        assert!(run(oversized).is_err());
        note.root.push('x');
        assert!(run(request(&folder.0, name, Some(&note))).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "Old");
        fs::write(&file, vec![b'x'; NOTE_LIMIT as usize + 1]).unwrap();
        assert!(run(request(&folder.0, name, None)).is_err());
        fs::write(&file, [0xff]).unwrap();
        assert!(run(request(&folder.0, name, None)).is_err());
    }
}
