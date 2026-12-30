//! Phone bridges: Consilium over Telegram, Discord or Matrix, next to the Signal one.
//!
//! The person makes a bot, gives its token (kept in the secrets vault, never in a file of its own)
//! and pairs one chat with it. After that the bridge
//! - passes on what they write there, once it got past `guard`;
//! - sends back the answers to it, and what waits for the person if they chose that;
//! - lets them answer a request that it showed them. Whatever needs the person at the computer
//!   (administrator rights, installs, what an optional feature asks, commands) stays there.
//!
//! These services can read what passes through a bot, which the person is told before anything is
//! sent. No bridge listens on a port: each one asks its service for news.

mod discord;
mod guard;
pub(crate) mod http;
mod matrix;
mod outbound;
mod telegram;

use crate::engine::Engine;
use crate::store::DeliveryContext;
use guard::{Ledger, Verdict};
use http::{Failure, Service};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::watch;
use zeroize::Zeroizing;

pub const SWITCH: &str = "phone_bridges";
const CHANGED: &str = "phone-bridges/changed";
/// What the tokens are filed under in the vault.
const KEPT_AS: &str = "bridge";
const PAIRING_MS: u64 = 10 * 60 * 1000;
/// Wrong codes before the pairing is given up.
const MAX_WRONG: u32 = 10;
const GUESSED: &str = "Too many wrong codes. Connect again.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Telegram,
    Discord,
    Matrix,
}

const KINDS: [Kind; 3] = [Kind::Telegram, Kind::Discord, Kind::Matrix];

impl Kind {
    fn id(self) -> &'static str {
        match self { Kind::Telegram => "telegram", Kind::Discord => "discord", Kind::Matrix => "matrix" }
    }
    fn name(self) -> &'static str {
        match self { Kind::Telegram => "Telegram", Kind::Discord => "Discord", Kind::Matrix => "Matrix" }
    }
    fn service(self, base: &str, token: Zeroizing<String>) -> Result<Service, String> {
        let scheme = match self { Kind::Telegram => "", Kind::Discord => "Bot", Kind::Matrix => "Bearer" };
        Service::new(self.name(), base, scheme, token)
    }
}

/// What is sent without being asked for from the phone.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Follow {
    /// Answers to what was written from this phone, and nothing else.
    #[default]
    Asked,
    /// Also what waits for the person's yes or no.
    Requests,
    /// Everything the AIs say in this computer's conversations.
    All,
}

/// One paired chat. Nothing in here is secret.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Link {
    base: String,
    bot: String,
    bot_name: String,
    user: String,
    user_name: String,
    /// Empty until the person has paired.
    chat: String,
    /// Where the pairing code is waited for, when that is known before.
    #[serde(default)]
    room: String,
    #[serde(default)]
    follow: Follow,
}

struct Inbound {
    id: String,
    user: String,
    user_name: String,
    chat: String,
    sent_ms: u64,
    text: String,
    /// Why this is not taken as the person's own words, if it is not.
    problem: Option<&'static str>,
}

#[derive(Debug, Clone, PartialEq)]
struct Pairing {
    code: String,
    until: u64,
    wrong: u32,
}

#[derive(Debug, Clone, Default)]
struct Live {
    problem: String,
    connected: bool,
    pairing: Option<Pairing>,
    received: Option<u64>,
    sent: Option<u64>,
    /// The requests this phone was shown. Only these can be answered from it.
    shown: Vec<String>,
}

static LIVE: Mutex<BTreeMap<(PathBuf, Kind), Live>> = Mutex::new(BTreeMap::new());
/// Links are read and written here only, one at a time.
static LINKS: Mutex<()> = Mutex::new(());
/// How often each bridge was changed by the person. A bridge begins again when its own number moves.
static TURNS: std::sync::LazyLock<watch::Sender<BTreeMap<(PathBuf, Kind), u64>>> = std::sync::LazyLock::new(|| watch::channel(BTreeMap::new()).0);

