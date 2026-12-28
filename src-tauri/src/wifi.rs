//! Samples the Wi-Fi link for the sidebar strength bar (0-100%, red to green).
//!
//! The percentage is link quality from signal strength, the figure Windows itself shows: -50 dBm
//! or better is 100%, -100 dBm is 0%. It is a strength reading, not measured throughput; the
//! negotiated link rate is reported beside it when the OS exposes one. Each platform uses a
//! built-in, read-only tool: macOS `airport -I` (removed in macOS 14.4) with `system_profiler` as
//! the fallback, Windows `netsh wlan show interfaces`, and Linux `/proc/net/wireless` (+ `iw` for
//! the rate). Wired Ethernet is sampled independently so its status is available even when
//! Wi-Fi is off or its platform probe fails.
//!
//! Probing is bounded three ways: every spawned tool is killed after [`PROBE_TIMEOUT`], only one
//! probe of each kind runs at a time, and results are cached by
//! cost: a few seconds for cheap probes, a minute for `system_profiler`, which takes seconds.

use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use std::time::{Duration, Instant};

mod ethernet;
#[cfg(windows)]
mod windows_radio;
#[cfg(any(target_os = "linux", test))]
mod linux_radio;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub(crate) struct BackupWifiProfile {
    pub interface_id: String,
    pub name: String,
}

#[derive(Serialize)]
pub(crate) struct BackupWifiOption {
    pub profile: BackupWifiProfile,
    pub adapter: String,
}

pub(crate) fn backup_wifi_profiles() -> Result<Vec<BackupWifiOption>, String> {
    #[cfg(windows)]
    return windows_radio::profiles();
    #[cfg(not(windows))]
    Err("The saved Wi-Fi profile picker is available on Windows.".into())
}

#[cfg(windows)]
pub(crate) fn wired_connected() -> Option<bool> {
    ethernet::probe().map(|status| status.connected)
}

