//! An incoming message can ask for a local decision. It can never approve one.
//! One request per desktop process, invalid after restart, expiry or account changes.
use crate::{
    bridge::{self, BridgeConfig},
    engine::Engine,
    store,
};
use serde::Serialize;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

const LIFETIME: Duration = Duration::from_secs(90);
const CHANGED: &str = "phone-launch-changed";
const EXPIRED: &str = "This phone request expired or changed. Nothing was opened.";

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Card {
    id: String,
    target: &'static str,
    expires_ms: u64,
}

struct Ticket {
    card: Card,
    started: Instant,
    owner: Weak<Engine>,
    conversation: String,
    config: BridgeConfig,
}

static PENDING: Mutex<Option<Ticket>> = Mutex::new(None);

fn target_name(target: &str) -> Result<&'static str, String> {
    match target {
        "terminal" => Ok("terminal"),
        "code" | "vscode" => Ok("vscode"),
        "dashboard" => Ok("dashboard"),
        _ => Err("Unknown desktop tool.".into()),
    }
}

fn settings() -> Result<BridgeConfig, String> {
    BridgeConfig::load(&bridge::config_path(None)).map_err(|_| EXPIRED.to_owned())
}

fn current(engine: &Arc<Engine>, conversation: &str) -> bool {
    engine.ui.is_window()
        && engine
            .store
            .list()
            .iter()
            .find(|chat| !crate::peer_sync::is_mirror(&chat.id))
            .is_some_and(|chat| chat.id == conversation)
}

impl Ticket {
    fn valid(&self, engine: &Arc<Engine>, config: &BridgeConfig, now: u64) -> bool {
        config.enabled
            && self.config == *config
            && self.owner.ptr_eq(&Arc::downgrade(engine))
            && now < self.card.expires_ms
            && self.started.elapsed() < LIFETIME
            && current(engine, &self.conversation)
    }
}

pub(crate) fn request(
    engine: &Arc<Engine>,
    conversation: &str,
    target: &str,
    expected: &BridgeConfig,
    sent_ms: u64,
) -> Result<(), String> {
    let target = target_name(target)?;
    let config = settings()?;
    if !config.enabled || &config != expected || !current(engine, conversation) {
        return Err(EXPIRED.into());
    }
    let mut slot = PENDING.lock().map_err(|_| EXPIRED.to_owned())?;
    let now = store::now_ms();
    let expires_ms = deadline(now, sent_ms).ok_or(EXPIRED)?;
    if slot.as_ref().is_some_and(|t| t.valid(engine, &config, now)) {
        return Err("Review the pending request on the desktop first.".into());
    }
    let card = Card {
        id: uuid::Uuid::new_v4().to_string(),
        target,
        expires_ms,
    };
    *slot = Some(Ticket {
        card,
        started: Instant::now(),
        owner: Arc::downgrade(engine),
        conversation: conversation.to_owned(),
        config,
    });
    drop(slot);
    engine.ui.signal(CHANGED, &serde_json::Value::Null);
    Ok(())
}

fn deadline(now: u64, sent_ms: u64) -> Option<u64> {
    // Bound the age of a delayed message and allow a little clock skew.
    if sent_ms == 0 || sent_ms > now.saturating_add(30_000) {
        return None;
    }
    let end = sent_ms.min(now).saturating_add(LIFETIME.as_millis() as u64);
    (end > now).then_some(end)
}

fn check_main(label: &str) -> Result<(), String> {
    if label == "main" {
        Ok(())
    } else {
        Err("Review phone requests in the main window.".into())
    }
}

fn read_or_take(engine: &Arc<Engine>, id: Option<&str>) -> Result<Option<Card>, String> {
    let mut slot = PENDING.lock().map_err(|_| EXPIRED.to_owned())?;
    if slot.is_none() {
        return Ok(None);
    }
    inspect(
        &mut slot,
        engine,
        settings().ok().as_ref(),
        store::now_ms(),
        id,
    )
}

fn inspect(
    slot: &mut Option<Ticket>,
    engine: &Arc<Engine>,
    config: Option<&BridgeConfig>,
    now: u64,
    id: Option<&str>,
) -> Result<Option<Card>, String> {
    let Some(ticket) = slot.as_ref() else {
        return Ok(None);
    };
    if !config.is_some_and(|cfg| ticket.valid(engine, cfg, now)) {
        *slot = None;
        return Ok(None);
    }
    match id {
        None => Ok(Some(ticket.card.clone())),
        Some(id) if ticket.card.id == id => Ok(slot.take().map(|t| t.card)),
        Some(_) => Err(EXPIRED.into()),
    }
}

#[tauri::command]
pub(crate) fn phone_launch_pending(
    window: tauri::Webview,
    state: tauri::State<'_, crate::AppState>,
) -> Result<Option<Card>, String> {
    check_main(window.label())?;
    read_or_take(&state.engine, None)
}

