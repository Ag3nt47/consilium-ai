use std::os::windows::ffi::OsStrExt;
use std::ptr::null;
use windows_sys::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows_sys::Win32::UI::Shell::{
    SHChangeNotify, SHGetFileInfoW, SHUpdateImageW, SetCurrentProcessExplicitAppUserModelID,
    SHCNE_UPDATEITEM, SHCNF_FLUSHNOWAIT, SHCNF_PATHW, SHFILEINFOW, SHGFI_SYSICONINDEX,
};

pub(super) fn set_app_id(identifier: &str) {
    let identifier: Vec<u16> = identifier.encode_utf16().chain([0]).collect();
    // The installer puts the same bundle identifier on the Start menu shortcut.
    let result = unsafe { SetCurrentProcessExplicitAppUserModelID(identifier.as_ptr()) };
    if result < 0 {
        eprintln!("Windows taskbar AppUserModelID could not be set (HRESULT {result:#010x})");
    }
}

pub(super) fn refresh_icon() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let exe: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
    // Refresh the executable's icon (index 0), which the installed shortcut references.
    // An installer can leave a generic icon cached while it replaces the executable.
    unsafe {
        let apartment = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        if apartment >= 0 {
            let mut icon = SHFILEINFOW::default();
            let image_list = SHGetFileInfoW(
                exe.as_ptr(),
                0,
                &mut icon,
                std::mem::size_of::<SHFILEINFOW>() as u32,
                SHGFI_SYSICONINDEX,
            );
            if image_list != 0 {
                SHUpdateImageW(exe.as_ptr(), 0, 0, icon.iIcon);
            }
            CoUninitialize();
        }
        SHChangeNotify(
            SHCNE_UPDATEITEM as i32,
            SHCNF_PATHW | SHCNF_FLUSHNOWAIT,
            exe.as_ptr().cast(),
            null(),
        );
    }
}
