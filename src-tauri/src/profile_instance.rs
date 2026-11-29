//! One GUI owner per resolved data directory. Terminal commands do not take this lock.
//!
//! Keep the acquired guard alive until GUI shutdown. The operating system releases the lock
//! when the handle closes, including on process exit. The lock file deliberately remains on
//! disk: deleting it could let another opener lock a different file at the same path.
//! Focus requests and restart/update handoffs belong to the caller.

use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};

const LOCK_NAME: &str = "gui-instance.lock";

/// A live, exclusive GUI claim for one canonical profile directory.
#[derive(Debug)]
#[must_use = "keep this guard alive until the GUI shuts down"]
pub struct ProfileInstance {
    profile: PathBuf,
    _lock: File,
}

/// Contention is a normal duplicate launch; filesystem/locking failures remain I/O errors.
#[derive(Debug)]
#[must_use = "handle duplicate launches before initializing the GUI or its engine"]
pub enum Acquisition {
    Acquired(ProfileInstance),
    Busy { profile: PathBuf },
}

impl ProfileInstance {
    /// Creates the resolved profile if necessary and tries its persistent lock file once.
    ///
    /// Resolve any environment/default profile selection before calling this function. Relative
    /// paths and existing symlink aliases are canonicalized, so callers addressing the same
    /// directory contend on the same file. Only `WouldBlock` becomes `Busy`; permission errors,
    /// invalid paths and unsupported locking are returned unchanged.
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

    /// The identity to use for profile-scoped focus IPC and restart/update coordination.
    pub fn profile(&self) -> &Path {
        &self.profile
    }
}

