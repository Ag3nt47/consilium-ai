//! Settings → Tools → Network displays: TVs, monitors, tablets and other screens the human uses as
//! extra displays for this computer over the network (Ethernet or Wi-Fi) instead of a cable.
//!
//! Consilium does not stream anything itself. It keeps the human's list of screens, checks whether
//! each one answers on the network, and reports whether this computer is ready to send a desktop to
//! them: a streaming host (Sunshine, for Moonlight clients) and, on Windows, a virtual monitor for
//! the screen to show. Installs go through the tool catalog's normal approved-install path.

use serde::{Deserialize, Serialize};
use std::io;
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

const LIMIT: usize = 32;
const NAME_LIMIT: usize = 60;
const HOST_LIMIT: usize = 253;
const PROBE_TIMEOUT: Duration = Duration::from_millis(700);

/// Sunshine's local web page, where Moonlight devices are paired with a PIN.
pub const SUNSHINE_WEB: &str = "https://localhost:47990";
const SUNSHINE_WEB_PORT: u16 = 47990;

pub const KINDS: &[&str] = &["tv", "monitor", "tablet", "computer", "other"];
pub const METHODS: &[&str] = &["moonlight", "miracast", "other"];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Display {
    pub id: String,
    pub name: String,
    pub kind: String,
    /// IP address or host name on the local network.
    pub host: String,
    /// How the screen receives the desktop: `moonlight` (Moonlight app streaming from Sunshine),
    /// `miracast` (the screen's built-in wireless display), or `other`.
    pub method: String,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Reachability {
    pub id: String,
    /// Whether any probed port accepted a connection.
    pub reachable: bool,
    /// The ports that answered.
    pub open_ports: Vec<u16>,
    pub note: String,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct HostStatus {
    pub os: String,
    /// Where Sunshine was found, if installed.
    pub sunshine: Option<String>,
    pub sunshine_running: bool,
    /// Whether a virtual monitor is present. `None` when this platform isn't checked.
    pub virtual_display: Option<bool>,
    pub sunshine_web: String,
    pub advice: Vec<String>,
}

pub struct Store {
    path: PathBuf,
    lock: Mutex<()>,
}

impl Store {
    pub fn open(data: &Path) -> Self {
        Self { path: data.join("network-displays.json"), lock: Mutex::new(()) }
    }

    fn read(&self) -> Result<Vec<Display>, String> {
        match std::fs::read(&self.path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(e.to_string()),
        }
    }

    fn write(&self, displays: &[Display]) -> Result<(), String> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let bytes = serde_json::to_vec_pretty(displays).map_err(|e| e.to_string())?;
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &self.path).map_err(|e| e.to_string())
    }

    pub fn list(&self) -> Result<Vec<Display>, String> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        self.read()
    }

    pub fn add(&self, name: &str, kind: &str, host: &str, method: &str) -> Result<Vec<Display>, String> {
        let name = name.trim();
        let host = host.trim();
        if name.is_empty() || name.chars().count() > NAME_LIMIT || name.chars().any(char::is_control) {
            return Err(format!("give the display a name of 1 to {NAME_LIMIT} characters"));
        }
        if !KINDS.contains(&kind) {
            return Err("pick what kind of display it is".into());
        }
        if !METHODS.contains(&method) {
            return Err("pick how the display connects".into());
        }
        if !valid_host(host) {
            return Err("enter the display's IP address or network name, such as 192.168.1.50 or living-room-tv".into());
        }
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut displays = self.read()?;
        if displays.len() >= LIMIT {
            return Err(format!("Consilium keeps up to {LIMIT} displays; remove one first"));
        }
        if displays.iter().any(|d| d.host.eq_ignore_ascii_case(host)) {
            return Err(format!("{host} is already in the list"));
        }
        displays.push(Display {
            id: new_id(&displays),
            name: name.into(),
            kind: kind.into(),
            host: host.into(),
            method: method.into(),
        });
        self.write(&displays)?;
        Ok(displays)
    }

    pub fn remove(&self, id: &str) -> Result<Vec<Display>, String> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut displays = self.read()?;
        let before = displays.len();
        displays.retain(|d| d.id != id);
        if displays.len() == before {
            return Err("that display is no longer in the list".into());
        }
        self.write(&displays)?;
        Ok(displays)
    }

    pub fn get(&self, id: &str) -> Result<Display, String> {
        self.list()?.into_iter().find(|d| d.id == id).ok_or_else(|| "that display is no longer in the list".into())
    }
}

