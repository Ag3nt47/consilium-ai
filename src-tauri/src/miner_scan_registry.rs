//! Native, read-only access to Windows startup Run keys for the miner scan.

use std::ptr::{null, null_mut};
use std::time::Instant;

use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS,
    ERROR_PATH_NOT_FOUND, ERROR_SUCCESS,
};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegEnumValueW, RegOpenKeyExW, RegQueryInfoKeyW, HKEY, HKEY_CURRENT_USER,
    HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE,
};

const MAX_VALUE_NAME_CHARS: usize = 16 * 1024;
const MAX_VALUE_BYTES: usize = 512 * 1024;

#[derive(Clone, Copy)]
enum Hive {
    CurrentUser,
    LocalMachine,
}

impl Hive {
    fn handle(self) -> HKEY {
        match self {
            Self::CurrentUser => HKEY_CURRENT_USER,
            Self::LocalMachine => HKEY_LOCAL_MACHINE,
        }
    }
}

#[derive(Clone, Copy)]
struct KeySpec {
    hive: Hive,
    path: &'static str,
    label: &'static str,
}

const KEYS: &[KeySpec] = &[
    KeySpec {
        hive: Hive::CurrentUser,
        path: r"Software\Microsoft\Windows\CurrentVersion\Run",
        label: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
    },
    KeySpec {
        hive: Hive::CurrentUser,
        path: r"Software\Microsoft\Windows\CurrentVersion\RunOnce",
        label: r"HKCU\Software\Microsoft\Windows\CurrentVersion\RunOnce",
    },
    KeySpec {
        hive: Hive::LocalMachine,
        path: r"Software\Microsoft\Windows\CurrentVersion\Run",
        label: r"HKLM\Software\Microsoft\Windows\CurrentVersion\Run",
    },
    KeySpec {
        hive: Hive::LocalMachine,
        path: r"Software\Microsoft\Windows\CurrentVersion\RunOnce",
        label: r"HKLM\Software\Microsoft\Windows\CurrentVersion\RunOnce",
    },
    KeySpec {
        hive: Hive::LocalMachine,
        path: r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
        label: r"HKLM\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
    },
    KeySpec {
        hive: Hive::LocalMachine,
        path: r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\RunOnce",
        label: r"HKLM\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\RunOnce",
    },
    KeySpec {
        hive: Hive::CurrentUser,
        path: r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer\Run",
        label: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Policies\Explorer\Run",
    },
    KeySpec {
        hive: Hive::LocalMachine,
        path: r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer\Run",
        label: r"HKLM\Software\Microsoft\Windows\CurrentVersion\Policies\Explorer\Run",
    },
];

#[derive(Debug, PartialEq, Eq)]
enum OpenStatus {
    Opened,
    Absent,
    Denied,
    Failed,
}

fn classify_open_status(status: u32) -> OpenStatus {
    match status {
        ERROR_SUCCESS => OpenStatus::Opened,
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => OpenStatus::Absent,
        ERROR_ACCESS_DENIED => OpenStatus::Denied,
        _ => OpenStatus::Failed,
    }
}

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: `self.0` is returned by a successful `RegOpenKeyExW` call and
        // this owner closes it exactly once.
        unsafe {
            RegCloseKey(self.0);
        }
    }
}

/// Read all configured Run-key values until `deadline`.
///
/// Each label identifies the key and value name; the bytes are returned exactly
/// as stored so the caller can inspect UTF-16 strings without locale-dependent
/// command output. The boolean is false if any requested key could not be read
/// completely.
pub(crate) fn entries(deadline: Instant) -> (Vec<(String, Vec<u8>)>, bool) {
    let mut found = Vec::new();
    let mut complete = true;
    for spec in KEYS {
        if Instant::now() >= deadline {
            return (found, false);
        }
        match open(spec) {
            Ok(Some(key)) => {
                if !enumerate(&key, spec.label, deadline, &mut found) {
                    complete = false;
                }
            }
            Ok(None) => {}
            Err(()) => complete = false,
        }
    }
    (found, complete)
}

