//! Auto-run and its optional Full capacity grant are saved per chat in this computer's data
//! folder. New chats start with both off. Command and request approval checks live in their
//! respective execution paths.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const FILE: &str = "auto-run.json";
static WRITE: Mutex<()> = Mutex::new(());

#[derive(Deserialize, Serialize)]
#[serde(untagged)]
enum Saved {
    Chats(BTreeSet<String>),
    WithProjects(BTreeMap<String, Option<ProjectGrant>>),
    // A preview build saved only folder paths. Preserve Auto-run and ask for fresh Full capacity approval.
    PathOnly(BTreeMap<String, Option<PathBuf>>),
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
pub(crate) struct ProjectGrant {
    pub(crate) folder: PathBuf,
    id: String,
    #[serde(default)]
    granted_at: Option<u64>,
}

impl Default for Saved {
    fn default() -> Self {
        Self::Chats(BTreeSet::new())
    }
}

impl Saved {
    fn load(dir: &Path) -> Self {
        std::fs::read(dir.join(FILE)).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
    }

    fn on(&self, conversation: &str) -> bool {
        match self {
            Self::Chats(chats) => chats.contains(conversation),
            Self::WithProjects(chats) => chats.contains_key(conversation),
            Self::PathOnly(chats) => chats.contains_key(conversation),
        }
    }

    fn projects(self) -> BTreeMap<String, Option<ProjectGrant>> {
        match self {
            Self::Chats(chats) => chats.into_iter().map(|id| (id, None)).collect(),
            Self::WithProjects(chats) => chats,
            Self::PathOnly(chats) => chats.into_keys().map(|id| (id, None)).collect(),
        }
    }

    fn project(&self, conversation: &str, workspace: &Path) -> Option<&ProjectGrant> {
        let Self::WithProjects(chats) = self else { return None };
        chats.get(conversation).and_then(Option::as_ref)
            .filter(|grant| workspace.is_dir() && workspace.canonicalize().is_ok_and(|path| path == grant.folder))
    }
}

/// Whether auto-run is on in `conversation`.
pub fn is_on(dir: impl AsRef<Path>, conversation: &str) -> bool {
    Saved::load(dir.as_ref()).on(conversation)
}

#[derive(Serialize)]
pub struct Status {
    pub on: bool,
    pub full_capacity: bool,
}

/// A grant is valid only on this host, for the project folder the person approved.
pub fn status(dir: &Path, conversation: &str, workspace: Option<&Path>) -> Status {
    let saved = Saved::load(dir);
    let full_capacity = workspace.is_some_and(|path| saved.project(conversation, path).is_some());
    Status { on: saved.on(conversation), full_capacity }
}

pub(crate) fn active_project(store: &crate::store::Store, conversation: &str, workspace: &Path) -> Option<ProjectGrant> {
    let selected = store.saved_workspace(conversation).ok().flatten()?;
    if Path::new(&selected) != workspace { return None }
    Saved::load(store.dir()).project(conversation, workspace).cloned()
}

impl ProjectGrant {
    pub(crate) fn covers_pending_box(&self, posted_at: u64) -> bool {
        self.granted_at.is_some_and(|granted_at| posted_at > granted_at)
    }

