//! Interrupted Windows and Linux release downloads. Only the publisher's temporary
//! layout is disposable. The next stage, install reservations and rollback copies
//! have different names and lifetimes.

use super::{release_stage, MAX_INSTALLER};
use crate::chat_workspace::plain;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const IDLE: Duration = Duration::from_secs(24 * 60 * 60);
const PACKAGES: &[&str] = if cfg!(windows) {
    &["Consilium-Windows-Setup.exe"]
} else {
    &["Consilium.deb", "Consilium.rpm", "Consilium.AppImage"]
};

fn download_name(name: &str) -> bool {
    name.strip_prefix("download-").is_some_and(|suffix| {
        uuid::Uuid::parse_str(suffix).is_ok_and(|id| {
            id.get_version_num() == 4 && id.get_variant() == uuid::Variant::RFC4122 && id.to_string() == suffix
        })
    })
}

/// Check every entry before asking the release verifier to open anything.
/// A partial, redirected, recently changed or unfamiliar layout stays untouched.
fn contents(dir: &Path, cutoff: SystemTime) -> Option<(String, String)> {
    plain(dir, true).ok()?;
    if dir.symlink_metadata().ok()?.modified().ok()? > cutoff {
        return None;
    }
    let mut asset = None;
    let mut count = 0;
    for entry in fs::read_dir(dir).ok()? {
        let entry = entry.ok()?;
        let name = entry.file_name().into_string().ok()?;
        let limit = match name.as_str() {
            "VERSION" => 33,
            "RELEASE.json" => 16 * 1024,
            file if asset.is_none() && PACKAGES.contains(&file) => {
                asset = Some(name);
                MAX_INSTALLER as u64
            }
            _ => return None,
        };
        plain(&entry.path(), false).ok()?;
        let meta = entry.metadata().ok()?;
        if meta.len() == 0 || meta.len() > limit || meta.modified().ok()? > cutoff {
            return None;
        }
        count += 1;
    }
    if count != 3 {
        return None;
    }
    let version = fs::read_to_string(dir.join("VERSION")).ok()?;
    Some((asset?, version.strip_suffix('\n')?.to_owned()))
}