#[tauri::command]
pub(crate) fn phone_launch_decide(
    window: tauri::Webview,
    state: tauri::State<'_, crate::AppState>,
    id: String,
    approve: bool,
) -> Result<String, String> {
    check_main(window.label())?;
    if approve && !window.window().is_focused().unwrap_or(false) {
        return Err("Bring Consilium to the front to approve this request.".into());
    }
    let card = read_or_take(&state.engine, Some(&id))?.ok_or(EXPIRED)?;
    state.engine.ui.signal(CHANGED, &serde_json::Value::Null);
    if !approve {
        return Ok("Dismissed. Nothing was opened.".into());
    }
    if card.target == "dashboard" {
        window
            .window()
            .show()
            .map_err(|_| "Could not show Consilium.")?;
        window
            .window()
            .unminimize()
            .map_err(|_| "Could not restore Consilium.")?;
        window
            .window()
            .set_focus()
            .map_err(|_| "Could not focus Consilium.")?;
        return Ok("Brought Consilium to the front.".into());
    }
    open_tool(card.target)
}

// No phone-provided paths, arguments, commands, URLs or working directory.
fn open_tool(target: &str) -> Result<String, String> {
    use std::process::{Command, Stdio};
    let tool = match target {
        "terminal" => "Terminal",
        "vscode" => "Visual Studio Code",
        _ => return Err("Unknown desktop tool.".into()),
    };
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut open = Command::new("/usr/bin/open");
        open.args(["-a", tool]);
        open
    };
    #[cfg(windows)]
    let mut command = {
        let choices = if target == "terminal" {
            vec![("LOCALAPPDATA", r"Microsoft\WindowsApps\wt.exe")]
        } else {
            vec![
                ("LOCALAPPDATA", r"Programs\Microsoft VS Code\Code.exe"),
                ("ProgramFiles", r"Microsoft VS Code\Code.exe"),
            ]
        };
        let exe = choices
            .into_iter()
            .filter_map(|(var, suffix)| {
                std::env::var_os(var).map(|dir| std::path::PathBuf::from(dir).join(suffix))
            })
            .find(|p| p.is_absolute() && p.is_file())
            .ok_or_else(|| format!("{tool} was not found."))?;
        Command::new(exe)
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = Command::new(if target == "terminal" {
        "/usr/bin/x-terminal-emulator"
    } else if std::path::Path::new("/usr/bin/code").is_file() {
        "/usr/bin/code"
    } else {
        "/snap/bin/code"
    });
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Could not open {tool}: {e}"))?;
    // GUI programs may remain open for hours. Reap the child away from the UI.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(format!("Sent the request to open {tool}."))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn late_messages_cannot_reset_the_clock() {
        assert_eq!(deadline(200_000, 0), None);
        assert_eq!(deadline(200_000, 110_000), None);
        assert_eq!(deadline(200_000, 110_001), Some(200_001));
        assert_eq!(deadline(200_000, 210_000), Some(290_000));
        assert_eq!(deadline(200_000, 230_001), None);
    }

    #[test]
    fn a_desktop_request_is_bound_to_the_account_profile_and_exact_card() {
        let bench = crate::test_support::temp_engine("");
        let engine = &bench.engine;
        let id = engine.store.create("Phone confirmation").unwrap().id;
        let config = BridgeConfig {
            enabled: true,
            ..Default::default()
        };
        let make = || {
            Some(Ticket {
                started: Instant::now(),
                owner: Arc::downgrade(engine),
                conversation: id.clone(),
                config: config.clone(),
                card: Card {
                    id: "first".into(),
                    target: "terminal",
                    expires_ms: 100,
                },
            })
        };
        let mut slot = make();
        assert!(inspect(&mut slot, engine, Some(&config), 90, Some("wrong")).is_err());
        let read = inspect(&mut slot, engine, Some(&config), 90, None)
            .unwrap()
            .unwrap();
        assert_eq!(read.target, "terminal");
        assert_eq!(
            inspect(&mut slot, engine, Some(&config), 90, Some("first")).unwrap(),
            Some(read)
        );
        assert!(inspect(&mut slot, engine, Some(&config), 90, Some("first"))
            .unwrap()
            .is_none());
        let mut changed = config.clone();
        changed.allowed_acis.push("changed".into());
        for (cfg, now) in [(None, 90), (Some(&changed), 90), (Some(&config), 100)] {
            let mut slot = make();
            assert!(inspect(&mut slot, engine, cfg, now, Some("first"))
                .unwrap()
                .is_none());
            assert!(slot.is_none());
        }
        let other = crate::test_support::temp_engine("");
        assert!(
            inspect(&mut make(), &other.engine, Some(&config), 90, Some("first"))
                .unwrap()
                .is_none()
        );
        bench
            .ui
            .terminal
            .store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(
            inspect(&mut make(), engine, Some(&config), 90, Some("first"))
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn only_known_targets_and_the_main_window() {
        for name in [
            "terminal",
            "vscode",
            "code",
            "dashboard",
            "Terminal",
            "terminal -e",
            "code --help",
            "url",
            "",
        ] {
            assert_eq!(
                target_name(name).is_ok(),
                bridge::is_launch_target_allowed(name) && name == name.to_ascii_lowercase()
            );
        }
        assert!(check_main("main").is_ok());
        for label in ["", "mobile", "main-2", "peer", "settings"] {
            assert!(check_main(label).is_err());
        }
        assert_eq!(target_name("code").unwrap(), "vscode");
    }
}
