//! One Windows GUI process for each physical profile folder.
//!
//! The directory's file ID, rather than the spelling of its path, names the kernel objects.
//! Case, relative paths and junctions therefore cannot turn one store into two instances.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
#[cfg(test)]
use std::time::Duration;
use windows_sys::Win32::Foundation::{
    GetLastError, ERROR_ALREADY_EXISTS, ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED, HANDLE, HWND,
    LPARAM, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Storage::FileSystem::{
    FileIdInfo, GetFileInformationByHandle, GetFileInformationByHandleEx,
    BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, FILE_ID_INFO, FILE_SHARE_READ,
    FILE_SHARE_WRITE,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, CreateMutexW, GetProcessId, OpenProcess, SetEvent, WaitForSingleObject,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, EnumWindows, GetPropW, GetWindowThreadProcessId, RemovePropW,
    SetPropW,
};

pub enum Claim {
    Primary(Instance),
    Secondary,
}

/// Adapter used by the cross-platform update tests. The Windows GUI itself keeps using
/// `Instance` directly so it can publish and activate its HWND.
#[cfg(test)]
pub struct ProfileInstance {
    inner: Instance,
}

#[cfg(test)]
pub enum Acquisition {
    Acquired(ProfileInstance),
    Busy { profile: PathBuf },
}

/// Closing the final mutex handle releases the admission lock. It is not thread-owned.
/// Keep the directory open too, so its identity cannot be deleted and reused while we run.
pub struct Instance {
    _directory: File,
    profile: PathBuf,
    identity: String,
    _mutex: OwnedHandle,
    activation: Arc<OwnedHandle>,
    stopping: Arc<AtomicBool>,
    listener: Option<JoinHandle<()>>,
    window_property: Vec<u16>,
    window: Option<isize>,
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

struct WindowSearch<'a> {
    property: &'a [u16],
    window: HWND,
}

unsafe extern "system" fn find_profile_window(window: HWND, state: LPARAM) -> i32 {
    // SAFETY: EnumWindows is synchronous and receives our live, uniquely borrowed search.
    let search = unsafe { &mut *(state as *mut WindowSearch<'_>) };
    let mut pid = 0;
    // SAFETY: EnumWindows supplied the HWND; the output and NUL-terminated key are valid.
    unsafe { GetWindowThreadProcessId(window, &mut pid) };
    if pid != 0 && unsafe { GetPropW(window, search.property.as_ptr()) } as usize == pid as usize {
        search.window = window;
        return 0;
    }
    1
}

struct ForegroundOwner {
    // Pin the process object so the verified PID cannot be recycled before permission is passed.
    _process: OwnedHandle,
    pid: u32,
}

fn foreground_owner(property: &[u16]) -> Option<ForegroundOwner> {
    let mut search = WindowSearch {
        property,
        window: std::ptr::null_mut(),
    };
    // SAFETY: the callback only uses this search during the synchronous enumeration.
    unsafe {
        EnumWindows(
            Some(find_profile_window),
            (&mut search as *mut WindowSearch<'_>) as LPARAM,
        )
    };
    if search.window.is_null() {
        return None;
    }
    let mut pid = 0;
    // SAFETY: the output pointer is valid; a window destroyed since enumeration gives PID zero.
    unsafe { GetWindowThreadProcessId(search.window, &mut pid) };
    if pid == 0 {
        return None;
    }
    // SAFETY: query/synchronize rights only, no inheritance or process mutation.
    let process = owned(unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            pid,
        )
    })
    .ok()?;
    let mut current_pid = 0;
    // SAFETY: the process handle remains owned, and all HWND/property reads are revalidated.
    let matches = unsafe {
        GetProcessId(process.as_raw_handle()) == pid
            && WaitForSingleObject(process.as_raw_handle(), 0) == WAIT_TIMEOUT
            && GetWindowThreadProcessId(search.window, &mut current_pid) != 0
            && current_pid == pid
            && GetPropW(search.window, property.as_ptr()) as usize == pid as usize
    };
    matches.then_some(ForegroundOwner {
        _process: process,
        pid,
    })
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

fn profile_directory(profile: &Path) -> io::Result<(PathBuf, File)> {
    fs::create_dir_all(profile)?;
    let profile = fs::canonicalize(profile)?;
    let directory = OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        // Deny deletion while this handle is live so the identity cannot change underneath us.
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .open(&profile)?;
    Ok((profile, directory))
}

/// The exact lifetime-mutex name used by the desktop GUI for this physical profile folder.
/// Update helpers derive it while the desktop still pins the folder, then use the same name for
/// both their read-only ownership probes and their mutation critical sections.
pub(crate) fn mutex_name(profile: &Path) -> io::Result<String> {
    let (_, directory) = profile_directory(profile)?;
    Ok(format!("{}.mutex", folder_key(&directory)?))
}

/// Called before assets or the engine touch a profile. Errors never admit an unguarded GUI.
pub fn claim(profile: &Path) -> io::Result<Claim> {
    let (profile, directory) = profile_directory(profile)?;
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
    let window_property = wide(&format!("{key}.window"));
    if existed {
        if let Some(owner) = foreground_owner(&window_property) {
            // SAFETY: grant only the live process owning this profile's tagged HWND. Do this
            // before the event, so its UI callback cannot race ahead of the permission grant.
            unsafe { AllowSetForegroundWindow(owner.pid) };
        }
        // SAFETY: activation is a live event handle. Its signal persists until a waiter starts.
        if unsafe { SetEvent(activation.as_raw_handle()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        return Ok(Claim::Secondary);
    }
    Ok(Claim::Primary(Instance {
        _directory: directory,
        profile,
        identity: key,
        _mutex: mutex,
        activation: Arc::new(activation),
        stopping: Arc::new(AtomicBool::new(false)),
        listener: None,
        window_property,
        window: None,
    }))
}

#[cfg(test)]
impl ProfileInstance {
    pub fn acquire(profile: &Path) -> io::Result<Acquisition> {
        match claim(profile)? {
            Claim::Primary(inner) => Ok(Acquisition::Acquired(Self { inner })),
            Claim::Secondary => Ok(Acquisition::Busy {
                profile: fs::canonicalize(profile)?,
            }),
        }
    }

    pub fn profile(&self) -> &Path {
        self.inner.profile()
    }
}

/// Convert canonical verbatim paths to spellings understood by Windows PowerShell 5.1.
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

impl Instance {
    pub fn profile(&self) -> &Path {
        &self.profile
    }

    pub(crate) fn mutex_name(&self) -> String {
        format!("{}.mutex", self.identity)
    }

    /// Compare a possible default folder without creating it. Physical identity preserves
    /// ordinary case aliases without conflating distinct case-sensitive Windows folders.
    pub fn matches_existing_folder(&self, profile: &Path) -> io::Result<bool> {
        let directory = match OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .open(profile)
        {
            Ok(directory) => directory,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error),
        };
        if !directory.metadata()?.is_dir() {
            return Ok(false);
        }
        Ok(folder_key(&directory)? == self.identity)
    }

    /// Publish only our own main HWND, so a secondary can transfer its foreground permission
    /// to the verified owner before signaling activation. The guard removes this tag on exit.
    pub fn publish_window(&mut self, window: isize) -> io::Result<()> {
        if self.window.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "profile window already published",
            ));
        }
        let window = window as HWND;
        let mut pid = 0;
        // SAFETY: Windows validates the supplied HWND; the PID output pointer is valid.
        unsafe { GetWindowThreadProcessId(window, &mut pid) };
        if pid != std::process::id() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "profile window belongs to another process",
            ));
        }
        // SAFETY: this process owns the HWND. Store an integer tag, never a dereferenced pointer.
        if unsafe {
            SetPropW(
                window,
                self.window_property.as_ptr(),
                pid as usize as HANDLE,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        self.window = Some(window as isize);
        Ok(())
    }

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
        if let Some(window) = self.window.take() {
            let window = window as HWND;
            let mut pid = 0;
            // SAFETY: revalidate the HWND and our tag before removing it. A destroyed or
            // replaced window is left alone; RemovePropW never destroys a window.
            unsafe {
                GetWindowThreadProcessId(window, &mut pid);
                if pid == std::process::id()
                    && GetPropW(window, self.window_property.as_ptr()) as usize == pid as usize
                {
                    RemovePropW(window, self.window_property.as_ptr());
                }
            }
        }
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
    use std::process::{Child, Command, Stdio};
    use std::sync::atomic::AtomicUsize;
    use std::time::{Instant, SystemTime, UNIX_EPOCH};
    use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow};

    struct HiddenWindow(HWND);

    impl HiddenWindow {
        fn new() -> Self {
            let class = wide("STATIC");
            let title = wide("Consilium profile-instance test");
            // SAFETY: STATIC is a predefined class; style zero creates a hidden top-level
            // test window. No user window is shown, focused or modified.
            let window = unsafe {
                CreateWindowExW(
                    0,
                    class.as_ptr(),
                    title.as_ptr(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null(),
                )
            };
            assert!(!window.is_null(), "{}", io::Error::last_os_error());
            Self(window)
        }
    }

    impl Drop for HiddenWindow {
        fn drop(&mut self) {
            // SAFETY: this fixture owns the window and drops it on its creating test thread.
            unsafe { DestroyWindow(self.0) };
        }
    }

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
        let first = primary(&profile);
        assert_eq!(first.profile(), fs::canonicalize(&profile).unwrap());
        let aliases = [
            profile.clone(),
            profile.join("..\\Profile"),
            fs::canonicalize(&profile).unwrap(),
        ];
        for alias in aliases {
            assert!(first.matches_existing_folder(&alias).unwrap());
            assert_eq!(mutex_name(&alias).unwrap(), first.mutex_name());
            assert!(
                matches!(claim(&alias).unwrap(), Claim::Secondary),
                "{}",
                alias.display()
            );
        }
        let case_variant = scratch.0.join("PROFILE");
        if case_variant.is_dir() {
            assert!(first.matches_existing_folder(&case_variant).unwrap());
            assert!(matches!(claim(&case_variant).unwrap(), Claim::Secondary));
        } else {
            // Windows also permits directories explicitly marked case-sensitive. Their
            // distinct file IDs must coexist instead of being conflated by lowercasing.
            let _case_distinct = primary(&case_variant);
            assert!(!first.matches_existing_folder(&case_variant).unwrap());
        }
        let _other = primary(&scratch.0.join("Other"));
        assert!(!first
            .matches_existing_folder(&scratch.0.join("Other"))
            .unwrap());
    }

    #[test]
    fn selecting_a_missing_default_does_not_create_an_unrelated_profile() {
        let scratch = Scratch::new();
        let selected = primary(&scratch.0.join("custom"));
        let default = scratch.0.join("missing-parent/default");
        assert!(!selected.matches_existing_folder(&default).unwrap());
        assert!(!default.parent().unwrap().exists());
        let file = scratch.0.join("file");
        fs::write(&file, "not a profile directory").unwrap();
        assert!(!selected.matches_existing_folder(&file).unwrap());
    }

    #[test]
    fn case_sensitive_siblings_have_separate_default_selection_when_supported() {
        use windows_sys::Win32::Foundation::{
            ERROR_ACCESS_DENIED, ERROR_INVALID_FUNCTION, ERROR_PRIVILEGE_NOT_HELD,
        };
        use windows_sys::Win32::Storage::FileSystem::{
            FileCaseSensitiveInfo, SetFileInformationByHandle, FILE_CASE_SENSITIVE_INFO,
            FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_WRITE_ATTRIBUTES,
        };
        let scratch = Scratch::new();
        let directory = OpenOptions::new()
            .read(true)
            .access_mode(FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .open(&scratch.0)
            .unwrap();
        // FILE_CS_FLAG_CASE_SENSITIVE_DIR from the Windows SDK's winnt.h; no extra feature
        // dependency is needed solely to name this test fixture flag.
        let info = FILE_CASE_SENSITIVE_INFO { Flags: 1 };
        // SAFETY: change only this empty fixture directory with a live writable-attributes
        // handle and correctly sized information structure. No privilege elevation is used.
        let ok = unsafe {
            SetFileInformationByHandle(
                directory.as_raw_handle(),
                FileCaseSensitiveInfo,
                (&info as *const FILE_CASE_SENSITIVE_INFO).cast(),
                std::mem::size_of::<FILE_CASE_SENSITIVE_INFO>() as u32,
            )
        };
        if ok == 0 {
            let error = io::Error::last_os_error();
            assert!(
                matches!(error.raw_os_error(), Some(code) if [ERROR_ACCESS_DENIED, ERROR_INVALID_FUNCTION,
                ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED, ERROR_PRIVILEGE_NOT_HELD].contains(&(code as u32))),
                "{error}"
            );
            eprintln!("case-sensitive fixture unavailable on this filesystem/account: {error}");
            return;
        }
        let default = scratch.0.join("Profile");
        let custom = scratch.0.join("PROFILE");
        let first = primary(&default);
        let second = primary(&custom);
        assert!(first.matches_existing_folder(&default.join(".")).unwrap());
        assert!(second.matches_existing_folder(&custom).unwrap());
        assert!(!first.matches_existing_folder(&custom).unwrap());
        assert!(!second.matches_existing_folder(&default).unwrap());
        eprintln!("case-sensitive sibling exclusion and default selection exercised");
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

    #[test]
    fn window_tag_verifies_the_kernel_pid_and_is_removed_before_unlock() {
        let scratch = Scratch::new();
        let mut first = primary(&scratch.0);
        let window = HiddenWindow::new();
        assert!(first.publish_window(0).is_err());
        first.publish_window(window.0 as isize).unwrap();
        let property = first.window_property.clone();
        assert_eq!(foreground_owner(&property).unwrap().pid, std::process::id());
        let other = primary(&scratch.0.join("other"));
        assert!(foreground_owner(&other.window_property).is_none());
        // SAFETY: deliberately corrupt only our own fixture's property; lookup must reject
        // a supplied PID that disagrees with the actual HWND owner.
        unsafe { SetPropW(window.0, property.as_ptr(), usize::MAX as HANDLE) };
        assert!(foreground_owner(&property).is_none());
        unsafe {
            SetPropW(
                window.0,
                property.as_ptr(),
                std::process::id() as usize as HANDLE,
            )
        };
        drop(first);
        assert!(foreground_owner(&property).is_none());
        let _replacement = primary(&scratch.0);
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
            Claim::Primary(mut instance) => {
                let window = HiddenWindow::new();
                instance.publish_window(window.0 as isize).unwrap();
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

    #[test]
    fn activation_targets_the_child_process_owning_this_profile() {
        let scratch = Scratch::new();
        let profile = scratch.0.join("profile");
        let start = scratch.0.join("start");
        let release = scratch.0.join("release");
        let result = scratch.0.join("result");
        let mut first = child(&profile, &result, &start, &release);
        fs::write(start, "go").unwrap();
        wait_file(&result);
        assert_eq!(fs::read_to_string(result).unwrap(), "primary");
        let directory = OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(&profile)
            .unwrap();
        let property = wide(&format!("{}.window", folder_key(&directory).unwrap()));
        let owner = foreground_owner(&property).unwrap();
        assert_eq!(owner.pid, first.0.id());
        assert_ne!(owner.pid, std::process::id());
        // claim transfers permission to that verified PID before it signals this event.
        assert!(matches!(claim(&profile).unwrap(), Claim::Secondary));
        fs::write(release, "go").unwrap();
        first.finish();
        assert!(foreground_owner(&property).is_none());
    }
}