    /// A new approval for the same path cannot restart work admitted by a revoked approval.
    pub(crate) fn is_current(&self, store: &crate::store::Store, conversation: &str) -> bool {
        active_project(store, conversation, &self.folder).as_ref() == Some(self)
    }
}

pub(crate) struct TurnGrant {
    pub store: Arc<crate::store::Store>,
    pub conversation: String,
    pub project: ProjectGrant,
}

tokio::task_local! {
    static TURN_GRANT: TurnGrant;
}

pub(crate) async fn with_turn_grant<T>(grant: Option<TurnGrant>, turn: impl Future<Output = T>) -> T {
    match grant {
        Some(grant) => TURN_GRANT.scope(grant, turn).await,
        None => turn.await,
    }
}

pub(crate) fn uses_turn_grant(access: crate::config::Access) -> bool {
    access == crate::config::Access::Unrestricted && TURN_GRANT.try_with(|_| ()).is_ok()
}

/// Provider retries and follow-ups may start after the initial access decision and async setup.
pub(crate) fn check_cli_launch(access: crate::config::Access) -> Result<(), String> {
    if access != crate::config::Access::Unrestricted { return Ok(()); }
    TURN_GRANT.try_with(|grant| {
        if grant.project.is_current(&grant.store, &grant.conversation) {
            Ok(())
        } else {
            Err("Full capacity for this chat was revoked before the AI could start. Send your message again to use the current access settings.".into())
        }
    }).unwrap_or(Ok(()))
}

/// Turns auto-run on or off in `conversation` only. Returns whether it is now on.
pub fn set(dir: impl AsRef<Path>, conversation: &str, on: bool) -> Result<bool, String> {
    set_with_project(dir, conversation, on, None)
}

pub fn set_with_project(dir: impl AsRef<Path>, conversation: &str, on: bool, project: Option<PathBuf>) -> Result<bool, String> {
    let dir = dir.as_ref();
    let _guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let saved: Saved = crate::saved::read_to_change(&dir.join(FILE))?;
    let mut all = saved.projects();
    if on {
        let grant = project.map(|folder| ProjectGrant {
            folder,
            id: uuid::Uuid::new_v4().to_string(),
            granted_at: Some(crate::store::now_ms()),
        });
        all.insert(conversation.to_string(), grant);
    } else {
        all.remove(conversation);
    }
    write(dir, all)?;
    Ok(on)
}

pub fn clear_project(dir: &Path, conversation: &str) -> Result<(), String> {
    let _guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let saved: Saved = crate::saved::read_to_change(&dir.join(FILE))?;
    let Saved::WithProjects(mut all) = saved else { return Ok(()) };
    if let Some(project @ Some(_)) = all.get_mut(conversation) {
        *project = None;
        write(dir, all)?;
    }
    Ok(())
}

fn write(dir: &Path, all: BTreeMap<String, Option<ProjectGrant>>) -> Result<(), String> {
    let saved = if all.values().all(Option::is_none) {
        Saved::Chats(all.into_keys().collect())
    } else {
        Saved::WithProjects(all)
    };
    let data = serde_json::to_vec_pretty(&saved).map_err(|e| e.to_string())?;
    crate::store::write_atomic(&dir.join(FILE), &data).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn on_in_one_chat_only_off_in_new_chats_and_back_off() {
        let d = std::env::temp_dir().join(format!("auto-run-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        assert!(!is_on(&d, "a"), "off by default");
        assert!(set(&d, "a", true).unwrap());
        assert!(is_on(&d, "a"));
        assert!(!is_on(&d, "b"), "a new chat starts with it off");
        assert!(!set(&d, "a", false).unwrap());
        assert!(!is_on(&d, "a"), "turning it off sticks");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn project_grant_is_host_chat_and_folder_specific_and_can_be_revoked() {
        let dir = std::env::temp_dir().join(format!("auto-run-project-{}", uuid::Uuid::new_v4()));
        let project = dir.join("project");
        let other = dir.join("other");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(dir.join(FILE), r#"["legacy"]"#).unwrap();
        let grant = || set_with_project(&dir, "chat", true, Some(project.canonicalize().unwrap())).unwrap();

        assert!(!status(&dir, "legacy", Some(&project)).full_capacity);
        grant();
        assert!(is_on(&dir, "legacy"));
        assert!(status(&dir, "chat", Some(&project)).full_capacity);
        assert!(!status(&dir, "chat", None).full_capacity);
        assert!(!status(&dir, "chat", Some(&other)).full_capacity);
        assert!(!status(&dir, "legacy", Some(&project)).full_capacity);
        assert!(!status(&other, "chat", Some(&project)).full_capacity);

        clear_project(&dir, "chat").unwrap();
        assert!(is_on(&dir, "chat"));
        assert!(!status(&dir, "chat", Some(&project)).full_capacity);
        grant();
        set(&dir, "chat", false).unwrap();
        set(&dir, "chat", true).unwrap();
        assert!(!status(&dir, "chat", Some(&project)).full_capacity);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn path_only_approval_preserves_auto_run_and_requires_a_new_project_grant() {
        let dir = std::env::temp_dir().join(format!("auto-run-preview-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let project = dir.canonicalize().unwrap();
        let preview = serde_json::json!({ "chat": &project, "other": null });
        std::fs::write(dir.join(FILE), preview.to_string()).unwrap();

        let status_before = status(&dir, "chat", Some(&project));
        assert!(status_before.on);
        assert!(!status_before.full_capacity);
        set_with_project(&dir, "chat", true, Some(project.clone())).unwrap();
        assert!(status(&dir, "chat", Some(&project)).full_capacity);
        assert!(is_on(&dir, "other"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn changing_workspace_drops_the_grant_even_if_the_original_folder_is_selected_again() {
        let dir = std::env::temp_dir().join(format!("auto-run-workspace-{}", uuid::Uuid::new_v4()));
        let project = dir.join("project");
        let other = dir.join("other");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let store = crate::store::Store::new(dir.clone()).unwrap();
        let chat = store.create("Project").unwrap().id;

        store.set_workspace(&chat, project.to_str()).unwrap();
        let selected = project.canonicalize().unwrap();
        set_with_project(&dir, &chat, true, Some(project.canonicalize().unwrap())).unwrap();
        let grant = active_project(&store, &chat, &selected).unwrap();
        store.set_workspace(&chat, project.to_str()).unwrap();
        assert!(grant.is_current(&store, &chat));
        store.set_workspace(&chat, other.to_str()).unwrap();
        assert!(!grant.is_current(&store, &chat));
        store.set_workspace(&chat, project.to_str()).unwrap();
        assert!(is_on(&dir, &chat));
        assert!(active_project(&store, &chat, &selected).is_none());
        set_with_project(&dir, &chat, true, Some(project.canonicalize().unwrap())).unwrap();
        let renewed = active_project(&store, &chat, &selected).unwrap();
        assert!(!grant.is_current(&store, &chat));
        set(&dir, &chat, false).unwrap();
        assert!(!renewed.is_current(&store, &chat));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn linked_catch_up_only_covers_boxes_posted_under_the_current_grant() {
        let dir = std::env::temp_dir().join(format!("auto-run-catch-up-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let project = dir.canonicalize().unwrap();
        set_with_project(&dir, "chat", true, Some(project.clone())).unwrap();
        let saved = Saved::load(&dir);
        let grant = saved.project("chat", &project).unwrap();
        let start = grant.granted_at.unwrap();
        assert!(!grant.covers_pending_box(start));
        assert!(grant.covers_pending_box(start + 1));

        let legacy = ProjectGrant { granted_at: None, ..grant.clone() };
        assert!(!legacy.covers_pending_box(start + 1));
        let replacement = ProjectGrant { granted_at: Some(start + 2), ..grant.clone() };
        assert!(!replacement.covers_pending_box(start + 1));
        let _ = std::fs::remove_dir_all(dir);
    }
}
