//! The secrets vault: keys and passwords, encrypted on this computer.
//!
//! `vault.json` in Consilium's data folder holds every secret sealed (`sealed`). The key that opens
//! them is kept by the operating system's own credential store (`os`), or, where there is none or
//! the person prefers it, wrapped with a passphrase that is asked for once after each start and
//! never saved. Nothing falls back to plain text by itself: a vault that does not open is locked.
//!
//! What is in it, by kind:
//! - `provider`: the AIs' API keys, once the person moved them here (see `apiagent`);
//! - `bridge`, `gateway`, `api`: what Consilium's own connections sign in with;
//! - `own`: secrets the person keeps here to use in a command. An AI may ask for one by name
//!   (`release`), and never sees it.
//!
//! A value never goes to the window, a log, a prompt or a linked computer. Values that were opened
//! in this run are masked wherever `redact` masks (`mask_known`).

mod os;
pub(crate) mod release;
mod sealed;

use sealed::{File, Key, Protector};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

/// The switch in `features`. Off, nothing new is put in; what is in it stays readable, so that
/// turning it off does not lock an AI out of its own key.
pub const SWITCH: &str = "secrets_vault";
pub const CHANGED: &str = "secrets-vault/changed";
pub(crate) const PROVIDER: &str = "provider";
pub(crate) const OWN: &str = "own";
const FILE: &str = "vault.json";
const MAX_VALUE: usize = 8 * 1024;
const MIN_PASSPHRASE: usize = 10;
/// After the credential store refused, how long until it is asked again by itself. Otherwise a
/// person who closed its window would get it again with every answer.
const ASK_AGAIN: Duration = Duration::from_secs(60);
/// How long work that needs a key waits for the credential store. A window of the store that is
/// still open then goes on; the next call finds the vault open.
const WAIT: Duration = Duration::from_secs(4);

#[derive(Default)]
struct Held {
    key: Option<Key>,
    /// The person locked it: only the person opens it again.
    shut: bool,
    asking: bool,
    refused: Option<(Instant, String)>,
}

static HELD: Mutex<BTreeMap<PathBuf, Held>> = Mutex::new(BTreeMap::new());
static ANSWERED: Condvar = Condvar::new();
/// One change of the file at a time.
static WRITE: Mutex<()> = Mutex::new(());
/// Values opened in this run, long enough to be told from ordinary words.
static KNOWN: Mutex<Vec<Zeroizing<String>>> = Mutex::new(Vec::new());
const MASKED_FROM: usize = 8;

fn held() -> MutexGuard<'static, BTreeMap<PathBuf, Held>> {
    HELD.lock().unwrap_or_else(|e| e.into_inner())
}

/// A key someone else issued is long. A short one belongs to a local model server that takes any
/// word, and that word may be an ordinary one.
fn remember(kind: &str, value: &str) {
    if value.chars().count() >= if kind == OWN { MASKED_FROM } else { 2 * MASKED_FROM } {
        let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
        if !known.iter().any(|one| one.as_str() == value) {
            known.push(Zeroizing::new(value.to_owned()));
        }
    }
}

/// `text` without any value of the vault that was opened in this run. Called by `redact::scrub`.
pub(crate) fn mask_known(text: String) -> String {
    let known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    // Longest first: one value may be the start of another.
    let mut inside: Vec<&str> = known.iter().map(|value| value.as_str()).filter(|value| text.contains(value)).collect();
    inside.sort_by_key(|value| std::cmp::Reverse(value.len()));
    let mut text = text;
    for value in inside {
        text = text.replace(value, "[REDACTED vault secret]");
    }
    text
}

fn read_file(data: &Path) -> Result<Option<File>, String> {
    let path = data.join(FILE);
    let file: Option<File> = crate::saved::read_json(&path).map_err(|fault| fault.of(&path))?;
    match file {
        Some(file) if file.version != sealed::VERSION => Err("The vault was made by a later version of Consilium. Nothing was changed.".into()),
        file => Ok(file),
    }
}

fn write_file(data: &Path, file: &File) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(file).map_err(|e| e.to_string())?;
    // Whole or not at all: half a vault is a lost one.
    crate::link::write_private_whole(&data.join(FILE), &bytes).map_err(|e| format!("The vault could not be saved: {e}"))
}

