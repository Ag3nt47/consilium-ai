use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

const MAX_BYTES: u64 = 16 * 1024;

fn directory() -> Result<PathBuf, String> {
    dirs::home_dir()
        .map(|home| home.join(".consilium").join("skills"))
        .ok_or_else(|| "Cannot find the home folder.".into())
}

fn valid_id(id: &str) -> bool {
    let lower_alphanumeric = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    id.len() <= 64
        && id.bytes().next().is_some_and(lower_alphanumeric)
        && id
            .bytes()
            .all(|byte| lower_alphanumeric(byte) || byte == b'-')
}

#[tauri::command]
pub async fn list_runbooks() -> Result<Vec<String>, String> {
    list_in(&directory()?)
}

fn list_in(directory: &Path) -> Result<Vec<String>, String> {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.to_string()),
    };
    let mut ids = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| error.to_string())?;
        if !entry
            .file_type()
            .map_err(|error| error.to_string())?
            .is_file()
        {
            continue;
        }
        if let Some(id) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.strip_suffix(".md"))
        {
            if valid_id(id) {
                ids.push(id.to_owned());
            }
        }
    }
    ids.sort_unstable();
    Ok(ids)
}

#[tauri::command]
pub async fn read_runbook(id: String) -> Result<String, String> {
    // Keep the local viewer readable even when the original file needs repair.
    let bytes = read_bytes(&directory()?, &id)?;
    Ok(String::from_utf8_lossy(&bytes).trim().to_owned())
}

fn read_bytes(directory: &Path, id: &str) -> Result<Vec<u8>, String> {
    if !valid_id(id) {
        return Err("Invalid runbook name.".into());
    }
    let path = directory.join(format!("{id}.md"));
    open_runbook(&path)
        .and_then(|(file, opened)| read_opened(&path, &file, &opened))
        .map_err(|error| error.to_string())
}

fn check_file(info: &fs::Metadata) -> io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        if info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(io::Error::other("Choose a runbook without a file link."));
        }
    }
    if !info.is_file() || info.len() > MAX_BYTES {
        return Err(io::Error::other(
            "A runbook must be a regular Markdown file up to 16 KiB.",
        ));
    }
    Ok(())
}

fn changed() -> io::Error {
    io::Error::other("The selected runbook changed. Choose it again.")
}

fn check_revision(before: &fs::Metadata, now: &fs::Metadata) -> io::Result<()> {
    check_file(now)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if before.dev() != now.dev()
            || before.ino() != now.ino()
            || before.ctime() != now.ctime()
            || before.ctime_nsec() != now.ctime_nsec()
        {
            return Err(changed());
        }
    }
    if before.len() != now.len() || before.modified()? != now.modified()? {
        return Err(changed());
    }
    Ok(())
}

fn open_runbook(path: &Path) -> io::Result<(File, fs::Metadata)> {
    let mut options = File::options();
    options.read(true);
    #[cfg(unix)]
    let selected = {
        use std::os::unix::fs::OpenOptionsExt;
        // Refuse a substituted symlink and avoid waiting for a writer on a FIFO.
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        let info = fs::symlink_metadata(path)?;
        check_file(&info)?;
        info
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
        };
        // Bind the selection at open. Deny writers, renames and deletion until the read ends.
        options
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .share_mode(FILE_SHARE_READ);
    }
    let file = options.open(path)?;
    let opened = file.metadata()?;
    #[cfg(unix)]
    check_revision(&selected, &opened)?;
    #[cfg(not(unix))]
    check_file(&opened)?;
    Ok((file, opened))
}

fn read_opened(path: &Path, file: &File, opened: &fs::Metadata) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != opened.len() {
        return Err(changed());
    }
    check_revision(opened, &file.metadata()?)?;
    #[cfg(windows)]
    {
        use same_file::Handle;
        // Reopen without following the final link in case a parent directory moved.
        let (named, info) = open_runbook(path)?;
        if Handle::from_file(file.try_clone()?)? != Handle::from_file(named)? {
            return Err(changed());
        }
        check_revision(opened, &info)?;
    }
    #[cfg(not(windows))]
    check_revision(opened, &fs::symlink_metadata(path)?)?;
    Ok(bytes)
}

/// A handoff must not silently replace invalid bytes in the text the person approves.
fn read_in(directory: &Path, id: &str) -> Result<String, String> {
    let bytes = read_bytes(directory, id)?;
    let body = std::str::from_utf8(&bytes)
        .map_err(|_| format!("Save runbook {id} as UTF-8 before handing it over."))?
        .trim_matches(|ch: char| ch.is_whitespace() || ch == '\u{feff}');
    if body.is_empty() || body.contains('\0') {
        return Err(format!(
            "Runbook {id} must contain nonempty plain text without NUL characters."
        ));
    }
    Ok(body.to_owned())
}

/// The runbooks there are, for a handoff.
pub(crate) fn names() -> Result<Vec<String>, String> {
    list_in(&directory()?)
}