fn restart(data: &Path, kind: Kind) {
    TURNS.send_modify(|turns| *turns.entry((data.to_path_buf(), kind)).or_default() += 1);
}

fn live<T>(data: &Path, kind: Kind, with: impl FnOnce(&mut Live) -> T) -> T {
    with(LIVE.lock().unwrap_or_else(|e| e.into_inner()).entry((data.to_path_buf(), kind)).or_default())
}

fn folder(data: &Path) -> PathBuf {
    data.join("bridges")
}

fn links(data: &Path) -> Result<BTreeMap<String, Link>, String> {
    let path = folder(data).join("bridges.json");
    Ok(crate::saved::read_json(&path).map_err(|fault| fault.of(&path))?.unwrap_or_default())
}

fn link(data: &Path, kind: Kind) -> Result<Option<Link>, String> {
    Ok(links(data)?.remove(kind.id()))
}

fn change(data: &Path, kind: Kind, with: impl FnOnce(&mut Option<Link>)) -> Result<(), String> {
    let _one = LINKS.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = links(data)?;
    let mut one = all.remove(kind.id());
    with(&mut one);
    if let Some(one) = one {
        all.insert(kind.id().into(), one);
    }
    std::fs::create_dir_all(folder(data)).map_err(|e| e.to_string())?;
    crate::link::write_private_whole(&folder(data).join("bridges.json"), &serde_json::to_vec_pretty(&all).map_err(|e| e.to_string())?)
}

fn ledger_path(data: &Path, kind: Kind) -> PathBuf {
    folder(data).join(format!("{}-seen.json", kind.id()))
}

fn changed(engine: &Engine) {
    engine.ui.signal(CHANGED, &serde_json::json!({}));
}

// ---- the window ------------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct Row {
    service: Kind,
    /// "off", "pairing", "connecting", "on" or "failed".
    state: &'static str,
    detail: String,
    bot: String,
    person: String,
    server: String,
    follow: Follow,
    /// The words that pair the chat, while they are waited for.
    code: String,
    until: u64,
    received: Option<u64>,
    sent: Option<u64>,
}

#[derive(Debug, Serialize)]
pub struct View {
    /// Why no bridge can be connected yet, or nothing.
    blocked: String,
    bridges: Vec<Row>,
}

#[derive(Deserialize)]
#[serde(tag = "what", rename_all = "snake_case")]
pub enum Step {
    /// `server` is needed for Matrix only, `person` for Discord and Matrix.
    Connect { service: Kind, server: String, token: String, person: String },
    Disconnect { service: Kind },
    Follow { service: Kind, follow: Follow },
    Test { service: Kind },
}

fn blocked(data: &Path) -> String {
    if !crate::features::is_on(data, SWITCH) {
        return "Turn the phone bridges on first.".into();
    }
    if !crate::features::is_on(data, crate::vault::SWITCH) {
        return "A bridge keeps its bot's token in the Secrets vault. Turn that on first.".into();
    }
    crate::vault::ready(data).err().unwrap_or_default()
}

fn view(data: &Path) -> Result<View, String> {
    let all = links(data)?;
    let on = crate::features::is_on(data, SWITCH);
    let bridges = KINDS.into_iter().map(|kind| {
        let link = all.get(kind.id()).cloned();
        let now = live(data, kind, |live| live.clone());
        let pairing = now.pairing.filter(|_| on && link.as_ref().is_some_and(|link| link.chat.is_empty()));
        let state = match &link {
            None => "off",
            Some(_) if !on => "off",
            Some(_) if !now.problem.is_empty() => "failed",
            Some(link) if link.chat.is_empty() => if pairing.is_some() { "pairing" } else { "failed" },
            Some(_) if now.connected => "on",
            Some(_) => "connecting",
        };
        let detail = if state == "failed" && now.problem.is_empty() { "The code was not used in time. Connect again.".into() } else { now.problem };
        let link = link.unwrap_or_default();
        Row {
            service: kind, state, detail, bot: link.bot_name, person: if link.user_name.is_empty() { link.user } else { link.user_name },
            server: http::host_of(&link.base), follow: link.follow, code: pairing.as_ref().map(|p| p.code.clone()).unwrap_or_default(),
            until: pairing.map_or(0, |p| p.until), received: now.received, sent: now.sent,
        }
    }).collect();
    Ok(View { blocked: blocked(data), bridges })
}