/// The key of this vault: from memory, or from the credential store while waiting at most `wait`.
fn key_for(data: &Path, file: &File, wait: Duration) -> Result<Key, String> {
    let mut all = held();
    let mine = all.entry(data.to_path_buf()).or_default();
    if let Some(key) = mine.key.as_ref().filter(|key| file.fits(key)) {
        return Ok(key.clone());
    }
    mine.key = None;
    if mine.shut || !matches!(file.protector, Protector::System) {
        return Err("The secrets vault is locked. Open it in Consilium's Secrets vault.".into());
    }
    if let Some((_, why)) = mine.refused.as_ref().filter(|(at, _)| at.elapsed() < ASK_AGAIN) {
        return Err(format!("The secrets vault is locked: {why}"));
    }
    if !mine.asking {
        mine.asking = true;
        let (data, file) = (data.to_path_buf(), file.clone());
        std::thread::spawn(move || {
            let found = os::load(&file.id).and_then(|key| {
                key.and_then(|key| sealed::key_of(&key)).filter(|key| file.fits(key))
                    .ok_or_else(|| format!("{} does not have its key.", os::NAME))
            });
            let mut all = held();
            let mine = all.entry(data).or_default();
            mine.asking = false;
            match found {
                Ok(key) if !mine.shut => (mine.key, mine.refused) = (Some(key), None),
                Ok(_) => {}
                Err(why) => mine.refused = Some((Instant::now(), why)),
            }
            ANSWERED.notify_all();
        });
    }
    let (all, _) = ANSWERED.wait_timeout_while(all, wait, |all| all.get(data).is_some_and(|mine| mine.asking)).unwrap_or_else(|e| e.into_inner());
    // Gone when the person began again with it meanwhile.
    let (key, refused) = all.get(data).map_or((None, None), |mine| (mine.key.as_ref(), mine.refused.as_ref()));
    match (key, refused) {
        (Some(key), _) if file.fits(key) => Ok(key.clone()),
        (_, Some((_, why))) => Err(format!("The secrets vault is locked: {why}")),
        _ => Err(format!("The secrets vault is waiting for {}.", os::NAME)),
    }
}

fn hold(data: &Path, key: Key) {
    held().insert(data.to_path_buf(), Held { key: Some(key), ..Held::default() });
}

fn change<T>(data: &Path, change: impl FnOnce(&mut File, &Key) -> Result<T, String>) -> Result<T, String> {
    let _one = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let mut file = read_file(data)?.ok_or("There is no secrets vault yet. Set it up first.")?;
    let key = key_for(data, &file, WAIT)?;
    let result = change(&mut file, &key)?;
    write_file(data, &file)?;
    Ok(result)
}

/// Whether there is a vault and it opens, asking the credential store if it has to.
pub(crate) fn ready(data: &Path) -> Result<(), String> {
    let file = read_file(data)?.ok_or("There is no secrets vault yet. Set it up in Consilium's Secrets vault first.")?;
    key_for(data, &file, WAIT).map(|_| ())
}

/// One value, for Consilium's own use. None when nothing is kept under that name.
pub(crate) fn read(data: &Path, kind: &str, name: &str) -> Result<Option<Zeroizing<String>>, String> {
    let Some(file) = read_file(data)? else { return Ok(None) };
    let Some(at) = file.at(kind, name) else { return Ok(None) };
    let key = key_for(data, &file, WAIT)?;
    let value = file.read(&key, &file.entries[at]).ok_or("This secret was altered in the vault's file, so it was not used.")?;
    remember(kind, &value);
    Ok(Some(value))
}

/// A setting that may name one of the person's secrets as `vault:<name>` instead of holding it.
/// Written by the person only: the settings that go through here are not an AI's to change.
pub(crate) fn resolved(data: &Path, setting: &str) -> Result<String, String> {
    let Some(name) = setting.strip_prefix("vault:").map(str::trim).filter(|name| name_ok(name)) else { return Ok(setting.to_owned()) };
    read(data, OWN, name)?.map(|value| value.to_string()).ok_or_else(|| format!("The secrets vault has no secret called \"{name}\"."))
}

/// Seals one value under its name. The same value again writes nothing.
pub(crate) fn put(data: &Path, kind: &str, name: &str, note: &str, value: &str) -> Result<(), String> {
    if value.is_empty() || value.len() > MAX_VALUE || value.contains('\0') {
        return Err("A secret has 1 to 8,192 characters.".into());
    }
    if let (Ok(Some(old)), Ok(Some(file))) = (read(data, kind, name), read_file(data)) {
        if old.as_str() == value && file.at(kind, name).is_some_and(|at| file.entries[at].note == note) {
            return Ok(());
        }
    }
    change(data, |file, key| file.put(key, kind, name, note, value, crate::store::now_ms()))?;
    remember(kind, value);
    Ok(())
}

