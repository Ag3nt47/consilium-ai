//! On/off switch for local offline models (Qwen, DeepSeek-R1-8B, …) running on this computer.
//!
//! Rules:
//! - Every local model starts **off** each time Consilium starts. While off it is never asked,
//!   never probed over the network and never auto-started, so it takes no memory or CPU.
//! - The person turns one on with its Turn On button. Before its server starts, Consilium checks
//!   free memory and, when short, frees room safely: it stops the other local models it started
//!   itself. It never closes the person's own apps; if memory is still short it says which apps
//!   use the most and starts only when the person chooses "Start anyway".
//! - Turning off (or quitting Consilium) ends only the server Consilium started. A server the
//!   person started themselves (an Ollama other apps rely on, say) is left running.
//! - Models assigned to another linked computer are not switched here: they use that computer's
//!   resources, not this one's.

use std::collections::{HashMap, HashSet};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;

/// How long a model server may take to load its weights before Turn On gives up.
const START_TIMEOUT: Duration = Duration::from_secs(120);
/// Memory kept free for macOS/Windows and Consilium on top of the model's own needs.
pub(crate) const HEADROOM_MB: u64 = 768;
/// When the weights' size is unknown, assume a small (3B, 4-bit) model.
const DEFAULT_NEED_MB: u64 = 3 * 1024;
/// How long a server group whose launcher exited by itself gets to end after SIGTERM before the
/// rest of its group is force-stopped.
const STUBBORN_GRACE: Duration = Duration::from_secs(3);

/// A model server one or more cards use, keyed by its normalized address (two cards that point
/// at the same Ollama share one server).
struct Server {
    /// The server process Consilium started, or None when one was already answering.
    child: Option<std::process::Child>,
    _registered: Option<crate::reaper::Registered>,
    /// The cards switched on that use this server.
    users: Vec<String>,
}

#[derive(Default)]
struct Power {
    /// Card id → the address key of the server it uses.
    members: HashMap<String, String>,
    servers: HashMap<String, Server>,
    /// Cards being started. Each start owns its process here from the moment it is spawned, so
    /// Turn Off, deletion and quitting can end it at once without waiting for the start's async
    /// task to run again.
    starting: HashMap<String, Starting>,
    /// Groups of servers whose launcher exited by itself, sent SIGTERM and kept here (still
    /// owned) until the whole group is gone, so a worker that ignores SIGTERM is force-stopped
    /// after `STUBBORN_GRACE` or by quitting.
    dying: Vec<Dying>,
    /// Set when the app quits: no start may publish a server after that.
    closing: bool,
}

struct Dying {
    child: std::process::Child,
    _registered: Option<crate::reaper::Registered>,
    since: std::time::Instant,
}

/// A start in progress.
struct Starting {
    /// Set by Turn Off, deletion or quitting; the start may never publish a server afterwards.
    cancel: Arc<AtomicBool>,
    /// The server process this start spawned (and its crash-reaper registration), until it is
    /// published as on, abandoned, or taken by whoever cancelled the start.
    process: Option<(std::process::Child, crate::reaper::Registered)>,
}

impl Starting {
    fn is(&self, cancel: &AtomicBool) -> bool {
        std::ptr::eq(Arc::as_ptr(&self.cancel), cancel)
    }
}

/// Cancels `id`'s start, if any, and hands back the process it had spawned so the caller ends it.
fn cancel_start(power: &mut Power, id: &str) -> (bool, Option<Ending>) {
    match power.starting.get_mut(id) {
        Some(start) => {
            start.cancel.store(true, Ordering::SeqCst);
            (true, start.process.take().map(|(child, _registered)| Ending::new(child)))
        }
        None => (false, None),
    }
}

static POWER: Mutex<Option<Power>> = Mutex::new(None);

fn with_power<R>(f: impl FnOnce(&mut Power) -> R) -> R {
    with_power_in(&POWER, f)
}

/// Marks a test's made-up model as on, as if the person ran its server themselves, or as off.
#[cfg(test)]
pub(crate) fn test_power(id: &str, on: bool) {
    with_power(|power| {
        let key = format!("test:{id}");
        if on {
            power.servers.insert(key.clone(), Server { child: None, _registered: None, users: vec![id.into()] });
            power.members.insert(id.into(), key);
        } else {
            power.members.remove(id);
            power.servers.remove(&key);
        }
        crate::auto_power::global().release(id);
    });
}

/// Marks a test's made-up model as on and owned by automatic fallback.
#[cfg(test)]
pub(crate) fn test_fallback_power(id: &str) {
    let flag = AtomicBool::new(false);
    let (published, _, _) = promote(id, &format!("test:{id}"), &flag, true);
    assert!(published);
}

fn with_power_in<R>(lock: &Mutex<Option<Power>>, f: impl FnOnce(&mut Power) -> R) -> R {
    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let power = guard.get_or_insert_with(Power::default);
    prune(power);
    f(power)
}

/// A process taken out of `Power` to be ended. Every one is created while the `Power` lock is
/// held (it is the only way a process leaves `Power` other than quitting's own drain), and it
/// counts in `ENDING` from that moment until its process group is gone. Quitting drains `Power`
/// under the same lock and then waits for `ENDING` to reach zero, so it can never return while a
/// process it didn't see is still between being taken and being ended. Dropping it ends the
/// process, so no path can forget one.
struct Ending(Option<std::process::Child>);

impl Ending {
    fn new(child: std::process::Child) -> Self {
        *ENDING.0.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        Ending(Some(child))
    }

    /// Ends the process now, on this thread.
    fn finish(self) {
        drop(self);
    }

    /// Ends the process off the async thread; still counted until it is gone.
    fn in_background(self) {
        std::thread::spawn(move || self.finish());
    }

    #[cfg(test)]
    fn id(&self) -> u32 {
        self.0.as_ref().map_or(0, |c| c.id())
    }
}

impl Drop for Ending {
    fn drop(&mut self) {
        if let Some(child) = self.0.take() {
            end(child);
        }
        let mut n = ENDING.0.lock().unwrap_or_else(|e| e.into_inner());
        *n = n.saturating_sub(1);
        ENDING.1.notify_all();
    }
}

/// AIs whose server ended by itself since the last `take_lost`: they are off now, though nobody
/// switched them off.
static LOST: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn lost(users: &[String]) {
    LOST.lock().unwrap_or_else(|e| e.into_inner()).extend_from_slice(users);
}

pub(crate) fn take_lost() -> Vec<String> {
    std::mem::take(&mut *LOST.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Forgets servers Consilium started that have since exited and switches every card that used
/// one off together, so no card shows ON over a server that is gone.
fn prune(power: &mut Power) {
    // A group that outlived its grace is force-stopped. It becomes an `Ending` here, under the
    // lock, so it stays counted until its group is confirmed gone: quitting waits for it instead
    // of returning while the SIGKILLed group still exists.
    let mut keep = Vec::with_capacity(power.dying.len());
    for d in power.dying.drain(..) {
        let pgid = d.child.id();
        if !group_alive(pgid) {
            continue;
        }
        if d.since.elapsed() >= STUBBORN_GRACE {
            signal_group(pgid, true);
            Ending::new(d.child).in_background();
            continue;
        }
        keep.push(d);
    }
    power.dying = keep;
    let dead: Vec<String> = power
        .servers
        .iter_mut()
        .filter_map(|(key, s)| s.child.as_mut()?.try_wait().ok().flatten().map(|_| key.clone()))
        .collect();
    for key in dead {
        if let Some(server) = power.servers.remove(&key) {
            for user in &server.users {
                power.members.remove(user);
                crate::auto_power::global().release(user);
            }
            lost(&server.users);
            // The launcher has exited; anything left in its group goes too. The group stays
            // owned in `dying` until it is gone, and a later prune force-stops what ignored SIGTERM.
            if let Some(child) = server.child {
                signal_group(child.id(), false);
                power.dying.push(Dying { child, _registered: server._registered, since: std::time::Instant::now() });
                // Make sure that later prune happens even if nothing else touches the switches.
                std::thread::spawn(|| {
                    std::thread::sleep(STUBBORN_GRACE + Duration::from_millis(200));
                    with_power(|_| ());
                });
            }
        }
    }
}

/// The key two base URLs share when they reach the same server: host (any loopback spelling is
/// one host) and port.
fn endpoint_key(base_url: &str) -> String {
    let Ok(url) = reqwest::Url::parse(base_url.trim()) else { return base_url.trim().to_ascii_lowercase() };
    let host = url.host_str().unwrap_or("").trim_matches(|c| c == '[' || c == ']').to_ascii_lowercase();
    let loopback = host == "localhost"
        || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback() || ip.is_unspecified());
    let port = url.port_or_known_default().unwrap_or(0);
    format!("{}:{port}", if loopback { "loopback" } else { host.as_str() })
}

/// What switching one card off did to its server.
enum Released {
    NotOn,
    /// Consilium started it and nothing else uses it: end this process.
    Ended(Ending),
    /// Another card that is on still uses it.
    Shared,
    /// The person started it; it is left running.
    External,
}

fn release(power: &mut Power, id: &str) -> Released {
    let Some(key) = power.members.remove(id) else { return Released::NotOn };
    let Some(server) = power.servers.get_mut(&key) else { return Released::External };
    server.users.retain(|u| u != id);
    if !server.users.is_empty() {
        return Released::Shared;
    }
    match power.servers.remove(&key).and_then(|s| s.child) {
        Some(child) => Released::Ended(Ending::new(child)),
        None => Released::External,
    }
}

/// Publishes `id` as on, using the server at `key` and the process its start spawned, if any.
/// Returns whether it was published (false when its start was cancelled meanwhile), whether the
/// server is one Consilium started, and a process that must be ended because it was not kept.
fn promote(id: &str, key: &str, cancel: &AtomicBool, fallback: bool) -> (bool, bool, Option<Ending>) {
    with_power(|power| {
        let process = power
            .starting
            .get_mut(id)
            .filter(|start| start.is(cancel))
            .and_then(|start| start.process.take());
        let (child, registered) = match process {
            Some((child, registered)) => (Some(child), Some(registered)),
            None => (None, None),
        };
        if cancel.load(Ordering::SeqCst) || power.closing {
            return (false, false, child.map(Ending::new));
        }
        let server = power
            .servers
            .entry(key.to_string())
            .or_insert_with(|| Server { child: None, _registered: None, users: Vec::new() });
        let mut leftover = None;
        if let Some(c) = child {
            if server.child.is_none() {
                server.child = Some(c);
                server._registered = registered;
            } else {
                leftover = Some(Ending::new(c));
            }
        }
        if !server.users.iter().any(|u| u == id) {
            server.users.push(id.to_string());
        }
        let owned = server.child.is_some();
        power.members.insert(id.to_string(), key.to_string());
        if fallback {
            crate::auto_power::global().claim(id);
        } else {
            crate::auto_power::global().release(id);
        }
        (true, owned, leftover)
    })
}

/// Processes taken out of `Power` and not yet ended (see `Ending`); quitting waits for them.
static ENDING: (Mutex<usize>, std::sync::Condvar) = (Mutex::new(0), std::sync::Condvar::new());

/// Waits until every taken process has been ended. There is no timeout here: each `Ending`
/// drops (and decrements) only after `end` returns, and `end` itself is bounded (about 8 s, SIGKILL
/// included), so this cannot return early while a counted group may still be alive.
fn wait_for_ends() {
    let n = ENDING.0.lock().unwrap_or_else(|e| e.into_inner());
    drop(ENDING.1.wait_while(n, |n| *n > 0).unwrap_or_else(|e| e.into_inner()));
}

/// Whether `id` is a local model whose power this computer controls.
pub fn controlled(id: &str) -> bool {
    crate::agents::is_local_id(id) && hosted_here(crate::customai::model_host(id).as_deref())
}

fn hosted_here(host: Option<&str>) -> bool {
    host.is_none_or(|h| h.is_empty() || h == "local")
}

/// Whether `id` is a local model on this computer that is switched on.
pub fn is_on(id: &str) -> bool {
    with_power(|power| power.members.contains_key(id))
}

/// Whether `id` must sit out because it is a local model that is switched off.
pub fn is_powered_off(id: &str) -> bool {
    controlled(id) && !is_on(id)
}

/// Keep manual-only and archived cards out of the standby queue, including saved old rankings.
pub(crate) fn automatic_start_allowed(id: &str) -> bool {
    !crate::red_team::specialist(id) && crate::customai::entry(id).is_none_or(|entry| {
        !crate::red_team::specialist_entry(&entry) && !crate::model_archive::archived_entry(&entry)
    })
}

/// "on", "off" or "starting" for a local model on this computer; None for every other AI.
pub fn state(id: &str) -> Option<&'static str> {
    if !controlled(id) {
        return None;
    }
    Some(with_power(|power| card_state(power, id)))
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PowerReport {
    pub id: String,
    pub state: String,
    /// What was done to make room, in plain words.
    pub freed: Vec<String>,
    pub need_mb: u64,
    pub available_mb: u64,
    /// Set when memory is still short: the biggest apps the person could close.
    pub short_by_mb: Option<u64>,
    pub top_apps: Vec<String>,
    pub detail: String,
}

fn card_state(power: &Power, id: &str) -> &'static str {
    if power.members.contains_key(id) { "on" }
    else if power.starting.contains_key(id) { "starting" }
    else { "off" }
}