pub(crate) fn text(id: &str) -> Result<String, String> {
    read_in(&directory()?, id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_runbook(test: impl FnOnce(&Path)) {
        let directory =
            std::env::temp_dir().join(format!("consilium-runbooks-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&directory).unwrap();
        fs::write(directory.join("guide.md"), "first").unwrap();
        test(&directory);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn an_unchanged_runbook_can_fill_the_entire_byte_budget() {
        with_runbook(|directory| {
            let full = "é".repeat(MAX_BYTES as usize / 2);
            fs::write(directory.join("guide.md"), &full).unwrap();
            assert_eq!(read_in(directory, "guide").unwrap(), full);
        });
    }

    #[cfg(unix)]
    #[test]
    fn changing_the_path_does_not_return_bytes_from_an_old_runbook() {
        with_runbook(|directory| {
            // Move the parent so the original file's own metadata stays unchanged.
            let current = directory.join("current");
            fs::create_dir(&current).unwrap();
            let path = current.join("guide.md");
            fs::write(&path, "first").unwrap();
            let (file, opened) = open_runbook(&path).unwrap();
            fs::rename(&current, directory.join("old")).unwrap();
            fs::create_dir(&current).unwrap();
            let replacement = File::create(&path).unwrap();
            replacement.set_len(opened.len()).unwrap();
            replacement.set_modified(opened.modified().unwrap()).unwrap();
            assert!(read_opened(&path, &file, &opened).is_err());
        });
    }

    #[cfg(unix)]
    #[test]
    fn same_length_edits_and_truncation_after_open_are_refused() {
        with_runbook(|directory| {
            let path = directory.join("guide.md");
            let (file, opened) = open_runbook(&path).unwrap();
            fs::write(&path, "other").unwrap();
            File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(std::time::UNIX_EPOCH)
                .unwrap();
            assert!(read_opened(&path, &file, &opened).is_err());

            let (file, opened) = open_runbook(&path).unwrap();
            fs::write(&path, "cut").unwrap();
            assert!(read_opened(&path, &file, &opened).is_err());
        });
    }

    #[cfg(unix)]
    #[test]
    fn a_runbook_symlink_is_refused_even_if_its_target_is_valid() {
        with_runbook(|directory| {
            std::os::unix::fs::symlink("guide.md", directory.join("link.md")).unwrap();
            assert!(read_bytes(directory, "link").is_err());
            assert_eq!(read_in(directory, "guide").unwrap(), "first");
        });
    }

    #[cfg(windows)]
    #[test]
    fn the_reader_blocks_writes_and_renames_only_until_it_closes() {
        with_runbook(|directory| {
            let path = directory.join("guide.md");
            let moved = directory.join("old.md");
            let (file, opened) = open_runbook(&path).unwrap();
            assert!(fs::write(&path, "other").is_err());
            assert!(fs::rename(&path, &moved).is_err());
            assert_eq!(read_opened(&path, &file, &opened).unwrap(), b"first");
            let (again, info) = open_runbook(&path).unwrap();
            let other = File::create(&moved).unwrap();
            other.set_len(info.len()).unwrap();
            other.set_modified(info.modified().unwrap()).unwrap();
            drop(other);
            assert!(read_opened(&moved, &again, &info).is_err());
            drop(again);
            fs::remove_file(&moved).unwrap();
            drop(file);
            fs::write(&path, "other").unwrap();
            fs::rename(&path, &moved).unwrap();
        });
    }

    #[test]
    fn handoffs_require_plain_utf8_and_preserve_a_literal_replacement_character() {
        let directory =
            std::env::temp_dir().join(format!("consilium-runbooks-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&directory).unwrap();
        let path = directory.join("guide.md");
        let read = |bytes: &[u8]| {
            fs::write(&path, bytes).unwrap();
            read_in(&directory, "guide")
        };
        let valid = read("  # Café \u{fffd} 世界\n".as_bytes());
        let invalid = [
            read(b"# Guide \xff"),
            read(b"Cut off \xe2\x82"),
            read(b"Before\0after"),
            read(b" \r\n\t"),
            read(b""),
            read("\u{feff}  ".as_bytes()),
        ];
        fs::remove_file(path).unwrap();
        fs::remove_dir(directory).unwrap();
        assert_eq!(valid.unwrap(), "# Café \u{fffd} 世界");
        assert!(invalid.iter().all(Result::is_err), "{invalid:?}");
    }

    #[test]
    fn lists_names_and_validates_reads() {
        let directory =
            std::env::temp_dir().join(format!("consilium-runbooks-{}", uuid::Uuid::new_v4()));
        assert!(list_in(&directory).unwrap().is_empty());
        fs::create_dir(&directory).unwrap();
        let result = {
            fs::write(directory.join("check.md"), "  # Check release\n").unwrap();
            fs::write(
                directory.join("large.md"),
                vec![b'x'; MAX_BYTES as usize + 1],
            )
            .unwrap();
            fs::write(directory.join("ignored.txt"), "ignore").unwrap();
            fs::create_dir(directory.join("folder.md")).unwrap();
            (
                list_in(&directory),
                read_in(&directory, "check"),
                read_in(&directory, "../check"),
                read_in(&directory, "large"),
                read_in(&directory, "folder"),
            )
        };
        for name in ["check.md", "large.md", "ignored.txt"] {
            fs::remove_file(directory.join(name)).unwrap();
        }
        fs::remove_dir(directory.join("folder.md")).unwrap();
        fs::remove_dir(&directory).unwrap();
        assert_eq!(result.0.unwrap(), ["check", "large"]);
        assert_eq!(result.1.unwrap(), "# Check release");
        assert!(result.2.is_err());
        assert!(result.3.is_err());
        assert!(result.4.is_err());
    }
}
