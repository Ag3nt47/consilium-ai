//! Machine-local fallback for a live conversation with no selected project. The caller
//! checks the council default. Only `work` is exposed to agents, never the control files.

use crate::store::{self, ConversationMeta};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Component, Path, PathBuf};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Owner {
    version: u8,
    conversation: String,
}

pub(crate) fn ensure(conversations: &Path, id: &str) -> Result<PathBuf, String> {
    // Two council members may make their first request for the same chat together.
    static INIT: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = INIT.lock().unwrap_or_else(|err| err.into_inner());
    resolve(conversations, id, true).map_err(|err| format!("Chat workspace unavailable: {err}"))
}

/// Read-only authorization check. Never create or revive a workspace during a preview.
pub(crate) fn existing(conversations: &Path, id: &str) -> Option<PathBuf> {
    resolve(conversations, id, false).ok()
}

fn invalid() -> io::Error {
    io::Error::new(ErrorKind::InvalidData, "unsafe or unrecognized chat workspace")
}

fn redirected(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Includes junctions and volume mount points.
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        metadata.is_symlink()
    }
}

// Device numbers alone cannot distinguish a bind mount on the same Linux filesystem.
#[cfg(target_os = "linux")]
fn mount_id(path: &Path) -> io::Result<u64> {
    use std::os::fd::AsRawFd;
    let handle = File::open(path)?;
    let info = fs::read_to_string(format!("/proc/self/fdinfo/{}", handle.as_raw_fd()))?;
    info.lines()
        .find_map(|line| line.strip_prefix("mnt_id:")?.trim().parse().ok())
        .ok_or_else(invalid)
}

/// Each child is joined to an already checked, canonical parent using a fixed name or UUID.
pub(crate) fn plain(path: &Path, directory: bool) -> io::Result<()> {
    let metadata = path.symlink_metadata()?;
    let right_kind = if directory {
        metadata.is_dir()
    } else {
        metadata.is_file()
    };
    if !right_kind || redirected(&metadata) || path.canonicalize()? != path {
        return Err(invalid());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let parent = path.parent().ok_or_else(invalid)?;
        if metadata.dev() != parent.metadata()?.dev() || (!directory && metadata.nlink() != 1) {
            return Err(invalid());
        }
        #[cfg(target_os = "linux")]
        if mount_id(path)? != mount_id(parent)? {
            return Err(invalid());
        }
    }
    #[cfg(windows)]
    if !directory {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION};
        let file = File::open(path)?;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: the handle is open for the duration of the call and info is correctly sized.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
            return Err(io::Error::last_os_error());
        }
        if info.nNumberOfLinks != 1 {
            return Err(invalid());
        }
    }
    Ok(())
}

/// Only the process that actually creates a directory can mark it as ours.
fn directory(path: &Path, create: bool) -> io::Result<bool> {
    let made = if create {
        match fs::create_dir(path) {
            Ok(()) => true,
            Err(err) if err.kind() == ErrorKind::AlreadyExists => false,
            Err(err) => return Err(err),
        }
    } else {
        false
    };
    plain(path, true)?;
    Ok(made)
}

fn check_idle(slot: &Path) -> io::Result<()> {
    match slot.join("cleaning").symlink_metadata() {
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
        Ok(_) => Err(io::Error::other("chat workspace cleanup is in progress")),
    }
}

