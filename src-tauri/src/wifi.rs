//! Samples the Wi-Fi link for the sidebar strength bar (0-100%, red to green).
//!
//! The percentage is link quality from signal strength, the figure Windows itself shows: -50 dBm
//! or better is 100%, -100 dBm is 0%. Signal strength sets the speed the radio can negotiate, so
//! it is the most portable "share of full speed" measure; the negotiated link rate is reported
//! beside it when the OS exposes one. Each platform uses a built-in, read-only tool:
//! macOS `airport -I` (removed in macOS 14.4) with `system_profiler` as the fallback, Windows
//! `netsh wlan show interfaces`, and Linux `/proc/net/wireless` (+ `iw` for the rate).
//! Results are cached for a few seconds because `system_profiler` is slow.

use serde::Serialize;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct WifiStatus {
    /// False when Wi-Fi is off, not joined, or the platform tool is unavailable.
    pub connected: bool,
    /// Link quality from 0 (unusable) to 100 (full speed available).
    pub percent: u8,
    pub rssi_dbm: Option<i32>,
    /// Negotiated link rate in Mbps, when the OS reports it.
    pub link_mbps: Option<f64>,
}

impl WifiStatus {
    fn off() -> Self {
        Self { connected: false, percent: 0, rssi_dbm: None, link_mbps: None }
    }
    fn from_dbm(dbm: i32, link_mbps: Option<f64>) -> Self {
        Self { connected: true, percent: quality_from_dbm(dbm), rssi_dbm: Some(dbm), link_mbps }
    }
}

/// Windows' mapping: quality = 2 × (dBm + 100), clamped to 0-100.
pub fn quality_from_dbm(dbm: i32) -> u8 {
    (2 * (dbm + 100)).clamp(0, 100) as u8
}

const CACHE_FOR: Duration = Duration::from_secs(4);

pub fn sample() -> WifiStatus {
    static CACHE: Mutex<Option<(Instant, WifiStatus)>> = Mutex::new(None);
    if let Some((at, status)) = CACHE.lock().unwrap_or_else(|p| p.into_inner()).as_ref() {
        if at.elapsed() < CACHE_FOR {
            return status.clone();
        }
    }
    let status = probe().unwrap_or_else(WifiStatus::off);
    *CACHE.lock().unwrap_or_else(|p| p.into_inner()) = Some((Instant::now(), status.clone()));
    status
}

#[allow(dead_code)]
fn run(program: &str, args: &[&str]) -> Option<String> {
    let mut cmd = std::process::Command::new(program);
    cmd.args(args).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let out = cmd.output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(target_os = "macos")]
fn probe() -> Option<WifiStatus> {
    const AIRPORT: &str =
        "/System/Library/PrivateFrameworks/Apple80211.framework/Versions/Current/Resources/airport";
    if std::path::Path::new(AIRPORT).exists() {
        if let Some(status) = run(AIRPORT, &["-I"]).and_then(|t| parse_airport(&t)) {
            return Some(status);
        }
    }
    run("/usr/sbin/system_profiler", &["SPAirPortDataType", "-json", "-detailLevel", "basic"])
        .and_then(|t| parse_system_profiler(&t))
}

#[cfg(windows)]
fn probe() -> Option<WifiStatus> {
    run("netsh", &["wlan", "show", "interfaces"]).and_then(|t| parse_netsh(&t))
}

#[cfg(target_os = "linux")]
fn probe() -> Option<WifiStatus> {
    let text = std::fs::read_to_string("/proc/net/wireless").ok()?;
    let (iface, dbm) = parse_proc_wireless(&text)?;
    let rate = run("iw", &["dev", &iface, "link"]).and_then(|t| parse_iw_rate(&t));
    Some(WifiStatus::from_dbm(dbm, rate))
}

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
fn probe() -> Option<WifiStatus> {
    None
}

fn field<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines().find_map(|line| {
        let (k, v) = line.split_once(':')?;
        (k.trim() == key).then(|| v.trim())
    })
}

/// `airport -I`: `agrCtlRSSI: -54`, `lastTxRate: 400`. RSSI 0 means not associated.
#[allow(dead_code)]
fn parse_airport(text: &str) -> Option<WifiStatus> {
    if field(text, "AirPort").is_some_and(|v| v.eq_ignore_ascii_case("off")) {
        return Some(WifiStatus::off());
    }
    let dbm: i32 = field(text, "agrCtlRSSI")?.parse().ok()?;
    if dbm >= 0 {
        return Some(WifiStatus::off());
    }
    let rate = field(text, "lastTxRate").and_then(|v| v.parse::<f64>().ok()).filter(|r| *r > 0.0);
    Some(WifiStatus::from_dbm(dbm, rate))
}

/// `system_profiler SPAirPortDataType -json`: the joined interface's
/// `spairport_signal_noise: "-52 dBm / -95 dBm"` and `spairport_network_rate`.
#[allow(dead_code)]
fn parse_system_profiler(text: &str) -> Option<WifiStatus> {
    let root: serde_json::Value = serde_json::from_str(text).ok()?;
    let interfaces = root["SPAirPortDataType"].as_array()?.iter()
        .filter_map(|d| d["spairport_airport_interfaces"].as_array())
        .flatten();
    for iface in interfaces {
        let net = &iface["spairport_current_network_information"];
        let Some(signal) = net["spairport_signal_noise"].as_str() else { continue };
        let Some(dbm) = signal.split_whitespace().next().and_then(|v| v.parse::<i32>().ok()) else { continue };
        let rate = net["spairport_network_rate"].as_f64().filter(|r| *r > 0.0);
        return Some(WifiStatus::from_dbm(dbm, rate));
    }
    Some(WifiStatus::off())
}

