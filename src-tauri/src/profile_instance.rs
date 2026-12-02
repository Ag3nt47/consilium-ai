//! One Windows GUI process for each physical profile folder.
//!
//! The directory's file ID, rather than the spelling of its path, names the kernel objects.
//! Case, relative paths and junctions therefore cannot turn one store into two instances.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
#[cfg(test)]
use std::time::Duration;
#[cfg(test)]
use windows_sys::Win32::Foundation::WAIT_TIMEOUT;
use windows_sys::Win32::Foundation::{
    GetLastError, ERROR_ALREADY_EXISTS, ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED, HANDLE,
    WAIT_OBJECT_0,
};
use windows_sys::Win32::Storage::FileSystem::{
    FileIdInfo, GetFileInformationByHandle, GetFileInformationByHandleEx,
    BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, FILE_ID_INFO, FILE_SHARE_READ,
    FILE_SHARE_WRITE,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, CreateMutexW, SetEvent, WaitForSingleObject,
};

pub enum Claim {
    Primary(Instance),
    Secondary,
}

/// Closing the final mutex handle releases the admission lock. It is not thread-owned.
/// Keep the directory open too, so its identity cannot be deleted and reused while we run.
pub struct Instance {
    _directory: File,
    _mutex: OwnedHandle,
    activation: Arc<OwnedHandle>,
    stopping: Arc<AtomicBool>,
    listener: Option<JoinHandle<()>>,
}

fn owned(raw: HANDLE) -> io::Result<OwnedHandle> {
    if raw.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the successful Create* call transferred this unique handle to us.
    Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}

fn folder_key(directory: &File) -> io::Result<String> {
    let mut identity = FILE_ID_INFO::default();
    // SAFETY: the live directory handle and correctly sized output buffer remain valid.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            directory.as_raw_handle(),
            FileIdInfo,
            (&mut identity as *mut FILE_ID_INFO).cast(),
            std::mem::size_of::<FILE_ID_INFO>() as u32,
        )
    };
    if ok != 0 && identity.FileId.Identifier != [0; 16] {
        let id: String = identity
            .FileId
            .Identifier
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        return Ok(format!(
            "Global\\Consilium.Profile.v1.id128.{:016x}.{id}",
            identity.VolumeSerialNumber
        ));
    }
    let error = io::Error::last_os_error();
    if ok == 0
        && !matches!(error.raw_os_error(), Some(code) if code == ERROR_INVALID_PARAMETER as i32 || code == ERROR_NOT_SUPPORTED as i32)
    {
        return Err(error);
    }
    // FAT/exFAT do not implement FileIdInfo. Their classic directory index is stable while
    // this non-delete-shared handle remains open. ReFS keeps its full 128-bit identity above.
    let mut classic = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the same live handle and correctly typed output buffer remain valid.
    if unsafe { GetFileInformationByHandle(directory.as_raw_handle(), &mut classic) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let index = (u64::from(classic.nFileIndexHigh) << 32) | u64::from(classic.nFileIndexLow);
    if index == 0 {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "the profile filesystem did not supply a stable directory identity",
        ));
    }
    Ok(format!(
        "Global\\Consilium.Profile.v1.id64.{:08x}.{index:016x}",
        classic.dwVolumeSerialNumber
    ))
}

