use std::ffi::OsString;
use std::fs::{self, DirEntry};
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::Once;
use windows::core::{Interface, GUID, HSTRING};
use windows::Win32::Foundation::MAX_PATH;
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToString};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile,
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, STGM_READ,
};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{
    FOLDERID_ImplicitAppShortcuts, FOLDERID_UserPinned, IShellLinkW, SHChangeNotify,
    SHGetFileInfoW, SHGetKnownFolderPath, SHUpdateImageW, SetCurrentProcessExplicitAppUserModelID,
    ShellLink, KF_FLAG_DEFAULT, SHCNE_UPDATEITEM, SHCNF_FLUSHNOWAIT, SHCNF_PATHW, SHFILEINFOW,
    SHGFI_SYSICONINDEX,
};

pub(super) fn set_app_id(identifier: &str) {
    // The installer puts the same bundle identifier on the Start menu shortcut.
    if let Err(error) =
        unsafe { SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(identifier)) }
    {
        eprintln!("Windows taskbar AppUserModelID could not be set: {error}");
    }
}

pub(super) fn refresh_once(identifier: &'static str) {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        // Leave window creation and the duplicate-launch activation setup ahead of Shell work.
        if let Err(error) = std::thread::Builder::new()
            .name("taskbar-icon-refresh".into())
            .spawn(move || refresh_icon(identifier))
        {
            eprintln!("Windows taskbar icon refresh could not start: {error}");
        }
    });
}

fn refresh_icon(identifier: &str) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };

    if unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_err() {
        notify_updated_item(&exe);
        return;
    }

    // Refresh the executable's icon (index 0), which the installed shortcut references.
    // An installer can leave a generic icon cached while it replaces the executable.
    let mut icon = SHFILEINFOW::default();
    let exe_name = HSTRING::from(exe.as_os_str());
    unsafe {
        let image_list = SHGetFileInfoW(
            &exe_name,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut icon),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_SYSICONINDEX,
        );
        if image_list != 0 {
            SHUpdateImageW(&exe_name, 0, 0, icon.iIcon);
        }
    }
    notify_updated_item(&exe);

    // Windows 11 also needs an item change notification for the pinned shortcut itself.
    let taskbar = known_folder(&FOLDERID_UserPinned).map(|path| path.join("TaskBar"));
    let implicit = known_folder(&FOLDERID_ImplicitAppShortcuts);
    refresh_pinned_shortcuts(&exe, identifier, taskbar.as_deref(), implicit.as_deref());
    unsafe { CoUninitialize() };
}

fn refresh_pinned_shortcuts(
    exe: &Path,
    identifier: &str,
    taskbar: Option<&Path>,
    implicit: Option<&Path>,
) {
    let Ok(exe) = exe.canonicalize() else {
        return;
    };
    for directory in taskbar.into_iter().map(Path::to_path_buf).chain(
        implicit
            .into_iter()
            .flat_map(directory_entries)
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .map(|entry| entry.path()),
    ) {
        for entry in directory_entries(&directory) {
            let path = entry.path();
            if path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("lnk"))
                && entry.file_type().is_ok_and(|kind| kind.is_file())
                && shortcut_matches(&path, &exe, identifier).unwrap_or(false)
            {
                notify_updated_item(&path);
            }
        }
    }
}

fn directory_entries(directory: &Path) -> impl Iterator<Item = DirEntry> {
    fs::read_dir(directory)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
}

fn shortcut_matches(path: &Path, exe: &Path, identifier: &str) -> windows::core::Result<bool> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.cast::<IPersistFile>()?
            .Load(&HSTRING::from(path.as_os_str()), STGM_READ)?;
        let store = link.cast::<IPropertyStore>()?;
        let mut property = store.GetValue(&PKEY_AppUserModel_ID)?;
        let mut app_id = [0; 129];
        let decoded = PropVariantToString(&property, &mut app_id);
        PropVariantClear(&mut property)?;
        decoded?;
        if without_nul(&app_id)
            .iter()
            .copied()
            .ne(identifier.encode_utf16())
        {
            return Ok(false);
        }
        let mut target = [0; MAX_PATH as usize];
        link.GetPath(&mut target, null_mut(), 0)?;
        let target = PathBuf::from(OsString::from_wide(without_nul(&target)));
        Ok(target.is_absolute() && target.canonicalize().is_ok_and(|path| path == exe))
    }
}

fn without_nul(value: &[u16]) -> &[u16] {
    value.split(|&unit| unit == 0).next().unwrap_or_default()
}

fn known_folder(id: &GUID) -> Option<PathBuf> {
    unsafe {
        let folder = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let path = PathBuf::from(OsString::from_wide(folder.as_wide()));
        CoTaskMemFree(Some(folder.0.cast()));
        Some(path)
    }
}

fn notify_updated_item(path: &Path) {
    let path = HSTRING::from(path.as_os_str());
    unsafe {
        SHChangeNotify(
            SHCNE_UPDATEITEM,
            SHCNF_PATHW | SHCNF_FLUSHNOWAIT,
            Some(path.as_ptr().cast()),
            None,
        );
    }
}