/// Eight characters that are not mistaken for each other.
fn new_code() -> String {
    const LETTERS: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
    let mut code = String::new();
    while code.len() < 8 {
        // Bytes past the last whole round of letters would make the first letters likelier.
        code.extend(uuid::Uuid::new_v4().as_bytes().iter().enumerate().filter(|(at, byte)| !matches!(at, 6 | 8) && usize::from(**byte) < LETTERS.len() * 8)
            .map(|(_, byte)| LETTERS[usize::from(*byte) % LETTERS.len()] as char).take(8 - code.len()));
    }
    code
}

async fn connect(engine: &Arc<Engine>, kind: Kind, server: &str, token: String, person: &str) -> Result<(), String> {
    let data = engine.data.clone();
    let why = blocked(&data);
    if !why.is_empty() {
        return Err(why);
    }
    let token = Zeroizing::new(token.trim().to_owned());
    if token.is_empty() || token.len() > 4_096 || !token.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("Paste the whole token of the bot, on one line.".into());
    }
    let person = person.trim();
    let base = match kind {
        _ if !server.trim().is_empty() => http::checked_base(server)?,
        Kind::Telegram => telegram::BASE.into(),
        Kind::Discord => discord::BASE.into(),
        Kind::Matrix => return Err("Give the address of your homeserver.".into()),
    };
    if kind != Kind::Matrix && !server.trim().is_empty() && !base.starts_with("http://") {
        return Err(format!("{} has one service. Another address can only be a server on this computer.", kind.name()));
    }
    match kind {
        Kind::Discord if !discord::is_id(person) => return Err("Give your Discord user id, a long number. In Discord, turn on Developer Mode, right-click your name and choose Copy User ID.".into()),
        Kind::Matrix if !matrix::is_user(person) => return Err("Give your own name on Matrix, such as @you:example.org.".into()),
        _ => {}
    }
    let host = http::host_of(&base);
    let pages = vec![format!("Connect Consilium to {name}?\n\nServer: {host}\n\nWhat you write to the bot, and the AIs' answers, pass through that server. {name} can read them: a chat with a bot is not end-to-end encrypted.\n\nThe chat you pair can give your AIs work in this computer's newest conversation, stop them, and say yes or no to what they ask in words. They then act with the access they have on this computer. It cannot approve command boxes, tool calls, installs or administrator rights.",
        name = kind.name())];
    if !crate::window_engine::confirm(&format!("Connect to {}", kind.name()), "Connect", pages).await {
        return Err("Nothing was connected.".into());
    }
    let service = kind.service(&base, token.clone())?;
    let signed_in = match kind {
        Kind::Telegram => telegram::sign_in(&service).await,
        Kind::Discord => discord::sign_in(&service).await,
        Kind::Matrix => matrix::sign_in(&service).await,
    };
    let (bot, bot_name) = signed_in.map_err(|failure| failure.to_string())?;
    if bot == person {
        return Err("That is the bot's own name. Give yours.".into());
    }
    crate::vault::put(&data, KEPT_AS, kind.id(), "", &token)?;
    // A new pairing starts with a new ledger: another bot counts its messages from the start.
    let _ = std::fs::remove_file(ledger_path(&data, kind));
    outbound::forget(&data, kind);
    let mut made = Link { base, bot, bot_name, user: person.to_owned(), ..Default::default() };
    if kind == Kind::Discord {
        let chat = discord::chat_with(&service, person).await.map_err(|failure| failure.to_string())?;
        let hello = Link { chat: chat.clone(), ..made.clone() };
        made.room = chat;
        discord::send(&service, &hello, "Consilium: send the code that Consilium shows on your computer.").await.map_err(|failure| failure.to_string())?;
    }
    live(&data, kind, |live| *live = Live { pairing: Some(Pairing { code: new_code(), until: crate::store::now_ms() + PAIRING_MS, wrong: 0 }), ..Default::default() });
    change(&data, kind, |link| *link = Some(made))
}

