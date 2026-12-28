//! Provenance travels with a downloaded stage. Locally built stages have no release receipt.
use crate::build_id::Build;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[cfg(any(not(target_os = "macos"), test))]
const FILE: &str = "RELEASE.json";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Receipt {
    pub repository: String,
    pub build: Build,
    pub asset: String,
    pub download_sha256: String,
    pub payload_sha256: String,
}

pub(super) fn digest(path: &Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut hash = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let n = file.read(&mut buffer).map_err(|e| e.to_string())?;
        if n == 0 { break; }
        hash.update(&buffer[..n]);
    }
    Ok(crate::watchdog::hex_encode(&hash.finalize()))
}

// Discovery is polled. Cache only a successful hash for unchanged file metadata.
// Install reservations independently hash the captured bytes again.
#[derive(PartialEq, Eq)]
struct Checked {
    path: PathBuf,
    len: u64,
    modified: std::time::SystemTime,
    sha256: String,
}

impl Receipt {
    fn source(&self, data: &Path, version: &str) -> Result<(), String> {
        crate::update_source::ensure_current(data, &self.repository)?;
        if self.build.version != version || super::release_version(version) != Some(version)
            || ![&self.download_sha256, &self.payload_sha256].iter().all(|hash| {
                hash.len() == 64 && hash.bytes().all(|c| c.is_ascii_hexdigit())
            }) {
            return Err("The staged release metadata is invalid.".into());
        }
        Ok(())
    }

    pub(crate) fn verify(&self, data: &Path, build: &Build, asset: &str, actual: &str) -> Result<(), String> {
        self.source(data, &build.version)?;
        if self.build != *build || self.asset != asset || self.payload_sha256 != actual {
            return Err("The staged release no longer matches the verified installer.".into());
        }
        Ok(())
    }

    fn discover(&self, data: &Path, version: &str, path: &Path) -> Result<(), String> {
        self.source(data, version)?;
        let meta = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
        if !meta.is_file() {
            return Err("The staged release payload must be a regular file.".into());
        }
        static LAST: Mutex<Option<Checked>> = Mutex::new(None);
        let checked = Checked {
            path: path.to_owned(), len: meta.len(),
            modified: meta.modified().map_err(|e| e.to_string())?,
            sha256: self.payload_sha256.clone(),
        };
        if LAST.lock().unwrap().as_ref() != Some(&checked) {
            let hash = digest(path)?;
            self.verify(data, &self.build, &self.asset, &hash)?;
            *LAST.lock().unwrap() = Some(checked);
        }
        Ok(())
    }

    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn mac_stamp(&self) -> Result<Vec<u8>, String> {
        let mut stamp = serde_json::to_value(&self.build).map_err(|e| e.to_string())?;
        stamp["release_source"] = serde_json::to_value(self).map_err(|e| e.to_string())?;
        serde_json::to_vec(&stamp).map_err(|e| e.to_string())
    }
}

fn metadata(path: &Path) -> Result<Option<serde_json::Value>, String> {
    match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.to_string()),
        Ok(meta) if meta.is_file() && meta.len() <= 16 * 1024 => {}
        _ => return Err("Invalid release metadata file.".into()),
    }
    serde_json::from_slice(&std::fs::read(path).map_err(|e| e.to_string())?)
        .map(Some).map_err(|e| e.to_string())
}

#[cfg(any(target_os = "macos", test))]
pub(crate) fn mac(data: &Path, build: &Build) -> Result<Option<Receipt>, String> {
    let Some(stamp) = metadata(&super::build_stamp(data))? else { return Ok(None) };
    let Some(source) = stamp.get("release_source") else { return Ok(None) };
    let receipt: Receipt = serde_json::from_value(source.clone()).map_err(|e| e.to_string())?;
    if receipt.build != *build || receipt.asset != "consilium" {
        return Err("The staged app and release metadata disagree.".into());
    }
    receipt.discover(data, &build.version, &super::staged_app(data).join("Contents/MacOS/consilium"))?;
    Ok(Some(receipt))
}

#[cfg(any(not(target_os = "macos"), test))]
pub(crate) fn read(data: &Path, dir: &Path, version: &str) -> Result<Option<Receipt>, String> {
    let Some(value) = metadata(&dir.join(FILE))? else {
        // Older downloads had no provenance. A local source stage contains the portable binary.
        if ["Consilium-Windows-Setup.exe", "Consilium.deb", "Consilium.rpm"].iter().any(|file| dir.join(file).exists())
            || (dir.join("Consilium.AppImage").exists() && !dir.join("consilium").is_file()) {
            return Err("Check for updates again to verify the installer source.".into());
        }
        return Ok(None);
    };
    let receipt: Receipt = serde_json::from_value(value).map_err(|e| e.to_string())?;
    if !matches!(receipt.asset.as_str(), "Consilium-Windows-Setup.exe" | "Consilium.deb" | "Consilium.rpm" | "Consilium.AppImage" | "consilium")
        || receipt.payload_sha256 != receipt.download_sha256 {
        return Err("Invalid staged release asset.".into());
    }
    receipt.discover(data, version, &dir.join(&receipt.asset))?;
    Ok(Some(receipt))
}

#[cfg(not(target_os = "macos"))]
pub(super) fn promote(data: &Path, dir: &Path, receipt: &Receipt) -> Result<(), String> {
    let version = std::fs::read_to_string(dir.join("VERSION")).map_err(|e| e.to_string())?;
    let bytes = serde_json::to_vec(receipt).map_err(|e| e.to_string())?;
    crate::store::write_atomic(&dir.join(FILE), &bytes).map_err(|e| e.to_string())?;
    if read(data, dir, version.trim())?.as_ref() != Some(receipt) {
        return Err("Cannot verify the prepared release.".into());
    }
    if super::staged_build(data).is_some_and(|current| current.newer_than(&receipt.build)) {
        return Err("A newer build is already staged.".into());
    }
    let next = super::staged_dir(data);
    let previous = data.join("update").join(format!("superseded-{}", uuid::Uuid::new_v4()));
    let had_previous = next.try_exists().map_err(|e| e.to_string())?;
    if had_previous {
        std::fs::rename(&next, &previous).map_err(|e| format!("Preserve the previous stage: {e}"))?;
    }
    let result = crate::update_source::ensure_current(data, &receipt.repository)
        .and_then(|()| std::fs::rename(dir, &next).map_err(|e| format!("Stage release: {e}")));
    if result.is_err() && had_previous {
        std::fs::rename(&previous, &next).map_err(|e| format!("Previous stage preserved at {}: {e}", previous.display()))?;
    }
    result?;
    let _ = std::fs::remove_file(super::build_stamp(data));
    if had_previous {
        let _ = std::fs::remove_dir_all(previous);
    }
    Ok(())
}
