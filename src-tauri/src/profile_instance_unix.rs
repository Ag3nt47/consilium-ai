//! One GUI owner per resolved profile directory on Unix.
//!
//! The persistent lock file is never deleted: unlinking it could let a second opener lock a
//! different inode at the same path. Dropping the guard, including at process exit, releases it.

use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};

const LOCK_NAME: &str = "gui-instance.lock";

#[derive(Debug)]
#[must_use = "keep this guard alive until the GUI shuts down"]
pub struct ProfileInstance {
    profile: PathBuf,
    _lock: File,
}

#[derive(Debug)]
#[must_use = "handle duplicate launches before initializing the GUI"]
pub enum Acquisition {
    Acquired(ProfileInstance),
    Busy { profile: PathBuf },
}

impl ProfileInstance {
    pub fn acquire(profile: &Path) -> io::Result<Acquisition> {
        std::fs::create_dir_all(profile)?;
        let profile = std::fs::canonicalize(profile)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(profile.join(LOCK_NAME))?;
        match lock.try_lock() {
            Ok(()) => Ok(Acquisition::Acquired(Self {
                profile,
                _lock: lock,
            })),
            Err(TryLockError::WouldBlock) => Ok(Acquisition::Busy { profile }),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }

    pub fn profile(&self) -> &Path {
        &self.profile
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "consilium-profile-instance-{}-{}",
                std::process::id(),
                uuid::Uuid::new_v4()
            ));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn same_profile_is_busy_until_guard_drops() {
        let scratch = Scratch::new();
        let owner = match ProfileInstance::acquire(&scratch.0).unwrap() {
            Acquisition::Acquired(owner) => owner,
            Acquisition::Busy { .. } => panic!("new profile was unexpectedly busy"),
        };
        assert!(matches!(
            ProfileInstance::acquire(&scratch.0).unwrap(),
            Acquisition::Busy { profile } if profile == owner.profile()
        ));
        let lock = owner.profile().join(LOCK_NAME);
        drop(owner);
        assert!(lock.is_file());
        assert!(matches!(
            ProfileInstance::acquire(&scratch.0).unwrap(),
            Acquisition::Acquired(_)
        ));
    }
}