async fn act(engine: &Arc<Engine>, step: Step) -> Result<(), String> {
    match step {
        Step::Connect { service, server, token, person } => {
            connect(engine, service, &server, token, &person).await?;
            restart(&engine.data, service);
        }
        Step::Disconnect { service } => {
            change(&engine.data, service, |link| *link = None)?;
            restart(&engine.data, service);
            live(&engine.data, service, |live| *live = Live::default());
            let _ = std::fs::remove_file(ledger_path(&engine.data, service));
            outbound::forget(&engine.data, service);
            // The vault may be locked. The link is gone either way, and the panel lists the token.
            crate::vault::remove(&engine.data, KEPT_AS, service.id()).map_err(|why| format!("Disconnected, but the token is still in the vault: {why}"))?;
        }
        Step::Follow { service, follow } => {
            change(&engine.data, service, |link| if let Some(link) = link { link.follow = follow })?;
            restart(&engine.data, service);
        }
        Step::Test { service } => {
            let link = link(&engine.data, service)?.filter(|link| !link.chat.is_empty()).ok_or("Pair the chat first.")?;
            let open = open(&engine.data, service, &link)?;
            send(service, &open, &link, "Consilium: this is the test message you asked for.").await.map_err(|failure| failure.to_string())?;
            live(&engine.data, service, |live| live.sent = Some(crate::store::now_ms()));
        }
    }
    Ok(())
}

/// The Phone bridges panel.
#[tauri::command]
pub async fn messenger_view(state: tauri::State<'_, crate::AppState>) -> Result<View, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || view(&engine.data)).await
}

#[tauri::command]
pub async fn messenger_step(state: tauri::State<'_, crate::AppState>, step: Step) -> Result<View, String> {
    let engine = state.engine.clone();
    let done = act(&engine, step).await;
    changed(&engine);
    done?;
    crate::ui_request::blocking(move || view(&engine.data)).await
}

// ---- the running bridges ---------------------------------------------------------------------

/// Runs while the window is open: every paired bridge, for as long as the switch is on.
pub async fn serve(engine: Arc<Engine>) {
    tokio::join!(supervise(&engine, Kind::Telegram), supervise(&engine, Kind::Discord), supervise(&engine, Kind::Matrix));
}

/// Ends a bridge and begins it again only when its own switch or its own link was changed: one
/// that is ended in the middle may have taken a message and not answered it yet.
async fn supervise(engine: &Arc<Engine>, kind: Kind) {
    let (mut switches, mut turns) = (crate::features::changes(), TURNS.subscribe());
    let place = (engine.data.clone(), kind);
    loop {
        let now = |turns: &mut watch::Receiver<BTreeMap<_, u64>>| (crate::features::is_on(&engine.data, SWITCH), turns.borrow_and_update().get(&place).copied());
        let wanted = now(&mut turns);
        let run = async {
            if wanted.0 {
                keep(engine, kind).await;
            }
            std::future::pending::<()>().await
        };
        let other = async {
            while now(&mut turns) == wanted {
                tokio::select! { _ = switches.changed() => {} _ = turns.changed() => {} }
            }
        };
        tokio::select! { _ = run => {} _ = other => {} }
    }
}

fn open(data: &Path, kind: Kind, link: &Link) -> Result<Service, String> {
    let token = crate::vault::read(data, KEPT_AS, kind.id())?.ok_or("The bot's token is not in the vault any more. Connect again.")?;
    kind.service(&link.base, token)
}