/// The GUI publishes its actual card states for other processes to observe. This does not
/// transfer power ownership or permit a terminal to start an off card.
pub(crate) fn snapshot_cards() -> Vec<(crate::customai::CustomAi, &'static str)> {
    let entries = crate::customai::local_power_entries();
    with_power(|power| entries.into_iter().filter(|entry| hosted_here(entry.host.as_deref())).map(|entry| {
        let state = card_state(power, &entry.id);
        (entry, state)
    }).collect())
}

/// The program that starts this model's server, if one can be found.
///
/// Order: the `launcher` saved with the AI, then a `*-server` script of the person's own in
/// `~/.local/bin` that serves this model's port, then `ollama serve` for an Ollama address.
pub fn launcher_for(id: &str) -> Option<Launcher> {
    let entry = crate::customai::entry(id)?;
    let port = reqwest::Url::parse(&entry.base_url).ok()?.port_or_known_default()?;
    if let Some(path) = entry.launcher.as_deref().map(PathBuf::from) {
        return trusted_launcher(&path).then_some(Launcher::Program(path));
    }
    if let Some(path) = home_bin_scripts().into_iter().find(|p| serves_port(p, port)) {
        return Some(Launcher::Program(path));
    }
    (port == 11434).then_some(Launcher::Ollama)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Launcher {
    Program(PathBuf),
    Ollama,
}

fn home_bin_scripts() -> Vec<PathBuf> {
    let Some(home) = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }) else { return Vec::new() };
    let dir = Path::new(&home).join(".local").join("bin");
    let Ok(read) = std::fs::read_dir(&dir) else { return Vec::new() };
    let mut out: Vec<PathBuf> = read
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            stem.ends_with("-server") && trusted_launcher(p)
        })
        .collect();
    out.sort();
    out
}

/// A launcher must be a regular file the person owns that nobody else can change.
fn trusted_launcher(path: &Path) -> bool {
    if !path.is_absolute() {
        return false;
    }
    let Ok(meta) = std::fs::symlink_metadata(path) else { return false };
    if !meta.is_file() || meta.len() > 64 * 1024 * 1024 {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // SAFETY: getuid has no preconditions.
        let me = unsafe { libc::getuid() };
        meta.uid() == me && meta.mode() & 0o022 == 0 && meta.mode() & 0o100 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Whether a small launcher script serves `port` (it passes `--port <port>`).
fn serves_port(path: &Path, port: u16) -> bool {
    let Ok(meta) = std::fs::metadata(path) else { return false };
    if meta.len() > 16 * 1024 {
        return false;
    }
    let text = std::fs::read_to_string(path).unwrap_or_default();
    script_port(&text) == Some(port)
}

fn script_port(text: &str) -> Option<u16> {
    let words: Vec<&str> = text.split_whitespace().collect();
    words.iter().enumerate().find_map(|(i, w)| {
        if let Some(v) = w.strip_prefix("--port=") {
            return v.trim_matches('"').parse().ok();
        }
        (*w == "--port").then(|| words.get(i + 1)?.trim_matches('"').parse().ok()).flatten()
    })
}

/// The weights file a launcher script loads (`-m <file>` or `--model <file>`), when it says.
fn script_model(text: &str) -> Option<PathBuf> {
    let words: Vec<&str> = text.split_whitespace().collect();
    words.iter().enumerate().find_map(|(i, w)| {
        (*w == "-m" || *w == "--model").then(|| words.get(i + 1).map(|p| PathBuf::from(p.trim_matches('"')))).flatten()
    })
}

/// Memory this model needs: its weights plus a quarter for the context cache, and headroom.
fn need_mb(launcher: Option<&Launcher>) -> u64 {
    need_mb_with_headroom(launcher, HEADROOM_MB)
}

fn need_mb_with_headroom(launcher: Option<&Launcher>, headroom_mb: u64) -> u64 {
    let weights = match launcher {
        Some(Launcher::Program(p)) => std::fs::read_to_string(p)
            .ok()
            .and_then(|t| script_model(&t))
            .and_then(|m| std::fs::metadata(m).ok())
            .map(|m| m.len() / (1024 * 1024) + crate::speculation::extra_mb(p)),
        _ => None,
    };
    weights.map(|w| w + w / 4).unwrap_or(DEFAULT_NEED_MB).saturating_add(headroom_mb)
}

fn available_mb() -> u64 {
    sysinfo::System::new()
        .map(|mut s| {
            s.refresh_memory();
            s.available_memory() / (1024 * 1024)
        })
        .unwrap_or(0)
}

/// The biggest apps by memory, with their size, for the "close something first" note.
pub(crate) fn top_apps(limit: usize) -> Vec<String> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
    let Ok(mut sys) = System::new() else { return Vec::new() };
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_memory());
    let mut by_name: HashMap<String, u64> = HashMap::new();
    for p in sys.processes().values() {
        let name = p.name().to_string_lossy().to_string();
        *by_name.entry(name).or_default() += p.memory();
    }
    let mut all: Vec<(String, u64)> = by_name.into_iter().collect();
    all.sort_by_key(|entry| std::cmp::Reverse(entry.1));
    all.into_iter()
        .take(limit)
        .map(|(name, bytes)| format!("{name} ({:.1} GB)", bytes as f64 / 1_073_741_824.0))
        .collect()
}

/// A model-specific native probe is only appropriate for the usual local Ollama endpoint.
pub(crate) fn local_ollama_model<'a>(base_url: &str, model: &'a str) -> Option<&'a str> {
    let name = model.trim().to_ascii_lowercase();
    (crate::ollama_down::is_ollama_here(base_url)
        && reqwest::Url::parse(base_url).is_ok_and(|url| url.path().trim_end_matches('/') == "/v1")
        && !name.is_empty() && !name.ends_with(":cloud") && !name.ends_with("-cloud"))
        .then_some(model)
}

/// A valid list suffices for a generic server. A named local Ollama must have the requested tag.
async fn answers(base_url: &str, ollama_model: Option<&str>) -> bool {
    let Ok(client) = reqwest::Client::builder().timeout(Duration::from_secs(3)).build() else { return false };
    let url = format!("{}/models", base_url.trim_end_matches('/'));
    match client.get(url).send().await {
        Ok(response) if response.status().is_success() => crate::web_answer::json::<serde_json::Value>(response).await
            .is_ok_and(|body| body["data"].as_array().is_some_and(|list| {
                ollama_model.is_none_or(|model| list.iter().any(|item| item["id"].as_str()
                    .is_some_and(|id| crate::local_scout::canonical(id) == crate::local_scout::canonical(model))))
            })),
        _ => false,
    }
}

/// A full inventory can take minutes on a busy disk. Ask for one model without loading it,
/// pulling it or sending a chat. An empty running list alone proves nothing about that model.
pub(crate) async fn ollama_model_ready(base_url: &str, model: &str) -> Option<()> {
    #[derive(serde::Deserialize)]
    struct Running { models: Vec<crate::ollama::OllamaTagModel> }

    let root = base_url.trim_end_matches('/').strip_suffix("/v1")?;
    let client = reqwest::Client::builder().user_agent("Consilium").no_proxy()
        .redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_secs(90)).build().ok()?;
    let get = |route: &str| client.get(format!("{root}/api/{route}")).timeout(crate::ollama::LOCAL_STATUS_TIMEOUT).send();
    let (version, running) = tokio::join!(get("version"), get("ps"));
    let (version, running) = (version.ok()?, running.ok()?);
    if !version.status().is_success() || !running.status().is_success() { return None; }
    let info = crate::web_answer::json::<serde_json::Value>(version).await.ok()?;
    semver::Version::parse(info["version"].as_str()?).ok()?;
    let running = crate::web_answer::json::<Running>(running).await.ok()?;
    if running.models.iter().any(|tag| tag_matches(model, tag) && tag.size > 0 && !tag.digest.is_empty()) {
        return Some(());
    }
    let response = client.post(format!("{root}/api/show")).json(&serde_json::json!({ "model": model })).send().await.ok()?;
    if !response.status().is_success() { return None; }
    let shown = crate::web_answer::json::<serde_json::Value>(response).await.ok()?;
    (shown.get("error").is_none() && shown.get("remote_host").is_none() && shown.get("remote_model").is_none()
        && shown["details"]["format"].as_str().is_some_and(|format| !format.is_empty())
        && shown["model_info"]["general.architecture"].as_str().is_some_and(|family| !family.is_empty())
        && shown["capabilities"].as_array().is_some_and(|caps| caps.iter().any(|cap| cap == "completion")))
        .then_some(())
}

/// A slow or nonresponsive listener is not evidence that its address is vacant. Recheck an
/// existing listener a bounded number of times before reporting it as not ready. Never launch
/// another server over a socket that is accepting connections.
async fn existing_server(base_url: &str, ollama_model: Option<&str>, cancel: &AtomicBool) -> Result<bool, String> {
    if answers(base_url, ollama_model).await {
        return Ok(true);
    }
    let url = reqwest::Url::parse(base_url).map_err(|_| "The configured local server address is invalid.")?;
    let host = url.host_str().ok_or("The configured local server address has no host.")?.trim_matches(['[', ']']);
    let port = url.port_or_known_default().ok_or("The configured local server address has no port.")?;
    match tokio::time::timeout(Duration::from_secs(2), tokio::net::TcpStream::connect((host, port))).await {
        Ok(Err(error)) if error.kind() == ErrorKind::ConnectionRefused => Ok(false),
        Ok(Ok(socket)) => {
            drop(socket);
            if let Some(model) = ollama_model {
                let cancelled = async {
                    while !cancel.load(Ordering::SeqCst) {
                        tokio::time::sleep(Duration::from_millis(200)).await;
                    }
                };
                return tokio::select! {
                    biased;
                    _ = cancelled => Err("The model start was cancelled.".into()),
                    ready = ollama_model_ready(base_url, model) => match ready {
                        Some(()) => Ok(true),
                        None => Err(format!("A server is already listening, but Consilium could not confirm that Ollama has {model} available. It was left running. Check the model name or retry when the disk is less busy.")),
                    },
                };
            }
            for _ in 0..2 {
                tokio::time::sleep(Duration::from_millis(500)).await;
                if answers(base_url, None).await {
                    return Ok(true);
                }
            }
            Err("A server is already listening at the configured address, but its model listing is not responding yet. Consilium left it running; retry when it has recovered.".into())
        }
        _ => Err("Consilium could not confirm that the configured server address is free. No new server was started; retry when the address is reachable.".into()),
    }
}

const START_DIAGNOSTIC_LIMIT: usize = 8192;

#[derive(Default)]
struct StartupStderr {
    // Raw stderr never leaves this in-memory buffer. Dropping the startup capture clears it
    // and the reader continues draining the child until EOF, preventing a blocked launcher.
    tail: Mutex<Option<Vec<u8>>>,
    finished: tokio::sync::Notify,
}

impl StartupStderr {
    fn record(&self, bytes: &[u8]) {
        if let Some(tail) = self.tail.lock().unwrap().as_mut() {
            let keep = bytes.len().min(START_DIAGNOSTIC_LIMIT);
            let excess = (tail.len() + keep).saturating_sub(START_DIAGNOSTIC_LIMIT);
            drop(tail.drain(..excess));
            tail.extend_from_slice(&bytes[bytes.len() - keep..]);
        }
    }
}

struct StartupCapture(Arc<StartupStderr>);

impl StartupCapture {
    fn new() -> Self {
        Self(Arc::new(StartupStderr { tail: Mutex::new(Some(Vec::new())), ..StartupStderr::default() }))
    }

    fn attach(&self, mut stderr: std::process::ChildStderr) -> std::io::Result<()> {
        let capture = self.0.clone();
        let _reader = std::thread::Builder::new().name("local-server-stderr".into()).spawn(move || {
            let mut bytes = [0; 1024];
            loop {
                let n = match stderr.read(&mut bytes) {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                    Err(_) => break,
                };
                capture.record(&bytes[..n]);
            }
            capture.finished.notify_one();
        })?;
        Ok(())
    }

    async fn failure(&self) -> StartupFailure {
        // The direct child may exit before its stderr reader or a descendant closes the pipe.
        // A short wait captures its final error without waiting for an inherited handle forever.
        let _ = tokio::time::timeout(Duration::from_millis(200), self.0.finished.notified()).await;
        let guard = self.0.tail.lock().unwrap();
        startup_failure(&String::from_utf8_lossy(guard.as_deref().unwrap_or_default()))
    }
}

