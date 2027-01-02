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
    let metadata = fs::symlink_metadata(&path).map_err(|error| error.to_string())?;
    if !metadata.is_file() || metadata.len() > MAX_BYTES {
        return Err("A runbook must be a regular Markdown file up to 16 KiB.".into());
    }
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(MAX_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|error| error.to_string())?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("Runbook exceeds 16 KiB.".into());
    }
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
