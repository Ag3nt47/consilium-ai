//! Windows Credential Manager, through the calls it has had since Windows XP. The credential is
//! this user's, on this computer only.

use windows_sys::Win32::Foundation::{GetLastError, ERROR_NOT_FOUND};
use windows_sys::Win32::Security::Credentials::{
    CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
};
use zeroize::Zeroizing;

pub const NAME: &str = "Windows Credential Manager";

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn failed(what: &str, code: u32) -> String {
    format!("{NAME} could not {what} the vault's key (error {code}).")
}

pub fn save(service: &str, id: &str, key: &[u8]) -> Result<(), String> {
    let mut target = wide(&format!("{service}/{id}"));
    let mut user = wide(id);
    let mut value = Zeroizing::new(key.to_vec());
    // SAFETY: a CREDENTIALW of zeros is valid, every pointer lives until the call returns, and the
    // call copies what it is given.
    let done = unsafe {
        let mut credential: CREDENTIALW = std::mem::zeroed();
        credential.Type = CRED_TYPE_GENERIC;
        credential.TargetName = target.as_mut_ptr();
        credential.UserName = user.as_mut_ptr();
        credential.CredentialBlobSize = value.len() as u32;
        credential.CredentialBlob = value.as_mut_ptr();
        credential.Persist = CRED_PERSIST_LOCAL_MACHINE;
        CredWriteW(&credential, 0)
    };
    // SAFETY: reads this thread's last error, nothing else.
    if done == 0 { Err(failed("save", unsafe { GetLastError() })) } else { Ok(()) }
}

pub fn load(service: &str, id: &str) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
    let target = wide(&format!("{service}/{id}"));
    let mut found: *mut CREDENTIALW = std::ptr::null_mut();
    // SAFETY: `found` is written only when the call succeeds, and freed once below. The blob is
    // `CredentialBlobSize` bytes long, or null when that is zero.
    unsafe {
        if CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut found) == 0 {
            return match GetLastError() {
                ERROR_NOT_FOUND => Ok(None),
                code => Err(failed("read", code)),
            };
        }
        let (at, len) = ((*found).CredentialBlob, (*found).CredentialBlobSize as usize);
        let value = if at.is_null() { Vec::new() } else { std::slice::from_raw_parts(at, len).to_vec() };
        CredFree(found.cast());
        Ok(Some(Zeroizing::new(value)))
    }
}

pub fn remove(service: &str, id: &str) -> Result<(), String> {
    let target = wide(&format!("{service}/{id}"));
    // SAFETY: the name is a zero-terminated string that outlives the call.
    unsafe {
        if CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) == 0 {
            let code = GetLastError();
            if code != ERROR_NOT_FOUND {
                return Err(failed("delete", code));
            }
        }
    }
    Ok(())
}