/// Deletes one value, or does nothing when it is not there. A locked vault can lose one too.
pub(crate) fn remove(data: &Path, kind: &str, name: &str) -> Result<(), String> {
    let _one = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut file) = read_file(data)? else { return Ok(()) };
    let Some(at) = file.at(kind, name) else { return Ok(()) };
    file.entries.remove(at);
    write_file(data, &file)
}

/// The names of one kind, never the values. Works while the vault is locked.
pub(crate) fn names(data: &Path, kind: &str) -> Vec<String> {
    read_file(data).ok().flatten().map(|file| file.entries.into_iter().filter(|entry| entry.kind == kind).map(|entry| entry.name).collect()).unwrap_or_default()
}

/// Whether the AIs' API keys live here. A vault that cannot be read is an error and not a no:
/// otherwise a new key would go into the plain file.
pub(crate) fn keeps_provider_keys(data: &Path) -> Result<bool, String> {
    Ok(read_file(data)?.is_some_and(|file| file.provider_keys))
}

/// Moves the AIs' API keys in or out. `apiagent` rewrites its file; what it writes decides where a
/// key is, so a crash in between leaves a key in both places and never in none.
fn move_provider_keys(data: &Path, into: bool) -> Result<(), String> {
    change(data, |file, _| { file.provider_keys = into; Ok(()) })?;
    if let Err(why) = crate::apiagent::rewrite(&data.join("api-keys.json")) {
        let _ = change(data, |file, _| { file.provider_keys = !into; Ok(()) });
        return Err(why);
    }
    if !into {
        for name in names(data, PROVIDER) {
            remove(data, PROVIDER, &name)?;
        }
    }
    Ok(())
}

fn passphrase_ok(passphrase: &str) -> Result<(), String> {
    if passphrase.chars().count() < MIN_PASSPHRASE || passphrase.len() > 1_024 {
        return Err(format!("Choose a passphrase of at least {MIN_PASSPHRASE} characters. A few unrelated words are easier to remember."));
    }
    Ok(())
}

fn create(data: &Path, passphrase: Option<&str>) -> Result<(), String> {
    begin(data, passphrase, File::new()?)
}

fn begin(data: &Path, passphrase: Option<&str>, (mut file, key): (File, Key)) -> Result<(), String> {
    let _one = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    if data.join(FILE).exists() {
        return Err("There is a secrets vault already.".into());
    }
    match passphrase {
        Some(passphrase) => {
            passphrase_ok(passphrase)?;
            file.wrap(&key, passphrase)?;
        }
        None => os::save(&file.id, &key)?,
    }
    write_file(data, &file)?;
    hold(data, key);
    Ok(())
}

/// Changes what protects the key. The secrets stay as they are.
fn protect(data: &Path, passphrase: Option<&str>) -> Result<(), String> {
    let id = change(data, |file, key| {
        match passphrase {
            Some(passphrase) => {
                passphrase_ok(passphrase)?;
                file.wrap(key, passphrase)?;
            }
            None => {
                os::save(&file.id, key)?;
                file.protector = Protector::System;
            }
        }
        Ok(file.id.clone())
    })?;
    // After the file: a key that stays behind in the store is untidy, a lost one is the vault's end.
    if passphrase.is_some() {
        os::remove(&id).map_err(|why| format!("The passphrase protects the vault now, but the old key could not be deleted. {why}"))?;
    }
    Ok(())
}

fn unlock(data: &Path, passphrase: Option<&str>) -> Result<(), String> {
    let file = read_file(data)?.ok_or("There is no secrets vault yet.")?;
    if matches!(file.protector, Protector::System) {
        held().remove(data);
        return key_for(data, &file, Duration::from_secs(90)).map(|_| ());
    }
    let key = file.unwrap(passphrase.unwrap_or_default())?.ok_or("That is not the passphrase of this vault.")?;
    hold(data, key);
    Ok(())
}

fn lock(data: &Path) {
    held().insert(data.to_path_buf(), Held { shut: true, ..Held::default() });
}

/// Puts a vault nobody can open aside and leaves room for a new one. The old file is kept.
fn start_over(data: &Path) -> Result<String, String> {
    let _one = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let aside = format!("vault-{}.locked.json", crate::store::now_ms());
    std::fs::rename(data.join(FILE), data.join(&aside)).map_err(|e| format!("The old vault could not be set aside: {e}"))?;
    held().remove(data);
    Ok(aside)
}

#[derive(Debug, Serialize)]
pub struct Row {
    kind: String,
    name: String,
    note: String,
    added: u64,
    changed: u64,
}

