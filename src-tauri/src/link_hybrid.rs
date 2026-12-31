//! A second layer around a session between two linked computers, whose key a quantum computer
//! cannot work out later from what was recorded today.
//!
//! The pair key of two computers comes from a pairing over elliptic curves. Somebody who records
//! the pairing and every session now, and has a large quantum computer one day, could derive that
//! key and read it all. With this layer each session also makes a fresh key from two exchanges:
//! ML-KEM-768 (FIPS 203) and X25519. Both have to be broken to read the session, so the new
//! algorithm can only add protection. Nothing here is cryptography of our own: ML-KEM comes from
//! `libcrux-ml-kem`, X25519 and HKDF from `ring`, the sealing from `chacha20poly1305`.
//!
//! How it is agreed: the two hellos of the ordinary handshake, which are sealed and signed with
//! the pair key and bound to fresh nonces, carry the public values in one more field. An older
//! version, or a computer where the switch is off, does not know the field and does not answer
//! it; then the session is the ordinary one, and Settings says so. Nobody without the pair key
//! can take the field out, because the hello would no longer be genuine.
//!
//! Inside the layer every packet stays sealed and signed exactly as before. What this does not
//! do: the pairing itself is still an elliptic curve exchange. Whoever breaks it later could pose
//! as one of the computers from then on, but not read the sessions that were protected.

use super::*;
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use libcrux_ml_kem::mlkem768;
use ring::{agreement, hkdf, rand::{SecureRandom, SystemRandom}};

pub(crate) const SWITCH: &str = "link_post_quantum";
pub(crate) const CHANGED: &str = "link_post_quantum/changed";
const LABEL: &[u8] = b"consilium-link-hybrid-v1";
const VERSION: u64 = 1;

/// The keys of one session: the pair key, and the layer when both sides agreed on one.
pub(super) struct SessionKeys {
    pub pair: Vec<u8>,
    pub layer: Option<Layer>,
}

impl From<Vec<u8>> for SessionKeys {
    fn from(pair: Vec<u8>) -> Self { Self { pair, layer: None } }
}

impl From<(Vec<u8>, Option<Layer>)> for SessionKeys {
    fn from((pair, layer): (Vec<u8>, Option<Layer>)) -> Self { Self { pair, layer } }
}

/// One direction of the layer. Frames are numbered, so one that is repeated, left out or moved
/// does not open.
pub(super) struct Half {
    cipher: ChaCha20Poly1305,
    count: u64,
}

pub(super) struct Layer {
    pub send: Half,
    pub receive: Half,
}

/// What both hellos have in common: who speaks to whom, and the nonces of this handshake.
pub(super) struct Context<'a> {
    pub pair: &'a [u8],
    pub dialler: &'a str,
    pub acceptor: &'a str,
    /// The acceptor's challenge, then the dialler's nonce.
    pub nonces: [&'a str; 2],
}

/// The dialler's private halves, for one handshake.
pub(super) struct Offer {
    curve: agreement::EphemeralPrivateKey,
    lattice: mlkem768::MlKem768KeyPair,
    curve_public: Vec<u8>,
}

impl Offer {
    pub fn new() -> Result<Self, String> {
        let (curve, curve_public) = curve()?;
        Ok(Self { curve, lattice: mlkem768::generate_key_pair(random()?), curve_public })
    }

    /// The public halves, for the hello.
    pub fn field(&self) -> Value {
        json!({ "v": VERSION, "x25519": BASE64.encode(&self.curve_public), "mlkem768": BASE64.encode(self.lattice.public_key().as_slice()) })
    }

    /// The layer from the acceptor's answer. An answer that does not fit ends the handshake.
    pub fn finish(self, answer: &Value, context: &Context) -> Result<Layer, String> {
        let (theirs, sealed) = (bytes(answer, "x25519", 32)?, bytes(answer, "mlkem768", mlkem768::MlKem768Ciphertext::len())?);
        let sealed_key: [u8; 1088] = sealed.as_slice().try_into().map_err(|_| "bad hybrid answer".to_string())?;
        let from_lattice = mlkem768::decapsulate(self.lattice.private_key(), &sealed_key.into());
        let from_curve = agree(self.curve, &theirs)?;
        let public = [&self.curve_public[..], self.lattice.public_key().as_slice(), &theirs, &sealed];
        let [to_acceptor, to_dialler] = keys(context, &from_lattice, &from_curve, &public)?;
        Ok(Layer { send: half(&to_acceptor)?, receive: half(&to_dialler)? })
    }
}

