//! Optional raster assets for a reviewed reassembly. No decoding or network access.
use super::scan;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Component, Path};

const PER_IMAGE: u64 = 2 * 1024 * 1024;
const TOTAL: u64 = 8 * 1024 * 1024;
const MAX_IMAGES: usize = 128;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Image {
    pub bytes: u64,
    pub hash: String,
}

fn redirected(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    meta.is_symlink()
}

pub fn root(dir: &Path) -> Result<std::path::PathBuf, String> {
    let meta =
        fs::symlink_metadata(dir).map_err(|_| "The mapped folder is no longer available.")?;
    if !meta.is_dir() || redirected(&meta) {
        return Err("The mapped folder was redirected. Review the original folder again.".into());
    }
    dir.canonicalize()
        .map_err(|_| "The mapped folder could not be opened.".into())
}

/// A path recorded in an old map is not authority to read a new link or a special file.
/// Bound even a file that grows between inspection and reading.
pub fn read(root: &Path, path: &str, max: u64) -> Option<(Vec<u8>, fs::Permissions)> {
    let mut from = root.to_path_buf();
    if path.is_empty() || path.contains(['\\', ':']) || path.chars().any(char::is_control) {
        return None;
    }
    for part in Path::new(path).components() {
        let Component::Normal(name) = part else {
            return None;
        };
        let name = name.to_str()?;
        if name.starts_with('.') || scan::is_secret(name) {
            return None;
        }
        from.push(name);
        let meta = fs::symlink_metadata(&from).ok()?;
        if redirected(&meta) {
            return None;
        }
    }
    let path = from.canonicalize().ok()?;
    if !path.starts_with(root) || !path.is_file() {
        return None;
    }
    let file = File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > max {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(max + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 == meta.len()).then(|| (bytes, meta.permissions()))
}

fn extension(path: &str) -> Option<String> {
    let ext = Path::new(path).extension()?.to_str()?.to_ascii_lowercase();
    matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp").then_some(ext)
}

fn matches_header(ext: &str, bytes: &[u8]) -> bool {
    match ext {
        "png" => bytes.starts_with(b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR"),
        "jpg" | "jpeg" => bytes.starts_with(&[0xff, 0xd8, 0xff]),
        "gif" => bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a"),
        "webp" => bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"),
        _ => false,
    }
}

pub fn collect(root: &Path, taken: &[&scan::FileFact]) -> BTreeMap<String, Image> {
    let mut images = BTreeMap::new();
    let mut left = TOTAL;
    let names: BTreeSet<_> = taken.iter().flat_map(|file| &file.beside).collect();
    // Limit rejected candidates and their I/O too.
    for (path, ext) in names
        .into_iter()
        .filter_map(|p| extension(p).map(|ext| (p, ext)))
        .take(MAX_IMAGES)
    {
        if left == 0 {
            break;
        }
        let Some((bytes, _)) = read(root, path, left.min(PER_IMAGE)) else {
            continue;
        };
        left -= bytes.len() as u64;
        if matches_header(&ext, &bytes) {
            images.insert(
                path.clone(),
                Image {
                    bytes: bytes.len() as u64,
                    hash: scan::hash(&bytes),
                },
            );
        }
    }
    images
}
