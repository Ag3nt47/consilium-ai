//! Mesh radio recovery policy, retry capping, and capability reporting.
//!
//! Tracks whether this host's Wi-Fi and Bluetooth adapters are powered, what level
//! of automatic radio recovery the platform provides, and the bounded retry budget
//! for recovery attempts so flapping hardware cannot spin in a hot loop.
//!
//! All state here is credential-free and safe to share over authenticated PeerLink
//! resource reports, startup checks, and the local Settings UI.

use serde::{Deserialize, Serialize};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const DEFAULT_MAX_ATTEMPTS: u32 = 3;
pub const DEFAULT_COOLDOWN: Duration = Duration::from_secs(30);
const MAX_DETAIL_CHARS: usize = 200;
const MAX_BOUNDED_LIMIT: u32 = 64;
const MAX_COOLDOWN_SECS: u64 = 3600;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RadioKind {
    Wifi,
    Bluetooth,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RadioPowerState {
    On,
    Off,
    Unavailable,
    Unknown,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RecoverySupport {
    /// Platform provides a verified automatic radio power-on path.
    Automatic,
    /// Platform detects or guides radio state, but enabling requires manual action.
    ManualOnly,
    /// Transport or recovery is not supported on this platform.
    Unsupported,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryOutcome {
    Idle,
    Recovered,
    AlreadyOn,
    Failed,
    Capped,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RadioCapability {
    pub kind: RadioKind,
    pub power_state: RadioPowerState,
    pub auto_recovery: RecoverySupport,
    pub enabled_in_app: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RecoverySnapshot {
    pub attempts_in_window: u32,
    pub max_attempts: u32,
    pub cooldown_secs: u64,
    pub cooldown_remaining_ms: u64,
    pub capped: bool,
    pub last_attempt_ms: Option<u64>,
    pub last_outcome: RecoveryOutcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MeshRadioCapabilities {
    pub os: String,
    pub wifi: RadioCapability,
    pub bluetooth: RadioCapability,
    pub recovery: RecoverySnapshot,
    pub updated_at: u64,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttemptGate {
    Allowed,
    NotNeeded,
    InFlight,
    Cooldown { remaining_ms: u64 },
    Capped,
}

struct CoordinatorState {
    in_flight: bool,
    attempts_in_window: u32,
    capped: bool,
    last_attempt_mono: Option<Instant>,
    last_attempt_ms: Option<u64>,
    last_outcome: RecoveryOutcome,
    last_error: Option<String>,
}

/// Thread-safe retry-budget and cooldown gate for mesh radio recovery.
pub struct RecoveryCoordinator {
    max_attempts: u32,
    cooldown: Duration,
    state: Mutex<CoordinatorState>,
}

static COORDINATOR: OnceLock<RecoveryCoordinator> = OnceLock::new();

pub fn coordinator() -> &'static RecoveryCoordinator {
    COORDINATOR.get_or_init(|| RecoveryCoordinator::new(DEFAULT_MAX_ATTEMPTS, DEFAULT_COOLDOWN))
}

impl RecoveryCoordinator {
    pub fn new(max_attempts: u32, cooldown: Duration) -> Self {
        Self {
            max_attempts: max_attempts.max(1),
            cooldown,
            state: Mutex::new(CoordinatorState {
                in_flight: false,
                attempts_in_window: 0,
                capped: false,
                last_attempt_mono: None,
                last_attempt_ms: None,
                last_outcome: RecoveryOutcome::Idle,
                last_error: None,
            }),
        }
    }

    #[allow(dead_code)]
    pub fn try_begin(
        &self,
        mono_now: Instant,
        wall_ms: u64,
        needs_recovery: bool,
    ) -> AttemptGate {
        let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if !needs_recovery {
            return AttemptGate::NotNeeded;
        }
        if state.in_flight {
            return AttemptGate::InFlight;
        }
        if state.capped || state.attempts_in_window >= self.max_attempts {
            state.capped = true;
            state.last_outcome = RecoveryOutcome::Capped;
            return AttemptGate::Capped;
        }
        if let Some(last) = state.last_attempt_mono {
            let elapsed = mono_now.saturating_duration_since(last);
            if elapsed < self.cooldown {
                let remaining = self.cooldown.saturating_sub(elapsed);
                return AttemptGate::Cooldown {
                    remaining_ms: remaining.as_millis().min(u64::MAX as u128) as u64,
                };
            }
        }
        state.in_flight = true;
        state.attempts_in_window = state.attempts_in_window.saturating_add(1);
        state.last_attempt_mono = Some(mono_now);
        state.last_attempt_ms = Some(wall_ms);
        AttemptGate::Allowed
    }

    #[allow(dead_code)]
    pub fn finish(&self, outcome: RecoveryOutcome, error: Option<&str>) {
        let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
        state.in_flight = false;
        state.last_outcome = outcome;
        state.last_error = error.map(sanitize_detail).filter(|s| !s.is_empty());
        match outcome {
            RecoveryOutcome::Recovered => {
                state.attempts_in_window = 0;
                state.capped = false;
                state.last_error = None;
            }
            RecoveryOutcome::AlreadyOn | RecoveryOutcome::Cancelled => {
                state.attempts_in_window = state.attempts_in_window.saturating_sub(1);
            }
            RecoveryOutcome::Failed if state.attempts_in_window >= self.max_attempts => {
                state.capped = true;
            }
            _ => {}
        }
    }

    /// Resets the outage retry budget after an authenticated mesh session connects.
    pub fn record_mesh_connected(&self) {
        let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
        state.attempts_in_window = 0;
        state.capped = false;
        state.last_error = None;
        if state.last_outcome == RecoveryOutcome::Capped {
            state.last_outcome = RecoveryOutcome::Idle;
        }
    }

    /// Resets the retry budget and cooldown (for example after an explicit user toggle).
    pub fn reset_budget(&self) {
        let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
        state.attempts_in_window = 0;
        state.capped = false;
        state.last_attempt_mono = None;
        state.last_error = None;
        state.last_outcome = RecoveryOutcome::Idle;
    }

    pub fn snapshot(&self, mono_now: Instant) -> RecoverySnapshot {
        let state = self.state.lock().unwrap_or_else(|p| p.into_inner());
        let cooldown_remaining_ms = state
            .last_attempt_mono
            .filter(|_| !state.capped)
            .map(|last| {
                self.cooldown
                    .saturating_sub(mono_now.saturating_duration_since(last))
                    .as_millis()
                    .min(u64::MAX as u128) as u64
            })
            .unwrap_or(0);
        RecoverySnapshot {
            attempts_in_window: state.attempts_in_window,
            max_attempts: self.max_attempts,
            cooldown_secs: self.cooldown.as_secs(),
            cooldown_remaining_ms,
            capped: state.capped,
            last_attempt_ms: state.last_attempt_ms,
            last_outcome: state.last_outcome,
            last_error: state.last_error.clone(),
        }
    }
}

/// Runs a coordinated recovery future under cooldown and retry-cap enforcement.
#[allow(dead_code)]
pub async fn run_coordinated<F, Fut>(
    coordinator: &RecoveryCoordinator,
    needs_recovery: bool,
    action: F,
) -> RecoveryOutcome
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = (RecoveryOutcome, Option<String>)>,
{
    match coordinator.try_begin(Instant::now(), crate::store::now_ms(), needs_recovery) {
        AttemptGate::Allowed => {}
        AttemptGate::NotNeeded => return RecoveryOutcome::Idle,
        AttemptGate::InFlight | AttemptGate::Cooldown { .. } => return RecoveryOutcome::Idle,
        AttemptGate::Capped => return RecoveryOutcome::Capped,
    }
    let (outcome, error) = action().await;
    coordinator.finish(outcome, error.as_deref());
    outcome
}

/// Fast, non-blocking capability snapshot from cached Wi-Fi state, in-memory Bluetooth state,
/// and the coordinator's current recovery snapshot.
pub fn cached_capabilities() -> MeshRadioCapabilities {
    build_capabilities(
        std::env::consts::OS,
        crate::wifi::cached_sample().as_ref(),
        crate::wifi::auto_recovery_supported(),
        &crate::bluetooth::status(),
        crate::bluetooth::auto_recovery_supported(),
        coordinator().snapshot(Instant::now()),
        crate::store::now_ms(),
    )
}

/// Probes Wi-Fi status (refreshing the shared Wi-Fi cache) and returns fresh capabilities.
/// Call from `spawn_blocking` or background workers, never on an async executor thread.
pub fn probe_capabilities() -> MeshRadioCapabilities {
    let wifi = crate::wifi::sample();
    build_capabilities(
        std::env::consts::OS,
        Some(&wifi),
        crate::wifi::auto_recovery_supported(),
        &crate::bluetooth::status(),
        crate::bluetooth::auto_recovery_supported(),
        coordinator().snapshot(Instant::now()),
        crate::store::now_ms(),
    )
}

pub fn build_capabilities(
    os: &str,
    wifi: Option<&crate::wifi::WifiStatus>,
    wifi_auto_supported: bool,
    bluetooth: &crate::bluetooth::Status,
    bluetooth_auto_supported: bool,
    recovery: RecoverySnapshot,
    updated_at: u64,
) -> MeshRadioCapabilities {
    MeshRadioCapabilities {
        os: os.to_string(),
        wifi: wifi_capability(os, wifi, wifi_auto_supported),
        bluetooth: bluetooth_capability(bluetooth, bluetooth_auto_supported),
        recovery,
        updated_at,
    }
}

fn wifi_capability(
    os: &str,
    wifi: Option<&crate::wifi::WifiStatus>,
    auto_supported: bool,
) -> RadioCapability {
    let auto_recovery = if auto_supported {
        RecoverySupport::Automatic
    } else if matches!(os, "macos" | "windows" | "linux") {
        RecoverySupport::ManualOnly
    } else {
        RecoverySupport::Unsupported
    };
    let (power_state, detail) = match wifi {
        Some(status) if status.connected => (
            RadioPowerState::On,
            match (auto_recovery, status.link_mbps) {
                (RecoverySupport::Automatic, Some(mbps)) => format!(
                    "Wi-Fi connected ({}%, {mbps:.0} Mbps); automatic recovery ready.",
                    status.percent
                ),
                (RecoverySupport::Automatic, None) => {
                    format!("Wi-Fi connected ({}%); automatic recovery ready.", status.percent)
                }
                (_, Some(mbps)) => format!(
                    "Wi-Fi connected ({}%, {mbps:.0} Mbps); automatic enable requires manual OS settings.",
                    status.percent
                ),
                (_, None) => format!(
                    "Wi-Fi connected ({}%); automatic enable requires manual OS settings.",
                    status.percent
                ),
            },
        ),
        Some(status) => (
            RadioPowerState::Off,
            if let Some(detail) = status.recovery_detail.as_deref().filter(|d| !d.trim().is_empty()) {
                detail.to_string()
            } else {
                match auto_recovery {
                    RecoverySupport::Automatic => {
                        "Wi-Fi disconnected or off; automatic radio recovery is available.".into()
                    }
                    RecoverySupport::ManualOnly => {
                        "Wi-Fi disconnected or off; enable Wi-Fi in system network settings.".into()
                    }
                    RecoverySupport::Unsupported => {
                        "Wi-Fi disconnected or off; radio control is unsupported on this OS.".into()
                    }
                }
            },
        ),
        None => (
            RadioPowerState::Unknown,
            match auto_recovery {
                RecoverySupport::Automatic => {
                    "Wi-Fi probe pending; automatic radio recovery is available.".into()
                }
                RecoverySupport::ManualOnly => {
                    "Wi-Fi probe pending; manual recovery only on this build.".into()
                }
                RecoverySupport::Unsupported => {
                    "Wi-Fi status and radio control are unsupported on this OS.".into()
                }
            },
        ),
    };
    RadioCapability {
        kind: RadioKind::Wifi,
        power_state,
        auto_recovery,
        enabled_in_app: true,
        detail: sanitize_detail(&detail),
    }
}

fn bluetooth_capability(
    bluetooth: &crate::bluetooth::Status,
    auto_supported: bool,
) -> RadioCapability {
    if !bluetooth.supported {
        return RadioCapability {
            kind: RadioKind::Bluetooth,
            power_state: RadioPowerState::Unavailable,
            auto_recovery: RecoverySupport::Unsupported,
            enabled_in_app: false,
            detail: sanitize_detail(&bluetooth.detail),
        };
    }
    let auto_recovery = if auto_supported {
        RecoverySupport::Automatic
    } else {
        RecoverySupport::ManualOnly
    };
    let lower = bluetooth.detail.to_ascii_lowercase();
    let power_state = if bluetooth.endpoint.is_some() {
        RadioPowerState::On
    } else if lower.contains("no bluetooth adapter") {
        RadioPowerState::Unavailable
    } else if lower.contains("turn on") || lower.contains("powered off") {
        RadioPowerState::Off
    } else {
        RadioPowerState::Unknown
    };
    RadioCapability {
        kind: RadioKind::Bluetooth,
        power_state,
        auto_recovery,
        enabled_in_app: bluetooth.enabled,
        detail: sanitize_detail(&bluetooth.detail),
    }
}

/// Validates and bounds a capability report received from a paired computer.
pub fn validate_peer_capabilities(mut caps: MeshRadioCapabilities) -> Option<MeshRadioCapabilities> {
    let valid_os = !caps.os.is_empty()
        && caps.os.len() <= 24
        && caps
            .os
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_');
    if !valid_os {
        return None;
    }
    if caps.wifi.kind != RadioKind::Wifi || caps.bluetooth.kind != RadioKind::Bluetooth {
        return None;
    }
    caps.wifi.detail = sanitize_detail(&caps.wifi.detail);
    caps.bluetooth.detail = sanitize_detail(&caps.bluetooth.detail);
    caps.recovery.max_attempts = caps.recovery.max_attempts.clamp(1, MAX_BOUNDED_LIMIT);
    caps.recovery.attempts_in_window = caps
        .recovery
        .attempts_in_window
        .min(caps.recovery.max_attempts);
    caps.recovery.cooldown_secs = caps.recovery.cooldown_secs.min(MAX_COOLDOWN_SECS);
    caps.recovery.cooldown_remaining_ms = caps
        .recovery
        .cooldown_remaining_ms
        .min(MAX_COOLDOWN_SECS * 1000);
    caps.recovery.last_error = caps
        .recovery
        .last_error
        .as_deref()
        .map(sanitize_detail)
        .filter(|s| !s.is_empty());
    Some(caps)
}

/// True when capability or recovery state changed materially (ignoring volatile clocks).
pub fn capabilities_changed(
    current: &MeshRadioCapabilities,
    previous: &MeshRadioCapabilities,
) -> bool {
    current.os != previous.os
        || current.wifi != previous.wifi
        || current.bluetooth != previous.bluetooth
        || current.recovery.attempts_in_window != previous.recovery.attempts_in_window
        || current.recovery.max_attempts != previous.recovery.max_attempts
        || current.recovery.capped != previous.recovery.capped
        || current.recovery.last_outcome != previous.recovery.last_outcome
        || current.recovery.last_error != previous.recovery.last_error
}

pub fn sanitize_detail(text: &str) -> String {
    let collapsed = text
        .split_whitespace()
        .map(|part| {
            part.chars()
                .filter(|ch| !ch.is_control())
                .collect::<String>()
        })
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let mut chars = collapsed.chars();
    let bounded: String = chars.by_ref().take(MAX_DETAIL_CHARS).collect();
    if chars.next().is_some() {
        let shortened: String = bounded.chars().take(MAX_DETAIL_CHARS - 1).collect();
        format!("{shortened}…")
    } else {
        bounded
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coordinator_enforces_cooldown_and_retry_cap_until_reset() {
        let coordinator = RecoveryCoordinator::new(2, Duration::from_secs(30));
        let t0 = Instant::now();

        assert_eq!(coordinator.try_begin(t0, 1000, false), AttemptGate::NotNeeded);
        assert_eq!(coordinator.snapshot(t0).attempts_in_window, 0);

        assert_eq!(coordinator.try_begin(t0, 1000, true), AttemptGate::Allowed);
        assert_eq!(coordinator.try_begin(t0, 1000, true), AttemptGate::InFlight);
        coordinator.finish(RecoveryOutcome::Failed, Some("Wi-Fi\npermission denied"));

        assert_eq!(
            coordinator.try_begin(t0 + Duration::from_secs(10), 11_000, true),
            AttemptGate::Cooldown { remaining_ms: 20_000 }
        );

        let t1 = t0 + Duration::from_secs(30);
        assert_eq!(coordinator.try_begin(t1, 31_000, true), AttemptGate::Allowed);
        coordinator.finish(RecoveryOutcome::Failed, Some("still off"));
        assert!(coordinator.snapshot(t1).capped);

        let t2 = t1 + Duration::from_secs(60);
        assert_eq!(coordinator.try_begin(t2, 91_000, true), AttemptGate::Capped);
        assert_eq!(coordinator.snapshot(t2).last_outcome, RecoveryOutcome::Capped);
        assert_eq!(
            coordinator.snapshot(t2).last_error.as_deref(),
            Some("still off")
        );

        coordinator.record_mesh_connected();
        let after_connect = coordinator.snapshot(t2);
        assert!(!after_connect.capped);
        assert_eq!(after_connect.attempts_in_window, 0);
        assert_eq!(after_connect.last_outcome, RecoveryOutcome::Idle);
        assert!(after_connect.last_error.is_none());

        assert_eq!(
            coordinator.try_begin(t2 + Duration::from_secs(30), 121_000, true),
            AttemptGate::Allowed
        );
        coordinator.finish(RecoveryOutcome::Recovered, None);
        let recovered = coordinator.snapshot(t2 + Duration::from_secs(30));
        assert_eq!(recovered.attempts_in_window, 0);
        assert_eq!(recovered.last_outcome, RecoveryOutcome::Recovered);
    }

    #[tokio::test]
    async fn run_coordinated_handles_success_and_cap() {
        let coordinator = RecoveryCoordinator::new(1, Duration::from_secs(0));
        let first = run_coordinated(&coordinator, true, || async {
            (RecoveryOutcome::Failed, Some("radio off".into()))
        })
        .await;
        assert_eq!(first, RecoveryOutcome::Failed);

        let second = run_coordinated(&coordinator, true, || async {
            panic!("capped coordinator must not invoke action")
        })
        .await;
        assert_eq!(second, RecoveryOutcome::Capped);

        coordinator.reset_budget();
        let third = run_coordinated(&coordinator, true, || async {
            (RecoveryOutcome::Recovered, None)
        })
        .await;
        assert_eq!(third, RecoveryOutcome::Recovered);
    }

    #[test]
    fn builds_and_validates_bounded_capability_reports() {
        let bt = crate::bluetooth::Status {
            supported: true,
            enabled: true,
            endpoint: Some("rfcomm://AABBCCDDEEFF".into()),
            detail: "Bluetooth is ready for a paired Windows computer.".into(),
        };
        let wifi = crate::wifi::WifiStatus {
            connected: true,
            percent: 88,
            rssi_dbm: Some(-56),
            link_mbps: Some(866.7),
            ethernet: None,
            recovery_detail: None,
        };
        let caps = build_capabilities(
            "macos",
            Some(&wifi),
            true,
            &bt,
            false,
            RecoveryCoordinator::new(3, DEFAULT_COOLDOWN).snapshot(Instant::now()),
            42_000,
        );
        assert_eq!(caps.wifi.power_state, RadioPowerState::On);
        assert_eq!(caps.wifi.auto_recovery, RecoverySupport::Automatic);
        assert_eq!(caps.bluetooth.power_state, RadioPowerState::On);
        assert_eq!(caps.bluetooth.auto_recovery, RecoverySupport::ManualOnly);

        let validated = validate_peer_capabilities(caps.clone()).unwrap();
        assert_eq!(validated, caps);

        let mut bad_os = caps.clone();
        bad_os.os = "bad os!".into();
        assert!(validate_peer_capabilities(bad_os).is_none());

        let mut oversized = caps;
        oversized.wifi.detail = "x".repeat(350);
        oversized.recovery.attempts_in_window = 999;
        oversized.recovery.max_attempts = 999;
        let clamped = validate_peer_capabilities(oversized).unwrap();
        assert_eq!(clamped.wifi.detail.chars().count(), MAX_DETAIL_CHARS);
        assert_eq!(clamped.recovery.max_attempts, MAX_BOUNDED_LIMIT);
        assert_eq!(clamped.recovery.attempts_in_window, MAX_BOUNDED_LIMIT);
    }

    #[test]
    fn already_on_and_cancelled_do_not_consume_failure_budget() {
        let coordinator = RecoveryCoordinator::new(2, Duration::from_secs(30));
        let t0 = Instant::now();

        assert_eq!(coordinator.try_begin(t0, 1000, true), AttemptGate::Allowed);
        coordinator.finish(RecoveryOutcome::AlreadyOn, None);
        assert_eq!(coordinator.snapshot(t0).attempts_in_window, 0);
        assert!(!coordinator.snapshot(t0).capped);
        assert_eq!(
            coordinator.try_begin(t0 + Duration::from_secs(5), 6000, true),
            AttemptGate::Cooldown { remaining_ms: 25_000 }
        );

        let t1 = t0 + Duration::from_secs(30);
        assert_eq!(coordinator.try_begin(t1, 31_000, true), AttemptGate::Allowed);
        coordinator.finish(RecoveryOutcome::Cancelled, None);
        assert_eq!(coordinator.snapshot(t1).attempts_in_window, 0);
        assert!(!coordinator.snapshot(t1).capped);
    }
}