impl Drop for StartupCapture {
    fn drop(&mut self) {
        drop(self.0.tail.lock().unwrap().take());
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StartupFailure {
    AddressInUse,
    Memory,
    Permission,
    Model,
    Hardware,
    Unknown,
}

fn startup_failure(stderr: &str) -> StartupFailure {
    let text = stderr.to_ascii_lowercase();
    let contains = |phrases: &[&str]| phrases.iter().any(|phrase| text.contains(phrase));
    if contains(&["address already in use", "only one usage of each socket address", "eaddrinuse"]) {
        StartupFailure::AddressInUse
    } else if contains(&["out of memory", "not enough memory", "insufficient memory", "requires more system memory", "failed to allocate memory"]) {
        StartupFailure::Memory
    } else if contains(&["permission denied", "access is denied", "operation not permitted"]) {
        StartupFailure::Permission
    } else if contains(&["model not found", "failed to load model", "no such file or directory", "the system cannot find the file specified"]) {
        StartupFailure::Model
    } else if contains(&["cuda error", "failed to initialize cuda", "failed to initialize gpu", "unsupported gpu"]) {
        StartupFailure::Hardware
    } else {
        StartupFailure::Unknown
    }
}

impl StartupFailure {
    fn explanation(self) -> &'static str {
        match self {
            Self::AddressInUse => "The launcher reported that its server address is already in use.",
            Self::Memory => "The launcher reported an out-of-memory or allocation failure. Retry after memory becomes available.",
            Self::Permission => "The launcher reported a permission failure. Check its existing local configuration.",
            Self::Model => "The launcher reported a missing file or model-load failure. Check the configured model and launcher.",
            Self::Hardware => "The launcher reported a GPU or runtime initialization failure. Check its local runtime configuration.",
            Self::Unknown => "The launcher did not report a recognized startup cause.",
        }
    }
}

fn spawn(launcher: &Launcher) -> Result<std::process::Child, String> {
    let mut cmd = match launcher {
        Launcher::Program(p) => std::process::Command::new(p),
        Launcher::Ollama => {
            let mut c = std::process::Command::new(crate::local_health::installed("ollama").unwrap_or_else(|| "ollama".into()));
            c.arg("serve");
            if let Some(window) = crate::ollama::serve_window() {
                c.env(crate::ollama::WINDOW_VARIABLE, window.to_string());
            }
            c
        }
    };
    cmd.envs(crate::speculation::variables(launcher));
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd.spawn().map_err(|e| format!("couldn't start the model server: {e}"))
}

/// Signals every process in the group this module created for a server (SIGTERM, or SIGKILL
/// when `kill`). A group ID is never reused while any member of the group is alive, so this
/// reaches only that server's processes even after its launcher has exited.
#[cfg(unix)]
fn signal_group(pgid: u32, kill: bool) {
    // SAFETY: a signal to the process group this module created for the server.
    unsafe {
        libc::killpg(pgid as i32, if kill { libc::SIGKILL } else { libc::SIGTERM });
    }
}

#[cfg(unix)]
fn group_alive(pgid: u32) -> bool {
    // SAFETY: signal 0 only checks whether the group still exists.
    unsafe { libc::killpg(pgid as i32, 0) == 0 }
}

#[cfg(windows)]
fn signal_group(pid: u32, _kill: bool) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .creation_flags(0x0800_0000)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

#[cfg(windows)]
fn group_alive(_pid: u32) -> bool {
    // taskkill /T /F ends the whole tree before it returns.
    false
}

/// Ends a server and everything its launcher started. It waits for the whole process group,
/// not just the launcher: a launcher script can exit on SIGTERM while its llama-server keeps
/// running and holding the model's memory.
fn end(mut child: std::process::Child) {
    let pid = child.id();
    signal_group(pid, false);
    // Give it a moment to let go of its memory, then make sure.
    for _ in 0..30 {
        // Reap the launcher first: a zombie leader still counts as a group member.
        let leader_done = child.try_wait().ok().flatten().is_some();
        if leader_done && !group_alive(pid) {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    signal_group(pid, true);
    let _ = child.kill();
    // Bounded: a blocking `wait` could hang shutdown on a process stuck in the kernel.
    for _ in 0..50 {
        let leader_done = child.try_wait().ok().flatten().is_some();
        if leader_done && !group_alive(pid) {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    eprintln!("[consilium] local model server group {pid} was still present 5 s after SIGKILL");
}

/// Switches a local model off. A start in progress is cancelled; the server Consilium started
/// ends once no card that is on still uses it.
pub fn turn_off(id: &str) -> PowerReport {
    turn_off_inner(id, false).expect("manual off is always admitted")
}

/// Recovery only switches off a still-owned idle model. A manual takeover and a newly busy
/// worker are checked before changing the card's state, under the same lock as power-on.
pub(crate) fn turn_off_if_auto_idle(id: &str) -> Option<PowerReport> {
    turn_off_inner(id, true)
}

fn turn_off_inner(id: &str, automatic: bool) -> Option<PowerReport> {
    let (cancelled, pending, released) = with_power(|power| {
        if automatic {
            if !crate::auto_power::global().release_if_idle(id) {
                return None;
            }
        } else {
            crate::auto_power::global().release(id);
        }
        let (cancelled, pending) = cancel_start(power, id);
        Some((cancelled, pending, release(power, id)))
    })?;
    if let Some(pending) = pending {
        pending.finish();
    }
    let detail = match released {
        Released::Ended(server) => {
            server.finish();
            "Turned off; its server was stopped and its memory released.".to_string()
        }
        Released::Shared => "Turned off. Another local model that is on uses the same server, so it keeps running until that one is turned off too.".to_string(),
        Released::External => "Turned off. Its server was already running before Consilium turned it on, so it was left running.".to_string(),
        Released::NotOn if cancelled => "Turned off while it was starting; the server it was starting was stopped.".to_string(),
        Released::NotOn => "It was already off.".to_string(),
    };
    Some(report(id, "off", Vec::new(), 0, available_mb(), None, Vec::new(), detail))
}

/// "Turn all off": switches off every model in `active`, then also stops model servers that were
/// already running at the address of any AI in `all`. Quitting the app never does the second part.
pub fn turn_all_off(active: &[String], all: &[String]) -> Vec<BatchOutcome> {
    let outcome = |id: &str| BatchOutcome::new(id, &display_name(id), &Ok(turn_off(id)));
    let mut outcomes: Vec<BatchOutcome> = active.iter().map(|id| outcome(id)).collect();
    for (id, detail) in stop_running_servers(all) {
        let index = active.iter().position(|a| *a == id).unwrap_or_else(|| {
            outcomes.push(outcome(&id));
            outcomes.len() - 1
        });
        outcomes[index].detail = detail;
    }
    outcomes
}

/// Stops each recognised model server on this computer that Consilium could start again, and
/// says what happened for every AI that uses it. A port with a model that is on is left alone.
fn stop_running_servers(ids: &[String]) -> Vec<(String, String)> {
    let ports: Vec<(&String, u16)> = ids.iter().filter_map(|id| Some((id, restartable_port(id)?))).collect();
    let mut results: std::collections::BTreeMap<u16, Option<String>> = std::collections::BTreeMap::new();
    // Another Council section may still own a card on the same server.
    let in_use = |port: u16| snapshot_cards().iter().any(|(entry, power)| {
        *power != "off" && loopback_port(&entry.base_url) == Some(port)
    });
    for (_, port) in &ports {
        if !in_use(*port) {
            results.entry(*port).or_insert_with(|| stop_server_on(*port, || in_use(*port)));
        }
    }
    ports.into_iter().filter_map(|(id, port)| Some((id.clone(), results.get(&port)?.clone()?))).collect()
}

fn restartable_port(id: &str) -> Option<u16> {
    launcher_for(id)?;
    loopback_port(&crate::customai::entry(id)?.base_url)
}

pub(crate) fn loopback_port(base_url: &str) -> Option<u16> {
    let url = reqwest::Url::parse(base_url).ok()?;
    let host = url.host_str()?.trim_matches(['[', ']']);
    let local = host.eq_ignore_ascii_case("localhost") || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback());
    if local { url.port_or_known_default() } else { None }
}

fn is_model_server(program: &str) -> bool {
    matches!(program_base(program).as_str(), "ollama" | "llama-server")
}

/// The program's file name in lower case, without its folder or `.exe`.
fn program_base(program: &str) -> String {
    let name = program.trim().rsplit(['/', '\\']).next().unwrap_or("").to_ascii_lowercase();
    name.strip_suffix(".exe").unwrap_or(&name).to_string()
}

/// Whether a process name is Ollama's desktop app: `ollama app.exe` on Windows, `Ollama` on macOS.
/// Its server is `ollama`, so the capital letter matters.
fn is_ollama_app(name: &str) -> bool {
    name == "Ollama" || name.eq_ignore_ascii_case("ollama app.exe")
}

/// Whether the desktop app started this server, and so would start it again.
fn started_by_ollama_app(pid: u32) -> bool {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
    let Ok(mut sys) = System::new() else { return false };
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().without_tasks());
    sys.process(Pid::from_u32(pid))
        .and_then(|server| server.parent())
        .and_then(|parent| sys.process(parent))
        .is_some_and(|parent| is_ollama_app(&parent.name().to_string_lossy()))
}

fn stop_server_on(port: u16, in_use: impl Fn() -> bool) -> Option<String> {
    let servers = || -> Vec<u32> {
        listeners(port).into_iter().filter(|pid| program_name(*pid).is_some_and(|name| is_model_server(&name))).collect()
    };
    let stop_app = || {
        if servers().into_iter().any(started_by_ollama_app) {
            stop_ollama_app();
        }
    };
    let stopped = stop_until_quiet(servers, server_starting, |pid| { stop_external(pid); }, stop_app, in_use, Duration::from_millis(500))?;
    Some(if stopped {
        format!("Off. The model server on port {port} was stopped and its memory released.")
    } else {
        format!("Off, but the model server on port {port} is still running. Another program may be restarting it.")
    })
}

/// Checks in a row that must find no server before it counts as stopped. Ollama's desktop app
/// restarts its server one second after it ends, so one empty check proves nothing.
const QUIET_CHECKS: u32 = 6;

/// Checks in total that may wait for a server that is still starting, about a minute.
const STARTING_CHECKS: u32 = 120;

/// Calls `stop_app` first (a desktop app restarts its server), then stops the servers and waits until
/// they stay away. A server that is still `starting` has no port yet, so it only delays the answer.
/// `None`: nothing was running, or an AI here was turned on again.
fn stop_until_quiet(
    servers: impl Fn() -> Vec<u32>,
    starting: impl Fn() -> bool,
    stop: impl Fn(u32),
    stop_app: impl Fn(),
    in_use: impl Fn() -> bool,
    every: Duration,
) -> Option<bool> {
    if servers().is_empty() {
        return None;
    }
    let mut waits = 0;
    for _ in 0..3 {
        if in_use() {
            return None;
        }
        stop_app();
        let found = servers();
        if in_use() {
            return None;
        }
        for pid in &found {
            stop(*pid);
        }
        let mut quiet = 0;
        let mut checks = 0;
        while checks < 12 && waits < STARTING_CHECKS {
            std::thread::sleep(every);
            // Asked first, so a server that opens its port in between is seen by `servers`.
            let still_starting = starting();
            let now = servers();
            if in_use() {
                return None;
            }
            if now.iter().any(|pid| !found.contains(pid)) {
                break; // a new server took its place
            }
            if still_starting {
                waits += 1;
                quiet = 0;
                continue;
            }
            checks += 1;
            quiet = if now.is_empty() { quiet + 1 } else { 0 };
            if quiet == QUIET_CHECKS {
                return Some(true);
            }
        }
    }
    Some(false)
}

#[cfg(windows)]
fn stop_ollama_app() {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("taskkill")
        .args(["/IM", "ollama app.exe", "/T", "/F"])
        .creation_flags(0x0800_0000)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

/// The desktop app is `Ollama`; its server is `ollama`, which this exact match leaves alone.
#[cfg(target_os = "macos")]
fn stop_ollama_app() {
    let _ = std::process::Command::new("pkill").args(["-x", "Ollama"]).status();
}

#[cfg(not(any(windows, target_os = "macos")))]
fn stop_ollama_app() {}

fn tool_output(program: &str, args: &[&str]) -> Option<String> {
    let mut cmd = std::process::Command::new(program);
    cmd.args(args).stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    Some(String::from_utf8_lossy(&cmd.output().ok()?.stdout).into_owned())
}

/// Whether an Ollama server started in the last minute and is not listening on any port yet.
fn server_starting() -> bool {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let Ok(mut sys) = System::new() else { return false };
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always).without_tasks(),
    );
    let recent: Vec<u32> = sys
        .processes()
        .iter()
        .filter(|(_, p)| {
            p.run_time() < 60
                && program_base(&p.name().to_string_lossy()) == "ollama"
                && p.cmd().iter().any(|arg| arg.to_string_lossy() == "serve")
        })
        .map(|(pid, _)| pid.as_u32())
        .collect();
    if recent.is_empty() {
        return false;
    }
    let listening = all_listeners();
    recent.iter().any(|pid| !listening.contains(pid))
}

/// Every process listening on any TCP port.
#[cfg(windows)]
fn all_listeners() -> Vec<u32> {
    tool_output("netstat", &["-ano"]).map(|text| parse_listening(&text, "")).unwrap_or_default()
}

#[cfg(not(windows))]
fn all_listeners() -> Vec<u32> {
    tool_output("lsof", &["-nP", "-iTCP", "-sTCP:LISTEN", "-t"])
        .map(|text| text.lines().filter_map(|line| line.trim().parse().ok()).collect())
        .unwrap_or_default()
}

#[cfg(windows)]
fn listeners(port: u16) -> Vec<u32> {
    tool_output("netstat", &["-ano"]).map(|text| parse_listeners(&text, port)).unwrap_or_default()
}

#[cfg(not(windows))]
fn listeners(port: u16) -> Vec<u32> {
    tool_output("lsof", &["-nP", &format!("-iTCP:{port}"), "-sTCP:LISTEN", "-t"])
        .map(|text| text.lines().filter_map(|line| line.trim().parse().ok()).collect())
        .unwrap_or_default()
}

/// Listening processes in Windows `netstat -ano` output. The state column is translated on
/// some systems, so a listener is recognised by its empty remote address instead.
#[cfg(any(windows, test))]
fn parse_listeners(text: &str, port: u16) -> Vec<u32> {
    parse_listening(text, &format!(":{port}"))
}

/// As `parse_listeners`, for local addresses ending in `suffix`; an empty one matches every port.
#[cfg(any(windows, test))]
fn parse_listening(text: &str, suffix: &str) -> Vec<u32> {
    let mut pids: Vec<u32> = text
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let listening = fields.len() >= 5
                && fields[0] == "TCP"
                && fields[1].ends_with(suffix)
                && matches!(fields[2], "0.0.0.0:0" | "[::]:0");
            if listening { fields.last()?.parse().ok() } else { None }
        })
        .collect();
    pids.sort_unstable();
    pids.dedup();
    pids
}