fn new_id(existing: &[Display]) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let mut n = nanos;
    loop {
        let id = format!("d{n:x}");
        if !existing.iter().any(|d| d.id == id) {
            return id;
        }
        n += 1;
    }
}

/// An IPv4/IPv6 address or a plain DNS name; nothing that could carry a port, path or command.
pub fn valid_host(host: &str) -> bool {
    if host.is_empty() || host.len() > HOST_LIMIT {
        return false;
    }
    if host.parse::<std::net::IpAddr>().is_ok() {
        return true;
    }
    host.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    })
}

/// Ports a screen of this kind usually answers on while it's on: webOS and Tizen TV remote
/// control, Google Cast, Miracast/UPnP, and Moonlight's own service on computers.
fn probe_ports(display: &Display) -> &'static [u16] {
    match (display.kind.as_str(), display.method.as_str()) {
        ("tv", _) => &[3000, 3001, 8001, 8002, 8008, 8009, 7236, 1900, 22],
        ("computer", _) => &[47989, 3389, 5900, 22, 445],
        (_, "miracast") => &[7236, 8008, 8009],
        _ => &[8008, 8009, 7236, 5900, 22, 80],
    }
}

pub fn check(display: &Display) -> Reachability {
    // Probe every port at once so an unanswering screen costs one timeout, not one per port.
    let open_ports: Vec<u16> = std::thread::scope(|scope| {
        let probes: Vec<_> = probe_ports(display)
            .iter()
            .map(|&port| scope.spawn(move || answers(&display.host, port).then_some(port)))
            .collect();
        probes.into_iter().filter_map(|p| p.join().ok().flatten()).collect()
    });
    let reachable = !open_ports.is_empty();
    let note = if reachable {
        format!("{} answered on the network.", display.name)
    } else {
        format!(
            "{} didn't answer. Check that it's on, on the same network, and that {} is still its address.",
            display.name, display.host
        )
    };
    Reachability { id: display.id.clone(), reachable, open_ports, note }
}

fn answers(host: &str, port: u16) -> bool {
    let Ok(addrs) = (host, port).to_socket_addrs() else { return false };
    addrs.take(2).any(|addr| TcpStream::connect_timeout(&addr, PROBE_TIMEOUT).is_ok())
}

pub fn host_status() -> HostStatus {
    let os = std::env::consts::OS.to_string();
    let sunshine = find_sunshine().map(|p| p.display().to_string());
    let sunshine_running = answers("127.0.0.1", SUNSHINE_WEB_PORT);
    let virtual_display = virtual_display_present();
    let mut advice = Vec::new();
    if sunshine.is_none() {
        advice.push("Install Sunshine from the tool catalog below. It sends this computer's screen to Moonlight on the display.".into());
    } else if !sunshine_running {
        advice.push("Sunshine is installed but not running. Start it, then come back.".into());
    }
    if virtual_display == Some(false) {
        advice.push(
            "Add a virtual monitor (Virtual Display Driver in the tool catalog) so the display extends your desktop \
instead of copying your main screen."
                .into(),
        );
    }
    if sunshine_running {
        advice.push(format!(
            "On the display, open Moonlight and pick this computer. Enter the PIN it shows on Sunshine's page ({SUNSHINE_WEB})."
        ));
    }
    HostStatus { os, sunshine, sunshine_running, virtual_display, sunshine_web: SUNSHINE_WEB.into(), advice }
}

pub fn find_sunshine() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        for var in ["ProgramFiles", "ProgramW6432"] {
            if let Some(dir) = std::env::var_os(var) {
                candidates.push(PathBuf::from(dir).join("Sunshine").join("sunshine.exe"));
            }
        }
    } else if cfg!(target_os = "macos") {
        candidates.push(PathBuf::from("/Applications/Sunshine.app"));
        candidates.push(PathBuf::from("/opt/homebrew/bin/sunshine"));
        candidates.push(PathBuf::from("/usr/local/bin/sunshine"));
    }
    let name = if cfg!(windows) { "sunshine.exe" } else { "sunshine" };
    candidates.extend(crate::searchpath::dirs().into_iter().map(|d| d.join(name)));
    candidates.into_iter().find(|p| p.exists())
}

