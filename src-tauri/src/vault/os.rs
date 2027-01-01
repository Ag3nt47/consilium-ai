//! The system's own credential store, which keeps the vault's key: Keychain on macOS, Credential
//! Manager on Windows, and on Linux whatever answers as the Secret Service (GNOME Keyring, KWallet,
//! KeePassXC). One file for each system; this one only chooses.

use zeroize::Zeroizing;

#[cfg(target_os = "linux")]
#[path = "os_linux.rs"]
pub(super) mod system;
#[cfg(target_os = "macos")]
#[path = "os_macos.rs"]
mod system;
#[cfg(windows)]
#[path = "os_windows.rs"]
mod system;

/// What the credentials are filed under, beside the vault's id.
const SERVICE: &str = "Consilium vault";
/// A question to the store that nobody answers (its own window is waiting for the person, say).
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(90);

pub(super) const NAME: &str = system::NAME;

/// Asks the store on a thread of its own: it may wait for the person, and its library may not run
/// inside the app's runtime.
fn ask<T: Send + 'static>(what: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    let (send, answer) = std::sync::mpsc::channel();
    std::thread::spawn(move || { let _ = send.send(what()); });
    answer.recv_timeout(PATIENCE).unwrap_or_else(|_| Err(format!("{NAME} did not answer.")))
}

/// Saves the key and reads it back: a store that forgets is found out before anything is sealed.
pub(super) fn save(id: &str, key: &[u8; 32]) -> Result<(), String> {
    let (id, key) = (id.to_owned(), Zeroizing::new(*key));
    ask(move || {
        store::save(SERVICE, &id, key.as_slice())?;
        match store::load(SERVICE, &id)? {
            Some(kept) if kept.as_slice() == key.as_slice() => Ok(()),
            _ => Err(format!("{NAME} did not keep the key.")),
        }
    })
}

pub(super) fn load(id: &str) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
    let id = id.to_owned();
    ask(move || store::load(SERVICE, &id))
}

pub(super) fn remove(id: &str) -> Result<(), String> {
    let id = id.to_owned();
    ask(move || store::remove(SERVICE, &id))
}

#[cfg(not(test))]
use system as store;

/// The tests never touch the credential store of whoever runs them. An id in `BROKEN` stands for
/// a system without one.
#[cfg(test)]
pub(super) mod store {
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::Mutex;
    use zeroize::Zeroizing;

    static KEPT: Mutex<BTreeMap<String, Vec<u8>>> = Mutex::new(BTreeMap::new());
    pub static BROKEN: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

    fn broken(id: &str) -> Result<(), String> {
        if BROKEN.lock().unwrap().contains(id) { Err("The credential store did not answer.".into()) } else { Ok(()) }
    }
    pub fn save(_: &str, id: &str, key: &[u8]) -> Result<(), String> {
        broken(id)?;
        KEPT.lock().unwrap().insert(id.into(), key.into());
        Ok(())
    }
    pub fn load(_: &str, id: &str) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
        broken(id)?;
        Ok(KEPT.lock().unwrap().get(id).cloned().map(Zeroizing::new))
    }
    pub fn remove(_: &str, id: &str) -> Result<(), String> {
        broken(id)?;
        KEPT.lock().unwrap().remove(id);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::system;

    /// The real store, where the machine that runs the tests offers one and says so. On a build
    /// server Windows always has one; elsewhere set CONSILIUM_TEST_CREDENTIAL_STORE=1.
    #[test]
    fn the_real_store_keeps_changes_and_forgets_a_key() {
        if !cfg!(windows) && std::env::var_os("CONSILIUM_TEST_CREDENTIAL_STORE").is_none() {
            eprintln!("left out: set CONSILIUM_TEST_CREDENTIAL_STORE=1 to try {} for real", system::NAME);
            return;
        }
        #[cfg(target_os = "macos")]
        let _keychain = system::disposable::create();
        let id = format!("test-{}", uuid::Uuid::new_v4());
        let service = "Consilium test";
        assert!(system::load(service, &id).unwrap().is_none());
        system::save(service, &id, &[7u8; 32]).unwrap();
        assert_eq!(system::load(service, &id).unwrap().unwrap().as_slice(), &[7u8; 32]);
        system::save(service, &id, &[0u8, 255, 9]).unwrap();
        assert_eq!(system::load(service, &id).unwrap().unwrap().as_slice(), &[0u8, 255, 9], "changed, not added twice");
        system::remove(service, &id).unwrap();
        assert!(system::load(service, &id).unwrap().is_none());
        system::remove(service, &id).unwrap();
        println!("Verified native credential store: {}", system::NAME);
    }
}
