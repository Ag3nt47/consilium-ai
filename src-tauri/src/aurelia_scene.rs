//! Where Aurelia's scene bus is.
//!
//! Aurelia (the HUD) owns storyline scenes: linked windows it opens beside what the human is
//! looking at and tells in order. Consilium only hands it scenes (src/scene.mjs) over the
//! socket Aurelia hosts on this computer. When that bus starts, Aurelia writes where it is and
//! a token made new each time into `scene-bus.json` in its own data folder, readable by the
//! signed-in user only. Being able to read that file is what shows Consilium runs as the same
//! person. This module finds and reads it, and does nothing else: the window connects.

use serde::Serialize;
use std::path::{Path, PathBuf};

const BUS_FILE: &str = "scene-bus.json";
const PROTOCOL: &str = "aurelia.scene/1";
/// The file is four short fields. Anything much larger is not Aurelia's.
const MAX_BUS_FILE_BYTES: u64 = 4096;

/// What the window needs to plug in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SceneBus {
    pub url: String,
    pub token: String,
}

/// Where Aurelia's bus file may be, by the same rules Aurelia uses (`aurelia/spatial/paths.py`).
/// `AURELIA_HOME` moves it. Otherwise it is in the user's local data folder, which the `dirs`
/// crate already resolves per system: `%LOCALAPPDATA%`, `~/Library/Application Support`, or
/// `$XDG_DATA_HOME` (`~/.local/share`). Aurelia calls its folder `Aurelia` on Windows and
/// macOS and `aurelia` on Linux, so both spellings are looked for.
fn bus_files() -> Vec<PathBuf> {
    if let Some(moved) = std::env::var_os("AURELIA_HOME").filter(|value| !value.is_empty()) {
        return vec![PathBuf::from(moved).join(BUS_FILE)];
    }
    dirs::data_local_dir()
        .map(|base| vec![base.join("Aurelia").join(BUS_FILE), base.join("aurelia").join(BUS_FILE)])
        .unwrap_or_default()
}

/// A bus address is this computer and a port, and nothing else. A file that names any other
/// host is not followed.
fn is_loopback_bus(url: &str) -> bool {
    url.strip_prefix("ws://127.0.0.1:")
        .is_some_and(|port| !port.is_empty() && port.len() <= 5 && port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok_and(|n| n > 0))
}

fn is_token(token: &str) -> bool {
    (16..=256).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Reads a bus file. `None` for a missing, oversized or malformed one, another protocol, or
/// an address that is not this computer.
pub fn read_bus_at(path: &Path) -> Option<SceneBus> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_BUS_FILE_BYTES {
        return None;
    }
    let found: serde_json::Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    if found.get("protocol")?.as_str()? != PROTOCOL {
        return None;
    }
    let url = found.get("url")?.as_str()?;
    let token = found.get("token")?.as_str()?;
    (is_loopback_bus(url) && is_token(token)).then(|| SceneBus { url: url.to_string(), token: token.to_string() })
}

/// The running bus, if Aurelia has said where it is.
pub fn read_bus() -> Option<SceneBus> {
    bus_files().iter().find_map(|path| read_bus_at(path))
}

/// Whether to tell the AIs about scenes at all: only while Aurelia's bus says it is up.
/// A file left by an Aurelia that crashed reads as up; a scene then shows as text in the chat.
pub fn bus_present() -> bool {
    read_bus().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own that is removed when the test is done with it.
    struct Folder(PathBuf);
    impl Folder {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("consilium-aurelia-scene-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn bus_file(body: &str) -> (Folder, PathBuf) {
        let dir = Folder::new();
        let path = dir.0.join(BUS_FILE);
        std::fs::write(&path, body).unwrap();
        (dir, path)
    }

    const TOKEN: &str = "nq3X0b7pYt1uQd9-_rA5sLk2";

    #[test]
    fn reads_the_file_aurelia_writes() {
        let (_dir, path) = bus_file(&format!(r#"{{"protocol":"aurelia.scene/1","url":"ws://127.0.0.1:8765","token":"{TOKEN}","pid":4242}}"#));
        assert_eq!(read_bus_at(&path), Some(SceneBus { url: "ws://127.0.0.1:8765".into(), token: TOKEN.into() }));
    }

    #[test]
    fn follows_only_an_address_on_this_computer() {
        for url in ["ws://example.com:8765", "ws://127.0.0.1.example.com:8765", "wss://127.0.0.1:8765", "ws://127.0.0.1:8765/x", "ws://127.0.0.1:", "ws://127.0.0.1:0", "ws://127.0.0.1:99999", "ws://127.0.0.1:8765@example.com", "ws://0.0.0.0:8765", "http://127.0.0.1:8765"] {
            let (_dir, path) = bus_file(&format!(r#"{{"protocol":"aurelia.scene/1","url":"{url}","token":"{TOKEN}"}}"#));
            assert_eq!(read_bus_at(&path), None, "{url}");
        }
        assert!(is_loopback_bus("ws://127.0.0.1:8765"));
        assert!(is_loopback_bus("ws://127.0.0.1:49152"));
    }

    #[test]
    fn refuses_what_is_not_aurelias_file() {
        let good = format!(r#"{{"protocol":"aurelia.scene/1","url":"ws://127.0.0.1:8765","token":"{TOKEN}"}}"#);
        for body in [
            String::new(),
            "not json".to_string(),
            "[]".to_string(),
            good.replace("aurelia.scene/1", "aurelia.scene/2"),
            good.replace(TOKEN, ""),
            good.replace(TOKEN, "short"),
            good.replace(TOKEN, "has spaces and \\n in it, which no token does"),
            format!(r#"{{"protocol":"aurelia.scene/1","url":8765,"token":"{TOKEN}"}}"#),
            format!("{good}{}", " ".repeat(5000)),
        ] {
            let (_dir, path) = bus_file(&body);
            assert_eq!(read_bus_at(&path), None, "{}", &body[..body.len().min(60)]);
        }
        let dir = Folder::new();
        assert_eq!(read_bus_at(&dir.0.join(BUS_FILE)), None, "no file");
        assert_eq!(read_bus_at(&dir.0), None, "a folder");
    }
}