/// One bridge, begun again after every failure, each time after a longer wait.
async fn keep(engine: &Arc<Engine>, kind: Kind) {
    let data = &engine.data;
    let mut wait = 2;
    loop {
        let begun = std::time::Instant::now();
        let ended = match link(data, kind) {
            Ok(None) => return,
            Err(why) => Failure::Other(why),
            Ok(Some(link)) if link.chat.is_empty() && live(data, kind, |live| live.pairing.is_none()) => return,
            Ok(Some(link)) => run(engine, kind, link).await,
        };
        live(data, kind, |live| { live.connected = false; live.problem = ended.to_string(); });
        changed(engine);
        if begun.elapsed() > Duration::from_secs(120) {
            wait = 2;
        }
        tokio::time::sleep(match ended {
            Failure::Wait(time) => time,
            // Only the person can change this, and most of what they do starts the bridge again.
            Failure::Refused(_) => Duration::from_secs(300),
            Failure::Other(_) => { wait = (wait * 2).min(120); Duration::from_secs(wait) }
        }).await;
    }
}

async fn run(engine: &Arc<Engine>, kind: Kind, link: Link) -> Failure {
    let data = engine.data.clone();
    let service = match open(&data, kind, &link) {
        Ok(service) => service,
        Err(why) => return Failure::Other(why),
    };
    let ledger = match Ledger::open(&ledger_path(&data, kind), &link.bot) {
        Ok(ledger) => Arc::new(Mutex::new(ledger)),
        Err(why) => return Failure::Other(format!("Which messages came before cannot be read, so none is taken: {why}")),
    };
    // Paired in the middle of a run: the bridge begins again with the chat it now has.
    if link.chat.is_empty() {
        return inbound(engine, kind, &service, link, ledger).await;
    }
    tokio::select! {
        ended = inbound(engine, kind, &service, link.clone(), ledger) => ended,
        ended = outbound::forward(engine, kind, &service, &link) => ended,
    }
}

async fn poll(kind: Kind, service: &Service, link: &Link, cursor: Option<&str>) -> Result<(Vec<Inbound>, Option<String>), Failure> {
    match kind {
        Kind::Telegram => telegram::poll(service, cursor).await,
        Kind::Discord => discord::poll(service, if link.chat.is_empty() { &link.room } else { &link.chat }, cursor).await,
        Kind::Matrix => matrix::poll(service, link, link.chat.is_empty(), cursor).await,
    }
}

/// Sends one text, in as many messages as the service needs.
async fn send(kind: Kind, service: &Service, link: &Link, text: &str) -> Result<(), Failure> {
    let limit = match kind { Kind::Telegram => 4_000, Kind::Discord => 1_900, Kind::Matrix => 16_000 };
    for piece in outbound::pieces(text, limit) {
        // Too fast is not a failure: wait as long as the service says, a few times.
        for tries in 0.. {
            let sent = match kind {
                Kind::Telegram => telegram::send(service, link, &piece).await,
                Kind::Discord => discord::send(service, link, &piece).await,
                Kind::Matrix => matrix::send(service, link, &piece).await,
            };
            match sent {
                Err(Failure::Wait(time)) if tries < 3 => tokio::time::sleep(time).await,
                Err(other) => return Err(other),
                Ok(()) => break,
            }
        }
    }
    Ok(())
}