/// Keep canonical identity while using a DOS/UNC spelling understood by Windows PowerShell 5.1.
/// Its filesystem provider cannot use the verbatim prefixes returned by `canonicalize`.
#[cfg(windows)]
pub(crate) fn windows_path(path: &Path) -> PathBuf {
    use std::path::{Component, Prefix};
    let mut components = path.components();
    let Some(Component::Prefix(prefix)) = components.next() else {
        return path.to_path_buf();
    };
    let mut result = match prefix.kind() {
        Prefix::VerbatimDisk(drive) => PathBuf::from(format!("{}:\\", char::from(drive))),
        Prefix::VerbatimUNC(server, share) => {
            let mut result = PathBuf::from(r"\\");
            result.push(server);
            result.push(share);
            result
        }
        _ => return path.to_path_buf(),
    };
    for component in components {
        if component != Component::RootDir {
            result.push(component.as_os_str());
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Output, Stdio};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Barrier};
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    #[cfg(windows)]
    #[test]
    fn windows_profile_paths_keep_disk_and_unc_identity_without_verbatim_prefixes() {
        assert_eq!(
            windows_path(Path::new(r"\\?\C:\Users\A B\profile")),
            Path::new(r"C:\Users\A B\profile")
        );
        assert_eq!(
            windows_path(Path::new(r"\\?\UNC\server\share\profile")),
            Path::new(r"\\server\share\profile")
        );
        assert_eq!(
            windows_path(Path::new(r"C:\profile")),
            Path::new(r"C:\profile")
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_canonical_profile_can_be_used_by_the_windows_powershell_filesystem_provider() {
        use std::os::windows::process::CommandExt;
        let scratch = Scratch::new();
        let canonical = std::fs::canonicalize(&scratch.0).unwrap();
        let normal = windows_path(&canonical);
        assert_eq!(std::fs::canonicalize(&normal).unwrap(), canonical);
        let quoted = normal.to_str().unwrap().replace('\'', "''");
        let output = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                &format!(
                    "$ErrorActionPreference='Stop'; Join-Path -Path '{quoted}' -ChildPath 'probe'"
                ),
            ])
            .creation_flags(0x0800_0000)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            Path::new(String::from_utf8_lossy(&output.stdout).trim()),
            normal.join("probe")
        );
    }

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "consilium-profile-instance-{}-{stamp}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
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

    fn acquired(profile: &Path) -> ProfileInstance {
        match ProfileInstance::acquire(profile).unwrap() {
            Acquisition::Acquired(guard) => guard,
            Acquisition::Busy { profile } => {
                panic!("unexpected busy profile: {}", profile.display())
            }
        }
    }

    #[test]
    fn same_profile_is_busy_and_reports_its_canonical_identity() {
        let scratch = Scratch::new();
        let owner = acquired(&scratch.0);
        match ProfileInstance::acquire(&scratch.0).unwrap() {
            Acquisition::Busy { profile } => assert_eq!(profile, owner.profile()),
            Acquisition::Acquired(_) => panic!("a second GUI acquired the same profile"),
        }
    }

    #[test]
    fn path_aliases_contend_on_the_same_profile() {
        let scratch = Scratch::new();
        let profile = scratch.0.join("profile");
        let owner = acquired(&profile);
        let alias = profile.join("child").join("..").join(".");
        match ProfileInstance::acquire(&alias).unwrap() {
            Acquisition::Busy { profile } => assert_eq!(profile, owner.profile()),
            Acquisition::Acquired(_) => panic!("a path alias bypassed the profile lock"),
        }
    }

    #[cfg(unix)]
    #[test]
    fn symlink_aliases_contend_on_the_same_profile() {
        let scratch = Scratch::new();
        let owner = acquired(&scratch.0.join("profile"));
        let alias = scratch.0.join("alias");
        std::os::unix::fs::symlink(owner.profile(), &alias).unwrap();
        assert!(matches!(
            ProfileInstance::acquire(&alias).unwrap(),
            Acquisition::Busy { profile } if profile == owner.profile()
        ));
    }

    #[test]
    fn separate_profiles_are_independent() {
        let scratch = Scratch::new();
        let first = acquired(&scratch.0.join("first"));
        let second = acquired(&scratch.0.join("second"));
        assert_ne!(first.profile(), second.profile());
    }

    #[test]
    fn dropping_the_guard_releases_the_lock_but_keeps_the_file() {
        let scratch = Scratch::new();
        let owner = acquired(&scratch.0);
        let lock_path = owner.profile().join(LOCK_NAME);
        drop(owner);
        assert!(lock_path.is_file());
        let _next = acquired(&scratch.0);
    }

    #[test]
    fn stale_file_contents_are_preserved_and_do_not_mean_busy() {
        let scratch = Scratch::new();
        let lock_path = scratch.0.join(LOCK_NAME);
        std::fs::write(&lock_path, b"left behind by a previous process").unwrap();
        let owner = acquired(&scratch.0);
        // Windows also prevents reads through another handle while the file is locked.
        drop(owner);
        assert_eq!(
            std::fs::read(&lock_path).unwrap(),
            b"left behind by a previous process"
        );
        assert!(lock_path.is_file());
    }

    #[test]
    fn invalid_profile_is_an_io_error_not_a_duplicate_launch() {
        let scratch = Scratch::new();
        let file = scratch.0.join("not-a-directory");
        std::fs::write(&file, b"existing file").unwrap();
        assert!(ProfileInstance::acquire(&file).is_err());
    }

    #[test]
    fn an_unopenable_lock_file_is_an_io_error_not_busy() {
        let scratch = Scratch::new();
        std::fs::create_dir(scratch.0.join(LOCK_NAME)).unwrap();
        assert!(ProfileInstance::acquire(&scratch.0).is_err());
    }

    #[test]
    fn concurrent_openers_have_exactly_one_owner() {
        let scratch = Scratch::new();
        let barrier = Arc::new(Barrier::new(6));
        let threads: Vec<_> = (0..6)
            .map(|_| {
                let profile = scratch.0.clone();
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    let result = ProfileInstance::acquire(&profile);
                    // Keep any winning guard until every contender has tried to acquire.
                    barrier.wait();
                    matches!(result.unwrap(), Acquisition::Acquired(_))
                })
            })
            .collect();
        let owners = threads
            .into_iter()
            .map(|thread| usize::from(thread.join().unwrap()))
            .sum::<usize>();
        assert_eq!(owners, 1);
        let _after_contention = acquired(&scratch.0);
    }

    fn subprocess(profile: &Path, mode: &str) -> Output {
        // The harness name omits the crate prefix, whether this module is compiled by itself
        // or included in consilium_lib. Select only the explicitly gated helper, never the suite.
        let module = module_path!().split_once("::").unwrap().1;
        let test_name = format!("{module}::subprocess_probe");
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["--exact", &test_name, "--ignored", "--nocapture"])
            .env("CONSILIUM_PROFILE_LOCK_TEST_DIR", profile)
            .env("CONSILIUM_PROFILE_LOCK_TEST_MODE", mode)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let mut child = command.spawn().unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match child.try_wait() {
                Ok(Some(_)) => return child.wait_with_output().unwrap(),
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                result => {
                    let _ = child.kill();
                    let output = child.wait_with_output().unwrap();
                    panic!("selected profile-lock probe did not finish: {result:?}; {output:?}");
                }
            }
        }
    }

    #[test]
    fn another_process_sees_the_held_profile_as_busy() {
        let scratch = Scratch::new();
        let _owner = acquired(&scratch.0);
        let output = subprocess(&scratch.0, "expect-busy");
        assert!(output.status.success(), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stdout).contains("PROFILE_LOCK_BUSY_CONFIRMED"));
    }

    #[test]
    fn process_exit_releases_the_lock_without_running_destructors() {
        let scratch = Scratch::new();
        let output = subprocess(&scratch.0, "exit-while-holding");
        assert!(output.status.success(), "{output:?}");
        // This marker proves the selected test actually acquired the lock before exiting.
        assert_eq!(
            std::fs::read(scratch.0.join("probe-acquired")).unwrap(),
            b"acquired"
        );
        assert!(scratch.0.join(LOCK_NAME).is_file());
        let _after_exit = acquired(&scratch.0);
    }

    #[test]
    #[ignore = "selected subprocess probe; requires an explicit temporary profile and mode"]
    fn subprocess_probe() {
        let profile = std::env::var_os("CONSILIUM_PROFILE_LOCK_TEST_DIR")
            .expect("the probe requires an explicitly selected temporary profile");
        let mode = std::env::var("CONSILIUM_PROFILE_LOCK_TEST_MODE")
            .expect("the probe requires an explicitly selected mode");
        let profile = Path::new(&profile);
        match mode.as_str() {
            "expect-busy" => {
                assert!(matches!(
                    ProfileInstance::acquire(profile).unwrap(),
                    Acquisition::Busy { .. }
                ));
                println!("PROFILE_LOCK_BUSY_CONFIRMED");
            }
            "exit-while-holding" => {
                let _owner = acquired(profile);
                std::fs::write(profile.join("probe-acquired"), b"acquired").unwrap();
                std::process::exit(0); // Deliberately skips the guard's destructor.
            }
            _ => panic!("unrecognized profile-lock probe mode"),
        }
    }
}
