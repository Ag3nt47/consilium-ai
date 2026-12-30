//! The Secret Service of a Linux desktop, over the session bus: GNOME Keyring, KWallet or
//! KeePassXC, whichever runs. The bus is this user's own, so the value travels on it as it is
//! (the interface calls that a "plain" session). A locked collection asks the person itself.

use std::collections::HashMap;
use std::time::{Duration, Instant};
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};
use zeroize::Zeroizing;

pub const NAME: &str = "this desktop's keyring";

const BUS: &str = "org.freedesktop.secrets";
const ROOT: &str = "/org/freedesktop/secrets";
/// How long the person has to answer the keyring's own window.
const PROMPT: Duration = Duration::from_secs(80);

/// Session, parameters, value and content type, in the order the interface gives them.
type Secret = (OwnedObjectPath, Vec<u8>, Vec<u8>, String);

struct Keyring {
    bus: Connection,
    session: OwnedObjectPath,
}

fn failed(error: zbus::Error) -> String {
    let what = match &error {
        zbus::Error::MethodError(name, _, _) => name.as_str().rsplit('.').next().unwrap_or_default().to_owned(),
        _ => "no connection".into(),
    };
    format!("This desktop's keyring did not answer ({what}). Is GNOME Keyring, KWallet or KeePassXC running?")
}

fn nothing(path: &ObjectPath) -> bool {
    path.as_str() == "/"
}

impl Keyring {
    fn open() -> Result<Self, String> {
        let bus = Connection::session().map_err(failed)?;
        let (_, session): (OwnedValue, OwnedObjectPath) = Proxy::new(&bus, BUS, ROOT, "org.freedesktop.Secret.Service")
            .and_then(|service| service.call("OpenSession", &("plain", Value::from("")))).map_err(failed)?;
        Ok(Self { bus, session })
    }

    fn proxy<'a>(&'a self, path: &'a ObjectPath<'_>, interface: &'static str) -> Result<Proxy<'a>, String> {
        Proxy::new(&self.bus, BUS, path.as_ref(), interface).map_err(failed)
    }

    fn service(&self) -> Result<Proxy<'_>, String> {
        Proxy::new(&self.bus, BUS, ROOT, "org.freedesktop.Secret.Service").map_err(failed)
    }

    /// Shows the keyring's own window and waits for the person.
    fn prompted(&self, prompt: &OwnedObjectPath) -> Result<OwnedValue, String> {
        let window = self.proxy(prompt, "org.freedesktop.Secret.Prompt")?;
        let answers = window.receive_signal("Completed").map_err(failed)?;
        let (send, answer) = std::sync::mpsc::channel();
        // The stream of signals has no time limit of its own.
        std::thread::spawn({
            let mut answers = answers;
            move || { if let Some(message) = answers.next() { let _ = send.send(message.body().deserialize::<(bool, OwnedValue)>()); } }
        });
        window.call::<_, _, ()>("Prompt", &("",)).map_err(failed)?;
        match answer.recv_timeout(PROMPT) {
            Ok(Ok((false, result))) => Ok(result),
            Ok(Ok((true, _))) => Err("The keyring's window was closed without an answer.".into()),
            _ => Err("The keyring's window was not answered.".into()),
        }
    }

    fn unlock(&self, path: &OwnedObjectPath) -> Result<(), String> {
        let (_, prompt): (Vec<OwnedObjectPath>, OwnedObjectPath) = self.service()?.call("Unlock", &(vec![path],)).map_err(failed)?;
        if !nothing(&prompt) {
            self.prompted(&prompt)?;
        }
        Ok(())
    }

    /// Where new items go: the person's default keyring.
    fn collection(&self) -> Result<OwnedObjectPath, String> {
        let service = self.service()?;
        let found: OwnedObjectPath = service.call("ReadAlias", &("default",)).map_err(failed)?;
        if !nothing(&found) {
            self.unlock(&found)?;
            return Ok(found);
        }
        let label = HashMap::from([("org.freedesktop.Secret.Collection.Label", Value::from("Default keyring"))]);
        let (made, prompt): (OwnedObjectPath, OwnedObjectPath) = service.call("CreateCollection", &(label, "default")).map_err(failed)?;
        if nothing(&prompt) {
            return Ok(made);
        }
        self.prompted(&prompt)?;
        let found: OwnedObjectPath = service.call("ReadAlias", &("default",)).map_err(failed)?;
        if nothing(&found) { Err("This desktop has no default keyring.".into()) } else { Ok(found) }
    }

    fn items(&self, service: &str, id: &str) -> Result<Vec<OwnedObjectPath>, String> {
        let (mut open, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) =
            self.service()?.call("SearchItems", &(HashMap::from([("service", service), ("vault", id)]),)).map_err(failed)?;
        for item in locked {
            self.unlock(&item)?;
            open.push(item);
        }
        Ok(open)
    }
}

pub fn save(service: &str, id: &str, key: &[u8]) -> Result<(), String> {
    let keyring = Keyring::open()?;
    let into = keyring.collection()?;
    let secret: Secret = (keyring.session.clone(), Vec::new(), key.to_vec(), "application/octet-stream".into());
    let about: HashMap<&str, Value> = HashMap::from([
        ("org.freedesktop.Secret.Item.Label", Value::from("Consilium vault key")),
        ("org.freedesktop.Secret.Item.Attributes", Value::from(HashMap::from([("service", service), ("vault", id)]))),
    ]);
    let (_, prompt): (OwnedObjectPath, OwnedObjectPath) =
        keyring.proxy(&into, "org.freedesktop.Secret.Collection")?.call("CreateItem", &(about, secret, true)).map_err(failed)?;
    if !nothing(&prompt) {
        keyring.prompted(&prompt)?;
    }
    Ok(())
}

pub fn load(service: &str, id: &str) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
    let keyring = Keyring::open()?;
    let Some(item) = keyring.items(service, id)?.into_iter().next() else { return Ok(None) };
    let (secret,): (Secret,) = keyring.proxy(&item, "org.freedesktop.Secret.Item")?.call("GetSecret", &(&keyring.session,)).map_err(failed)?;
    Ok(Some(Zeroizing::new(secret.2)))
}

pub fn remove(service: &str, id: &str) -> Result<(), String> {
    let keyring = Keyring::open()?;
    let started = Instant::now();
    for item in keyring.items(service, id)? {
        let prompt: OwnedObjectPath = keyring.proxy(&item, "org.freedesktop.Secret.Item")?.call("Delete", &()).map_err(failed)?;
        if !nothing(&prompt) && started.elapsed() < PROMPT {
            keyring.prompted(&prompt)?;
        }
    }
    Ok(())
}