async fn inbound(engine: &Arc<Engine>, kind: Kind, service: &Service, link: Link, ledger: Arc<Mutex<Ledger>>) -> Failure {
    let data = &engine.data;
    loop {
        if link.chat.is_empty() && live(data, kind, |live| live.pairing.as_ref().is_none_or(|p| p.until < crate::store::now_ms())) {
            live(data, kind, |live| live.pairing = None);
            return Failure::Refused("The code was not used in time. Connect again.".into());
        }
        let cursor = ledger.lock().unwrap_or_else(|e| e.into_inner()).cursor().map(str::to_owned);
        let (messages, next) = match poll(kind, service, &link, cursor.as_deref()).await {
            Ok(found) => found,
            Err(failure) => return failure,
        };
        if live(data, kind, |live| { let news = !live.connected || !live.problem.is_empty(); live.connected = true; live.problem.clear(); news }) {
            changed(engine);
        }
        for message in messages {
            // Admitted and acted on in one go on another thread: a bridge that is switched off in
            // the middle has either not seen a message or has finished with it.
            let (engine_, link_, ledger_) = (engine.clone(), link.clone(), ledger.clone());
            let taken = tokio::task::spawn_blocking(move || {
                let mut ledger = ledger_.lock().unwrap_or_else(|e| e.into_inner());
                take(&engine_, kind, &link_, &mut ledger, message)
            }).await;
            match taken {
                Ok(Taken::Nothing) => {}
                Ok(Taken::Answer(answer)) => match send(kind, service, &link, &answer).await {
                    Ok(()) => { live(data, kind, |live| live.sent = Some(crate::store::now_ms())); changed(engine); }
                    Err(failure) => return failure,
                },
                Ok(Taken::Paired(paired)) => {
                    // A chat that cannot be answered is not kept, such as a room with others in it.
                    if let Err(failure) = send(kind, service, &paired, "Consilium: this chat is paired. Write here to give your AIs work. \"help\" lists what else you can say.").await {
                        let undone = change(data, kind, |link| if let Some(link) = link { link.chat.clear() });
                        return Failure::Refused(undone.err().unwrap_or_else(|| failure.to_string()));
                    }
                    restart(data, kind);
                    changed(engine);
                    return Failure::Other(String::new());
                }
                Ok(Taken::Stop(why)) => return Failure::Refused(why),
                Err(_) => return Failure::Other("A message could not be handled.".into()),
            }
        }
        if let Err(why) = ledger.lock().unwrap_or_else(|e| e.into_inner()).moved(next) {
            return Failure::Other(format!("Where the bridge is cannot be saved: {why}"));
        }
    }
}

enum Taken {
    Nothing,
    Answer(String),
    Paired(Link),
    Stop(String),
}

/// One message, judged and acted on. Strangers get no answer at all, so nobody learns from the bot
/// that it belongs to someone.
fn take(engine: &Arc<Engine>, kind: Kind, link: &Link, ledger: &mut Ledger, message: Inbound) -> Taken {
    if link.chat.is_empty() {
        return pair(engine, kind, link, ledger, message);
    }
    if message.user != link.user || message.chat != link.chat {
        return Taken::Nothing;
    }
    let now = crate::store::now_ms();
    let verdict = match ledger.admit(&message.id, message.sent_ms, now) {
        Ok(verdict) => verdict,
        Err(why) => return Taken::Stop(format!("What came in cannot be written down, so nothing is taken: {why}")),
    };
    if verdict != Verdict::Repeated {
        live(&engine.data, kind, |live| live.received = Some(now));
        changed(engine);
    }
    Taken::Answer(match (verdict, message.problem) {
        (Verdict::Repeated, _) => return Taken::Nothing,
        (Verdict::Old, _) => "Consilium: that message came too late to act on, so nothing was done. Send it again if you still want it.".into(),
        (Verdict::TooMany, _) => "Consilium: too many messages in one minute. That one was not taken.".into(),
        (_, Some("encrypted")) => "Consilium: this room is encrypted, and the bridge cannot read it. Make a new room without encryption.".into(),
        (_, Some(problem)) => format!("Consilium: that was {problem}, so it was not taken. Write it as a new message."),
        (Verdict::Fresh, None) => said(engine, kind, link, message.text.trim()),
    })
}

