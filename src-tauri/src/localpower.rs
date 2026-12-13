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

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use serde::Serialize;

/// How long a model server may take to load its weights before Turn On gives up.
const START_TIMEOUT: Duration = Duration::from_secs(120);
/// Memory kept free for macOS/Windows and Consilium on top of the model's own needs.
const HEADROOM_MB: u64 = 768;
/// When the weights' size is unknown, assume a small (3B, 4-bit) model.
const DEFAULT_NEED_MB: u64 = 3 * 1024;

struct Running {
    /// The server process Consilium started, or None when one was already answering.
    child: Option<std::process::Child>,
    _registered: Option<crate::reaper::Registered>,
}

static ON: Mutex<Option<HashMap<String, Running>>> = Mutex::new(None);
/// Models in the middle of starting, so the card can say so and a second click is ignored.
static STARTING: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn with_on<R>(f: impl FnOnce(&mut HashMap<String, Running>) -> R) -> R {
    let mut guard = ON.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(HashMap::new))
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
    with_on(|on| on.contains_key(id))
}

/// Whether `id` must sit out because it is a local model that is switched off.
pub fn is_powered_off(id: &str) -> bool {
    controlled(id) && !is_on(id)
}

/// "on", "off" or "starting" for a local model on this computer; None for every other AI.
pub fn state(id: &str) -> Option<&'static str> {
    if !controlled(id) {
        return None;
    }
    Some(if is_on(id) {
        "on"
    } else if STARTING.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|s| s == id) {
        "starting"
    } else {
        "off"
    })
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
    let weights = match launcher {
        Some(Launcher::Program(p)) => std::fs::read_to_string(p)
            .ok()
            .and_then(|t| script_model(&t))
            .and_then(|m| std::fs::metadata(m).ok())
            .map(|m| m.len() / (1024 * 1024)),
        _ => None,
    };
    weights.map(|w| w + w / 4).unwrap_or(DEFAULT_NEED_MB) + HEADROOM_MB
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
fn top_apps(limit: usize) -> Vec<String> {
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

/// Whether the model's server answers at its address.
async fn answers(base_url: &str) -> bool {
    let Ok(client) = reqwest::Client::builder().timeout(Duration::from_secs(3)).build() else { return false };
    let url = format!("{}/models", base_url.trim_end_matches('/'));
    client.get(url).send().await.is_ok_and(|r| r.status().is_success())
}

fn spawn(launcher: &Launcher) -> Result<std::process::Child, String> {
    let mut cmd = match launcher {
        Launcher::Program(p) => std::process::Command::new(p),
        Launcher::Ollama => {
            let mut c = std::process::Command::new("ollama");
            c.arg("serve");
            c
        }
    };
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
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

fn end(mut child: std::process::Child) {
    let pid = child.id();
    #[cfg(unix)]
    // SAFETY: a signal to the process group this module created for the server.
    unsafe {
        libc::killpg(pid as i32, libc::SIGTERM);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .creation_flags(0x0800_0000)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    // Give it a moment to let go of its memory, then make sure.
    for _ in 0..20 {
        if child.try_wait().ok().flatten().is_some() {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    #[cfg(unix)]
    // SAFETY: as above.
    unsafe {
        libc::killpg(pid as i32, libc::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Switches a local model off, ending the server Consilium started for it.
pub fn turn_off(id: &str) -> PowerReport {
    let running = with_on(|on| on.remove(id));
    let detail = match running {
        Some(Running { child: Some(child), .. }) => {
            end(child);
            "Turned off; its server was stopped and its memory released.".to_string()
        }
        Some(_) => "Turned off. Its server was already running before Consilium turned it on, so it was left running.".to_string(),
        None => "It was already off.".to_string(),
    };
    report(id, "off", Vec::new(), 0, available_mb(), None, Vec::new(), detail)
}

/// Ends every server Consilium started; called when the app quits.
pub fn stop_all() {
    let all: Vec<Running> = with_on(|on| on.drain().map(|(_, r)| r).collect());
    for r in all {
        if let Some(child) = r.child {
            end(child);
        }
    }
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

struct StartingGuard(String);
impl Drop for StartingGuard {
    fn drop(&mut self) {
        STARTING.lock().unwrap_or_else(|e| e.into_inner()).retain(|s| s != &self.0);
    }
}

/// Turns a local model on: frees room if needed, starts its server and waits for it to answer.
/// With `force`, it starts even when memory still looks short after freeing what it safely can.
pub async fn turn_on(id: &str, force: bool) -> Result<PowerReport, String> {
    if !controlled(id) {
        return Err("Only local models on this computer have an on/off switch.".into());
    }
    if is_on(id) {
        return Ok(report(id, "on", Vec::new(), 0, available_mb(), None, Vec::new(), "It's already on.".into()));
    }
    {
        let mut starting = STARTING.lock().unwrap_or_else(|e| e.into_inner());
        if starting.iter().any(|s| s == id) {
            return Err("It's already starting.".into());
        }
        starting.push(id.to_string());
    }
    let _guard = StartingGuard(id.to_string());
    let entry = crate::customai::entry(id).ok_or("unknown local model")?;
    let base_url = entry.base_url.clone();

    // A server the person started themselves: just use it.
    if answers(&base_url).await {
        with_on(|on| on.insert(id.to_string(), Running { child: None, _registered: None }));
        return Ok(report(id, "on", Vec::new(), 0, available_mb(), None, Vec::new(),
            "Turned on. Its server was already running, so Consilium will leave it running when turned off.".into()));
    }

    let launcher = launcher_for(id).ok_or_else(|| {
        format!("Consilium couldn't find how to start {}. Save a launcher for it (a script in ~/.local/bin ending in -server that passes --port), or start its server yourself and press Turn On again.", entry.name)
    })?;
    let need = need_mb(Some(&launcher));

    // Make room: stop the other local models Consilium started, largest need first.
    let mut freed = Vec::new();
    let mut avail = available_mb();
    if avail < need {
        let others: Vec<String> = with_on(|on| on.iter().filter(|(k, r)| *k != id && r.child.is_some()).map(|(k, _)| k.clone()).collect());
        for other in others {
            if avail >= need {
                break;
            }
            let before = avail;
            turn_off(&other);
            tokio::time::sleep(Duration::from_millis(500)).await;
            avail = available_mb();
            let name = crate::agents::by_id(&other).map(|a| a.name).unwrap_or(other.as_str());
            freed.push(format!("Turned off {name} (freed about {:.1} GB)", avail.saturating_sub(before) as f64 / 1024.0));
        }
    }
    if avail < need && !force {
        let short = need - avail;
        return Ok(report(id, "off", freed, need, avail, Some(short), top_apps(5), format!(
            "{} needs about {:.1} GB of free memory and {:.1} GB is free. Close an app you don't need, or choose Start anyway (the computer may slow down while it runs).",
            entry.name, need as f64 / 1024.0, avail as f64 / 1024.0,
        )));
    }

    let child = spawn(&launcher)?;
    let registered = crate::reaper::Registered::new(Some(child.id()));
    let mut child = Some(child);
    let deadline = std::time::Instant::now() + START_TIMEOUT;
    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        if answers(&base_url).await {
            break;
        }
        let exited = child.as_mut().and_then(|c| c.try_wait().ok().flatten());
        if let Some(status) = exited {
            return Err(format!("{}'s server stopped while starting ({status}). It may not have enough memory.", entry.name));
        }
        if std::time::Instant::now() > deadline {
            if let Some(c) = child.take() {
                end(c);
            }
            return Err(format!("{}'s server didn't answer within {} s, so it was stopped again.", entry.name, START_TIMEOUT.as_secs()));
        }
    }
    with_on(|on| on.insert(id.to_string(), Running { child, _registered: Some(registered) }));
    let detail = if avail < need {
        "Turned on anyway with less free memory than it needs; the computer may be slow while it runs.".to_string()
    } else {
        "Turned on.".to_string()
    };
    Ok(report(id, "on", freed, need, available_mb(), None, Vec::new(), detail))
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

    #[test]
    fn status_notes_say_on_off_and_why() {
        let on = report("q", "on", vec!["Turned off Qwen (freed about 2.0 GB)".into()], 3000, 4096, None, vec![], "Turned on.".into());
        let n = status_note("Qwen-Lite", &Ok(on));
        assert!(n.starts_with("Local model Qwen-Lite is ON.") && n.contains("Made room: Turned off Qwen") && n.contains("4.0 GB"));
        let short = report("q", "off", vec![], 6000, 2048, Some(3952), vec![], "Needs more.".into());
        assert!(status_note("Q", &Ok(short)).contains("stays OFF: not enough free memory"));
        assert!(status_note("Q", &Err("boom.".into())).contains("couldn't turn on. boom."));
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
}