fn refresh(slot: &Path, stamp: &Path) -> io::Result<()> {
    // Rename only. A failed replacement must never fall back to truncating an existing target.
    let tmp = slot.join(format!(".last-used-{}.tmp", uuid::Uuid::new_v4()));
    let mut file = File::create_new(&tmp)?;
    let result = (|| {
        write!(file, "{}", store::now_ms())?;
        file.sync_all()?;
        drop(file);
        store::rename_into_place(&tmp, stamp)
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

fn resolve(conversations: &Path, id: &str, create: bool) -> io::Result<PathBuf> {
    if !store::valid_id(id)
        || id.bytes().any(|byte| byte.is_ascii_uppercase())
        || !conversations.is_absolute()
        || conversations.file_name() != Some("conversations".as_ref())
        || conversations
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
    {
        return Err(invalid());
    }
    let data = conversations
        .parent()
        .filter(|p| p.file_name().is_some())
        .ok_or_else(invalid)?;
    if redirected(&data.symlink_metadata()?) {
        return Err(invalid());
    }
    let data = data.canonicalize()?;
    let conversations = data.join("conversations");
    plain(&conversations, true)?;
    plain(&conversations.join(format!("{id}.jsonl")), false)?;
    let meta = conversations.join(format!("{id}.json"));
    plain(&meta, false)?;
    let meta = File::open(meta)?;
    if meta.metadata()?.len() > 128 * 1024 {
        return Err(invalid());
    }
    let meta: ConversationMeta = serde_json::from_reader(meta.take(128 * 1024 + 1))?;
    if meta.id != id || meta.workspace.is_some() {
        return Err(invalid());
    }

    let root = data.join("chat-workspaces");
    directory(&root, create)?;
    let slot = root.join(id);
    let made = directory(&slot, create)?;
    check_idle(&slot)?;
    let marker = slot.join("owner.json");
    if made {
        let mut file = File::create_new(&marker)?;
        serde_json::to_writer(
            &mut file,
            &Owner {
                version: 1,
                conversation: id.to_owned(),
            },
        )?;
        file.sync_all()?;
    }
    plain(&marker, false)?;
    let marker = File::open(marker)?;
    if marker.metadata()?.len() > 1024 {
        return Err(invalid());
    }
    let owner: Owner = serde_json::from_reader(marker.take(1025))?;
    if owner.version != 1 || owner.conversation != id {
        return Err(invalid());
    }
    let stamp = slot.join("last-used");
    let work = slot.join("work");
    if create {
        for (path, is_dir) in [(&stamp, false), (&work, true)] {
            match path.symlink_metadata() {
                Err(err) if err.kind() == ErrorKind::NotFound => {}
                Err(err) => return Err(err),
                Ok(_) => plain(path, is_dir)?,
            }
        }
        check_idle(&slot)?;
        refresh(&slot, &stamp)?;
        // Cleanup takes its marker first and rechecks recency before removing work.
        check_idle(&slot)?;
    }
    plain(&stamp, false)?;
    directory(&work, create)?;
    check_idle(&slot)?;
    Ok(work)
}

#[cfg(test)]
mod tests {
    use super::*;
    use store::Store;

    struct Chat {
        data: PathBuf,
        store: Store,
        id: String,
    }

    impl Chat {
        fn new() -> Self {
            let data = std::env::temp_dir()
                .canonicalize()
                .unwrap()
                .join(format!("chat-workspace-{}", uuid::Uuid::new_v4()));
            fs::create_dir(&data).unwrap();
            let store = Store::new(data.join("conversations")).unwrap();
            let id = store.create("Scratch test").unwrap().id;
            Self { data, store, id }
        }

        fn slot(&self) -> PathBuf {
            self.data.join("chat-workspaces").join(&self.id)
        }

        fn refused(&self) {
            assert!(existing(self.store.dir(), &self.id).is_none());
            assert!(ensure(self.store.dir(), &self.id).is_err());
        }
    }

    impl Drop for Chat {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.data);
        }
    }

    #[test]
    fn local_and_mirror_get_separate_empty_folders_and_reopen_preserves_files() {
        let chat = Chat::new();
        let dir = chat.store.dir();
        let id = &chat.id;
        assert!(existing(dir, id).is_none());
        assert!(!chat.data.join("chat-workspaces").exists());
        let work = ensure(dir, id).unwrap();
        assert_eq!(work, chat.slot().join("work"));
        assert_eq!(fs::read_dir(&work).unwrap().count(), 0);
        assert_eq!(chat.store.saved_workspace(id).unwrap(), None);
        let mirror = chat.store.create_mirror("Other chat", 42).unwrap();
        let other = ensure(dir, &mirror.id).unwrap();
        assert_ne!(work, other);
        fs::write(work.join("note.txt"), "kept").unwrap();
        let stamp = chat.slot().join("last-used");
        fs::write(&stamp, "1").unwrap();
        assert_eq!(existing(dir, id).as_deref(), Some(work.as_path()));
        assert_eq!(fs::read_to_string(&stamp).unwrap(), "1");
        assert_eq!(ensure(dir, id).unwrap(), work);
        assert!(fs::read_to_string(stamp).unwrap().parse::<u64>().unwrap() > 1);
        assert_eq!(fs::read_to_string(work.join("note.txt")).unwrap(), "kept");
        assert_eq!(fs::read_dir(&other).unwrap().count(), 0);
        fs::remove_dir(&other).unwrap();
        assert!(existing(dir, &mirror.id).is_none());
        assert!(!other.exists());
        assert_eq!(ensure(dir, &mirror.id).unwrap(), other);
    }

    #[test]
    fn invalid_paths_unavailable_chats_and_user_projects_cannot_acquire_scratch() {
        let chat = Chat::new();
        let dir = chat.store.dir();
        for id in [
            "../outside",
            "AAAAAAAA-AAAA-AAAA-AAAA-AAAAAAAAAAAA",
            "00000000-0000-0000-0000-000000000000",
        ] {
            assert!(ensure(dir, id).is_err());
        }
        assert!(ensure(&chat.data, &chat.id).is_err());
        // Joining onto a verbatim Windows path normalizes ".." before resolve sees it.
        let mut traversal = dir.as_os_str().to_owned();
        traversal.push(std::path::MAIN_SEPARATOR_STR);
        traversal.push("..");
        traversal.push(std::path::MAIN_SEPARATOR_STR);
        traversal.push("conversations");
        assert!(ensure(Path::new(&traversal), &chat.id).is_err());
        assert!(!chat.data.join("chat-workspaces").exists());
        let work = ensure(dir, &chat.id).unwrap();
        chat.store.set_workspace(&chat.id, chat.data.to_str()).unwrap();
        chat.refused();
        chat.store.set_workspace(&chat.id, None).unwrap();
        assert_eq!(existing(dir, &chat.id), Some(work));
        let meta = dir.join(format!("{}.json", chat.id));
        let other = chat.store.create("Other").unwrap();
        fs::write(&meta, serde_json::to_vec(&other).unwrap()).unwrap();
        chat.refused();
        fs::write(&meta, b"{").unwrap();
        chat.refused();
        fs::remove_file(&meta).unwrap();
        chat.refused();
        assert!(!meta.exists());
        fs::remove_file(dir.join(format!("{}.jsonl", other.id))).unwrap();
        assert!(ensure(dir, &other.id).is_err());
    }

    #[test]
    fn unmarked_or_mismatched_folders_are_never_adopted() {
        let chat = Chat::new();
        let slot = chat.slot();
        fs::create_dir_all(slot.join("work")).unwrap();
        let note = slot.join("work/important");
        fs::write(&note, "unowned").unwrap();
        chat.refused();
        let owner = slot.join("owner.json");
        assert!(!owner.exists());
        for bad in [
            "{".to_owned(),
            format!(r#"{{"version":2,"conversation":"{}"}}"#, chat.id),
            format!(r#"{{"version":1,"conversation":"{}"}}"#, uuid::Uuid::new_v4()),
            format!(r#"{{"version":1,"conversation":"{}","extra":1}}"#, chat.id),
        ] {
            fs::write(&owner, &bad).unwrap();
            chat.refused();
            assert_eq!(fs::read_to_string(&owner).unwrap(), bad);
        }
        assert!(!slot.join("last-used").exists());
        assert_eq!(fs::read_to_string(note).unwrap(), "unowned");
    }

    #[test]
    fn cleaning_file_or_directory_blocks_reuse_and_recreation() {
        let chat = Chat::new();
        let work = ensure(chat.store.dir(), &chat.id).unwrap();
        let cleaning = chat.slot().join("cleaning");
        let stamp = chat.slot().join("last-used");
        fs::write(&stamp, "1").unwrap();
        fs::write(&cleaning, b"").unwrap();
        chat.refused();
        fs::remove_file(&cleaning).unwrap();
        fs::create_dir(&cleaning).unwrap();
        fs::remove_dir(&work).unwrap();
        chat.refused();
        assert!(cleaning.is_dir());
        assert!(!work.exists());
        assert_eq!(fs::read_to_string(stamp).unwrap(), "1");
    }

    #[test]
    fn refuses_directory_or_multiple_links_for_recency_marker() {
        let chat = Chat::new();
        ensure(chat.store.dir(), &chat.id).unwrap();
        let stamp = chat.slot().join("last-used");
        fs::remove_file(&stamp).unwrap();
        fs::create_dir(&stamp).unwrap();
        chat.refused();
        fs::remove_dir(&stamp).unwrap();
        let outside = chat.data.join("other");
        fs::write(&outside, "untouched").unwrap();
        match fs::hard_link(&outside, &stamp) {
            Ok(()) => chat.refused(),
            Err(err) if err.kind() == ErrorKind::Unsupported => return,
            Err(err) => panic!("creating test hard link: {err}"),
        }
        assert_eq!(fs::read_to_string(outside).unwrap(), "untouched");
    }

    #[cfg(unix)]
    #[test]
    fn refuses_links_at_workspace_and_control_boundaries() {
        use std::os::unix::fs::symlink;
        let chat = Chat::new();
        let work = ensure(chat.store.dir(), &chat.id).unwrap();
        let slot = chat.slot();
        let moved = chat.data.join("moved");
        for path in [
            work,
            slot.join("last-used"),
            slot.join("owner.json"),
            slot.clone(),
            chat.data.join("chat-workspaces"),
            chat.store.dir().to_owned(),
        ] {
            fs::rename(&path, &moved).unwrap();
            symlink(&moved, &path).unwrap();
            chat.refused();
            fs::remove_file(&path).unwrap();
            fs::rename(&moved, &path).unwrap();
        }
        symlink(chat.data.join("missing"), slot.join("cleaning")).unwrap();
        chat.refused();
    }
}