fn pair(engine: &Arc<Engine>, kind: Kind, link: &Link, ledger: &mut Ledger, message: Inbound) -> Taken {
    let now = crate::store::now_ms();
    if (!link.user.is_empty() && message.user != link.user) || ledger.admit(&message.id, message.sent_ms, now) != Ok(Verdict::Fresh) {
        return Taken::Nothing;
    }
    if message.problem == Some("encrypted") {
        return Taken::Stop("That room is encrypted, and the bridge cannot read it. Make a new room without encryption and invite the bot there.".into());
    }
    if message.problem.is_some() {
        return Taken::Nothing;
    }
    let given: String = message.text.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_uppercase();
    let right = live(&engine.data, kind, |live| {
        let Some(pairing) = live.pairing.as_mut().filter(|pairing| pairing.until >= now) else { return false };
        if given == pairing.code {
            live.pairing = None;
            return true;
        }
        // Telegram opens every chat with this word by itself.
        if given != "START" {
            pairing.wrong += 1;
        }
        if pairing.wrong >= MAX_WRONG {
            live.pairing = None;
            live.problem = GUESSED.into();
        }
        false
    });
    if !right {
        return if live(&engine.data, kind, |live| live.pairing.is_none()) { Taken::Stop(GUESSED.into()) } else { Taken::Nothing };
    }
    let paired = Link { user: message.user, user_name: message.user_name, chat: message.chat, ..link.clone() };
    match change(&engine.data, kind, |link| *link = Some(paired.clone())) {
        Ok(()) => Taken::Paired(paired),
        Err(why) => Taken::Stop(format!("The pairing could not be saved: {why}")),
    }
}

/// A short word for one request, so that an answer cannot land on another one.
fn tag(event: &str, index: usize) -> String {
    let digest = Sha256::digest(format!("{event}\n{index}"));
    digest[..3].iter().map(|byte| format!("{byte:02x}")).collect()
}

struct Request {
    tag: String,
    conversation: String,
    sender: String,
    text: String,
}

/// What waits for the person and may be answered from a phone, and how much more waits at the
/// computer: commands and tool calls, what a linked computer or a feature asks, and whatever asks
/// for administrator rights or an install.
fn waiting(engine: &Engine) -> (Vec<Request>, usize) {
    let found = crate::approvals::waiting(engine, crate::store::now_ms());
    let mut here = Vec::new();
    for group in found.groups.into_iter().filter(|group| !crate::peer_sync::is_mirror(&group.conversation)) {
        for item in group.items {
            if item.kind == crate::approvals::Kind::Request && !item.linked && item.sender != crate::council::CONSILIUM
                && !crate::prompt::requires_human_approval(&item.text) {
                here.push(Request { tag: tag(&item.event, item.index), conversation: group.conversation.clone(), sender: item.sender, text: item.text });
            }
        }
    }
    let elsewhere = found.total.saturating_sub(here.len());
    (here, elsewhere)
}

fn name_of(agent: &str) -> String {
    crate::agents::by_id(agent).map_or_else(|| agent.to_owned(), |agent| agent.name.to_owned())
}

/// The request as the phone sees it. Answering it needs its tag.
fn shown_request(engine: &Engine, kind: Kind, request: &Request) -> String {
    live(&engine.data, kind, |live| {
        if !live.shown.contains(&request.tag) {
            live.shown.push(request.tag.clone());
            let extra = live.shown.len().saturating_sub(200);
            live.shown.drain(..extra);
        }
    });
    let text = crate::redact::scrub(&request.text);
    format!("{} asks: {}\nAnswer with \"approve {tag}\" or \"deny {tag}\".", name_of(&request.sender), text, tag = request.tag)
}

const HELP: &str = "Consilium: what you can say here\n\
status: tasks, usage and what waits for you\n\
requests: the questions you can answer from here\n\
approve <mark> / deny <mark>: answer one of them\n\
stop: stop the AIs in the newest conversation\n\
help: this list\n\
Anything else goes to your AIs in the newest conversation on this computer.";