fn idle(update: &Path) -> bool {
    matches!(fs::symlink_metadata(update.join("installing.lock")), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
}

/// The caller holds the download lock and has checked the canonical update directory.
pub(super) fn sweep(data: &Path, now: SystemTime, removed: &mut Vec<PathBuf>) {
    let update = data.join("update");
    let Some(cutoff) = now.checked_sub(IDLE) else { return };
    if !idle(&update) || plain(&data.join("update-source.json"), false).is_err() {
        return;
    }
    let Ok(entries) = fs::read_dir(&update) else { return };
    for entry in entries.flatten() {
        if !entry.file_name().to_str().is_some_and(download_name) {
            continue;
        }
        let dir = entry.path();
        let Some(layout) = contents(&dir, cutoff) else { continue };
        // Uses the same repository, version and payload digest checks as an install.
        let Ok(Some(receipt)) = release_stage::read(data, &dir, &layout.1) else { continue };
        if receipt.asset != layout.0 || receipt.build.newer_than(&crate::build_id::Build::this()) {
            continue;
        }
        // Hashing an installer can take time. Check again and never recursively
        // remove a directory that may have acquired unrelated files.
        if !idle(&update) || plain(&update, true).is_err() || contents(&dir, cutoff).as_ref() != Some(&layout)
            || crate::update_source::ensure_current(data, &receipt.repository).is_err()
        {
            continue;
        }
        if [receipt.asset.as_str(), "RELEASE.json", "VERSION"].iter().all(|file| fs::remove_file(dir.join(file)).is_ok())
            && fs::remove_dir(&dir).is_ok()
        {
            removed.push(dir);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::{sweep_stale_at, DownloadState};
    use std::sync::Mutex;

    struct Profile(PathBuf);

    impl Profile {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("consilium-sweep-test-{}", uuid::Uuid::new_v4()));
            fs::create_dir(&root).unwrap();
            let data = root.canonicalize().unwrap();
            fs::create_dir(data.join("update")).unwrap();
            fs::write(data.join("update-source.json"), br#"{"repository":"alice/app"}"#).unwrap();
            Self(data)
        }

        fn package(&self, asset: &str, version: &str) -> PathBuf {
            let dir = self.0.join("update").join(format!("download-{}", uuid::Uuid::new_v4()));
            fs::create_dir(&dir).unwrap();
            fs::write(dir.join(asset), b"test package").unwrap();
            fs::write(dir.join("VERSION"), format!("{version}\n")).unwrap();
            let hash = release_stage::digest(&dir.join(asset)).unwrap();
            let receipt = release_stage::Receipt {
                repository: "alice/app".into(),
                build: crate::build_id::Build { version: version.into(), ..Default::default() },
                asset: asset.into(),
                payload_sha256: hash.clone(),
                download_sha256: hash,
            };
            fs::write(dir.join("RELEASE.json"), serde_json::to_vec(&receipt).unwrap()).unwrap();
            dir
        }

        fn after_a_day(&self) -> Vec<PathBuf> {
            sweep_stale_at(&self.0, &Mutex::default(), SystemTime::now() + IDLE + Duration::from_secs(60))
        }
    }

    impl Drop for Profile {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn orphaned_downloads_wait_for_age_and_idle_installer_and_downloader() {
        let profile = Profile::new();
        let update = profile.0.join("update");
        for asset in PACKAGES {
            let dir = profile.package(asset, "0.0.1");
            assert!(sweep_stale_at(&profile.0, &Mutex::default(), SystemTime::now()).is_empty());
            let busy = Mutex::new(DownloadState { active: 1, ..Default::default() });
            assert!(sweep_stale_at(&profile.0, &busy, SystemTime::now() + IDLE * 2).is_empty());
            fs::write(update.join("installing.lock"), "held").unwrap();
            assert!(profile.after_a_day().is_empty());
            assert!(dir.join(asset).exists());
            fs::remove_file(update.join("installing.lock")).unwrap();
            assert_eq!(profile.after_a_day(), std::slice::from_ref(&dir));
            assert!(!dir.exists());
        }
    }

    #[test]
    fn orphaned_downloads_keep_unverified_newer_and_recovery_material() {
        let profile = Profile::new();
        let asset = PACKAGES[0];
        let make = || profile.package(asset, "0.0.1");
        let changed = make();
        fs::write(changed.join(asset), b"substitute").unwrap();
        fs::write(make().join("VERSION"), "0.0.2\n").unwrap();
        fs::remove_file(make().join("RELEASE.json")).unwrap();
        fs::write(make().join("notes.txt"), "mine").unwrap();
        fs::hard_link(make().join(asset), profile.0.join("linked-package")).unwrap();
        fs::File::options().write(true).open(make().join(asset)).unwrap()
            .set_modified(SystemTime::now() + Duration::from_secs(3600)).unwrap();
        profile.package(asset, "999.0.0");
        profile.package("consilium", "0.0.1");
        let update = profile.0.join("update");
        for prefix in ["windows-install-", "install-", "superseded-", "download-backup-"] {
            fs::rename(make(), update.join(format!("{prefix}{}", uuid::Uuid::new_v4()))).unwrap();
        }
        let previous = make();
        fs::rename(&previous, update.join("download-00000000-0000-0000-0000-000000000000")).unwrap();
        let entries = fs::read_dir(&update).unwrap().count();
        assert!(profile.after_a_day().is_empty());
        assert_eq!(fs::read_dir(&update).unwrap().count(), entries);
        assert_eq!(fs::read(changed.join(asset)).unwrap(), b"substitute");

        let other_source = make();
        fs::write(profile.0.join("update-source.json"), br#"{"repository":"bob/app"}"#).unwrap();
        assert!(profile.after_a_day().is_empty());
        assert!(other_source.join(asset).exists());
    }

    #[cfg(unix)]
    #[test]
    fn orphaned_downloads_do_not_follow_links_to_a_valid_package() {
        let profile = Profile::new();
        let dir = profile.package(PACKAGES[0], "0.0.1");
        let outside = profile.0.join("elsewhere");
        fs::rename(&dir, &outside).unwrap();
        std::os::unix::fs::symlink(&outside, &dir).unwrap();
        assert!(profile.after_a_day().is_empty());
        assert!(dir.is_symlink() && outside.join(PACKAGES[0]).is_file());
    }
}