/// The acceptor's side: the answer for its hello, and the layer. None when the hello offers
/// nothing this version knows.
pub(super) fn accept(offer: Option<&Value>, context: &Context) -> Option<(Value, Layer)> {
    let offer = offer.filter(|offer| offer.get("v").and_then(Value::as_u64) == Some(VERSION))?;
    let made = (|| {
        let theirs = bytes(offer, "x25519", 32)?;
        let lattice: [u8; 1184] = bytes(offer, "mlkem768", 1184)?.try_into().map_err(|_| "bad hybrid offer".to_string())?;
        let lattice = mlkem768::MlKem768PublicKey::from(lattice);
        // Required by FIPS 203 before a received key is used.
        if !mlkem768::validate_public_key(&lattice) { return Err("bad hybrid offer".to_string()); }
        let (sealed, from_lattice) = mlkem768::encapsulate(&lattice, random()?);
        let (mine, public_mine) = curve()?;
        let from_curve = agree(mine, &theirs)?;
        let public = [&theirs[..], lattice.as_slice(), &public_mine, sealed.as_ref()];
        let [to_acceptor, to_dialler] = keys(context, &from_lattice, &from_curve, &public)?;
        let answer = json!({ "v": VERSION, "x25519": BASE64.encode(&public_mine), "mlkem768": BASE64.encode(sealed.as_ref()) });
        Ok::<_, String>((answer, Layer { send: half(&to_dialler)?, receive: half(&to_acceptor)? }))
    })();
    // It came from the paired computer itself, so a fault in it is a fault and not an attack: the
    // ordinary session still protects this link.
    made.inspect_err(|why| eprintln!("link: no post-quantum session: {why}")).ok()
}

fn random<const N: usize>() -> Result<[u8; N], String> {
    let mut bytes = [0; N];
    SystemRandom::new().fill(&mut bytes).map_err(|_| "this computer gave no random numbers".to_string())?;
    Ok(bytes)
}

fn curve() -> Result<(agreement::EphemeralPrivateKey, Vec<u8>), String> {
    let private = agreement::EphemeralPrivateKey::generate(&agreement::X25519, &SystemRandom::new()).map_err(|_| "this computer gave no random numbers")?;
    let public = private.compute_public_key().map_err(|_| "no curve key could be made")?.as_ref().to_vec();
    Ok((private, public))
}

fn agree(mine: agreement::EphemeralPrivateKey, theirs: &[u8]) -> Result<Vec<u8>, String> {
    agreement::agree_ephemeral(mine, &agreement::UnparsedPublicKey::new(&agreement::X25519, theirs), <[u8]>::to_vec).map_err(|_| "bad curve key".into())
}

fn bytes(from: &Value, name: &str, length: usize) -> Result<Vec<u8>, String> {
    from.get(name).and_then(Value::as_str).filter(|text| text.len() <= 2_000).and_then(|text| BASE64.decode(text).ok())
        .filter(|bytes| bytes.len() == length).ok_or_else(|| format!("bad hybrid {name}"))
}

/// HKDF-SHA256 over both secrets, salted with the pair key and bound to everything both sides said.
fn keys(context: &Context, lattice: &[u8], curve: &[u8], public: &[&[u8]; 4]) -> Result<[[u8; 32]; 2], String> {
    use sha2::Digest;
    let mut said = Sha256::new();
    let parts = [LABEL, context.dialler.as_bytes(), context.acceptor.as_bytes(), context.nonces[0].as_bytes(), context.nonces[1].as_bytes()];
    for part in parts.iter().chain(public) {
        said.update((part.len() as u64).to_be_bytes());
        said.update(part);
    }
    let said = said.finalize();
    let secret = hkdf::Salt::new(hkdf::HKDF_SHA256, context.pair).extract(&[lattice, curve].concat());
    let key = |direction: &[u8]| {
        let mut key = [0u8; 32];
        secret.expand(&[LABEL, direction, &said], hkdf::HKDF_SHA256).and_then(|made| made.fill(&mut key)).map_err(|_| "no session key could be made".to_string())?;
        Ok::<_, String>(key)
    };
    Ok([key(b"dialler to acceptor")?, key(b"acceptor to dialler")?])
}

fn half(key: &[u8]) -> Result<Half, String> {
    Ok(Half { cipher: ChaCha20Poly1305::new_from_slice(key).map_err(|_| "bad session key")?, count: 0 })
}

impl Half {
    /// The number of the next frame as its nonce. A key belongs to one direction of one session.
    fn next(&mut self) -> Result<Nonce, String> {
        let mut nonce = [0u8; 12];
        nonce[4..].copy_from_slice(&self.count.to_be_bytes());
        self.count = self.count.checked_add(1).ok_or("this session is used up")?;
        <Nonce>::try_from(&nonce[..]).map_err(|_| "bad frame nonce".into())
    }

    /// Wraps one line of the ordinary session.
    pub fn wrap(&mut self, line: &str) -> Result<String, String> {
        let nonce = self.next()?;
        let sealed = self.cipher.encrypt(&nonce, Payload { msg: line.as_bytes(), aad: LABEL }).map_err(|_| "couldn't seal frame")?;
        serde_json::to_string(&Wire::Hybrid { c: BASE64.encode(sealed) }).map_err(|e| e.to_string())
    }

    /// The frame inside. Anything that is not the next frame of this session ends it.
    pub fn unwrap(&mut self, frame: Wire) -> Result<Wire, String> {
        let Wire::Hybrid { c } = frame else { return Err("a frame came without the session's protection".into()) };
        let sealed = BASE64.decode(c).map_err(|_| "bad frame")?;
        let nonce = self.next()?;
        let line = self.cipher.decrypt(&nonce, Payload { msg: &sealed, aad: LABEL }).map_err(|_| "frame failed authentication")?;
        serde_json::from_slice(&line).map_err(|_| "malformed frame".into())
    }
}