/// What the window shows: names and states, never a value.
#[derive(Debug, Serialize)]
pub struct View {
    /// "none", "open", "locked" or "damaged".
    state: &'static str,
    /// "system" or "passphrase"; "" while there is no vault.
    how: &'static str,
    /// What the credential store of this computer is called.
    system: &'static str,
    detail: String,
    provider_keys: bool,
    /// The API keys that still lie in `api-keys.json` as plain text.
    plain_keys: usize,
    entries: Vec<Row>,
}

fn view(data: &Path) -> View {
    let mut view = View {
        state: "none", how: "", system: os::NAME, detail: String::new(), provider_keys: false,
        plain_keys: crate::apiagent::plain_keys(&data.join("api-keys.json")), entries: vec![],
    };
    let file = match read_file(data) {
        Ok(Some(file)) => file,
        Ok(None) => return view,
        Err(why) => return View { state: "damaged", detail: why, ..view },
    };
    (view.state, view.detail) = match key_for(data, &file, WAIT) {
        Ok(_) => ("open", String::new()),
        Err(why) => ("locked", why),
    };
    view.how = if matches!(file.protector, Protector::System) { "system" } else { "passphrase" };
    view.provider_keys = file.provider_keys;
    view.entries = file.entries.into_iter()
        .map(|entry| Row { kind: entry.kind, name: entry.name, note: entry.note, added: entry.added, changed: entry.changed }).collect();
    view.entries.sort_by(|a, b| (&a.kind, a.name.to_lowercase()).cmp(&(&b.kind, b.name.to_lowercase())));
    view
}

/// A name an AI can write in one line of JSON and a person can read on a card.
fn name_ok(name: &str) -> bool {
    (1..=60).contains(&name.chars().count()) && name.trim() == name
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'))
}

/// One thing the person does in the panel. The passphrase and the value come from its fields and
/// go no further than this call.
#[derive(serde::Deserialize)]
#[serde(tag = "what", rename_all = "snake_case", deny_unknown_fields)]
pub enum Step {
    Create { passphrase: Option<String> },
    Protect { passphrase: Option<String> },
    Unlock { passphrase: Option<String> },
    Lock,
    Put { name: String, note: String, value: String },
    Remove { kind: String, name: String },
    MoveKeys { into: bool },
    StartOver,
}

fn act(data: &Path, step: Step) -> Result<(), String> {
    let passphrase = |given: Option<String>| given.map(Zeroizing::new);
    // Off, the vault can be opened, emptied and left, but takes nothing new.
    let puts_in = matches!(step, Step::Create { .. } | Step::Put { .. } | Step::MoveKeys { into: true });
    if puts_in && !crate::features::is_on(data, SWITCH) {
        return Err("Turn the secrets vault on first.".into());
    }
    match step {
        Step::Create { passphrase: given } => create(data, passphrase(given).as_deref().map(String::as_str)),
        Step::Protect { passphrase: given } => protect(data, passphrase(given).as_deref().map(String::as_str)),
        Step::Unlock { passphrase: given } => unlock(data, passphrase(given).as_deref().map(String::as_str)),
        Step::Lock => { lock(data); Ok(()) }
        Step::Put { name, note, value } => {
            let value = Zeroizing::new(value);
            if !name_ok(&name) {
                return Err("A name has 1 to 60 letters, digits, spaces, dots, dashes or underscores.".into());
            }
            if note.chars().count() > 200 || note.chars().any(char::is_control) || crate::redact::scrub(&note) != note {
                return Err("A note is one line of at most 200 characters, without anything secret in it.".into());
            }
            put(data, OWN, &name, note.trim(), &value)
        }
        Step::Remove { kind, name } => remove(data, &kind, &name),
        Step::MoveKeys { into } => move_provider_keys(data, into),
        Step::StartOver => start_over(data).map(|_| ()),
    }
}

/// The Secrets vault panel.
#[tauri::command]
pub async fn vault_view(state: tauri::State<'_, crate::AppState>) -> Result<View, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || Ok(view(&engine.data))).await
}

#[tauri::command]
pub async fn vault_step(state: tauri::State<'_, crate::AppState>, step: Step) -> Result<View, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        act(&engine.data, step)?;
        engine.ui.signal(CHANGED, &serde_json::json!({}));
        Ok(view(&engine.data))
    }).await
}

/// Opens the vault as the app starts, so that the first answer does not wait for it.
pub async fn open_early(engine: std::sync::Arc<crate::engine::Engine>) {
    let _ = tokio::task::spawn_blocking(move || ready(&engine.data)).await;
}

/// An open, empty vault for the tests of what keeps something in it.
#[cfg(test)]
pub(crate) fn for_tests(data: &Path) {
    act(data, Step::Create { passphrase: None }).unwrap();
}

#[cfg(test)]
#[path = "../vault_tests.rs"]
mod tests;
