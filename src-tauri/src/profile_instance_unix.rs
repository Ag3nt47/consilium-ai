//! One GUI owner per resolved profile directory on Unix.
//!
//! The persistent lock file is never deleted: unlinking it could let a second opener lock a
//! different inode at the same path. Dropping the guard, including at process exit, releases it.

use sha2::{Digest, Sha256};
use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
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
    lock: File,
    creator_pid: u32,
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
                let activation = if activate {
                    match Activation::bind(&profile) {
                        Ok(activation) => Some(activation),
                        Err(error) => {
                            // Admission protects the store; focusing a duplicate is convenience.
                            // A hostile or broken runtime socket must never prevent the GUI from
                            // starting after it has safely acquired the profile.
                            eprintln!("Consilium duplicate-launch focus unavailable: {error}");
                            None
                        }
                    }
                } else {
                    None
                };
                Ok(Acquisition::Acquired(Self {
                    profile,
                    activation,
                    lock,
                    creator_pid: std::process::id(),
                }))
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
        match self.activation.as_mut() {
            Some(activation) => activation.listen(callback),
            None => Ok(()),
        }
    }
}

impl Drop for ProfileInstance {
    fn drop(&mut self) {
        if self.creator_pid == std::process::id() {
            // Close our activation socket before admitting a new GUI. Its path is shared.
            drop(self.activation.take());
            // A concurrent fork may still hold a copy of this descriptor after we close ours.
            // Only the original process may release its lease explicitly.
            let _ = self.lock.unlock();
        }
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
    fn private_runtime_dir() -> io::Result<PathBuf> {
        #[cfg(target_os = "linux")]
        let preferred = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
        #[cfg(target_os = "macos")]
        let preferred = std::env::var_os("TMPDIR").map(PathBuf::from);
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        let preferred: Option<PathBuf> = None;

        let owner = unsafe { libc::geteuid() };
        let private = |path: &Path| {
            let metadata = std::fs::symlink_metadata(path)?;
            if !metadata.file_type().is_dir()
                || metadata.uid() != owner
                || metadata.mode() & 0o077 != 0
            {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    format!("runtime directory is not private to this user: {}", path.display()),
                ));
            }
            Ok(path.to_path_buf())
        };
        if let Some(preferred) = preferred {
            if let Ok(path) = private(&preferred) {
                return Ok(path);
            }
        }

        let fallback = PathBuf::from(format!("/tmp/consilium-runtime-{owner}"));
        match std::fs::create_dir(&fallback) {
            Ok(()) => std::fs::set_permissions(&fallback, std::fs::Permissions::from_mode(0o700))?,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
        private(&fallback)
    }

    fn path(profile: &Path) -> io::Result<PathBuf> {
        let digest = Sha256::digest(profile.as_os_str().as_encoded_bytes());
        let key: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        let path = Self::private_runtime_dir()?.join(format!("consilium-{}.sock", &key[..16]));
        // sockaddr_un.sun_path is 104 bytes on macOS, including the trailing NUL.
        if path.as_os_str().as_encoded_bytes().len() >= 104 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("GUI activation path is too long: {}", path.display()),
            ));
        }
        Ok(path)
    }

    fn bind(profile: &Path) -> io::Result<Self> {
        let path = Self::path(profile)?;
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
        let Ok(path) = Self::path(profile) else { return };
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
    fn dropping_the_owner_unlocks_even_when_an_inherited_descriptor_is_still_open() {
        let scratch = Scratch::new();
        let owner = match ProfileInstance::acquire(&scratch.0).unwrap() {
            Acquisition::Acquired(owner) => owner,
            Acquisition::Busy { .. } => panic!("new profile was unexpectedly busy"),
        };
        let inherited = owner.lock.try_clone().unwrap();
        drop(owner);
        let next = match ProfileInstance::acquire(&scratch.0).unwrap() {
            Acquisition::Acquired(owner) => owner,
            Acquisition::Busy { .. } => panic!("released profile still busy while a duplicate descriptor is open"),
        };
        drop(inherited);
        assert!(matches!(
            ProfileInstance::acquire(&scratch.0).unwrap(),
            Acquisition::Busy { .. }
        ));
        drop(next);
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

    #[test]
    fn a_blocked_focus_socket_never_blocks_profile_admission() {
        let scratch = Scratch::new();
        let profile = std::fs::canonicalize(&scratch.0).unwrap();
        let socket = Activation::path(&profile).unwrap();
        std::fs::write(&socket, b"occupied by a non-socket").unwrap();

        let mut owner = match ProfileInstance::acquire_for_gui(&profile).unwrap() {
            Acquisition::Acquired(owner) => owner,
            Acquisition::Busy { .. } => panic!("new profile was unexpectedly busy"),
        };
        owner.on_activation(|| panic!("no listener should exist")).unwrap();
        assert!(matches!(
            ProfileInstance::acquire(&profile).unwrap(),
            Acquisition::Busy { .. }
        ));

        drop(owner);
        std::fs::remove_file(socket).unwrap();
    }
}