#[cfg(windows)]
pub(crate) fn join_backup_wifi(
    profile: &BackupWifiProfile,
    authorized: &tokio_util::sync::CancellationToken,
) -> Result<bool, String> {
    let outcome = windows_radio::join(profile, authorized);
    if !authorized.is_cancelled() {
        *RECOVERY_DETAIL.lock().unwrap_or_else(|p| p.into_inner()) = outcome.as_ref().err().cloned();
        if matches!(outcome, Ok(true)) {
            *WIFI_CACHE.lock().unwrap_or_else(|p| p.into_inner()) = None;
        }
    }
    outcome
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
pub struct EthernetStatus {
    /// An active wired link.
    pub connected: bool,
    /// Negotiated speed in Mbps, when available.
    pub link_mbps: Option<f64>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct WifiStatus {
    /// False when Wi-Fi is off, not joined, or the platform tool is unavailable.
    pub connected: bool,
    /// Link quality from signal strength, 0 (unusable) to 100 (strong).
    pub percent: u8,
    pub rssi_dbm: Option<i32>,
    /// Negotiated link rate in Mbps, when the OS reports it.
    pub link_mbps: Option<f64>,
    /// None when the Ethernet probe cannot determine the link state.
    pub ethernet: Option<EthernetStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recovery_detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ethernet_recovery_detail: Option<String>,
}

impl WifiStatus {
    fn off() -> Self {
        Self { connected: false, percent: 0, rssi_dbm: None, link_mbps: None, ethernet: None, recovery_detail: None, ethernet_recovery_detail: None }
    }
    fn from_dbm(dbm: i32, link_mbps: Option<f64>) -> Self {
        Self { connected: true, percent: quality_from_dbm(dbm), rssi_dbm: Some(dbm), link_mbps, ethernet: None, recovery_detail: None, ethernet_recovery_detail: None }
    }
}

/// Windows' mapping: quality = 2 × (dBm + 100), clamped to 0-100.
pub fn quality_from_dbm(dbm: i32) -> u8 {
    (2 * (dbm + 100)).clamp(0, 100) as u8
}

/// How costly the probe that produced a reading was; decides how long it is reused.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Cost {
    /// `airport`, `netsh`, `/proc` + `iw`: tens of milliseconds.
    Cheap,
    /// macOS `system_profiler`: several seconds of CPU, so at most once a minute.
    /// Only built on macOS and unsupported platforms (and in tests).
    #[cfg_attr(any(windows, target_os = "linux"), allow(dead_code))]
    Heavy,
}

fn cache_for(cost: Cost) -> Duration {
    match cost {
        Cost::Cheap => Duration::from_secs(4),
        Cost::Heavy => Duration::from_secs(60),
    }
}

/// Hard ceiling for any spawned tool; a hung one is killed and reaped.
const PROBE_TIMEOUT: Duration = Duration::from_secs(8);

type Cached<T> = Option<(Instant, Duration, T)>;

static WIFI_CACHE: Mutex<Cached<WifiStatus>> = Mutex::new(None);
static WIFI_PROBING: Mutex<()> = Mutex::new(());
static RECOVERY_DETAIL: Mutex<Option<String>> = Mutex::new(None);
static ETHERNET_RECOVERY_DETAIL: Mutex<Option<String>> = Mutex::new(None);
static ETHERNET_CACHE: Mutex<Cached<Option<EthernetStatus>>> = Mutex::new(None);
static ETHERNET_PROBING: Mutex<()> = Mutex::new(());

fn fresh<T: Clone>(cache: &Mutex<Cached<T>>) -> Option<T> {
    let guard = cache.lock().unwrap_or_else(|p| p.into_inner());
    let (at, ttl, status) = guard.as_ref()?;
    (at.elapsed() < *ttl).then(|| status.clone())
}

pub fn sample() -> WifiStatus {
    let mut status = sample_with(&WIFI_CACHE, &WIFI_PROBING, || {
        let (status, cost) = probe();
        (status.unwrap_or_else(WifiStatus::off), cost)
    });
    status.ethernet = sample_with(&ETHERNET_CACHE, &ETHERNET_PROBING, || {
        (ethernet::probe(), Cost::Cheap)
    });
    if !status.connected {
        status.recovery_detail = RECOVERY_DETAIL.lock().unwrap_or_else(|p| p.into_inner()).clone();
    }
    status.ethernet_recovery_detail = ETHERNET_RECOVERY_DETAIL.lock().unwrap_or_else(|p| p.into_inner()).clone();
    status
}

/// Recovery is enabled only by the PeerLink supervisor for a disconnected saved peer. The
/// platform adapter may enable a verified software-disabled Wi-Fi radio, never hardware blocks,
/// and only verified readback may invalidate the cached status.
pub(crate) fn recover_radio_power(
    authorized: tokio_util::sync::CancellationToken,
) -> Result<bool, String> {
    #[cfg(target_os = "macos")]
    let outcome = recover_macos_radio_power(&authorized);
    #[cfg(windows)]
    let outcome = windows_radio::recover(&authorized);
    #[cfg(target_os = "linux")]
    let outcome = linux_radio::recover(&authorized);
    #[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
    let outcome = Ok(false);
    if !authorized.is_cancelled() {
        *RECOVERY_DETAIL.lock().unwrap_or_else(|p| p.into_inner()) =
            outcome.as_ref().err().cloned();
        if matches!(outcome, Ok(true)) {
            *WIFI_CACHE.lock().unwrap_or_else(|p| p.into_inner()) = None;
        }
    }
    outcome
}

/// Enable one administratively disabled physical Ethernet service while a saved peer is offline.
/// Platform adapters never request elevation themselves: Windows returns access denied and macOS
/// reports the one-time administrator setup requirement unless Consilium is already authorized.
/// A successful setter is always followed by an OS readback before the route dialler is woken.
pub(crate) fn recover_ethernet_power(
    authorized: tokio_util::sync::CancellationToken,
) -> Result<bool, String> {
    let outcome = ethernet::recover(&authorized);
    if !authorized.is_cancelled() {
        *ETHERNET_RECOVERY_DETAIL.lock().unwrap_or_else(|p| p.into_inner()) = outcome.as_ref().err().cloned();
        if matches!(outcome, Ok(true)) {
            *ETHERNET_CACHE.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
        }
    }
    outcome
}

/// Private worker entry: perform only the native enable-and-readback operation, never invoke the
/// scheduled helper recursively and never read a caller-controlled command or adapter name.
#[cfg(windows)]
pub(crate) fn recover_ethernet_privileged(
    authorized: tokio_util::sync::CancellationToken,
) -> Result<bool, String> {
    ethernet::recover_privileged(&authorized)
}

/// Turns on the default macOS Wi-Fi interface through Apple's public CoreWLAN
/// API. The caller decides whether mesh recovery is warranted; this function
/// never turns a radio off, never changes the joined network, and verifies the
/// resulting power state before reporting success.
const RADIO_VERIFY_ATTEMPTS: usize = 8;

#[allow(dead_code)]
fn recover_radio_with(
    authorized: &tokio_util::sync::CancellationToken,
    mut power_on: impl FnMut() -> Result<bool, String>,
    mut enable: impl FnMut() -> Result<(), String>,
    mut wait: impl FnMut(),
) -> Result<bool, String> {
    if authorized.is_cancelled() {
        return Err("Automatic Wi-Fi recovery is no longer enabled".into());
    }
    if power_on()? {
        return Ok(false);
    }
    if authorized.is_cancelled() {
        return Err("Automatic Wi-Fi recovery was cancelled before changing the radio".into());
    }
    enable()?;
    for _ in 0..RADIO_VERIFY_ATTEMPTS {
        wait();
        if authorized.is_cancelled() {
            return Err("Automatic Wi-Fi recovery was cancelled while verifying the radio".into());
        }
        if power_on()? {
            return Ok(true);
        }
    }
    Err("Automatic Wi-Fi recovery did not verify that Wi-Fi turned on; use System Settings".into())
}

#[cfg(target_os = "macos")]
fn recover_macos_radio_power(
    authorized: &tokio_util::sync::CancellationToken,
) -> Result<bool, String> {
    const VERIFY_PAUSE: Duration = Duration::from_millis(250);

    if authorized.is_cancelled() {
        return Err("Automatic Wi-Fi recovery is no longer enabled".into());
    }
    // SAFETY: CoreWLAN returns retained Objective-C objects. This worker keeps
    // both objects on one thread and uses only documented query/setter calls.
    let client = unsafe { objc2_core_wlan::CWWiFiClient::sharedWiFiClient() };
    let interface = unsafe { client.interface() }
        .ok_or("Automatic Wi-Fi recovery could not identify the Mac Wi-Fi interface")?;
    recover_radio_with(
        authorized,
        // SAFETY: Read-only CoreWLAN state query on the same interface object.
        || Ok(unsafe { interface.powerOn() }),
        || {
            // SAFETY: `true` is enable-only. CoreWLAN owns the NSError out-parameter
            // represented by the binding's Result and retains it on failure.
            unsafe { interface.setPower_error(true) }.map_err(|error| {
                format!(
                    "Automatic Wi-Fi recovery failed: {error:?}; turn on Wi-Fi in System Settings"
                )
            })
        },
        || std::thread::sleep(VERIFY_PAUSE),
    )
}

/// Cache lookup plus single-flight probing; split out so tests can count probe calls.
fn sample_with<T: Clone>(
    cache: &Mutex<Cached<T>>,
    probing: &Mutex<()>,
    probe: impl FnOnce() -> (T, Cost),
) -> T {
    if let Some(status) = fresh(cache) {
        return status;
    }
    let _one_at_a_time = probing.lock().unwrap_or_else(|p| p.into_inner());
    // Another caller may have finished a probe while this one waited.
    if let Some(status) = fresh(cache) {
        return status;
    }
    let (status, cost) = probe();
    *cache.lock().unwrap_or_else(|p| p.into_inner()) =
        Some((Instant::now(), cache_for(cost), status.clone()));
    status
}

#[allow(dead_code)]
fn run(program: &str, args: &[&str]) -> Option<String> {
    run_with_timeout(program, args, PROBE_TIMEOUT)
}

/// Runs a tool with stdout captured, ending it with all it started if it outlives `timeout`.
#[allow(dead_code)]
fn run_with_timeout(program: &str, args: &[&str], timeout: Duration) -> Option<String> {
    run_tool(program, args, timeout, None)
}

fn run_tool(
    program: &str, args: &[&str], timeout: Duration,
    authorized: Option<&tokio_util::sync::CancellationToken>,
) -> Option<String> {
    let mut cmd = std::process::Command::new(program);
    cmd.args(args);
    // nmcli state labels must be stable across desktop locales.
    if program == "nmcli" { cmd.env("LC_ALL", "C"); }
    if authorized.is_some_and(|token| token.is_cancelled()) { return None; }
    let limits = crate::one_shot::Limits { time: timeout, keep: crate::one_shot::ANSWER, stop: authorized };
    let out = crate::one_shot::run_blocking(cmd, limits).ok()?;
    out.success().then(|| out.stdout.text())
}

#[cfg(target_os = "macos")]
fn probe() -> (Option<WifiStatus>, Cost) {
    const AIRPORT: &str =
        "/System/Library/PrivateFrameworks/Apple80211.framework/Versions/Current/Resources/airport";
    if std::path::Path::new(AIRPORT).exists() {
        if let Some(status) = run(AIRPORT, &["-I"]).and_then(|t| parse_airport(&t)) {
            return (Some(status), Cost::Cheap);
        }
    }
    let status = run("/usr/sbin/system_profiler", &["SPAirPortDataType", "-json", "-detailLevel", "basic"])
        .and_then(|t| parse_system_profiler(&t));
    (status, Cost::Heavy)
}

#[cfg(windows)]
fn probe() -> (Option<WifiStatus>, Cost) {
    (run("netsh", &["wlan", "show", "interfaces"]).and_then(|t| parse_netsh(&t)), Cost::Cheap)
}

#[cfg(target_os = "linux")]
fn probe() -> (Option<WifiStatus>, Cost) {
    let status = (|| {
        let text = std::fs::read_to_string("/proc/net/wireless").ok()?;
        let (iface, dbm) = parse_proc_wireless(&text)?;
        let rate = run("iw", &["dev", &iface, "link"]).and_then(|t| parse_iw_rate(&t));
        Some(WifiStatus::from_dbm(dbm, rate))
    })();
    (status, Cost::Cheap)
}

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
fn probe() -> (Option<WifiStatus>, Cost) {
    (None, Cost::Heavy)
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
    Some(WifiStatus { connected: true, percent, rssi_dbm: Some(dbm), link_mbps: rate, ethernet: None, recovery_detail: None, ethernet_recovery_detail: None })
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
    fn radio_recovery_does_not_write_when_wifi_is_already_on() {
        let authorized = tokio_util::sync::CancellationToken::new();
        let enable_calls = std::cell::Cell::new(0);
        let outcome = recover_radio_with(
            &authorized,
            || Ok(true),
            || {
                enable_calls.set(enable_calls.get() + 1);
                Ok(())
            },
            || {},
        );

        assert_eq!(outcome, Ok(false));
        assert_eq!(enable_calls.get(), 0);
    }

    #[test]
    fn radio_recovery_enables_and_verifies_a_mocked_wifi_state_change() {
        let authorized = tokio_util::sync::CancellationToken::new();
        let powered = std::cell::Cell::new(false);
        let enable_calls = std::cell::Cell::new(0);
        let read_calls = std::cell::Cell::new(0);
        let outcome = recover_radio_with(
            &authorized,
            || {
                read_calls.set(read_calls.get() + 1);
                Ok(powered.get())
            },
            || {
                enable_calls.set(enable_calls.get() + 1);
                powered.set(true);
                Ok(())
            },
            || {},
        );

        assert_eq!(outcome, Ok(true));
        assert_eq!(enable_calls.get(), 1);
        assert_eq!(read_calls.get(), 2);
    }

    #[test]
    fn radio_recovery_bounds_mocked_state_verification() {
        let authorized = tokio_util::sync::CancellationToken::new();
        let read_calls = std::cell::Cell::new(0);
        let wait_calls = std::cell::Cell::new(0);
        let outcome = recover_radio_with(
            &authorized,
            || {
                read_calls.set(read_calls.get() + 1);
                Ok(false)
            },
            || Ok(()),
            || wait_calls.set(wait_calls.get() + 1),
        );

        assert!(outcome.unwrap_err().contains("did not verify"));
        assert_eq!(wait_calls.get(), RADIO_VERIFY_ATTEMPTS);
        assert_eq!(read_calls.get(), RADIO_VERIFY_ATTEMPTS + 1);
    }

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

    #[test]
    fn heavy_probes_are_cached_far_longer_than_cheap_ones() {
        assert!(cache_for(Cost::Heavy) >= Duration::from_secs(30));
        assert!(cache_for(Cost::Cheap) <= Duration::from_secs(5));
    }

    #[test]
    fn cached_reading_is_reused_without_probing_again() {
        let cache = Mutex::new(None);
        let probing = Mutex::new(());
        let calls = std::sync::atomic::AtomicUsize::new(0);
        let probe = || {
            calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            (WifiStatus::from_dbm(-60, None), Cost::Heavy)
        };
        let first = sample_with(&cache, &probing, probe);
        let second = sample_with(&cache, &probing, probe);
        assert_eq!(first, second);
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        // An expired entry is probed again.
        cache.lock().unwrap().as_mut().unwrap().1 = Duration::ZERO;
        sample_with(&cache, &probing, probe);
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 2);
    }

    #[test]
    fn ethernet_serialization_distinguishes_unavailable_and_disconnected() {
        let mut status = WifiStatus::off();
        let wifi_only = serde_json::to_value(&status).unwrap();
        assert_eq!(wifi_only["ethernet"], serde_json::Value::Null);
        status.ethernet = Some(EthernetStatus { connected: false, link_mbps: None });
        status.ethernet_recovery_detail = Some("one-time permission required".into());
        let disconnected = serde_json::to_value(&status).unwrap();
        assert_eq!(
            disconnected["ethernet"],
            serde_json::json!({ "connected": false, "link_mbps": null })
        );
        assert_eq!(disconnected["connected"], wifi_only["connected"]);
        assert_eq!(disconnected["percent"], wifi_only["percent"]);
        assert_eq!(disconnected["ethernet_recovery_detail"], "one-time permission required");
    }

    #[cfg(unix)]
    #[test]
    fn hung_tool_is_killed_at_the_timeout() {
        let started = Instant::now();
        assert_eq!(run_with_timeout("/bin/sleep", &["30"], Duration::from_millis(300)), None);
        assert!(started.elapsed() < Duration::from_secs(5), "took {:?}", started.elapsed());
        assert_eq!(run_with_timeout("/bin/echo", &["hi"], Duration::from_secs(5)).as_deref(), Some("hi\n"));
    }
}