/// `netsh wlan show interfaces`: `Signal : 87%`, `Receive rate (Mbps) : 866.7`. The signal line
/// is missing when the adapter is disconnected. Labels are matched loosely because netsh output
/// is localised; the percentage itself is already Windows' quality figure.
#[allow(dead_code)]
fn parse_netsh(text: &str) -> Option<WifiStatus> {
    let mut percent = None;
    let mut rate = None;
    for line in text.lines() {
        let Some((k, v)) = line.split_once(" : ").or_else(|| line.split_once(": ")) else { continue };
        let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
        if percent.is_none() && k.starts_with("signal") {
            percent = v.trim_end_matches('%').trim().parse::<u8>().ok();
        } else if rate.is_none() && k.contains("mbps") && (k.starts_with("receive") || k.starts_with("transmit")) {
            rate = v.replace(',', ".").parse::<f64>().ok().filter(|r| *r > 0.0);
        }
    }
    let Some(percent) = percent else { return Some(WifiStatus::off()) };
    let percent = percent.min(100);
    // Inverse of the quality mapping, so the tooltip can still show an approximate dBm.
    let dbm = i32::from(percent) / 2 - 100;
    Some(WifiStatus { connected: true, percent, rssi_dbm: Some(dbm), link_mbps: rate })
}

/// `/proc/net/wireless`: `wlan0: 0000   54.  -56.  -256 ...` (level in dBm on modern drivers).
#[allow(dead_code)]
fn parse_proc_wireless(text: &str) -> Option<(String, i32)> {
    text.lines().skip(2).find_map(|line| {
        let (iface, rest) = line.split_once(':')?;
        let mut cols = rest.split_whitespace();
        let _status = cols.next()?;
        let _link = cols.next()?;
        let level: f64 = cols.next()?.trim_end_matches('.').parse().ok()?;
        let level = level as i32;
        // Some old drivers report 0-255 unsigned; convert to signed dBm.
        let dbm = if level > 0 { level - 256 } else { level };
        (dbm < 0).then(|| (iface.trim().to_string(), dbm))
    })
}

/// `iw dev wlan0 link`: `tx bitrate: 433.3 MBit/s ...`.
#[allow(dead_code)]
fn parse_iw_rate(text: &str) -> Option<f64> {
    field(text, "tx bitrate")?.split_whitespace().next()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quality_follows_the_windows_mapping() {
        assert_eq!(quality_from_dbm(-40), 100);
        assert_eq!(quality_from_dbm(-50), 100);
        assert_eq!(quality_from_dbm(-54), 92);
        assert_eq!(quality_from_dbm(-75), 50);
        assert_eq!(quality_from_dbm(-90), 20);
        assert_eq!(quality_from_dbm(-110), 0);
    }

    #[test]
    fn parses_airport_output() {
        let text = "     agrCtlRSSI: -54\n    agrCtlNoise: -96\n     lastTxRate: 400\n        maxRate: 300\n           SSID: Home\n";
        assert_eq!(parse_airport(text), Some(WifiStatus::from_dbm(-54, Some(400.0))));
        assert_eq!(parse_airport("AirPort: Off\n"), Some(WifiStatus::off()));
        assert_eq!(parse_airport("     agrCtlRSSI: 0\n     lastTxRate: 0\n"), Some(WifiStatus::off()));
    }

    #[test]
    fn parses_system_profiler_json() {
        let text = r#"{"SPAirPortDataType":[{"spairport_airport_interfaces":[
            {"_name":"en0","spairport_current_network_information":{"spairport_network_rate":400,"spairport_signal_noise":"-52 dBm / -95 dBm"}},
            {"_name":"awdl0","spairport_current_network_information":{}}]}]}"#;
        assert_eq!(parse_system_profiler(text), Some(WifiStatus::from_dbm(-52, Some(400.0))));
        let off = r#"{"SPAirPortDataType":[{"spairport_airport_interfaces":[{"_name":"en0","spairport_status_information":"spairport_status_off"}]}]}"#;
        assert_eq!(parse_system_profiler(off), Some(WifiStatus::off()));
    }

    #[test]
    fn parses_netsh_output() {
        let text = "    Name                   : Wi-Fi\r\n    State                  : connected\r\n    Receive rate (Mbps)    : 866.7\r\n    Transmit rate (Mbps)   : 650\r\n    Signal                 : 87%\r\n";
        let s = parse_netsh(text).unwrap();
        assert!(s.connected);
        assert_eq!(s.percent, 87);
        assert_eq!(s.link_mbps, Some(866.7));
        let off = "    Name                   : Wi-Fi\r\n    State                  : disconnected\r\n";
        assert_eq!(parse_netsh(off), Some(WifiStatus::off()));
    }

    #[test]
    fn parses_linux_sources() {
        let text = "Inter-| sta-|   Quality        |   Discarded packets\n face | tus | link level noise |  nwid  crypt\n wlan0: 0000   54.  -56.  -256        0      0\n";
        assert_eq!(parse_proc_wireless(text), Some(("wlan0".into(), -56)));
        assert_eq!(parse_iw_rate("Connected to aa\n\ttx bitrate: 433.3 MBit/s VHT-MCS 9\n"), Some(433.3));
    }
}
