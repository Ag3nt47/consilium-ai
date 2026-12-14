//! One GUI owner per resolved profile directory on Unix.
//!
//! The persistent lock file is never deleted: unlinking it could let a second opener lock a
//! different inode at the same path. Dropping the guard, including at process exit, releases it.

use sha2::{Digest, Sha256};
use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::UnixDatagram;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

const LOCK_NAME: &str = "gui-instance.lock";

#[derive(Debug)]
#[must_use = "keep this guard alive until the GUI shuts down"]
pub struct ProfileInstance {
    profile: PathBuf,
    activation: Option<Activation>,
    // Drop the activation socket before releasing admission, so a new owner cannot bind and then
    // have this process unlink its live socket.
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
        Self::acquire_mode(profile, false)
    }

    /// Acquire the GUI lifetime lock and prepare a private activation channel. A duplicate GUI
    /// launch signals the existing owner before returning `Busy`; updater probes deliberately use
    /// `acquire` so checking whether the profile is free never steals focus.
    pub fn acquire_for_gui(profile: &Path) -> io::Result<Acquisition> {
        Self::acquire_mode(profile, true)
    }

    fn acquire_mode(profile: &Path, activate: bool) -> io::Result<Acquisition> {
        std::fs::create_dir_all(profile)?;
        let profile = std::fs::canonicalize(profile)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(profile.join(LOCK_NAME))?;
        match lock.try_lock() {
            Ok(()) => {
                let activation = activate.then(|| Activation::bind(&profile)).transpose()?;
                Ok(Acquisition::Acquired(Self { profile, activation, _lock: lock }))
            }
            Err(TryLockError::WouldBlock) => {
                if activate {
                    Activation::notify(&profile);
                }
                Ok(Acquisition::Busy { profile })
            }
            Err(TryLockError::Error(error)) => Err(error),
        }
    }

    pub fn profile(&self) -> &Path {
        &self.profile
    }

    pub fn on_activation(&mut self, callback: impl Fn() + Send + 'static) -> io::Result<()> {
        self.activation
            .as_mut()
            .ok_or_else(|| io::Error::other("this profile lock has no GUI activation channel"))?
            .listen(callback)
    }
}

#[derive(Debug)]
struct Activation {
    socket: UnixDatagram,
    path: PathBuf,
    stopping: Arc<AtomicBool>,
    listener: Option<JoinHandle<()>>,
}

impl Activation {
    fn path(profile: &Path) -> PathBuf {
        let digest = Sha256::digest(profile.as_os_str().as_encoded_bytes());
        let key: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        // AF_UNIX paths are only 104 bytes on macOS. `/tmp` keeps the fixed, profile-derived name
        // below that limit even when CONSILIUM_DATA itself is deeply nested.
        PathBuf::from(format!("/tmp/consilium-gui-{key}.sock"))
    }

    fn bind(profile: &Path) -> io::Result<Self> {
        let path = Self::path(profile);
        match std::fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.file_type().is_socket() => std::fs::remove_file(&path)?,
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!("GUI activation path is not a socket: {}", path.display()),
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        let socket = UnixDatagram::bind(&path)?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        socket.set_read_timeout(Some(Duration::from_millis(100)))?;
        Ok(Self {
            socket,
            path,
            stopping: Arc::new(AtomicBool::new(false)),
            listener: None,
        })
    }

    fn notify(profile: &Path) {
        let path = Self::path(profile);
        // A concurrent primary may hold the file lock just before binding its socket. Give that
        // narrow startup window a bounded chance to finish; failure still closes this duplicate.
        for _ in 0..20 {
            let Ok(socket) = UnixDatagram::unbound() else { return };
            match socket.send_to(&[1], &path) {
                Ok(_) => return,
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::NotFound
                            | io::ErrorKind::ConnectionRefused
                            | io::ErrorKind::WouldBlock
                    ) =>
                {
                    thread::sleep(Duration::from_millis(25));
                }
                Err(_) => return,
            }
        }
    }

    fn listen(&mut self, callback: impl Fn() + Send + 'static) -> io::Result<()> {
        if self.listener.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "GUI activation listener is already running",
            ));
        }
        let socket = self.socket.try_clone()?;
        let stopping = Arc::clone(&self.stopping);
        self.listener = Some(thread::Builder::new().name("profile-activation".into()).spawn(
            move || {
                let mut signal = [0_u8; 1];
                while !stopping.load(Ordering::Acquire) {
                    match socket.recv(&mut signal) {
                        Ok(1) if !stopping.load(Ordering::Acquire) => callback(),
                        Ok(_) => {}
                        Err(error)
                            if matches!(
                                error.kind(),
                                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                            ) => {}
                        Err(_) => break,
                    }
                }
            },
        )?);
        Ok(())
    }
}

impl Drop for Activation {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        if let Some(listener) = self.listener.take() {
            let _ = listener.join();
        }
        let _ = std::fs::remove_file(&self.path);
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

    #[test]
    fn duplicate_gui_launch_activates_the_existing_owner() {
        let scratch = Scratch::new();
        let mut owner = match ProfileInstance::acquire_for_gui(&scratch.0).unwrap() {
            Acquisition::Acquired(owner) => owner,
            Acquisition::Busy { .. } => panic!("new profile was unexpectedly busy"),
        };
        let (sent, received) = std::sync::mpsc::channel();
        owner.on_activation(move || sent.send(()).unwrap()).unwrap();

        assert!(matches!(
            ProfileInstance::acquire_for_gui(&scratch.0).unwrap(),
            Acquisition::Busy { profile } if profile == owner.profile()
        ));
        received
            .recv_timeout(Duration::from_secs(2))
            .expect("the existing GUI did not receive the activation signal");
    }

    #[test]
    fn updater_probe_does_not_activate_the_gui() {
        let scratch = Scratch::new();
        let mut owner = match ProfileInstance::acquire_for_gui(&scratch.0).unwrap() {
            Acquisition::Acquired(owner) => owner,
            Acquisition::Busy { .. } => panic!("new profile was unexpectedly busy"),
        };
        let (sent, received) = std::sync::mpsc::channel();
        owner.on_activation(move || sent.send(()).unwrap()).unwrap();

        assert!(matches!(
            ProfileInstance::acquire(&scratch.0).unwrap(),
            Acquisition::Busy { .. }
        ));
        assert!(received.recv_timeout(Duration::from_millis(200)).is_err());
    }
}