/// Called before assets or the engine touch a profile. Errors never admit an unguarded GUI.
pub fn claim(profile: &Path) -> io::Result<Claim> {
    fs::create_dir_all(profile)?;
    let profile = fs::canonicalize(profile)?;
    let directory = OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        // Deny deletion of the profile root while its identity owns the lock.
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .open(profile)?;
    let key = folder_key(&directory)?;
    // Open the activation event before the mutex. Concurrent cold launches then share an
    // event even if the eventual primary has not started its listener yet.
    let event_name = wide(&format!("{key}.activate"));
    // SAFETY: names are NUL-terminated; default security, auto-reset and no inherited handle.
    let activation = owned(unsafe { CreateEventW(std::ptr::null(), 0, 0, event_name.as_ptr()) })?;
    let mutex_name = wide(&format!("{key}.mutex"));
    // SAFETY: as above. No initial owner: its lifetime, not thread ownership, is the lock.
    let raw_mutex = unsafe { CreateMutexW(std::ptr::null(), 0, mutex_name.as_ptr()) };
    // Save this immediately: converting handles must not overwrite CreateMutexW's status.
    let existed = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    let mutex = owned(raw_mutex)?;
    if existed {
        // SAFETY: activation is a live event handle. Its signal persists until a waiter starts.
        if unsafe { SetEvent(activation.as_raw_handle()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        return Ok(Claim::Secondary);
    }
    Ok(Claim::Primary(Instance {
        _directory: directory,
        _mutex: mutex,
        activation: Arc::new(activation),
        stopping: Arc::new(AtomicBool::new(false)),
        listener: None,
    }))
}

impl Instance {
    /// Queue UI work from this callback; it runs on a dedicated event-waiting thread.
    pub fn on_activation(&mut self, callback: impl Fn() + Send + 'static) -> io::Result<()> {
        if self.listener.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "activation listener already started",
            ));
        }
        let event = self.activation.clone();
        let stopping = self.stopping.clone();
        self.listener = Some(
            thread::Builder::new()
                .name("profile-activation".into())
                .spawn(move || {
                    loop {
                        // SAFETY: the event's Arc keeps its handle live throughout the wait.
                        let result =
                            unsafe { WaitForSingleObject(event.as_raw_handle(), u32::MAX) };
                        if stopping.load(Ordering::Acquire) || result != WAIT_OBJECT_0 {
                            break;
                        }
                        callback();
                    }
                })?,
        );
        Ok(())
    }

    #[cfg(test)]
    fn wait_for_activation(&self, timeout: Duration) -> io::Result<bool> {
        let millis = timeout.as_millis().min(u128::from(u32::MAX - 1)) as u32;
        // SAFETY: this instance owns the event throughout the wait.
        match unsafe { WaitForSingleObject(self.activation.as_raw_handle(), millis) } {
            WAIT_OBJECT_0 => Ok(true),
            WAIT_TIMEOUT => Ok(false),
            _ => Err(io::Error::last_os_error()),
        }
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        // SAFETY: wake the listener before joining it, and close the handles only afterwards.
        unsafe { SetEvent(self.activation.as_raw_handle()) };
        if let Some(listener) = self.listener.take() {
            let _ = listener.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::process::CommandExt;
    use std::path::PathBuf;
    use std::process::{Child, Command, Stdio};
    use std::sync::atomic::AtomicUsize;
    use std::time::{Instant, SystemTime, UNIX_EPOCH};

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let serial = NEXT.fetch_add(1, Ordering::Relaxed);
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "consilium-profile-instance-{}-{now}-{serial}",
                std::process::id()
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            assert_eq!(self.0.parent(), Some(std::env::temp_dir().as_path()));
            assert!(self
                .0
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("consilium-profile-instance-"));
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn primary(path: &Path) -> Instance {
        match claim(path).unwrap() {
            Claim::Primary(instance) => instance,
            Claim::Secondary => panic!("expected a primary instance"),
        }
    }

    #[test]
    fn aliases_share_one_lock_and_different_profiles_coexist() {
        let scratch = Scratch::new();
        let profile = scratch.0.join("Profile");
        let _first = primary(&profile);
        let aliases = [
            profile.clone(),
            profile.join("..\\Profile"),
            fs::canonicalize(&profile).unwrap(),
        ];
        for alias in aliases {
            assert!(
                matches!(claim(&alias).unwrap(), Claim::Secondary),
                "{}",
                alias.display()
            );
        }
        let case_variant = scratch.0.join("PROFILE");
        if case_variant.is_dir() {
            assert!(matches!(claim(&case_variant).unwrap(), Claim::Secondary));
        } else {
            // Windows also permits directories explicitly marked case-sensitive. Their
            // distinct file IDs must coexist instead of being conflated by lowercasing.
            let _case_distinct = primary(&case_variant);
        }
        let _other = primary(&scratch.0.join("Other"));
    }

    #[test]
    fn activation_is_queued_before_listener_and_drop_releases_lock() {
        let scratch = Scratch::new();
        let mut first = primary(&scratch.0);
        assert!(matches!(claim(&scratch.0).unwrap(), Claim::Secondary));
        let (tx, rx) = std::sync::mpsc::channel();
        first
            .on_activation(move || {
                let _ = tx.send(());
            })
            .unwrap();
        rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(rx.recv_timeout(Duration::from_millis(50)).is_err());
        drop(first);
        let _replacement = primary(&scratch.0);
    }

    #[test]
    fn an_invalid_profile_is_never_admitted() {
        let scratch = Scratch::new();
        let path = scratch.0.join("file");
        fs::write(&path, "not a directory").unwrap();
        assert!(claim(&path).is_err());
    }

    const CHILD_PROFILE: &str = "CONSILIUM_PROFILE_INSTANCE_TEST_PROFILE";
    const CHILD_RESULT: &str = "CONSILIUM_PROFILE_INSTANCE_TEST_RESULT";
    const CHILD_START: &str = "CONSILIUM_PROFILE_INSTANCE_TEST_START";
    const CHILD_RELEASE: &str = "CONSILIUM_PROFILE_INSTANCE_TEST_RELEASE";

    fn wait_file(path: &Path) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !path.is_file() {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {}",
                path.display()
            );
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn write_result(path: &Path, result: &str) {
        let pending = path.with_extension("pending");
        fs::write(&pending, result).unwrap();
        fs::rename(pending, path).unwrap();
    }

    struct TestChild(Child);

    impl TestChild {
        fn finish(&mut self) {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                if let Some(status) = self.0.try_wait().unwrap() {
                    assert!(status.success(), "child failed: {status}");
                    return;
                }
                assert!(Instant::now() < deadline, "child did not exit");
                thread::sleep(Duration::from_millis(10));
            }
        }
    }

    impl Drop for TestChild {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn child(profile: &Path, result: &Path, start: &Path, release: &Path) -> TestChild {
        TestChild(
            Command::new(std::env::current_exe().unwrap())
                .args([
                    "--ignored",
                    "--exact",
                    "profile_instance::tests::child_profile_claim",
                    "--nocapture",
                ])
                .env(CHILD_PROFILE, profile)
                .env(CHILD_RESULT, result)
                .env(CHILD_START, start)
                .env(CHILD_RELEASE, release)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(0x08000000)
                .spawn()
                .unwrap(),
        )
    }

    #[test]
    #[ignore = "launched by the process tests"]
    fn child_profile_claim() {
        let Some(profile) = std::env::var_os(CHILD_PROFILE) else {
            return;
        };
        let result = PathBuf::from(std::env::var_os(CHILD_RESULT).unwrap());
        wait_file(&PathBuf::from(std::env::var_os(CHILD_START).unwrap()));
        match claim(Path::new(&profile)).unwrap() {
            Claim::Primary(instance) => {
                write_result(&result, "primary");
                wait_file(&PathBuf::from(std::env::var_os(CHILD_RELEASE).unwrap()));
                assert!(instance
                    .wait_for_activation(Duration::from_secs(3))
                    .unwrap());
            }
            Claim::Secondary => write_result(&result, "secondary"),
        }
    }

    #[test]
    fn simultaneous_processes_exclude_one_another_and_release_on_exit() {
        let scratch = Scratch::new();
        let profile = scratch.0.join("new-profile");
        let start = scratch.0.join("start");
        let release = scratch.0.join("release");
        let a_result = scratch.0.join("a-result");
        let b_result = scratch.0.join("b-result");
        let mut a = child(&profile, &a_result, &start, &release);
        let mut b = child(&profile, &b_result, &start, &release);
        fs::write(&start, "go").unwrap();
        wait_file(&a_result);
        wait_file(&b_result);
        let mut results = [
            fs::read_to_string(a_result).unwrap(),
            fs::read_to_string(b_result).unwrap(),
        ];
        results.sort();
        assert_eq!(results, ["primary", "secondary"]);
        fs::write(release, "go").unwrap();
        a.finish();
        b.finish();
        let _replacement = primary(&profile);
    }

    #[test]
    fn terminating_the_primary_does_not_leave_a_stale_lock() {
        let scratch = Scratch::new();
        let profile = scratch.0.join("profile");
        let start = scratch.0.join("start");
        let result = scratch.0.join("result");
        let mut first = child(&profile, &result, &start, &scratch.0.join("never-release"));
        fs::write(start, "go").unwrap();
        wait_file(&result);
        assert_eq!(fs::read_to_string(result).unwrap(), "primary");
        assert!(matches!(claim(&profile).unwrap(), Claim::Secondary));
        first.0.kill().unwrap();
        first.0.wait().unwrap();
        let _replacement = primary(&profile);
    }
}
