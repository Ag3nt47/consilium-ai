//! The vault's file: how one secret is sealed, and how the key that seals them is protected.
//!
//! Each secret is sealed on its own with ChaCha20-Poly1305 and a fresh random nonce. What it is
//! called, its kind, its note and the vault it belongs to are authenticated with it, so a sealed
//! value cannot be moved to another name or another vault. One random 32-byte key seals them all.
//! That key is never written down here: the system's credential store holds it, or a passphrase
//! wraps it (PBKDF2-HMAC-SHA256).

use base64::{engine::general_purpose::STANDARD, Engine as _};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

pub(super) const VERSION: u32 = 1;
/// What a guess at the passphrase costs. Raised here, it counts for the next vault or passphrase.
const ROUNDS: u32 = 600_000;
/// More than this is a damaged file, not a careful one: the window would seem to hang.
const MOST_ROUNDS: u32 = 10_000_000;
const CHECK: &[u8] = b"consilium vault";

pub(super) type Key = Zeroizing<[u8; 32]>;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub(super) struct Sealed {
    nonce: String,
    text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "how", rename_all = "snake_case")]
pub(super) enum Protector {
    /// The key is in the system's credential store, under the vault's id.
    System,
    Passphrase { salt: String, rounds: u32, key: Sealed },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Entry {
    pub kind: String,
    pub name: String,
    #[serde(default)]
    pub note: String,
    pub added: u64,
    pub changed: u64,
    pub value: Sealed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct File {
    pub version: u32,
    pub id: String,
    pub protector: Protector,
    /// Proof that a key is the right one, so that a wrong one never seals anything.
    check: Sealed,
    /// Whether the AIs' own API keys are kept here too.
    #[serde(default)]
    pub provider_keys: bool,
    #[serde(default)]
    pub entries: Vec<Entry>,
}

pub(super) fn random<const N: usize>() -> Result<Zeroizing<[u8; N]>, String> {
    let mut bytes = Zeroizing::new([0u8; N]);
    SystemRandom::new().fill(bytes.as_mut_slice()).map_err(|_| "This computer gave no random numbers, so nothing was sealed.")?;
    Ok(bytes)
}

fn seal(key: &Key, about: &str, plain: &[u8]) -> Result<Sealed, String> {
    let nonce = random::<12>()?;
    let cipher = ChaCha20Poly1305::new_from_slice(key.as_slice()).map_err(|_| "bad vault key")?;
    let text = cipher.encrypt(<&Nonce>::try_from(nonce.as_slice()).map_err(|_| "bad vault nonce")?, Payload { msg: plain, aad: about.as_bytes() })
        .map_err(|_| "The secret could not be sealed.")?;
    Ok(Sealed { nonce: STANDARD.encode(nonce.as_slice()), text: STANDARD.encode(text) })
}

fn unseal(key: &Key, about: &str, sealed: &Sealed) -> Option<Zeroizing<Vec<u8>>> {
    let nonce = STANDARD.decode(&sealed.nonce).ok()?;
    let text = STANDARD.decode(&sealed.text).ok()?;
    ChaCha20Poly1305::new_from_slice(key.as_slice()).ok()?
        .decrypt(<&Nonce>::try_from(nonce.as_slice()).ok()?, Payload { msg: &text, aad: about.as_bytes() }).ok().map(Zeroizing::new)
}

fn from_passphrase(passphrase: &str, salt: &[u8], rounds: u32) -> Result<Key, String> {
    let rounds = std::num::NonZeroU32::new(rounds).filter(|rounds| rounds.get() <= MOST_ROUNDS).ok_or("The vault file is damaged.")?;
    let mut key = Zeroizing::new([0u8; 32]);
    ring::pbkdf2::derive(ring::pbkdf2::PBKDF2_HMAC_SHA256, rounds, salt, passphrase.as_bytes(), key.as_mut_slice());
    Ok(key)
}

impl File {
    /// A new, empty vault whose key is for the caller to put in the system's store.
    pub fn new() -> Result<(File, Key), String> {
        let key = random::<32>()?;
        let id = uuid::Uuid::new_v4().to_string();
        let check = seal(&key, &format!("{VERSION}|{id}|check"), CHECK)?;
        Ok((File { version: VERSION, id, protector: Protector::System, check, provider_keys: false, entries: Vec::new() }, key))
    }

    fn about(&self, what: &str) -> String {
        format!("{}|{}|{what}", self.version, self.id)
    }

    fn about_entry(&self, kind: &str, name: &str, note: &str) -> String {
        self.about(&serde_json::json!(["entry", kind, name, note]).to_string())
    }

    /// Whether `key` is the one this vault was sealed with.
    pub fn fits(&self, key: &Key) -> bool {
        unseal(key, &self.about("check"), &self.check).is_some_and(|plain| plain.as_slice() == CHECK)
    }

    /// Wraps the key with a passphrase, in place of whatever protected it before.
    pub fn wrap(&mut self, key: &Key, passphrase: &str) -> Result<(), String> {
        let salt = random::<16>()?;
        let wrapping = from_passphrase(passphrase, salt.as_slice(), ROUNDS)?;
        let sealed = seal(&wrapping, &self.about("key"), key.as_slice())?;
        self.protector = Protector::Passphrase { salt: STANDARD.encode(salt.as_slice()), rounds: ROUNDS, key: sealed };
        Ok(())
    }

    /// The key, from the passphrase. None when it is the wrong one.
    pub fn unwrap(&self, passphrase: &str) -> Result<Option<Key>, String> {
        let Protector::Passphrase { salt, rounds, key } = &self.protector else { return Ok(None) };
        let salt = STANDARD.decode(salt).map_err(|_| "The vault file is damaged.")?;
        let wrapping = from_passphrase(passphrase, &salt, *rounds)?;
        Ok(unseal(&wrapping, &self.about("key"), key).and_then(|plain| key_of(&plain)).filter(|key| self.fits(key)))
    }

    pub fn at(&self, kind: &str, name: &str) -> Option<usize> {
        self.entries.iter().position(|entry| entry.kind == kind && entry.name == name)
    }

    pub fn put(&mut self, key: &Key, kind: &str, name: &str, note: &str, value: &str, now: u64) -> Result<(), String> {
        let sealed = seal(key, &self.about_entry(kind, name, note), value.as_bytes())?;
        let at = self.at(kind, name);
        let added = at.map_or(now, |at| self.entries[at].added);
        let entry = Entry { kind: kind.into(), name: name.into(), note: note.into(), added, changed: now, value: sealed };
        match at {
            Some(at) => self.entries[at] = entry,
            None => self.entries.push(entry),
        }
        Ok(())
    }

    /// One value. None when the entry was altered or belongs elsewhere.
    pub fn read(&self, key: &Key, entry: &Entry) -> Option<Zeroizing<String>> {
        let plain = unseal(key, &self.about_entry(&entry.kind, &entry.name, &entry.note), &entry.value)?;
        std::str::from_utf8(&plain).ok().map(|text| Zeroizing::new(text.to_owned()))
    }
}

pub(super) fn key_of(bytes: &[u8]) -> Option<Key> {
    Some(Zeroizing::new(<[u8; 32]>::try_from(bytes).ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sealed_value_opens_only_with_its_key_under_its_own_name_and_in_its_own_vault() {
        let (mut file, key) = File::new().unwrap();
        file.put(&key, "own", "build", "for CI", "correct horse", 1).unwrap();
        assert_eq!(file.read(&key, &file.entries[0]).unwrap().as_str(), "correct horse");
        assert!(!serde_json::to_string(&file).unwrap().contains("correct horse"));

        let (other, other_key) = File::new().unwrap();
        assert!(file.fits(&key) && !file.fits(&other_key));
        assert!(file.read(&other_key, &file.entries[0]).is_none());
        assert!(other.read(&key, &file.entries[0]).is_none(), "another vault's file");
        for change in [|e: &mut Entry| e.name = "deploy".into(), |e: &mut Entry| e.kind = "provider".into(), |e: &mut Entry| e.note = "harmless".into()] {
            let mut moved = file.entries[0].clone();
            change(&mut moved);
            assert!(file.read(&key, &moved).is_none(), "{} {} {}", moved.kind, moved.name, moved.note);
        }
    }

    #[test]
    fn the_same_value_is_never_sealed_the_same_way_twice() {
        let (mut file, key) = File::new().unwrap();
        file.put(&key, "own", "a", "", "same", 1).unwrap();
        let first = file.entries[0].value.clone();
        file.put(&key, "own", "a", "", "same", 2).unwrap();
        assert_ne!(file.entries[0].value, first);
        assert_eq!((file.entries.len(), file.entries[0].added, file.entries[0].changed), (1, 1, 2));
    }

    #[test]
    fn a_passphrase_gives_the_key_back_and_a_wrong_one_does_not() {
        let (mut file, key) = File::new().unwrap();
        assert!(file.unwrap("anything").unwrap().is_none(), "this one has no passphrase");
        file.wrap(&key, "four quiet green lamps").unwrap();
        assert_eq!(file.unwrap("four quiet green lamps").unwrap().unwrap().as_slice(), key.as_slice());
        assert!(file.unwrap("four quiet green lamp").unwrap().is_none());
        if let Protector::Passphrase { rounds, .. } = &mut file.protector {
            *rounds = u32::MAX;
        }
        assert!(file.unwrap("four quiet green lamps").is_err(), "a damaged file does not hang the window");
    }
}