fn open(spec: &KeySpec) -> Result<Option<Key>, ()> {
    let path: Vec<u16> = spec.path.encode_utf16().chain(Some(0)).collect();
    let mut key = null_mut();
    // SAFETY: `path` is NUL-terminated and valid for the call, and `key`
    // points to writable storage for the returned handle.
    let status = unsafe {
        RegOpenKeyExW(
            spec.hive.handle(),
            path.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut key,
        )
    };
    match classify_open_status(status) {
        OpenStatus::Opened if !key.is_null() => Ok(Some(Key(key))),
        OpenStatus::Opened => Err(()),
        OpenStatus::Absent => Ok(None),
        OpenStatus::Denied | OpenStatus::Failed => Err(()),
    }
}

fn enumerate(
    key: &Key,
    key_label: &str,
    deadline: Instant,
    found: &mut Vec<(String, Vec<u8>)>,
) -> bool {
    let mut value_count = 0;
    let mut max_name_chars = 0;
    let mut max_value_bytes = 0;
    // SAFETY: `key` is open, the optional output pointers are null, and the
    // requested output pointers refer to initialized writable integers.
    let status = unsafe {
        RegQueryInfoKeyW(
            key.0,
            null_mut(),
            null_mut(),
            null(),
            null_mut(),
            null_mut(),
            null_mut(),
            &mut value_count,
            &mut max_name_chars,
            &mut max_value_bytes,
            null_mut(),
            null_mut(),
        )
    };
    if status != ERROR_SUCCESS || Instant::now() >= deadline {
        return false;
    }
    if value_count == 0 {
        return true;
    }

    let name_capacity = match usize::try_from(max_name_chars)
        .ok()
        .and_then(|size| size.checked_add(1))
        .filter(|size| *size <= MAX_VALUE_NAME_CHARS)
    {
        Some(size) => size.max(1),
        None => return false,
    };
    let data_capacity = match usize::try_from(max_value_bytes)
        .ok()
        .filter(|size| *size <= MAX_VALUE_BYTES)
    {
        Some(size) => size.max(1),
        None => return false,
    };
    let mut name = vec![0u16; name_capacity];
    let mut data = vec![0u8; data_capacity];
    let mut complete = true;

    for index in 0..value_count {
        if Instant::now() >= deadline {
            return false;
        }
        let mut name_len = name.len() as u32;
        let mut data_len = data.len() as u32;
        // SAFETY: both buffers are writable for their supplied lengths and the
        // remaining optional pointers are either valid outputs or null.
        let status = unsafe {
            RegEnumValueW(
                key.0,
                index,
                name.as_mut_ptr(),
                &mut name_len,
                null(),
                null_mut(),
                data.as_mut_ptr(),
                &mut data_len,
            )
        };
        if Instant::now() >= deadline {
            return false;
        }
        match status {
            ERROR_SUCCESS => {
                let Some(name) = name.get(..name_len as usize) else {
                    complete = false;
                    continue;
                };
                let Some(data) = data.get(..data_len as usize) else {
                    complete = false;
                    continue;
                };
                found.push((entry_label(key_label, name), data.to_vec()));
            }
            ERROR_NO_MORE_ITEMS => return false,
            ERROR_MORE_DATA => complete = false,
            _ => complete = false,
        }
    }
    complete
}

fn entry_label(key: &str, value_name: &[u16]) -> String {
    let name = String::from_utf16_lossy(value_name);
    if name.is_empty() {
        format!(r"{key}\(Default)")
    } else {
        format!(r"{key}\{name}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_status_distinguishes_absent_from_unreadable() {
        assert_eq!(classify_open_status(ERROR_SUCCESS), OpenStatus::Opened);
        assert_eq!(
            classify_open_status(ERROR_FILE_NOT_FOUND),
            OpenStatus::Absent
        );
        assert_eq!(
            classify_open_status(ERROR_PATH_NOT_FOUND),
            OpenStatus::Absent
        );
        assert_eq!(
            classify_open_status(ERROR_ACCESS_DENIED),
            OpenStatus::Denied
        );
        assert_eq!(classify_open_status(0xffff_ffff), OpenStatus::Failed);
    }

    #[test]
    fn labels_include_value_names_and_identify_the_default_value() {
        let name: Vec<u16> = "Updater".encode_utf16().collect();
        assert_eq!(entry_label("HKCU\\Run", &name), "HKCU\\Run\\Updater");
        assert_eq!(entry_label("HKCU\\Run", &[]), "HKCU\\Run\\(Default)");
    }

    #[test]
    fn expired_deadline_reports_incomplete_without_opening_keys() {
        let (entries, complete) = entries(Instant::now());
        assert!(entries.is_empty());
        assert!(!complete);
    }
}