/// The Virtual Display Driver's settings file, which its installer and VDD Control create. A cheap
/// file check for the tool catalog; `host_status` asks Windows for the live device instead.
pub fn virtual_display_settings() -> Option<PathBuf> {
    if !cfg!(windows) {
        return None;
    }
    let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    let path = PathBuf::from(format!("{drive}\\")).join("VirtualDisplayDriver").join("vdd_settings.xml");
    path.is_file().then_some(path)
}

#[cfg(windows)]
fn virtual_display_present() -> Option<bool> {
    use std::os::windows::process::CommandExt;
    let output = std::process::Command::new("pnputil")
        .args(["/enum-devices", "/class", "Display", "/connected"])
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(lists_virtual_display(&String::from_utf8_lossy(&output.stdout)))
}

#[cfg(not(windows))]
fn virtual_display_present() -> Option<bool> {
    None
}

/// Whether `pnputil` output names a known virtual-monitor driver.
#[cfg_attr(not(windows), allow(dead_code))]
fn lists_virtual_display(pnputil: &str) -> bool {
    let text = pnputil.to_ascii_lowercase();
    ["virtual display driver", "mttvdd", "parsec virtual display", "iddsampledriver", "usbmmidd"]
        .iter()
        .any(|needle| text.contains(needle))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store() -> (Store, PathBuf) {
        let dir = std::env::temp_dir().join(format!("consilium-displays-{}", new_id(&[])));
        (Store::open(&dir), dir)
    }

    #[test]
    fn hosts_are_addresses_or_plain_names_only() {
        for good in ["192.168.1.169", "::1", "fe80::1", "living-room-tv", "tv.local", "LGwebOSTV"] {
            assert!(valid_host(good), "{good}");
        }
        for bad in ["", "tv:3000", "http://tv", "tv/path", "-tv", "tv..local", "a b", "tv;rm", &"a".repeat(64)] {
            assert!(!valid_host(bad), "{bad}");
        }
    }

    #[test]
    fn displays_are_added_listed_and_removed() {
        let (store, dir) = temp_store();
        assert!(store.list().unwrap().is_empty());
        let list = store.add("Living room TV", "tv", "192.168.1.169", "moonlight").unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "Living room TV");
        let id = list[0].id.clone();
        assert!(store.add("Same TV", "tv", "192.168.1.169", "moonlight").is_err());
        assert!(store.add("", "tv", "192.168.1.2", "moonlight").is_err());
        assert!(store.add("Bad kind", "toaster", "192.168.1.2", "moonlight").is_err());
        assert!(store.add("Bad method", "monitor", "192.168.1.2", "hdmi").is_err());
        assert!(store.add("Bad host", "monitor", "192.168.1.2:80", "other").is_err());
        store.add("Desk tablet", "tablet", "tablet.local", "moonlight").unwrap();
        assert_eq!(store.get(&id).unwrap().host, "192.168.1.169");
        assert_eq!(store.remove(&id).unwrap().len(), 1);
        assert!(store.remove(&id).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn virtual_monitor_drivers_are_recognised() {
        assert!(lists_virtual_display("Device Description: Virtual Display Driver\nStatus: Started"));
        assert!(lists_virtual_display("Instance ID: ROOT\\MttVDD\\0000"));
        assert!(!lists_virtual_display("Device Description: NVIDIA GeForce GTX 1060"));
    }

    #[test]
    fn an_unanswering_display_is_reported_unreachable() {
        let display = Display {
            id: "d1".into(),
            name: "Nowhere".into(),
            kind: "monitor".into(),
            host: "192.0.2.1".into(), // TEST-NET-1, never routed
            method: "other".into(),
        };
        let result = check(&display);
        assert!(!result.reachable);
        assert!(result.open_ports.is_empty());
    }
}