/// The person's own fresh words. The answer goes back to their phone.
fn said(engine: &Arc<Engine>, kind: Kind, link: &Link, text: &str) -> String {
    let plain = text.strip_prefix('/').unwrap_or(text);
    let lower = plain.to_ascii_lowercase();
    let words: Vec<&str> = lower.split_whitespace().collect();
    match words.as_slice() {
        ["help" | "start"] => return HELP.into(),
        ["status"] => return outbound::status(engine),
        ["requests"] => {
            let (requests, elsewhere) = waiting(engine);
            let mut lines: Vec<String> = requests.iter().take(10).map(|request| shown_request(engine, kind, request)).collect();
            if lines.is_empty() {
                lines.push("Consilium: nothing waits that you can answer from here.".into());
            }
            if elsewhere > 0 {
                lines.push(format!("{elsewhere} more can only be answered at the computer."));
            }
            return lines.join("\n\n");
        }
        ["stop"] => return stop(engine),
        [answer @ ("approve" | "deny"), mark] => return decide(engine, kind, link, *answer == "approve", mark),
        ["approve" | "approved" | "yes" | "ok" | "deny" | "denied" | "no"] => {
            return "Consilium: say which one, with its mark: \"approve <mark>\". \"requests\" lists them.".into();
        }
        _ => {}
    }
    // These words are how the window reports the person's own clicks. From outside they are never
    // taken, whatever they quote.
    const RECEIPTS: [&str; 6] = ["Approved:", "Denied:", "Response to request:", crate::autocontinue::RAN, crate::autocontinue::DENIED, crate::toolbox::CATALOG_INSTALL_PREFIX];
    if RECEIPTS.iter().any(|receipt| crate::prompt::strip_prefix_ci(text, receipt).is_some()) || crate::prompt::requires_human_approval(text) {
        return "Consilium: that reads like an approval given at the computer, so it was not taken. Answer requests with \"approve <mark>\".".into();
    }
    let Some(conversation) = newest(engine) else { return "Consilium: there is no conversation on this computer yet. Start one there first.".into() };
    deliver(engine, kind, link, &conversation, text, engine.config.regular().members)
}

/// The newest conversation this computer owns.
fn newest(engine: &Engine) -> Option<String> {
    engine.store.list().into_iter().map(|meta| meta.id).find(|id| !crate::peer_sync::is_mirror(id))
}

fn key(kind: Kind, link: &Link) -> String {
    format!("{}:{}", kind.id(), link.chat)
}

fn deliver(engine: &Arc<Engine>, kind: Kind, link: &Link, conversation: &str, text: &str, to: Vec<String>) -> String {
    // Answers are looked for from here on, also when this is the first word in a conversation.
    outbound::begin(engine, kind, conversation);
    let context = DeliveryContext { trigger: None, signal_group: Some(key(kind, link)) };
    match engine.send_with_delivery_context(conversation, text, vec![], to, 1, Some(kind.name()), None, context) {
        Ok(event) if event.to.is_empty() => "Consilium: it is in the conversation, but no AI is on to answer it.".into(),
        Ok(event) => format!("Consilium: passed to {}.", event.to.iter().map(|id| name_of(id)).collect::<Vec<_>>().join(", ")),
        Err(why) => format!("Consilium: that was not posted. {}", crate::redact::scrub(&why)),
    }
}

fn decide(engine: &Arc<Engine>, kind: Kind, link: &Link, yes: bool, mark: &str) -> String {
    if !live(&engine.data, kind, |live| live.shown.iter().any(|shown| shown == mark)) {
        return "Consilium: this chat was not shown a request with that mark. \"requests\" lists what waits.".into();
    }
    let Some(request) = waiting(engine).0.into_iter().find(|request| request.tag == mark) else {
        return "Consilium: that request does not wait any more.".into();
    };
    // The same words the request card sends (see `bridge::resolve_incoming_message`).
    let answer = format!("{}: {}", if yes { "Approved" } else { "Denied" }, request.text);
    deliver(engine, kind, link, &request.conversation, &answer, vec![request.sender])
}

fn stop(engine: &Arc<Engine>) -> String {
    let Some(conversation) = newest(engine) else { return "Consilium: there is no conversation on this computer.".into() };
    match engine.stop_by_person(&conversation) {
        Ok(true) => "Consilium: stopping the AIs in the newest conversation. They stay stopped until you write again.".into(),
        Ok(false) => "Consilium: nobody was answering in the newest conversation. The AIs stay stopped until you write again.".into(),
        Err(why) => format!("Consilium: they could not be stopped. {}", crate::redact::scrub(&why)),
    }
}

#[cfg(test)]
#[path = "../messenger_tests.rs"]
mod tests;