impl Link {
    /// Whether the person switched it on. The link's folder stands in Consilium's data folder.
    pub(super) fn hybrid_on(&self) -> bool {
        self.0.cfg_path.parent().and_then(Path::parent).is_some_and(|data| crate::features::is_on(data, SWITCH))
    }

    /// Ends the running sessions, so that they are dialled again at once with what is chosen now.
    /// Nothing is lost: what was not acknowledged is sent again.
    pub(crate) fn renew_sessions(&self) {
        for state in self.0.peers.lock().unwrap().values() {
            if let Some(session) = &state.session_cancel { session.cancel(); }
        }
        self.0.wake_dial.notify_waiters();
    }
}

/// Renews the sessions whenever the switch is changed (see `background`).
pub(crate) async fn follow_switch(engine: Arc<crate::engine::Engine>) {
    let mut changes = crate::features::changes();
    let mut on = crate::features::is_on(&engine.data, SWITCH);
    while changes.changed().await.is_ok() {
        let now = crate::features::is_on(&engine.data, SWITCH);
        if std::mem::replace(&mut on, now) != now {
            if let Some(link) = crate::link_handle() { link.renew_sessions(); }
            engine.ui.signal(CHANGED, &json!({ "on": now }));
        }
    }
}

#[derive(Serialize)]
pub struct Row {
    node_id: String,
    name: String,
    connected: bool,
    /// Whether the session that runs now has the layer.
    protected: bool,
}

#[derive(Serialize)]
pub struct View {
    link_on: bool,
    peers: Vec<Row>,
}

#[tauri::command]
pub async fn link_hybrid_view() -> Result<View, String> {
    crate::ui_request::blocking(|| {
        let Some(link) = crate::link_handle() else { return Ok(View { link_on: false, peers: vec![] }) };
        let status = link.status();
        Ok(View { link_on: status.enabled, peers: status.peers.into_iter().map(|peer| Row { protected: peer.hybrid && peer.connected, node_id: peer.node_id, name: peer.name, connected: peer.connected }).collect() })
    }).await
}

/// Whether the link would connect to this address (see `defence_drills`).
pub(crate) fn address_allowed(address: IpAddr) -> bool {
    route_ip_allowed(address)
}

/// One handshake and what an attacker on the way could try with it, all in memory and with made-up
/// keys. For the defence drills. Each entry: what was tried, and whether it was refused.
pub(crate) fn drill() -> Result<Vec<(&'static str, bool)>, String> {
    let pair = random::<32>()?;
    let context = Context { pair: &pair, dialler: "drill-a", acceptor: "drill-b", nonces: ["one", "two"] };
    let session = || -> Result<(Layer, Layer), String> {
        let offer = Offer::new()?;
        let (answer, acceptor) = accept(Some(&offer.field()), &context).ok_or("no layer was agreed")?;
        Ok((offer.finish(&answer, &context)?, acceptor))
    };
    let frame = |line: &str| serde_json::from_str::<Wire>(line).map_err(|e| e.to_string());
    let line = serde_json::to_string(&Wire::Challenge { nonce: "hello".into() }).map_err(|e| e.to_string())?;

    let (mut a, mut b) = session()?;
    let first = a.send.wrap(&line)?;
    if !matches!(b.receive.unwrap(frame(&first)?), Ok(Wire::Challenge { nonce }) if nonce == "hello") { return Err("an honest frame did not arrive".into()); }
    let mut tried = vec![("A recorded frame is sent a second time", b.receive.unwrap(frame(&first)?).is_err())];

    let (mut a, mut b) = session()?;
    let sent = a.send.wrap(&line)?;
    let at = sent.len() / 2;
    let other = if sent.as_bytes()[at] == b'A' { "B" } else { "A" };
    tried.push(("One letter of a frame is changed on the way", b.receive.unwrap(frame(&format!("{}{other}{}", &sent[..at], &sent[at + 1..]))?).is_err()));

    let (_, mut b) = session()?;
    tried.push(("The protection is left off in the middle of a session", b.receive.unwrap(frame(&line)?).is_err()));

    let (mut a, _) = session()?;
    let (_, mut stranger) = session()?;
    tried.push(("A frame of one session is sent into another", stranger.receive.unwrap(frame(&a.send.wrap(&line)?)?).is_err()));

    // Somebody who knows no pair key puts values of their own into the exchange.
    let offer = Offer::new()?;
    let wrong = random::<32>()?;
    let (answer, mut stranger) = accept(Some(&offer.field()), &Context { pair: &wrong, ..context }).ok_or("no layer was agreed")?;
    let mut a = offer.finish(&answer, &context)?;
    tried.push(("A stranger answers in place of the paired computer", stranger.receive.unwrap(frame(&a.send.wrap(&line)?)?).is_err()));
    Ok(tried)
}

#[cfg(test)]
#[path = "link_hybrid_tests.rs"]
mod tests;
