//! Read the cleanup worker's small, profile-local notification record. Never pass
//! file paths, diagnostic text, or unrecognized fields through to the webview.

use serde::{Deserialize, Serialize};
use std::fs::OpenOptions;
use std::io::Read;
use std::path::Path;

const FILE: &str = "cleanup-status.json";
const LIMIT: u64 = 4096;
const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;
const WINDOWS: bool = cfg!(windows);

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum State {
    Running,
    Finished,
    Failed,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
enum Reason {
    LowDisk,
    Interval,
    First,
    PostUpdate,
    Requested,
}

// Nullable fields must still be present. A partial write is not a notification.
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Status {
    version: u8,
    run_id: String,
    state: State,
    reason: Reason,
    started_at: u64,
    #[serde(deserialize_with = "Option::deserialize")]
    finished_at: Option<u64>,
    #[serde(deserialize_with = "Option::deserialize")]
    free_before: Option<u64>,
    #[serde(deserialize_with = "Option::deserialize")]
    free_after: Option<u64>,
    #[serde(deserialize_with = "Option::deserialize")]
    reclaimed_bytes: Option<u64>,
    #[serde(deserialize_with = "Option::deserialize")]
    removed_count: Option<u64>,
    #[serde(deserialize_with = "Option::deserialize")]
    drive: Option<String>,
}

fn parse(bytes: &[u8]) -> Option<Status> {
    let s: Status = serde_json::from_slice(bytes).ok()?;
    let id = uuid::Uuid::try_parse(&s.run_id).ok()?;
    if s.version != 1
        || id.get_version_num() != 4
        || id.get_variant() != uuid::Variant::RFC4122
        || id.to_string() != s.run_id
        || !(1..=MAX_SAFE_INTEGER).contains(&s.started_at)
        || [
            s.finished_at,
            s.free_before,
            s.free_after,
            s.reclaimed_bytes,
            s.removed_count,
        ]
        .into_iter()
        .flatten()
        .any(|n| n > MAX_SAFE_INTEGER)
        || s.drive
            .as_ref()
            .is_some_and(|d| !WINDOWS || !matches!(d.as_bytes(), [b'A'..=b'Z', b':']))
    {
        return None;
    }
    match s.state {
        State::Running
            if s.finished_at.is_none()
                && s.free_after.is_none()
                && s.reclaimed_bytes.is_none()
                && s.removed_count.is_none() =>
        {
            Some(s)
        }
        State::Finished | State::Failed if s.finished_at.is_some_and(|end| end >= s.started_at) => {
            Some(s)
        }
        _ => None,
    }
}

pub(crate) fn read(data: &Path) -> Option<Status> {
    if !data.is_absolute() || !data.symlink_metadata().ok()?.is_dir() {
        return None;
    }
    let path = data.canonicalize().ok()?.join(FILE);
    crate::chat_workspace::plain(&path, false).ok()?;
    // Also guard the actual open in case the worker replaced the file after validation.
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > LIMIT {
        return None;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes()
            & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT
            != 0
        {
            return None;
        }
    }
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > LIMIT {
        return None;
    }
    parse(&bytes)
}

#[cfg(test)]
#[path = "cleanup_report_tests.rs"]
mod tests;
