//! The login Keychain of macOS. Only Consilium may read the item without the system asking the
//! person first; that is the Keychain's own rule for an item an app made.

use std::ffi::c_void;
use std::ptr::{null, null_mut};
use zeroize::Zeroizing;

pub const NAME: &str = "the macOS Keychain";

const NOT_FOUND: i32 = -25_300;
const DUPLICATE: i32 = -25_299;

#[link(name = "Security", kind = "framework")]
extern "C" {
    fn SecKeychainAddGenericPassword(
        keychain: *const c_void, service_len: u32, service: *const u8, account_len: u32, account: *const u8,
        value_len: u32, value: *const c_void, item: *mut *mut c_void,
    ) -> i32;
    fn SecKeychainFindGenericPassword(
        keychain: *const c_void, service_len: u32, service: *const u8, account_len: u32, account: *const u8,
        value_len: *mut u32, value: *mut *mut c_void, item: *mut *mut c_void,
    ) -> i32;
    fn SecKeychainItemFreeContent(attributes: *const c_void, value: *mut c_void) -> i32;
    fn SecKeychainItemDelete(item: *mut c_void) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(object: *const c_void);
}

fn failed(what: &str, code: i32) -> String {
    format!("The macOS Keychain could not {what} the vault's key (error {code}).")
}

#[cfg(not(test))]
fn keychain() -> *const c_void {
    null()
}

// Always supply a private Keychain for tests. Never change the default or
// silently fall back to the login Keychain if the test setup failed.
#[cfg(test)]
use disposable::selected as keychain;

pub fn save(service: &str, id: &str, key: &[u8]) -> Result<(), String> {
    // SAFETY: every pointer goes with its own length and lives until the call returns.
    let add = || unsafe {
        SecKeychainAddGenericPassword(
            keychain(), service.len() as u32, service.as_ptr(), id.len() as u32, id.as_ptr(),
            key.len() as u32, key.as_ptr().cast(), null_mut(),
        )
    };
    match add() {
        0 => Ok(()),
        DUPLICATE => {
            remove(service, id)?;
            match add() {
                0 => Ok(()),
                code => Err(failed("save", code)),
            }
        }
        code => Err(failed("save", code)),
    }
}

pub fn load(service: &str, id: &str) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
    let (mut len, mut value) = (0u32, null_mut::<c_void>());
    // SAFETY: on success `value` points to `len` bytes that are copied and then freed once.
    unsafe {
        match SecKeychainFindGenericPassword(
            keychain(), service.len() as u32, service.as_ptr(), id.len() as u32, id.as_ptr(), &mut len, &mut value, null_mut(),
        ) {
            0 => {
                let copy = if value.is_null() { Vec::new() } else { std::slice::from_raw_parts(value.cast::<u8>(), len as usize).to_vec() };
                SecKeychainItemFreeContent(null(), value);
                Ok(Some(Zeroizing::new(copy)))
            }
            NOT_FOUND => Ok(None),
            code => Err(failed("read", code)),
        }
    }
}

pub fn remove(service: &str, id: &str) -> Result<(), String> {
    let mut item = null_mut::<c_void>();
    // SAFETY: on success `item` is a reference this function owns and releases once.
    unsafe {
        match SecKeychainFindGenericPassword(
            keychain(), service.len() as u32, service.as_ptr(), id.len() as u32, id.as_ptr(), null_mut(), null_mut(), &mut item,
        ) {
            0 => {
                let code = SecKeychainItemDelete(item);
                CFRelease(item);
                if code == 0 { Ok(()) } else { Err(failed("delete", code)) }
            }
            NOT_FOUND => Ok(()),
            code => Err(failed("find", code)),
        }
    }
}

#[cfg(test)]
pub(super) mod disposable {
    use super::*;
    use std::cell::Cell;
    use std::ffi::{c_char, CString};

    extern "C" {
        fn SecKeychainCreate(path: *const c_char, len: u32, password: *const c_void, prompt: u8,
                             access: *const c_void, keychain: *mut *mut c_void) -> i32;
        fn SecKeychainUnlock(keychain: *const c_void, len: u32, password: *const c_void, supplied: u8) -> i32;
        fn SecKeychainDelete(keychain: *const c_void) -> i32;
    }

    thread_local! {
        static ACTIVE: Cell<*const c_void> = const { Cell::new(null()) };
    }

    pub(super) fn selected() -> *const c_void {
        let handle = ACTIVE.get();
        assert!(!handle.is_null(), "No temporary test keychain is active");
        handle
    }

    pub(crate) struct Temporary(*mut c_void);

    pub(crate) fn create() -> Temporary {
        assert!(ACTIVE.get().is_null());
        let file = std::env::temp_dir().join(format!("consilium-{}.keychain-db", uuid::Uuid::new_v4()));
        let path = CString::new(file.as_os_str().as_encoded_bytes()).unwrap();
        let password = uuid::Uuid::new_v4().to_string();
        let len = password.len() as u32;
        let mut handle = null_mut();
        // SAFETY: both buffers live through these synchronous calls. The guard owns
        // the returned keychain immediately after creation, even if unlocking fails.
        unsafe {
            assert_eq!(SecKeychainCreate(path.as_ptr(), len, password.as_ptr().cast(), 0, null(), &mut handle), 0);
            assert!(!handle.is_null());
            let guard = Temporary(handle);
            assert_eq!(SecKeychainUnlock(handle, len, password.as_ptr().cast(), 1), 0);
            ACTIVE.set(handle);
            guard
        }
    }

    impl Drop for Temporary {
        fn drop(&mut self) {
            ACTIVE.set(null());
            // SAFETY: only this guard owns the reference returned by SecKeychainCreate.
            let status = unsafe {
                let code = SecKeychainDelete(self.0);
                CFRelease(self.0);
                code
            };
            if !std::thread::panicking() {
                assert_eq!(status, 0, "Could not delete the temporary keychain");
            }
        }
    }
}
