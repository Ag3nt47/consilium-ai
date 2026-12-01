//! Copies a message's attached files to linked computers.
//!
//! A peer frame holds at most 1 MB, so each file travels as numbered "file_part" packets sent
//! just before its message. The message names its files by SHA-256; the receiving computer puts
//! the parts back together, checks the hash and attaches the file to its copy of the message.
//! Older versions ignore "file_part" packets and the `files` field, and show the text alone.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Bytes of a file in one part (base64 makes it a third larger, well under the frame limit).
pub const PART_BYTES: usize = 384 * 1024;
/// Larger attachments stay on the computer they were attached on.
pub const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
/// Files copied per message.
pub const MAX_FILES: usize = 8;
const MAX_PARTS: u32 = MAX_FILE_BYTES.div_ceil(PART_BYTES as u64) as u32;
/// Unclaimed parts older than this are cleared away.
const STALE_MS: u64 = 24 * 60 * 60 * 1000;

/// A file named by a shared message.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SharedFile {
    pub name: String,
    pub sha256: String,
    pub size: u64,
}

/// One piece of a file, sent ahead of the message that names it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FilePart {
    pub sha256: String,
    pub index: u32,
    pub count: u32,
    /// Standard base64.
    pub data: String,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn valid_sha(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn encode_base64(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16) | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8) | u32::from(*chunk.get(2).unwrap_or(&0));
        out.push(A[(n >> 18) as usize & 63] as char);
        out.push(A[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { A[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { A[n as usize & 63] as char } else { '=' });
    }
    out
}

/// The files to send with a message, each with its parts; files too large or outside the
/// conversation's folder are left out.
pub fn outgoing(attachments: &[crate::attach::Attachment], dir: &Path) -> Vec<(SharedFile, Vec<FilePart>)> {
    attachments
        .iter()
        .filter(|a| a.size <= MAX_FILE_BYTES && crate::attach::belongs(dir, a))
        .take(MAX_FILES)
        .filter_map(|a| {
            let bytes = std::fs::read(&a.path).ok()?;
            if bytes.len() as u64 > MAX_FILE_BYTES {
                return None;
            }
            Some(split(&a.name, &bytes))
        })
        .collect()
}

pub fn split(name: &str, bytes: &[u8]) -> (SharedFile, Vec<FilePart>) {
    let sha256 = hex(&Sha256::digest(bytes));
    let chunks: Vec<&[u8]> = if bytes.is_empty() { vec![&[][..]] } else { bytes.chunks(PART_BYTES).collect() };
    let count = chunks.len() as u32;
    let parts = chunks
        .into_iter()
        .enumerate()
        .map(|(i, c)| FilePart { sha256: sha256.clone(), index: i as u32, count, data: encode_base64(c) })
        .collect();
    (SharedFile { name: name.to_string(), sha256, size: bytes.len() as u64 }, parts)
}

/// Where received parts wait for their message.
pub struct Incoming {
    dir: PathBuf,
}

impl Incoming {
    pub fn new(dir: PathBuf) -> Self {
        Incoming { dir }
    }

    /// Saves one received part. Returns true when it completes its file.
    pub fn store(&self, part: &FilePart) -> Result<bool, String> {
        if !valid_sha(&part.sha256) || part.count == 0 || part.count > MAX_PARTS || part.index >= part.count {
            return Err("malformed file part".into());
        }
        let bytes = crate::signal_chat::decode_base64(&part.data).ok_or("file part isn't base64")?;
        if bytes.len() > PART_BYTES {
            return Err("file part is too large".into());
        }
        self.clear_stale();
        let folder = self.dir.join(&part.sha256);
        std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        let tmp = folder.join(format!("{}.tmp", part.index));
        std::fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, folder.join(format!("{}-of-{}", part.index, part.count))).map_err(|e| e.to_string())?;
        Ok(self.assemble(&part.sha256).is_some())
    }

    /// The whole file, if every part arrived and the hash matches.
    fn assemble(&self, sha256: &str) -> Option<Vec<u8>> {
        if !valid_sha(sha256) {
            return None;
        }
        let folder = self.dir.join(sha256);
        let count = std::fs::read_dir(&folder)
            .ok()?
            .filter_map(|e| e.ok()?.file_name().to_str()?.split_once("-of-")?.1.parse::<u32>().ok())
            .next()?;
        if count == 0 || count > MAX_PARTS {
            return None;
        }
        let mut bytes = Vec::new();
        for i in 0..count {
            bytes.extend(std::fs::read(folder.join(format!("{i}-of-{count}"))).ok()?);
        }
        (hex(&Sha256::digest(&bytes)) == sha256).then_some(bytes)
    }

    /// Saves `file` in `files_dir` as an attachment once all its parts are here, and clears them.
    pub fn take(&self, file: &SharedFile, files_dir: &Path) -> Option<crate::attach::Attachment> {
        let bytes = self.assemble(&file.sha256)?;
        if bytes.len() as u64 != file.size {
            return None;
        }
        let a = crate::attach::save(files_dir, &file.name, &bytes).ok()?;
        Some(a)
    }

    /// Removes a file's parts once every message naming it has claimed it.
    pub fn forget(&self, sha256: &str) {
        if valid_sha(sha256) {
            let _ = std::fs::remove_dir_all(self.dir.join(sha256));
        }
    }

    fn clear_stale(&self) {
        let Ok(entries) = std::fs::read_dir(&self.dir) else { return };
        let now = std::time::SystemTime::now();
        for e in entries.flatten() {
            let old = e
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| now.duration_since(t).ok())
                .is_some_and(|age| age.as_millis() as u64 > STALE_MS);
            if old {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_round_trips() {
        for len in 0..10 {
            let bytes: Vec<u8> = (0..len).map(|i| (i * 37 + 5) as u8).collect();
            assert_eq!(crate::signal_chat::decode_base64(&encode_base64(&bytes)).unwrap(), bytes);
        }
        assert_eq!(encode_base64(b"Man"), "TWFu");
        assert_eq!(encode_base64(b"Ma"), "TWE=");
    }

    #[test]
    fn a_file_split_into_parts_comes_back_whole_in_any_order() {
        let root = std::env::temp_dir().join(format!("peer-files-{}", uuid::Uuid::new_v4()));
        let incoming = Incoming::new(root.join("in"));
        let bytes: Vec<u8> = (0..(PART_BYTES * 2 + 100)).map(|i| (i % 251) as u8).collect();
        let (file, mut parts) = split("photo.jpg", &bytes);
        assert_eq!(parts.len(), 3);
        parts.reverse();
        assert!(!incoming.store(&parts[0]).unwrap());
        assert!(incoming.take(&file, &root.join("files")).is_none(), "not complete yet");
        assert!(!incoming.store(&parts[1]).unwrap());
        assert!(incoming.store(&parts[2]).unwrap(), "the last part completes it");
        let a = incoming.take(&file, &root.join("files")).expect("assembled");
        assert_eq!(a.kind, "image");
        assert_eq!(std::fs::read(&a.path).unwrap(), bytes);
        incoming.forget(&file.sha256);
        assert!(incoming.take(&file, &root.join("files")).is_none(), "parts cleared");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_tampered_or_malformed_part_is_refused() {
        let root = std::env::temp_dir().join(format!("peer-files-bad-{}", uuid::Uuid::new_v4()));
        let incoming = Incoming::new(root.join("in"));
        let (file, parts) = split("a.txt", b"hello");
        let mut bad = parts[0].clone();
        bad.data = encode_base64(b"HELLO");
        assert!(!incoming.store(&bad).unwrap());
        assert!(incoming.take(&file, &root.join("files")).is_none(), "hash mismatch");
        let mut evil = parts[0].clone();
        evil.sha256 = "../../etc".into();
        assert!(incoming.store(&evil).is_err());
        let mut many = parts[0].clone();
        many.count = MAX_PARTS + 1;
        assert!(incoming.store(&many).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}