#[cfg(windows)]
fn program_name(pid: u32) -> Option<String> {
    let text = tool_output("tasklist", &["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])?;
    text.trim().strip_prefix('"')?.split('"').next().map(str::to_string)
}

#[cfg(not(windows))]
fn program_name(pid: u32) -> Option<String> {
    tool_output("ps", &["-o", "comm=", "-p", &pid.to_string()])
}

#[cfg(windows)]
fn stop_external(pid: u32) {
    signal_group(pid, true);
}

/// Only the server itself is signalled: its process group can belong to the person's terminal.
#[cfg(unix)]
fn stop_external(pid: u32) {
    // SAFETY: kill has no memory preconditions, and `pid` was just read from the system.
    unsafe {
        libc::kill(pid as i32, libc::SIGTERM);
    }
}

/// Ends every server Consilium started, including ones still starting, before it returns;
/// called when the app quits. A start's async task need not run again for its process to end.
pub fn stop_all() {
    stop_all_in(&POWER);
}

fn stop_all_in(lock: &Mutex<Option<Power>>) {
    for child in with_power_in(lock, drain_for_exit) {
        end(child);
    }
    // Any process another thread took out of `Power` before the drain is counted in `ENDING`
    // (it was counted under the same lock), so this returns only after it is gone too.
    wait_for_ends();
}

/// Marks the app as quitting, cancels every start and hands back every process Consilium owns,
/// both servers that are on and ones still starting.
fn drain_for_exit(power: &mut Power) -> Vec<std::process::Child> {
    power.closing = true;
    let mut children: Vec<std::process::Child> = power
        .starting
        .values_mut()
        .filter_map(|start| {
            start.cancel.store(true, Ordering::SeqCst);
            start.process.take().map(|(child, _registered)| child)
        })
        .collect();
    power.members.clear();
    children.extend(power.servers.drain().filter_map(|(_, s)| s.child));
    children.extend(power.dying.drain(..).map(|d| d.child));
    children
}

#[allow(clippy::too_many_arguments)]
fn report(
    id: &str,
    state: &str,
    freed: Vec<String>,
    need_mb: u64,
    available_mb: u64,
    short_by_mb: Option<u64>,
    top_apps: Vec<String>,
    detail: String,
) -> PowerReport {
    PowerReport { id: id.into(), state: state.into(), freed, need_mb, available_mb, short_by_mb, top_apps, detail }
}

/// Removes this start's entry (and only this start's) when the start ends, however it ends,
/// ending any process it still owns: a start whose task is dropped mid-wait leaves nothing running.
struct StartingGuard(String, Arc<AtomicBool>);
impl Drop for StartingGuard {
    fn drop(&mut self) {
        let leftover = with_power(|power| {
            if power.starting.get(&self.0).is_some_and(|start| start.is(&self.1)) {
                power.starting.remove(&self.0).and_then(|start| start.process).map(|(child, _registered)| Ending::new(child))
            } else {
                None
            }
        });
        if let Some(leftover) = leftover {
            leftover.in_background();
        }
    }
}

/// What a start's process is doing, read under the lock that cancelling takes.
enum Pending {
    Running,
    /// The start was cancelled; any process it still owned is handed back to end.
    Cancelled(Option<Ending>),
    Exited(std::process::ExitStatus, Ending),
}

fn poll_pending(id: &str, cancel: &AtomicBool) -> Pending {
    with_power(|power| {
        let Some(start) = power.starting.get_mut(id).filter(|start| start.is(cancel)) else {
            return Pending::Cancelled(None);
        };
        if cancel.load(Ordering::SeqCst) || power.closing {
            return Pending::Cancelled(start.process.take().map(|(child, _)| Ending::new(child)));
        }
        let Some((child, _)) = start.process.as_mut() else { return Pending::Cancelled(None) };
        let exited = child.try_wait().ok().flatten();
        match exited {
            Some(status) => {
                let (child, _registered) = start.process.take().expect("checked above");
                Pending::Exited(status, Ending::new(child))
            }
            None => Pending::Running,
        }
    })
}

/// Spawns `id`'s server straight into its start's entry, under the same lock that Turn Off,
/// deletion and quitting take, so none of them can run between the process's creation and its
/// ownership. Nothing is spawned when the start was already cancelled or the app is quitting
/// (`Err(None)`); `Err(Some(_))` is a spawn failure.
fn spawn_into(power: &mut Power, id: &str, cancel: &AtomicBool, launcher: &Launcher, capture: &StartupCapture) -> Result<(), Option<String>> {
    if cancel.load(Ordering::SeqCst) || power.closing {
        return Err(None);
    }
    let Some(start) = power.starting.get_mut(id).filter(|start| start.is(cancel)) else { return Err(None) };
    let mut child = spawn(launcher).map_err(Some)?;
    let stderr = child.stderr.take();
    let registered = crate::reaper::Registered::new(Some(child.id()));
    start.process = Some((child, registered));
    if let Some(stderr) = stderr {
        capture.attach(stderr).map_err(|error| Some(format!("couldn't monitor the model server's startup: {error}")))?;
    }
    Ok(())
}

/// The servers Consilium started, each as the models that use it, split into those with a model
/// at work and those that are idle. Only the idle ones may be stopped to make room.
fn split_at_work(servers: Vec<Vec<String>>, at_work: &dyn Fn(&str) -> bool) -> (Vec<Vec<String>>, Vec<Vec<String>>) {
    servers.into_iter().partition(|users| users.iter().any(|user| at_work(user)))
}

/// Serializes admission of shared cards: a second card observes the first card's reservation
/// even when Ollama has not loaded the first model's weights yet.
static SHARED_ADMISSION: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn tag_matches(model: &str, tag: &crate::ollama::OllamaTagModel) -> bool {
    let canonical = crate::local_scout::canonical(model);
    [&tag.name, &tag.model].iter().any(|name| !name.is_empty() && crate::local_scout::canonical(name) == canonical)
}

/// Additional runtime memory needed by this model, with the system headroom accounted for once
/// after all distinct unloaded models are included. A confirmed loaded tag/digest needs no
/// second copy of its weights. Unknown tags reserve a conservative estimate from their name.
fn model_memory(
    model: &str, tags: &[crate::ollama::OllamaTagModel], loaded: &[crate::ollama::OllamaTagModel], default_need: u64,
) -> (String, u64) {
    let model = if model.trim().is_empty() && tags.len() == 1 { tags[0].name.as_str() } else { model };
    let tag = tags.iter().find(|tag| tag_matches(model, tag));
    let digest = tag.map(|tag| tag.digest.as_str()).filter(|digest| !digest.is_empty());
    let identity = digest.map_or_else(|| crate::local_scout::canonical(model), |digest| format!("digest:{digest}"));
    let resident = !model.trim().is_empty() && loaded.iter().any(|entry| {
        tag_matches(model, entry) || digest.is_some_and(|digest| digest == entry.digest)
    });
    if resident {
        return (identity, 0);
    }
    let weights = tag.map(|tag| tag.size.div_ceil(1024 * 1024)).filter(|&size| size > 0)
        .or_else(|| model.trim().is_empty().then(|| tags.iter().map(|tag| tag.size.div_ceil(1024 * 1024)).max()).flatten());
    let additional = if let Some(weights) = weights.filter(|&size| size > 0) {
        weights.saturating_add(weights.div_ceil(4))
    } else {
        let from_name = model.split([':', '-', '_', '/']).find_map(crate::local_scout::billions)
            .map(|billions| (billions * 1024.0).ceil() as u64).unwrap_or(0);
        default_need.saturating_sub(HEADROOM_MB).max(from_name.saturating_add(from_name.div_ceil(4)))
    };
    (identity, additional)
}

#[cfg(test)]
fn shared_memory_plan(
    model: &str, on_models: &[String], tags: &[crate::ollama::OllamaTagModel], loaded: &[crate::ollama::OllamaTagModel], default_need: u64,
) -> (u64, u64) {
    shared_memory_plan_with_headroom(model, on_models, tags, loaded, default_need, HEADROOM_MB)
}

fn shared_memory_plan_with_headroom(
    model: &str, on_models: &[String], tags: &[crate::ollama::OllamaTagModel], loaded: &[crate::ollama::OllamaTagModel], default_need: u64, headroom_mb: u64,
) -> (u64, u64) {
    let (identity, additional) = model_memory(model, tags, loaded, default_need);
    let mut seen = HashSet::from([identity]);
    let reserved = on_models.iter().fold(0_u64, |reserved, other| {
        let (identity, additional) = model_memory(other, tags, loaded, default_need);
        if seen.insert(identity) { reserved.saturating_add(additional) } else { reserved }
    });
    (additional.saturating_add(headroom_mb), reserved)
}

async fn share_existing_server(entry: &crate::customai::CustomAi, key: &str, cancel: &AtomicBool, fallback: bool, force: bool, freed: Vec<String>, headroom_mb: u64) -> Result<PowerReport, String> {
    let _admission = SHARED_ADMISSION.lock().await;
    let id = entry.id.as_str();
    let name = entry.name.as_str();
    let cancelled = || format!("{name} was turned off while it was starting, so it stays off.");
    if cancel.load(Ordering::SeqCst) { return Err(cancelled()); }
    let is_ollama = reqwest::Url::parse(&entry.base_url).ok().and_then(|url| url.port_or_known_default()) == Some(11434);
    if !force && (is_ollama || fallback) {
        let (need, reserved) = if is_ollama {
            let url = entry.base_url.trim_end_matches('/').trim_end_matches("/v1").trim_end_matches('/');
            let (tags, loaded) = tokio::join!(crate::ollama::list_models(Some(url)), crate::ollama::loaded_models(Some(url)));
            if tags.is_err() && loaded.is_err() && !answers(&entry.base_url, local_ollama_model(&entry.base_url, &entry.model)).await {
                return Err("The existing Ollama server stopped responding during memory admission. No new server was started; retry when it recovers.".into());
            }
            let users: Vec<String> = with_power(|power| power.members.iter().filter(|(_, address)| address.as_str() == key)
                .map(|(id, _)| id.clone()).collect());
            let models: Vec<String> = users.iter().filter_map(|id| crate::customai::entry(id)).map(|model| model.model).collect();
            let default_need = need_mb(launcher_for(id).as_ref());
            shared_memory_plan_with_headroom(&entry.model, &models, &tags.unwrap_or_default(), &loaded.unwrap_or_default(), default_need, headroom_mb)
        } else {
            (need_mb_with_headroom(launcher_for(id).as_ref(), headroom_mb), 0)
        };
        if cancel.load(Ordering::SeqCst) { return Err(cancelled()); }
        let free = available_mb();
        let avail = free.saturating_sub(reserved);
        if avail < need {
            let reserve_note = if headroom_mb != HEADROOM_MB {
                format!(" (includes {:.1} GB backup RAM reserve)", headroom_mb as f64 / 1024.0)
            } else {
                String::new()
            };
            let detail = format!("{} needs about {:.1} GB of additional free memory{reserve_note}. {:.1} GB is free and {:.1} GB is reserved for other switched-on models whose weights are not resident; {:.1} GB remains for this start. Consilium left the shared server and other models running.",
                entry.name, need as f64 / 1024.0, free as f64 / 1024.0, reserved as f64 / 1024.0, avail as f64 / 1024.0);
            let apps = if fallback { Vec::new() } else { top_apps(5) };
            return Ok(report(id, "off", freed, need, free, Some(need - avail), apps, detail));
        }
    }
    let (published, owned, _) = promote(id, key, cancel, fallback);
    if !published { return Err(cancelled()); }
    let detail = if owned {
        "Turned on. It shares the server Consilium started for another local model; that server stops when the last model using it is turned off."
    } else {
        "Turned on. Its server was already running. Turning off only this AI leaves that server running; Turn off all local AIs stops it if Consilium can start it again."
    };
    Ok(report(id, "on", freed, 0, available_mb(), None, Vec::new(), detail.into()))
}

/// Turns a local model on: frees room if needed, starts its server and waits for it to answer.
/// With `force`, it starts even when memory still looks short after freeing what it safely can.
pub async fn turn_on(id: &str, force: bool) -> Result<PowerReport, String> {
    turn_on_inner(id, force, false, true, HEADROOM_MB).await
}

/// Turn On for one model of a Turn On All: a model that is already on is never stopped to make
/// room for the next one, so each model that fits stays on.
pub async fn turn_on_keeping_others(id: &str) -> Result<PowerReport, String> {
    turn_on_inner(id, false, false, false, HEADROOM_MB).await
}

/// Automatic standby must never displace a model the user already switched on.
/// Claim ownership only if this start actually changes the card from off to on.
pub(crate) async fn turn_on_for_fallback(id: &str) -> Result<PowerReport, String> {
    turn_on_for_fallback_with_reserve(id, HEADROOM_MB).await
}

pub(crate) async fn turn_on_for_fallback_with_reserve(id: &str, min_free_ram_mb: u64) -> Result<PowerReport, String> {
    turn_on_inner(id, false, true, false, min_free_ram_mb).await
}

async fn turn_on_inner(id: &str, force: bool, fallback: bool, make_room: bool, headroom_mb: u64) -> Result<PowerReport, String> {
    if !controlled(id) {
        return Err("Only local models on this computer have an on/off switch.".into());
    }
    if let Some(entry) = crate::customai::entry(id) {
        if crate::model_archive::archived_entry(&entry) {
            return Err("This model is archived. Restore it from its Council card first.".into());
        }
        if fallback && crate::red_team::member_id(&entry).is_some() {
            return Err("Red Team AI cards require an explicit start.".into());
        }
        if fallback && crate::red_team::specialist_entry(&entry) {
            return Err("Blue Team AI cards require an explicit start.".into());
        }
    }
    let cancel = with_power(|power| {
        if power.closing {
            return Err("Consilium is quitting.".to_string());
        }
        if power.members.contains_key(id) {
            if !fallback {
                crate::auto_power::global().release(id);
            }
            return Ok(None);
        }
        if let Some(start) = power.starting.get(id) {
            return Err(if start.cancel.load(Ordering::SeqCst) {
                "Its earlier start is still being stopped; try again in a moment.".to_string()
            } else {
                "It's already starting.".to_string()
            });
        }
        let flag = Arc::new(AtomicBool::new(false));
        power.starting.insert(id.to_string(), Starting { cancel: flag.clone(), process: None });
        Ok(Some(flag))
    })?;
    let Some(cancel) = cancel else {
        return Ok(report(id, "on", Vec::new(), 0, available_mb(), None, Vec::new(), "It's already on.".into()));
    };
    let _guard = StartingGuard(id.to_string(), cancel.clone());
    let entry = crate::customai::entry(id).ok_or("unknown local model")?;
    let base_url = entry.base_url.clone();
    let ollama_model = local_ollama_model(&base_url, &entry.model);
    let key = endpoint_key(&base_url);
    let cancelled_note = || format!("{} was turned off while it was starting, so it stays off.", entry.name);

    // A healthy existing server is shared. An occupied but temporarily slow address must
    // never trigger a duplicate launcher; only a confirmed vacant socket can be started.
    let existing = existing_server(&base_url, ollama_model, &cancel).await;
    if cancel.load(Ordering::SeqCst) { return Err(cancelled_note()); }
    if existing? {
        return share_existing_server(&entry, &key, &cancel, fallback, force, Vec::new(), headroom_mb).await;
    }

    let launcher = launcher_for(id).ok_or_else(|| {
        format!("Consilium couldn't find how to start {}. Save a launcher for it (a script in ~/.local/bin ending in -server that passes --port), or start its server yourself and press Turn On again.", entry.name)
    })?;
    let need = need_mb_with_headroom(Some(&launcher), headroom_mb);

    // Make room: stop the other local model servers Consilium started.
    let mut freed = Vec::new();
    let mut avail = available_mb();
    if avail < need && make_room {
        let others: Vec<Vec<String>> = with_power(|power| {
            power.servers.iter().filter(|(k, s)| **k != key && s.child.is_some()).map(|(_, s)| s.users.clone()).collect()
        });
        // A server whose model is answering, in any conversation, is not one to make room with.
        let (at_work, others) = split_at_work(others, &|user| crate::auto_power::global().is_busy(user));
        let name_of = |u: &String| crate::agents::by_id(u).map(|a| a.name.to_string()).unwrap_or_else(|| u.clone());
        for users in &at_work {
            freed.push(format!("Left {} on: it is answering right now", users.iter().map(name_of).collect::<Vec<_>>().join(" and ")));
        }
        for users in others {
            if avail >= need {
                break;
            }
            let before = avail;
            for other in &users {
                turn_off(other);
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
            avail = available_mb();
            let names: Vec<&str> = users.iter().map(|u| crate::agents::by_id(u).map(|a| a.name).unwrap_or(u.as_str())).collect();
            freed.push(format!("Turned off {} (freed about {:.1} GB)", names.join(" and "), avail.saturating_sub(before) as f64 / 1024.0));
        }
    }
    if cancel.load(Ordering::SeqCst) {
        return Err(cancelled_note());
    }
    if avail < need && !force {
        let short = need - avail;
        let reserve_note = if headroom_mb != HEADROOM_MB {
            format!(" (includes {:.1} GB backup RAM reserve)", headroom_mb as f64 / 1024.0)
        } else {
            String::new()
        };
        return Ok(report(id, "off", freed, need, avail, Some(short), top_apps(5), format!(
            "{} needs about {:.1} GB of free memory{reserve_note} and {:.1} GB is free. Close an app you don't need, or choose Start anyway (the computer may slow down while it runs).",
            entry.name, need as f64 / 1024.0, avail as f64 / 1024.0,
        )));
    }

    // Memory admission may take seconds. Recheck that nobody started an existing listener
    // meanwhile, before spawning anything ourselves.
    let existing = existing_server(&base_url, ollama_model, &cancel).await;
    if cancel.load(Ordering::SeqCst) { return Err(cancelled_note()); }
    if existing? {
        return share_existing_server(&entry, &key, &cancel, fallback, force, freed, headroom_mb).await;
    }
    let capture = StartupCapture::new();
    // From here the process lives in this start's entry, where Turn Off, deletion and quitting
    // can end it synchronously; this task only polls it.
    match with_power(|power| spawn_into(power, id, &cancel, &launcher, &capture)) {
        Ok(()) => {}
        Err(Some(error)) => return Err(error),
        Err(None) => return Err(cancelled_note()),
    }
    let deadline = std::time::Instant::now() + START_TIMEOUT;
    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        // A listing may be from an external server that won a bind race. Inspect the owned
        // launcher after the request so an already-exited child cannot be published as its owner.
        let ready = answers(&base_url, ollama_model).await;
        match poll_pending(id, &cancel) {
            Pending::Cancelled(child) => {
                if let Some(child) = child {
                    child.in_background();
                }
                return Err(cancelled_note());
            }
            Pending::Exited(status, child) => {
                child.in_background();
                let cause = capture.failure().await;
                if cause == StartupFailure::AddressInUse {
                    // Another process may have bound the address between our final socket
                    // check and spawn. Adopt only a genuinely answering shared endpoint.
                    let existing = existing_server(&base_url, ollama_model, &cancel).await;
                    if cancel.load(Ordering::SeqCst) { return Err(cancelled_note()); }
                    if matches!(existing, Ok(true)) {
                        return share_existing_server(&entry, &key, &cancel, fallback, force, freed, headroom_mb).await;
                    }
                }
                return Err(format!("{}'s server stopped while starting ({status}). {}", entry.name, cause.explanation()));
            }
            Pending::Running if ready => break,
            Pending::Running => {}
        }
        if std::time::Instant::now() > deadline {
            // The guard ends the process this start still owns.
            let cause = capture.failure().await;
            let mut why = format!("{}'s server didn't answer within {} s, so it was stopped again.", entry.name, START_TIMEOUT.as_secs());
            if cause != StartupFailure::Unknown { why.push(' '); why.push_str(cause.explanation()); }
            return Err(why);
        }
    }
    let (published, _, leftover) = promote(id, &key, &cancel, fallback);
    if let Some(extra) = leftover {
        extra.in_background();
    }
    if !published {
        return Err(cancelled_note());
    }
    let detail = if avail < need {
        "Turned on anyway with less free memory than it needs; the computer may be slow while it runs.".to_string()
    } else {
        "Turned on.".to_string()
    };
    Ok(report(id, "on", freed, need, available_mb(), None, Vec::new(), detail))
}

/// One local model's result in a Turn On All or Turn Off All.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct BatchOutcome {
    pub id: String,
    pub name: String,
    /// "on", "off" or "starting" once its step finished.
    pub state: String,
    pub detail: String,
}

impl BatchOutcome {
    pub fn new(id: &str, name: &str, result: &Result<PowerReport, String>) -> Self {
        let (state, detail) = match result {
            Ok(report) => (report.state.clone(), report.detail.clone()),
            // "It's already starting" is not a model that stays off.
            Err(error) => (state(id).unwrap_or("off").to_string(), error.clone()),
        };
        Self { id: id.to_string(), name: name.to_string(), state, detail }
    }
}

/// Turn Off All cancels a Turn On All in progress: the batch reads this before each model.
static BATCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Only one Turn On All runs at a time.
static BATCH_RUNNING: AtomicBool = AtomicBool::new(false);

/// A Turn On All in progress. Dropping it lets the next one start.
pub struct Batch(u64);

impl Batch {
    /// None while another Turn On All is still running.
    pub fn begin() -> Option<Self> {
        if BATCH_RUNNING.swap(true, Ordering::SeqCst) {
            return None;
        }
        Some(Self(BATCH.fetch_add(1, Ordering::SeqCst) + 1))
    }

    /// False once Turn Off All was pressed after this batch began.
    pub fn current(&self) -> bool {
        BATCH.load(Ordering::SeqCst) == self.0
    }
}

impl Drop for Batch {
    fn drop(&mut self) {
        BATCH_RUNNING.store(false, Ordering::SeqCst);
    }
}

/// Stops a Turn On All before its next model.
pub fn cancel_batch() {
    BATCH.fetch_add(1, Ordering::SeqCst);
}

/// The order Turn On All starts local models in: the favourite, then the saved fallback order,
/// then the rest as listed. Ids that are not candidates, and repeats, are left out.
pub fn start_order(candidates: &[String], priority: &[String]) -> Vec<String> {
    let mut order: Vec<String> = Vec::with_capacity(candidates.len());
    for id in priority.iter().chain(candidates) {
        if candidates.contains(id) && !order.contains(id) {
            order.push(id.clone());
        }
    }
    order
}

/// The Consilium note that closes a Turn On All. `cancelled` names the models it never reached
/// because Turn Off All was pressed.
pub fn all_on_note(outcomes: &[BatchOutcome], cancelled: &[String]) -> String {
    let names = |on: bool| -> Vec<&str> {
        outcomes.iter().filter(|outcome| (outcome.state == "on") == on).map(|outcome| outcome.name.as_str()).collect()
    };
    let (on, off) = (names(true), names(false));
    let mut text = match (on.len(), outcomes.len()) {
        (0, _) => "Local AIs: none could be turned on.".to_string(),
        (n, total) if n == total && cancelled.is_empty() => format!("Local AIs: all {n} are ON ({}).", on.join(", ")),
        (n, total) => format!("Local AIs: {n} of {} are ON ({}).", total + cancelled.len(), on.join(", ")),
    };
    if !off.is_empty() {
        text.push_str(&format!(" Skipped and left off: {}. The reason for each is in its own note above.", off.join(", ")));
    }
    if !cancelled.is_empty() {
        text.push_str(&format!(" Not started because Turn Off was pressed: {}.", cancelled.join(", ")));
    }
    text
}

/// The Consilium note after a Turn Off All. `stopped` is how many answers in progress it ended.
pub fn all_off_note(outcomes: &[BatchOutcome], stopped: usize) -> String {
    if outcomes.is_empty() {
        return "Local AIs: every local AI on this computer was already off.".to_string();
    }
    let mut text = "Local AIs are OFF.".to_string();
    if stopped > 0 {
        text.push_str(&format!(" {stopped} answer{} in progress {} stopped.", if stopped == 1 { "" } else { "s" }, if stopped == 1 { "was" } else { "were" }));
    }
    for outcome in outcomes {
        text.push_str(&format!("\n• {}: {}", outcome.name, outcome.detail));
    }
    let free = available_mb();
    if free > 0 {
        text.push_str(&format!("\nFree memory now: {:.1} GB.", free as f64 / 1024.0));
    }
    text
}

/// The name shown for a local model, falling back to its id.
pub fn display_name(id: &str) -> String {
    crate::customai::entry(id).map(|e| e.name).unwrap_or_else(|| id.to_string())
}

/// The Consilium note posted after a Turn On or Turn Off, in plain words.
pub fn status_note(name: &str, result: &Result<PowerReport, String>) -> String {
    match result {
        Err(e) => format!("Local model {name}: couldn't turn on. {e} It stays off and uses no memory."),
        Ok(r) => {
            let mut text = match (r.state.as_str(), r.short_by_mb) {
                ("on", _) => format!("Local model {name} is ON. {}", r.detail),
                (_, Some(_)) => format!("Local model {name} stays OFF: not enough free memory. {}", r.detail),
                _ => format!("Local model {name} is OFF. {}", r.detail),
            };
            if !r.freed.is_empty() {
                text.push_str(&format!(" Made room: {}.", r.freed.join("; ")));
            }
            if r.available_mb > 0 {
                text.push_str(&format!(" Free memory now: {:.1} GB.", r.available_mb as f64 / 1024.0));
            }
            text
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ollama_tag(name: &str, digest: &str, mb: u64) -> crate::ollama::OllamaTagModel {
        crate::ollama::OllamaTagModel { name: name.into(), model: name.into(), size: mb * 1024 * 1024, digest: digest.into(), details: None }
    }

    #[test]
    fn shared_ollama_admission_uses_real_weights_and_reserves_distinct_pending_models() {
        let phi = ollama_tag("phi4-mini:latest", "phi-digest", 2376);
        let phi_alias = ollama_tag("phi-alias:latest", "phi-digest", 2376);
        let qwen = ollama_tag("qwen2.5-coder:7b", "qwen-digest", 4500);
        let tags = vec![phi.clone(), phi_alias, qwen];
        let loaded = vec![ollama_tag(&phi.name, &phi.digest, 3485)];
        let on = vec!["phi4-mini".into(), "phi-alias".into()];
        let default = need_mb(None);
        // The loaded model's actual 3485 MiB is already accounted for in the OS's free memory.
        assert_eq!(shared_memory_plan("phi-alias", &on, &tags, &loaded, default), (HEADROOM_MB, 0));
        assert_eq!(shared_memory_plan("qwen2.5-coder:7b", &on, &tags, &loaded, default), (4500 + 1125 + HEADROOM_MB, 0));
        // Both aliases represent one pending model, so reserve its weights only once.
        assert_eq!(shared_memory_plan("qwen2.5-coder:7b", &on, &tags, &[], default), (4500 + 1125 + HEADROOM_MB, 2376 + 594));
        assert_eq!(shared_memory_plan("phi4-mini", &on, &tags, &[], default), (2376 + 594 + HEADROOM_MB, 0));
        assert!(shared_memory_plan("unknown:7b", &[], &[], &[], default).0 > default);
    }

    #[test]
    fn startup_failures_classify_evidence_without_exposing_stderr() {
        assert_eq!(startup_failure("Error: listen tcp 127.0.0.1:11434: bind: Only one usage of each socket address is normally permitted."), StartupFailure::AddressInUse);
        assert_eq!(startup_failure("model requires more system memory than is available"), StartupFailure::Memory);
        assert_eq!(startup_failure("GPU initialized; worker killed"), StartupFailure::Unknown);
        assert_eq!(startup_failure("failed to load model: private path"), StartupFailure::Model);
        assert_eq!(startup_failure("Error: Access is denied"), StartupFailure::Permission);
        assert!(!StartupFailure::Model.explanation().contains("private path"));
        assert!(!StartupFailure::Unknown.explanation().contains("memory"));
    }

    #[tokio::test]
    async fn startup_stderr_is_bounded_and_discarded_when_start_finishes() {
        let capture = StartupCapture::new();
        let inner = capture.0.clone();
        inner.record(&vec![b'x'; START_DIAGNOSTIC_LIMIT * 2]);
        inner.record(b"\nError: address already in use\n");
        assert_eq!(inner.tail.lock().unwrap().as_ref().unwrap().len(), START_DIAGNOSTIC_LIMIT);
        inner.finished.notify_one();
        assert_eq!(capture.failure().await, StartupFailure::AddressInUse);
        drop(capture);
        inner.record(b"later server output");
        assert!(inner.tail.lock().unwrap().is_none());
    }

    #[tokio::test]
    async fn ollama_slow_inventory_checks_one_named_model_without_loading_it() {
        use crate::test_support::scripted_http::{ok, serve};
        use serde_json::json;
        let server = serve(|path, body| match path {
            "/api/version" => ok(json!({ "version": "0.40.13" })),
            "/api/ps" => ok(json!({ "models": [] })),
            "/api/show" if *body == json!({ "model": "qwen2.5-coder:7b" }) => ok(json!({
                "details": { "format": "gguf" },
                "model_info": { "general.architecture": "qwen2" },
                "capabilities": ["completion", "tools"]
            })),
            _ => (503, String::new(), "{}".into()),
        }).await;
        let base = format!("{}/v1", server.url);
        let model = "qwen2.5-coder:7b";
        assert!(existing_server(&base, Some(model), &AtomicBool::new(false)).await.unwrap());
        let seen = server.seen.lock().unwrap();
        assert_eq!(seen.len(), 4);
        assert_eq!(seen[0].0, "/v1/models");
        assert_eq!(seen[3].0, "/api/show");
        // An installed model is not a resident one. Keep the default RAM reservation when
        // its weights cannot be listed, including reservations made by other local cards.
        let (need, reserved) = shared_memory_plan(model, &["other:3b".into()], &[], &[], need_mb(None));
        assert!(need > need_mb(None) && reserved > 0);
    }

    #[tokio::test]
    async fn ollama_running_proof_is_tag_specific_and_an_unready_listener_stays_occupied() {
        use crate::test_support::scripted_http::{ok, serve};
        use serde_json::json;
        let server = serve(|path, _| match path {
            "/v1/models" => ok(json!({ "data": [{ "id": "other" }] })),
            "/api/version" => ok(json!({ "version": "0.40.13" })),
            "/api/ps" => ok(json!({ "models": [{ "name": "coder:latest", "size": 1234567890, "digest": "resident" }] })),
            _ => (404, String::new(), "{}".into()),
        }).await;
        let base = format!("{}/v1", server.url);
        let cancel = AtomicBool::new(false);
        assert!(existing_server(&base, Some("coder"), &cancel).await.unwrap());
        assert_eq!(server.requests(), 3, "no show needed for an exact resident tag");
        assert!(existing_server(&base, Some("coder:7b"), &cancel).await.unwrap_err().contains("already listening"));
        assert!(server.seen.lock().unwrap().iter().any(|(path, body)| path == "/api/show" && body["model"] == "coder:7b"));
    }

    #[tokio::test]
    async fn ollama_cancelled_start_does_not_wait_for_model_details() {
        use crate::test_support::scripted_http::serve;
        let cancel = Arc::new(AtomicBool::new(false));
        let off = cancel.clone();
        let server = serve(move |_, _| {
            off.store(true, Ordering::SeqCst);
            (503, String::new(), "{}".into())
        }).await;
        let result = existing_server(&format!("{}/v1", server.url), Some("coder"), &cancel).await;
        assert!(result.unwrap_err().contains("cancelled"));
        assert_eq!(server.requests(), 1);
    }

    #[tokio::test]
    async fn ollama_health_or_unrelated_metadata_cannot_confirm_a_model() {
        use crate::test_support::scripted_http::{ok, serve};
        use serde_json::json;
        let server = serve(|path, body| match path {
            "/api/version" => ok(json!({ "version": "0.40.13" })),
            "/api/ps" => ok(json!({ "models": [] })),
            "/api/show" if body["model"] == "remote" => ok(json!({
                "remote_host": "example.invalid", "details": { "format": "gguf" },
                "model_info": { "general.architecture": "qwen2" }, "capabilities": ["completion"]
            })),
            _ => ok(json!({ "version": "0.40.13" })),
        }).await;
        for model in ["missing", "remote"] {
            assert!(ollama_model_ready(&format!("{}/v1", server.url), model).await.is_none());
        }
        let unrelated = serve(|_, _| ok(json!({ "models": [] }))).await;
        assert!(ollama_model_ready(&format!("{}/v1", unrelated.url), "coder").await.is_none());
        assert_eq!(unrelated.requests(), 2, "no model name sent to an unrecognized listener");
    }

    #[test]
    fn ollama_slow_probe_is_scoped_to_named_local_cards() {
        let local = "http://127.0.0.1:11434/v1";
        assert_eq!(local_ollama_model(local, "coder"), Some("coder"));
        for model in ["", "model:cloud", "model:7b-cloud"] {
            assert_eq!(local_ollama_model(local, model), None);
        }
        for base in ["http://192.168.1.2:11434/v1", "http://localhost:8080/v1", "http://localhost:11434/custom/v1"] {
            assert_eq!(local_ollama_model(base, "coder"), None);
        }
    }

    #[tokio::test]
    async fn an_existing_listener_is_rechecked_and_never_treated_as_vacant() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let base = format!("http://{address}/v1");
        let requests = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let observed = requests.clone();
        let server = tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let observed = observed.clone();
                tokio::spawn(async move {
                    let mut input = [0; 2048];
                    if !matches!(stream.read(&mut input).await, Ok(n) if n > 0) { return; }
                    let count = observed.fetch_add(1, Ordering::SeqCst);
                    let status = if count == 0 { "503 Service Unavailable" } else { "200 OK" };
                    let body = r#"{"data":[]}"#;
                    let reply = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                    let _ = stream.write_all(reply.as_bytes()).await;
                });
            }
        });
        assert!(existing_server(&base, None, &AtomicBool::new(false)).await.unwrap());
        assert!(requests.load(Ordering::SeqCst) >= 2, "existing listener is probed again");
        server.abort();
        let _ = server.await;
        // Windows can report an uncertain/timed-out connection immediately after the socket
        // closes. Both a confirmed vacancy and a conservative refusal are valid here.
        assert!(!matches!(existing_server(&base, None, &AtomicBool::new(false)).await, Ok(true)), "a closed listener cannot be ready");
    }

    #[tokio::test]
    async fn an_occupied_but_unready_address_never_admits_a_launcher() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut input = [0; 2048];
                    if matches!(stream.read(&mut input).await, Ok(n) if n > 0) {
                        let _ = stream.write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                    }
                });
            }
        });
        let error = existing_server(&base, None, &AtomicBool::new(false)).await.unwrap_err();
        assert!(error.contains("already listening"));
        server.abort();
    }

    #[test]
    fn launcher_scripts_report_their_port_and_weights() {
        let qwen = "#!/bin/bash\nexec /x/llama-server \\\n  -m /models/qwen.gguf \\\n  -c 8192 --port 8080 -t 2 --host 127.0.0.1 \"$@\"\n";
        assert_eq!(script_port(qwen), Some(8080));
        assert_eq!(script_model(qwen), Some(PathBuf::from("/models/qwen.gguf")));
        assert_eq!(script_port("llama-server --port=8081"), Some(8081));
        assert_eq!(script_port("llama-server --model \"/a b.gguf\""), None);
        assert_eq!(script_port("echo hi"), None);
    }

    #[test]
    fn unknown_weights_assume_a_small_model_plus_headroom() {
        assert_eq!(need_mb(None), DEFAULT_NEED_MB + HEADROOM_MB);
        assert_eq!(need_mb(Some(&Launcher::Ollama)), DEFAULT_NEED_MB + HEADROOM_MB);
        assert_eq!(need_mb_with_headroom(None, 4096), DEFAULT_NEED_MB + 4096);
        assert_eq!(
            shared_memory_plan_with_headroom("unknown", &[], &[], &[], need_mb(None), 4096),
            (DEFAULT_NEED_MB + 4096, 0)
        );
        assert_eq!(
            shared_memory_plan_with_headroom("unknown:7b", &[], &[], &[], need_mb(None), 4096),
            (7 * 1024 + (7 * 1024) / 4 + 4096, 0)
        );
    }

    #[test]
    fn only_models_hosted_on_this_computer_get_a_switch() {
        assert!(hosted_here(None));
        assert!(hosted_here(Some("local")));
        assert!(hosted_here(Some("")));
        assert!(!hosted_here(Some("msi-agent47")));
    }

    #[test]
    fn cloud_ais_are_never_powered_off_and_local_ones_start_off() {
        for id in ["gpt", "claude", "gemini", "grok", "deepseek"] {
            assert!(!is_powered_off(id));
            assert_eq!(state(id), None);
        }
        assert!(!is_on("qwen-test-never-started"));
    }

    fn outcome(name: &str, state: &str, detail: &str) -> BatchOutcome {
        BatchOutcome { id: name.to_lowercase(), name: name.into(), state: state.into(), detail: detail.into() }
    }

    #[test]
    fn turn_on_all_starts_the_favourite_first_then_the_saved_order_then_the_rest() {
        let ids = |names: &[&str]| names.iter().map(|name| name.to_string()).collect::<Vec<_>>();
        let candidates = ids(&["a", "b", "c", "d"]);
        // The favourite leads, the saved order follows, and unlisted models keep their own order.
        assert_eq!(start_order(&candidates, &ids(&["c", "a"])), ids(&["c", "a", "b", "d"]));
        // A model that left the council, a deleted one and a repeat are not started.
        assert_eq!(start_order(&candidates, &ids(&["gone", "d", "d"])), ids(&["d", "a", "b", "c"]));
        assert_eq!(start_order(&candidates, &[]), candidates);
        assert!(start_order(&[], &ids(&["a"])).is_empty());
    }

    #[test]
    fn turn_on_all_reports_who_is_on_and_who_was_skipped() {
        let on = outcome("Qwen", "on", "Turned on.");
        let short = outcome("Gemma", "off", "Gemma needs about 9.0 GB of free memory and 2.0 GB is free.");
        let failed = BatchOutcome::new("phi", "Phi", &Err("Phi's server didn't answer within 120 s, so it was stopped again.".into()));
        assert_eq!(failed.state, "off");
        assert_eq!(all_on_note(std::slice::from_ref(&on), &[]), "Local AIs: all 1 are ON (Qwen).");
        // A failure does not stop the batch: the models after it are still tried and reported.
        let note = all_on_note(&[short.clone(), on.clone(), failed], &[]);
        assert!(note.starts_with("Local AIs: 1 of 3 are ON (Qwen)."), "{note}");
        assert!(note.contains("Skipped and left off: Gemma, Phi."), "{note}");
        assert_eq!(all_on_note(std::slice::from_ref(&short), &[]), "Local AIs: none could be turned on. Skipped and left off: Gemma. The reason for each is in its own note above.");
        let stopped = all_on_note(&[on], &["Gemma".into()]);
        assert!(stopped.starts_with("Local AIs: 1 of 2 are ON (Qwen)."), "{stopped}");
        assert!(stopped.ends_with("Not started because Turn Off was pressed: Gemma."), "{stopped}");
    }

    #[test]
    fn turn_off_all_reports_each_model_and_the_answers_it_ended() {
        assert_eq!(all_off_note(&[], 0), "Local AIs: every local AI on this computer was already off.");
        let note = all_off_note(&[outcome("Qwen", "off", "Turned off; its server was stopped and its memory released.")], 1);
        assert!(note.starts_with("Local AIs are OFF. 1 answer in progress was stopped.\n• Qwen: Turned off; its server was stopped"), "{note}");
        assert!(all_off_note(&[outcome("Qwen", "off", "It was already off.")], 2).contains("2 answers in progress were stopped."));
        assert!(!all_off_note(&[outcome("Qwen", "off", "It was already off.")], 0).contains("in progress"));
    }

    #[test]
    fn turn_off_all_stops_a_turn_on_all_before_its_next_model_and_only_one_runs_at_a_time() {
        let batch = Batch::begin().expect("no batch is running");
        assert!(batch.current());
        assert!(Batch::begin().is_none(), "a second Turn On All must wait for the first");
        cancel_batch();
        assert!(!batch.current());
        drop(batch);
        let next = Batch::begin().expect("the finished batch released its place");
        assert!(next.current());
    }

    #[test]
    fn status_notes_say_on_off_and_why() {
        let on = report("q", "on", vec!["Turned off Qwen (freed about 2.0 GB)".into()], 3000, 4096, None, vec![], "Turned on.".into());
        let n = status_note("Qwen-Lite", &Ok(on));
        assert!(n.starts_with("Local model Qwen-Lite is ON.") && n.contains("Made room: Turned off Qwen") && n.contains("4.0 GB"));
        let short = report("q", "off", vec![], 6000, 2048, Some(3952), vec![], "Needs more.".into());
        assert!(status_note("Q", &Ok(short)).contains("stays OFF: not enough free memory"));
        assert!(status_note("Q", &Err("boom.".into())).contains("couldn't turn on. boom."));
    }

    #[test]
    fn every_loopback_spelling_is_one_server() {
        let k = endpoint_key("http://127.0.0.1:11434/v1");
        assert_eq!(k, "loopback:11434");
        assert_eq!(endpoint_key("http://localhost:11434/v1/"), k);
        assert_eq!(endpoint_key("http://[::1]:11434"), k);
        assert_ne!(endpoint_key("http://127.0.0.1:8080/v1"), k);
        assert_eq!(endpoint_key("http://MyBox.lan:11434/v1"), "mybox.lan:11434");
    }

    #[test]
    fn fallback_ownership_is_only_released_while_still_automatic_and_idle() {
        let id = "fallback-ownership-fixture";
        let flag = AtomicBool::new(false);
        let (published, _, _) = promote(id, "loopback:65009", &flag, true);
        assert!(published && crate::auto_power::global().owns(id));
        let busy = crate::auto_power::global().busy(id);
        assert!(turn_off_if_auto_idle(id).is_none());
        assert!(is_on(id));
        drop(busy);
        // A manual on-card promotion transfers ownership away from automatic recovery.
        let (published, _, _) = promote(id, "loopback:65009", &flag, false);
        assert!(published && !crate::auto_power::global().owns(id));
        assert!(turn_off_if_auto_idle(id).is_none());
        assert!(is_on(id));
        turn_off(id);
        assert!(!is_on(id));
    }

    #[test]
    fn a_cancelled_start_never_publishes_and_hands_its_process_back() {
        let flag = AtomicBool::new(true);
        let (published, _, leftover) = promote("qwen-test-cancelled", "loopback:65001", &flag, false);
        assert!(!published && leftover.is_none());
        assert!(!is_on("qwen-test-cancelled"));
    }

    #[test]
    fn turning_off_during_a_start_cancels_it() {
        let id = "qwen-test-starting";
        let flag = Arc::new(AtomicBool::new(false));
        with_power(|p| p.starting.insert(id.to_string(), Starting { cancel: flag.clone(), process: None }));
        let r = turn_off(id);
        assert!(flag.load(Ordering::SeqCst), "the start must see the cancel");
        assert!(r.detail.contains("while it was starting"));
        let (published, _, _) = promote(id, "loopback:65002", &flag, false);
        assert!(!published && !is_on(id));
        with_power(|p| p.starting.remove(id));
    }

    /// Process-group behaviour; Windows ends whole trees with taskkill /T instead.
    #[cfg(unix)]
    mod groups {
        use super::*;

        fn sleeper() -> std::process::Child {
            use std::os::unix::process::CommandExt;
            std::process::Command::new("sleep").arg("30").process_group(0).spawn().unwrap()
        }

        #[test]
        fn a_shared_server_ends_only_with_its_last_user() {
            let mut power = Power::default();
            let key = "loopback:65003".to_string();
            power.servers.insert(key.clone(), Server { child: Some(sleeper()), _registered: None, users: vec!["a".into(), "b".into()] });
            power.members.insert("a".into(), key.clone());
            power.members.insert("b".into(), key.clone());
            assert!(matches!(release(&mut power, "a"), Released::Shared));
            assert!(power.members.contains_key("b"), "the other card stays on");
            match release(&mut power, "b") {
                Released::Ended(server) => server.finish(),
                _ => panic!("the last user must end the server Consilium started"),
            }
            assert!(power.servers.is_empty() && power.members.is_empty());
            assert!(matches!(release(&mut power, "b"), Released::NotOn));
        }

        #[test]
        fn cards_switch_off_together_when_their_server_exits() {
            let mut power = Power::default();
            let mut child = sleeper();
            let _ = child.kill();
            let _ = child.wait();
            // try_wait on an already-reaped child reports its saved status.
            power.servers.insert("loopback:65004".into(), Server { child: Some(child), _registered: None, users: vec!["a".into(), "b".into()] });
            power.members.insert("a".into(), "loopback:65004".into());
            power.members.insert("b".into(), "loopback:65004".into());
            prune(&mut power);
            assert!(power.members.is_empty() && power.servers.is_empty());
        }

        /// Quitting while a start waits on a slow readiness check ends its real process at once:
        /// the start's async task never runs again here, yet nothing is left running.
        #[test]
        fn quitting_ends_a_server_that_is_still_starting() {
            let mut power = Power::default();
            let cancel = Arc::new(AtomicBool::new(false));
            let child = sleeper();
            let pgid = child.id();
            power.starting.insert(
                "qwen-test-exit".into(),
                Starting { cancel: cancel.clone(), process: Some((child, crate::reaper::Registered::new(None))) },
            );
            let children = drain_for_exit(&mut power);
            assert_eq!(children.len(), 1, "the pending process is handed to the exit path");
            for child in children {
                end(child);
            }
            assert!(!group_alive(pgid), "the starting server must be gone when the app exits");
            assert!(cancel.load(Ordering::SeqCst) && power.closing);
            assert!(power.starting["qwen-test-exit"].process.is_none());
        }

        /// Turn Off during a start ends the spawned process itself, and the start then sees it
        /// was cancelled without getting the process back.
        #[test]
        fn turning_off_a_starting_model_ends_its_process_synchronously() {
            let id = "qwen-test-starting-real";
            let cancel = Arc::new(AtomicBool::new(false));
            let child = sleeper();
            let pgid = child.id();
            with_power(|p| {
                p.starting.insert(
                    id.into(),
                    Starting { cancel: cancel.clone(), process: Some((child, crate::reaper::Registered::new(None))) },
                )
            });
            turn_off(id);
            assert!(!group_alive(pgid), "Turn Off must end the starting server before it returns");
            assert!(matches!(poll_pending(id, &cancel), Pending::Cancelled(None)));
            let (published, _, leftover) = promote(id, "loopback:65005", &cancel, false);
            assert!(!published && leftover.is_none() && !is_on(id));
            with_power(|p| p.starting.remove(id));
        }

        /// The handoff race: another thread has just taken a starting server out of `Power` (as
        /// Turn Off, a dropped start or a failed readiness poll do) and is paused before ending
        /// it. Quitting then drains an empty `Power`, yet must not return until that real
        /// process group is gone.
        #[test]
        fn quitting_waits_for_a_process_taken_out_just_before_it() {
            use std::sync::{mpsc, Barrier};
            let lock: &'static Mutex<Option<Power>> = Box::leak(Box::new(Mutex::new(None)));
            let cancel = Arc::new(AtomicBool::new(false));
            let child = sleeper();
            let pgid = child.id();
            with_power_in(lock, |p| {
                p.starting.insert(
                    "qwen-test-handoff".into(),
                    Starting { cancel: cancel.clone(), process: Some((child, crate::reaper::Registered::new(None))) },
                )
            });
            let taken = Arc::new(Barrier::new(2));
            let (go, resume) = mpsc::channel::<()>();
            let taker = {
                let taken = taken.clone();
                std::thread::spawn(move || {
                    let (_, ending) = with_power_in(lock, |p| cancel_start(p, "qwen-test-handoff"));
                    let ending = ending.expect("the start's process is handed over");
                    assert_eq!(ending.id(), pgid);
                    taken.wait(); // paused right after the transfer, lock released
                    resume.recv().unwrap();
                    ending.finish();
                })
            };
            taken.wait();
            let (done_tx, done) = mpsc::channel::<()>();
            let exit = std::thread::spawn(move || {
                stop_all_in(lock);
                done_tx.send(()).unwrap();
            });
            assert!(
                done.recv_timeout(Duration::from_millis(600)).is_err(),
                "quitting must not return while a taken process is still alive"
            );
            assert!(group_alive(pgid), "nothing ended it yet");
            go.send(()).unwrap();
            done.recv_timeout(Duration::from_secs(10)).expect("quitting returns once the process is ended");
            assert!(!group_alive(pgid), "the server must be gone when quitting returns");
            taker.join().unwrap();
            exit.join().unwrap();
        }

        /// A launcher that exits on SIGTERM while its worker ignores SIGTERM, started and waited
        /// on until the worker is up. Returns the launcher process and its temp folder.
        fn stubborn(tag: &str) -> (std::process::Child, PathBuf) {
            use std::os::unix::fs::PermissionsExt;
            let dir = std::env::temp_dir().join(format!("consilium-localpower-{tag}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let script = dir.join("stubborn-server");
            let ready = dir.join("worker-ready");
            let body = format!(
                "#!/bin/sh\nperl -e '$SIG{{TERM}}=\"IGNORE\"; open(F, \">\", \"{}\"); close(F); sleep 60' &\nsleep 60\n",
                ready.display()
            );
            std::fs::write(&script, body).unwrap();
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
            let child = spawn(&Launcher::Program(script)).unwrap();
            // Wait until the worker is ignoring SIGTERM (a busy runner can take seconds to start it).
            for _ in 0..300 {
                if ready.exists() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            assert!(ready.exists(), "the worker never started");
            (child, dir)
        }

        /// Ends only the launcher, leaving its SIGTERM-ignoring worker running in the group.
        fn launcher_exits(child: &mut std::process::Child) {
            // SAFETY: SIGKILL to the launcher process this test spawned.
            unsafe { libc::kill(child.id() as i32, libc::SIGKILL) };
            let _ = child.wait();
        }

        #[test]
        fn shutdown_waits_for_the_whole_group_not_just_the_launcher() {
            let (child, dir) = stubborn("group");
            let pgid = child.id();
            assert!(group_alive(pgid));
            end(child);
            assert!(!group_alive(pgid), "the worker must not survive the launcher");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// Quitting first: a start can no longer spawn, so no process exists for exit to miss.
        #[test]
        fn a_start_cannot_spawn_once_quitting_has_drained() {
            let mut power = Power::default();
            let cancel = Arc::new(AtomicBool::new(false));
            power.starting.insert("qwen-test-late".into(), Starting { cancel: cancel.clone(), process: None });
            assert!(drain_for_exit(&mut power).is_empty());
            let dir = std::env::temp_dir().join(format!("consilium-localpower-late-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let marker = dir.join("spawned");
            let script = dir.join("late-server");
            std::fs::write(&script, format!("#!/bin/sh\ntouch '{}'\n", marker.display())).unwrap();
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            assert!(matches!(spawn_into(&mut power, "qwen-test-late", &cancel, &Launcher::Program(script), &StartupCapture::new()), Err(None)));
            std::thread::sleep(Duration::from_millis(300));
            assert!(!marker.exists(), "nothing may be spawned after quitting drained the starts");
            assert!(power.starting["qwen-test-late"].process.is_none());
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// Spawning first: the process is owned by the start entry the moment it exists, so the
        /// next thing to take the lock (here, quitting) ends it.
        #[test]
        fn a_spawned_start_is_owned_before_quitting_can_run() {
            let mut power = Power::default();
            let cancel = Arc::new(AtomicBool::new(false));
            power.starting.insert("qwen-test-owned".into(), Starting { cancel: cancel.clone(), process: None });
            let script = std::env::temp_dir().join(format!("consilium-localpower-owned-{}", std::process::id()));
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::write(&script, "#!/bin/sh\nexec sleep 30\n").unwrap();
                std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            spawn_into(&mut power, "qwen-test-owned", &cancel, &Launcher::Program(script.clone()), &StartupCapture::new()).unwrap();
            let children = drain_for_exit(&mut power);
            assert_eq!(children.len(), 1);
            let pgid = children[0].id();
            for child in children {
                end(child);
            }
            assert!(!group_alive(pgid));
            let _ = std::fs::remove_file(&script);
        }

        /// A launcher that exits by itself leaves a worker ignoring SIGTERM: prune keeps owning
        /// the group, and quitting force-stops it.
        #[test]
        fn quitting_ends_a_stubborn_worker_whose_launcher_exited() {
            let (mut child, dir) = stubborn("pruned-exit");
            let pgid = child.id();
            launcher_exits(&mut child);
            let mut power = Power::default();
            power.servers.insert("loopback:65006".into(), Server { child: Some(child), _registered: None, users: vec!["a".into()] });
            power.members.insert("a".into(), "loopback:65006".into());
            prune(&mut power);
            assert!(power.servers.is_empty() && power.members.is_empty());
            assert_eq!(power.dying.len(), 1, "the surviving group must stay owned");
            assert!(group_alive(pgid), "the worker ignored SIGTERM");
            for child in drain_for_exit(&mut power) {
                end(child);
            }
            assert!(!group_alive(pgid), "quitting must force-stop the worker");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// Without quitting, a later prune force-stops the stubborn worker after the grace.
        #[test]
        fn prune_force_stops_a_stubborn_worker_after_its_grace() {
            let (mut child, dir) = stubborn("pruned-grace");
            let pgid = child.id();
            launcher_exits(&mut child);
            let mut power = Power::default();
            power.servers.insert("loopback:65007".into(), Server { child: Some(child), _registered: None, users: vec!["a".into()] });
            prune(&mut power);
            assert!(group_alive(pgid));
            std::thread::sleep(STUBBORN_GRACE + Duration::from_millis(100));
            prune(&mut power);
            assert!(power.dying.is_empty());
            for _ in 0..30 {
                if !group_alive(pgid) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            assert!(!group_alive(pgid), "the worker must be force-stopped after its grace");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// Quitting right as prune force-stops an expired group: prune runs first under the lock
        /// and takes the group out of `dying`, so the drain sees nothing. Quitting must still
        /// not return until that group is gone (no polling after it returns).
        #[test]
        fn quitting_waits_for_a_group_prune_just_force_stopped() {
            let (mut child, dir) = stubborn("pruned-expired-exit");
            let pgid = child.id();
            launcher_exits(&mut child);
            signal_group(pgid, false);
            let since = std::time::Instant::now()
                .checked_sub(STUBBORN_GRACE + Duration::from_millis(100))
                .expect("a monotonic clock past the grace");
            let mut power = Power::default();
            power.dying.push(Dying { child, _registered: None, since });
            assert!(group_alive(pgid), "the worker ignored SIGTERM");
            let lock: &'static Mutex<Option<Power>> = Box::leak(Box::new(Mutex::new(Some(power))));
            stop_all_in(lock);
            assert!(!group_alive(pgid), "quitting returned while the force-stopped group still existed");
            assert!(with_power_in(lock, |p| p.dying.is_empty()));
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[cfg(unix)]
    #[test]
    fn launchers_must_be_private_executables() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("consilium-localpower-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("qwen-server");
        std::fs::write(&script, "#!/bin/sh\nexec llama-server --port 8080\n").unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(trusted_launcher(&script));
        assert!(serves_port(&script, 8080) && !serves_port(&script, 8081));
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(!trusted_launcher(&script), "others can change it");
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(!trusted_launcher(&script), "not executable");
        assert!(!trusted_launcher(Path::new("relative/qwen-server")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn room_is_never_made_with_a_server_whose_model_is_answering() {
        let servers = vec![vec!["qwen".to_string()], vec!["llama".to_string(), "phi".to_string()], vec!["gemma".to_string()]];
        let (at_work, idle) = split_at_work(servers.clone(), &|id| id == "phi");
        assert_eq!(at_work, [vec!["llama".to_string(), "phi".to_string()]], "one model at work keeps the server it shares");
        assert_eq!(idle, [vec!["qwen".to_string()], vec!["gemma".to_string()]]);
        // The same register that every answer in the app holds while it runs.
        let answering = crate::auto_power::global().busy("power-test-qwen");
        let (at_work, _) = split_at_work(vec![vec!["power-test-qwen".to_string()]], &|id| crate::auto_power::global().is_busy(id));
        assert_eq!(at_work.len(), 1);
        drop(answering);
        let (at_work, idle) = split_at_work(vec![vec!["power-test-qwen".to_string()]], &|id| crate::auto_power::global().is_busy(id));
        assert!(at_work.is_empty() && idle.len() == 1);
    }
}

#[cfg(test)]
mod all_off_tests {
    use super::*;

    #[test]
    fn listeners_are_found_by_exact_port_in_any_language() {
        let text = "  TCP    127.0.0.1:11434   0.0.0.0:0         LISTENING    12184\r\n  TCP    [::1]:11434       [::]:0            ABH\u{d6}REN      12185\r\n  TCP    127.0.0.1:11434   127.0.0.1:50000   ESTABLISHED  7\r\n  TCP    127.0.0.1:1143    0.0.0.0:0         LISTENING    8\r\n";
        assert_eq!(parse_listeners(text, 11434), vec![12184, 12185]);
        assert!(parse_listeners(text, 434).is_empty());
    }

    #[test]
    fn only_known_model_servers_are_stopped() {
        assert!(is_model_server("ollama.exe"));
        assert!(is_model_server("/Applications/Ollama.app/Contents/Resources/ollama\n"));
        assert!(is_model_server("llama-server"));
        assert!(!is_model_server("ssh"));
        assert!(!is_model_server("svchost.exe"));
        assert!(!is_model_server(""));
    }

    #[test]
    fn only_servers_on_this_computer_have_a_port_to_stop() {
        assert_eq!(loopback_port("http://127.0.0.1:11434/v1"), Some(11434));
        assert_eq!(loopback_port("http://localhost:8080"), Some(8080));
        assert_eq!(loopback_port("http://[::1]:8080"), Some(8080));
        assert_eq!(loopback_port("http://192.168.1.5:11434"), None);
        assert_eq!(loopback_port("https://example.com"), None);
    }

    /// A server that its desktop app, or something else when `stubborn`, restarts after two empty
    /// checks. Returns the result, the servers stopped and whether the app is still running.
    fn stop_fake(app: bool, stubborn: bool, turned_on: bool) -> (Option<bool>, Vec<u32>, bool) {
        use std::cell::{Cell, RefCell};
        let running = Cell::new(Some(1u32));
        let empty_checks = Cell::new(0);
        let app = Cell::new(app);
        let stopped = RefCell::new(Vec::new());
        let result = stop_until_quiet(
            || {
                if running.get().is_none() {
                    empty_checks.set(empty_checks.get() + 1);
                    if empty_checks.get() > 2 && (app.get() || stubborn) {
                        running.set(Some(stopped.borrow().len() as u32 + 1));
                        empty_checks.set(0);
                    }
                }
                running.get().into_iter().collect()
            },
            || false,
            |pid| {
                stopped.borrow_mut().push(pid);
                running.set(None);
            },
            || app.set(false),
            || turned_on && running.get() == Some(2),
            Duration::ZERO,
        );
        (result, stopped.into_inner(), app.get())
    }

    #[test]
    fn the_ollama_app_is_told_apart_from_its_server() {
        assert!(is_ollama_app("ollama app.exe"));
        assert!(is_ollama_app("Ollama"));
        assert!(!is_ollama_app("ollama"));
        assert!(!is_ollama_app("ollama.exe"));
        assert!(!is_ollama_app("explorer.exe"));
    }

    #[test]
    fn a_server_counts_as_stopped_only_once_it_stays_away() {
        assert_eq!(stop_fake(false, false, false), (Some(true), vec![1], false));
        assert_eq!(stop_fake(true, false, false), (Some(true), vec![1], false), "its desktop app is closed first, so it never restarts");
        assert_eq!(stop_fake(false, true, false), (Some(false), vec![1, 2, 3], false), "never report a server that returns as off");
    }

    #[test]
    fn a_server_that_is_still_starting_counts_as_running() {
        use std::cell::{Cell, RefCell};
        let running = Cell::new(Some(1u32));
        let checks_left = Cell::new(0u32);
        let stopped = RefCell::new(Vec::new());
        let result = stop_until_quiet(
            || running.get().into_iter().collect(),
            || {
                let left = checks_left.get();
                if left == 0 {
                    return false;
                }
                checks_left.set(left - 1);
                if left == 1 {
                    running.set(Some(2));
                }
                true
            },
            |pid| {
                stopped.borrow_mut().push(pid);
                running.set(None);
                if pid == 1 {
                    checks_left.set(40); // longer than three full rounds of checks
                }
            },
            || {},
            || false,
            Duration::ZERO,
        );
        assert_eq!((result, stopped.into_inner()), (Some(true), vec![1, 2]));
    }

    #[test]
    fn a_server_that_never_finishes_starting_is_not_reported_as_stopped() {
        let stopped = std::cell::Cell::new(false);
        let result = stop_until_quiet(
            || if stopped.get() { vec![] } else { vec![1] },
            || true,
            |_| stopped.set(true),
            || {},
            || false,
            Duration::ZERO,
        );
        assert_eq!(result, Some(false));
    }

    #[test]
    fn a_server_turned_on_again_meanwhile_is_left_running() {
        assert_eq!(stop_fake(false, true, true), (None, vec![1], false));
    }

    #[test]
    fn the_desktop_app_is_left_open_while_an_ai_on_its_server_is_on() {
        let touched = std::cell::Cell::new(false);
        let result = stop_until_quiet(|| vec![1], || false, |_| touched.set(true), || touched.set(true), || true, Duration::ZERO);
        assert_eq!(result, None);
        assert!(!touched.get());
    }
}
