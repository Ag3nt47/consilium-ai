//! The startup check: each time Consilium starts, it checks every connection it depends on
//! (Signal, linked computers, each council AI, the internet and GitHub's checks). It posts the
//! result in the newest conversation and sends it to the Consilium Signal group.
//! It waits for Signal and linked computers to come up first, so something that is merely still
//! starting isn't reported as broken.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::bridge::{self, BridgeConfig};
use crate::engine::Engine;
use crate::link::{SignalRelayReadiness, SignalRelayStatus};
use crate::store::now_ms;

/// Every startup report starts with this; Signal mirroring skips notes that start with it,
/// because the report is sent to the phone directly.
pub const HEADER: &str = "Startup check";

/// How long to wait for Signal and linked computers to connect before reporting.
const SETTLE: Duration = Duration::from_secs(60);
/// The shortest wait, so the first connection attempts have finished.
const MIN_WAIT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_secs(2);
/// A linked computer that was connected this recently when SETTLE ran out may only be restarting
/// (often for the same update), so the report waits a little longer for it.
const RECENT_MS: u64 = 30_000;
/// The longest extra wait, counted from the end of SETTLE. One fixed cap, never extended.
const EXTRA: Duration = Duration::from_secs(90);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Ok,
    /// Works, but needs attention soon (out of usage, checks still running).
    Warn,
    Bad,
    /// For information only: not set up, or nothing to do.
    Info,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub mark: Mark,
    pub text: String,
}

fn line(mark: Mark, text: impl Into<String>) -> Line {
    Line { mark, text: text.into() }
}

/// The report text for the chat and the phone.
pub fn render(device: &str, version: &str, lines: &[Line]) -> String {
    let problems = lines.iter().filter(|l| l.mark == Mark::Bad).count();
    let warnings = lines.iter().filter(|l| l.mark == Mark::Warn).count();
    let summary = match (problems, warnings) {
        (0, 0) => "everything is working.".to_string(),
        (0, w) => format!("everything is connected; {w} item(s) need attention."),
        (p, _) => format!("{p} problem(s) found."),
    };
    let mut out = format!("{HEADER} on {device} (Consilium {version}): {summary}");
    for l in lines {
        let sym = match l.mark {
            Mark::Ok => "✓",
            Mark::Warn => "!",
            Mark::Bad => "✗",
            Mark::Info => "·",
        };
        out.push_str(&format!("\n{sym} {}", l.text));
    }
    out
}

/// What is known about Signal on this computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignalState {
    NotSetUp,
    /// Number saved, but the setup code hasn't been returned from the Consilium group.
    Unverified,
    Off,
    Connected,
    NotConnected,
}

fn signal_state() -> SignalState {
    let Ok(cfg) = BridgeConfig::load(&bridge::config_path(None)) else { return SignalState::NotSetUp };
    if !bridge::valid_account(&cfg.account) {
        return SignalState::NotSetUp;
    }
    if cfg.allowed_acis.is_empty() {
        return SignalState::Unverified;
    }
    if !cfg.enabled {
        return SignalState::Off;
    }
    if crate::link::signal_on() { SignalState::Connected } else { SignalState::NotConnected }
}

pub fn signal_line(s: SignalState) -> Line {
    match s {
        SignalState::NotSetUp => line(Mark::Info, "Signal: not set up (Settings → Signal)."),
        SignalState::Unverified => line(
            Mark::Warn,
            "Signal: number saved but not verified. Open Settings → Signal, then send the code in the Consilium group.",
        ),
        SignalState::Off => line(Mark::Info, "Signal: switched off in Settings."),
        SignalState::Connected => line(Mark::Ok, "Signal: connected to signal-cli on this computer; its receive session is active."),
        SignalState::NotConnected => line(
            Mark::Bad,
            "Signal: set up but not connected to signal-cli. Phone messages won't arrive until it reconnects; Settings → Signal shows why.",
        ),
    }
}

fn signal_line_with_relay(local: SignalState, relay: SignalRelayReadiness<'_>) -> Line {
    if local == SignalState::Connected {
        return signal_line(local);
    }
    match relay {
        SignalRelayReadiness::Available(name) => line(
            Mark::Ok,
            format!("Signal: via {name} over encrypted PeerSync; that paired computer reports its Signal connection active."),
        ),
        SignalRelayReadiness::Multiple => line(
            Mark::Warn,
            "Signal: multiple paired computers report active Signal connections; a single relay cannot be identified.",
        ),
        SignalRelayReadiness::Unavailable => signal_line(local),
    }
}

/// The startup report's Signal line. Beyond `signal_line_with_relay`, it reports what a paired
/// computer said instead of blaming this computer's signal-cli: a fresh "Signal down" report from it,
/// or, after waiting for a computer that had just dropped, no fresh report at all.
fn startup_signal_line(local: SignalState, relay: SignalRelayReadiness<'_>, down: &[String], waited: bool) -> Line {
    if local != SignalState::NotConnected || relay != SignalRelayReadiness::Unavailable {
        return signal_line_with_relay(local, relay);
    }
    if !down.is_empty() {
        return line(
            Mark::Bad,
            format!("Signal: {} reports Signal unavailable there, so phone messages can't be relayed through it.", down.join(", ")),
        );
    }
    if waited {
        return line(
            Mark::Warn,
            "Signal: relay status unverified; the paired computer sent no fresh Signal report before this check.",
        );
    }
    signal_line(local)
}

/// One snapshot of the relayed Signal reports: the healthy relay status and the computers
/// (node ID, name) that freshly report Signal down.
fn signal_reports() -> (Option<SignalRelayStatus>, Vec<(String, String)>) {
    crate::link_handle().map_or((None, vec![]), |l| {
        let (relay, down) = l.signal_report_snapshot();
        (Some(relay), down)
    })
}

fn signal_settled(local: SignalState, relay: SignalRelayReadiness<'_>) -> bool {
    local != SignalState::NotConnected || relay != SignalRelayReadiness::Unavailable
}

fn relay_readiness(status: Option<&SignalRelayStatus>) -> SignalRelayReadiness<'_> {
    status.map_or(SignalRelayReadiness::Unavailable, SignalRelayStatus::readiness)
}

fn current_signal_line(waited: bool) -> Line {
    let local = signal_state();
    if local == SignalState::Connected {
        return signal_line(local);
    }
    let (relay, down) = signal_reports();
    let names: Vec<String> = down.into_iter().map(|(_, name)| name).collect();
    startup_signal_line(local, relay_readiness(relay.as_ref()), &names, waited)
}

fn ago(ms: u64) -> String {
    let s = ms / 1000;
    if s < 90 {
        format!("{s} s ago")
    } else if s < 5400 {
        format!("{} min ago", s / 60)
    } else {
        format!("{} h ago", s / 3600)
    }
}

pub fn link_lines(st: &crate::link::LinkStatus, now: u64) -> Vec<Line> {
    if st.peers.is_empty() {
        return vec![line(Mark::Info, "Linked computers: none paired.")];
    }
    if !st.enabled {
        return vec![line(
            Mark::Warn,
            format!("Linked computers: {} paired, but the link is switched off in Settings.", st.peers.len()),
        )];
    }
    let names: Vec<(String, String)> = st.peers.iter().map(|p| (p.node_id.clone(), p.name.clone())).collect();
    st.peers
        .iter()
        .map(|p| {
            let name = crate::link::nickname(&p.node_id, &names);
            let routes = p.addrs.len();
            let routes = if routes == 1 { "1 route known".to_string() } else { format!("{routes} routes known") };
            if p.connected {
                let via = p.route.as_deref().map(|r| format!(" via {r}")).unwrap_or_default();
                let rtt = p.rtt_ms.map(|r| format!(" ({r} ms)")).unwrap_or_default();
                let queued = if p.queued > 0 { format!("; {} message(s) still waiting to send", p.queued) } else { String::new() };
                let mark = if p.queued > 0 { Mark::Warn } else { Mark::Ok };
                line(mark, format!("{name}: connected{via}{rtt}, {routes}{queued}."))
            } else {
                let seen = p.last_seen_ms.map(|t| format!(" (last seen {})", ago(now.saturating_sub(t)))).unwrap_or_default();
                let queued = if p.queued > 0 { format!("; {} message(s) waiting for it", p.queued) } else { String::new() };
                line(Mark::Bad, format!("{name}: not connected{seen}, {routes}{queued}."))
            }
        })
        .collect()
}

pub fn radio_capability_line(caps: &crate::radio_recovery::MeshRadioCapabilities) -> Line {
    use crate::radio_recovery::{RadioPowerState, RecoveryOutcome, RecoverySupport};

    let power_label = |state: RadioPowerState| match state {
        RadioPowerState::On => "on",
        RadioPowerState::Off => "off",
        RadioPowerState::Unavailable => "unavailable",
        RadioPowerState::Unknown => "unknown",
    };
    let recovery_label = |support: RecoverySupport| match support {
        RecoverySupport::Automatic => "auto recovery",
        RecoverySupport::ManualOnly => "manual only",
        RecoverySupport::Unsupported => "unsupported",
    };
    let wifi_summary = format!(
        "Wi-Fi {} ({})",
        power_label(caps.wifi.power_state),
        recovery_label(caps.wifi.auto_recovery)
    );
    let bt_summary = if !caps.bluetooth.enabled_in_app && caps.bluetooth.auto_recovery != RecoverySupport::Unsupported {
        "Bluetooth off in Consilium".to_string()
    } else {
        format!(
            "Bluetooth {} ({})",
            power_label(caps.bluetooth.power_state),
            recovery_label(caps.bluetooth.auto_recovery)
        )
    };
    let base = format!("Mesh radios: {wifi_summary}; {bt_summary}");

    if caps.recovery.capped {
        let err = caps
            .recovery
            .last_error
            .as_deref()
            .map(|e| format!(": {e}"))
            .unwrap_or_default();
        return line(
            Mark::Warn,
            format!(
                "{base}. Automatic radio recovery paused after {}/{} attempts{err}.",
                caps.recovery.attempts_in_window, caps.recovery.max_attempts
            ),
        );
    }
    if caps.recovery.last_outcome == RecoveryOutcome::Failed {
        let err = caps
            .recovery
            .last_error
            .as_deref()
            .map(|e| format!(": {e}"))
            .unwrap_or_default();
        return line(Mark::Warn, format!("{base}. Last radio recovery failed{err}."));
    }
    let wifi_off = caps.wifi.power_state == RadioPowerState::Off;
    let bt_off = caps.bluetooth.enabled_in_app && caps.bluetooth.power_state == RadioPowerState::Off;
    if wifi_off || bt_off {
        return line(Mark::Warn, format!("{base}. Check system radio settings if a paired computer stays unreachable."));
    }
    line(Mark::Info, format!("{base}."))
}

pub fn agent_line(info: &crate::agents::AgentInfo, benched_until: Option<u64>, now: u64) -> Line {
    let name = &info.name;
    if !info.available {
        return line(Mark::Bad, format!("{name}: {} not found. {}", info.tool, info.hint).trim_end().to_string());
    }
    if info.signed_in == Some(false) {
        return line(Mark::Bad, format!("{name}: not signed in. {}", info.hint).trim_end().to_string());
    }
    let installed = info
        .version
        .as_deref()
        .map(|version| format!("{} {version}", info.tool));
    if let Some(until) = benched_until.filter(|&u| u > now) {
        let update = info.update_available.then(|| {
            format!(
                " {} is available; choose Update on its council card.",
                info.latest_version.as_deref().unwrap_or("A newer release")
            )
        });
        return line(
            Mark::Warn,
            format!(
                "{name}: out of usage until {}.{}{}",
                crate::usage::when(until, now),
                installed.as_deref().map(|v| format!(" {v}.")).unwrap_or_default(),
                update.unwrap_or_default(),
            ),
        );
    }
    if info.update_available {
        let installed = installed.as_deref().unwrap_or(&info.tool);
        let latest = info.latest_version.as_deref().unwrap_or("a newer release");
        return line(
            Mark::Warn,
            format!(
                "{name}: ready; {installed} is behind {latest}. Choose Update on its council card to open the matching publisher updater."
            ),
        );
    }
    if let Some(error) = &info.update_check_error {
        return line(
            Mark::Warn,
            format!(
                "{name}: ready{}; latest version could not be checked: {error}.",
                installed.as_deref().map(|v| format!(" ({v})")).unwrap_or_default(),
            ),
        );
    }
    let source = info
        .update_source
        .as_deref()
        .map(|source| format!("; {source}"))
        .unwrap_or_default();
    line(
        Mark::Ok,
        format!(
            "{name}: ready{}{}.",
            installed.as_deref().map(|v| format!(" ({v}")).unwrap_or_default(),
            if installed.is_some() { format!("{source})") } else { source },
        ),
    )
}

pub fn ci_line(s: &crate::ci::CiStatus) -> Option<Line> {
    let at = s.commit.as_deref().map(|c| format!(" @{c}")).unwrap_or_default();
    let what = format!("GitHub checks for {} {}{at}", s.project, s.branch);
    Some(match s.state.as_str() {
        "pass" => line(Mark::Ok, format!("{what}: passing.")),
        "running" => line(Mark::Warn, format!("{what}: still running.")),
        "fail" => line(Mark::Bad, format!("{what}: failing ({}).", s.failed.join(", "))),
        "error" => line(Mark::Warn, format!("{what}: couldn't be read (is the GitHub CLI signed in?).")),
        _ => return None,
    })
}

fn internet_line() -> Line {
    use std::net::{TcpStream, ToSocketAddrs};
    let reachable = ("github.com", 443)
        .to_socket_addrs()
        .ok()
        .and_then(|mut a| a.next())
        .is_some_and(|a| TcpStream::connect_timeout(&a, Duration::from_secs(4)).is_ok());
    if reachable {
        line(Mark::Ok, "Internet: reachable.")
    } else {
        line(Mark::Bad, "Internet: github.com couldn't be reached, so online AIs and GitHub won't work.")
    }
}

/// Whether connection attempts have settled enough for the report to go out early.
fn settled() -> bool {
    let relay = crate::link_handle().map(|link| link.signal_relay_status());
    let signal_ok = signal_settled(signal_state(), relay_readiness(relay.as_ref()));
    let link_ok = crate::link_handle().is_none_or(|l| {
        let st = l.status();
        !st.enabled || st.peers.iter().all(|p| p.connected)
    });
    signal_ok && link_ok
}

/// Linked computers that were disconnected at the SETTLE deadline but seen within RECENT_MS.
/// Decided once at that deadline, so the wait doesn't end early as `last_seen` ages.
fn recently_dropped(st: &crate::link::LinkStatus, now: u64) -> Vec<String> {
    if !st.enabled {
        return vec![];
    }
    st.peers
        .iter()
        .filter(|p| !p.connected && p.last_seen_ms.is_some_and(|t| now.saturating_sub(t) <= RECENT_MS))
        .map(|p| p.node_id.clone())
        .collect()
}

/// Whether every computer the extra wait is for has reconnected.
fn reconnected(st: &crate::link::LinkStatus, waiting_for: &[String]) -> bool {
    waiting_for.iter().all(|id| st.peers.iter().any(|p| &p.node_id == id && p.connected))
}

/// Whether the extra wait can end: the recently dropped computers are back and Signal has settled.
/// Signal settles on a working local connection or healthy relay, or once every computer being
/// waited for has sent a fresh "Signal down" report. A down report from some other computer
/// doesn't count, so it can't end the wait before the reconnected one reports.
fn extra_wait_done(link_ok: bool, signal_ok: bool, waiting_for: &[String], down: &[(String, String)]) -> bool {
    link_ok && (signal_ok || waiting_for.iter().all(|id| down.iter().any(|(node, _)| node == id)))
}

fn extra_wait_over(waiting_for: &[String]) -> bool {
    let link_ok = crate::link_handle().is_none_or(|l| reconnected(&l.status(), waiting_for));
    let (relay, down) = signal_reports();
    extra_wait_done(link_ok, signal_settled(signal_state(), relay_readiness(relay.as_ref())), waiting_for, &down)
}

async fn gather(engine: &Arc<Engine>, data: &Path, workspace: Option<PathBuf>, waited: bool) -> Vec<Line> {
    let now = now_ms();
    let mut lines = Vec::new();
    let mut check_radios = false;
    if let Some(l) = crate::link_handle() {
        let st = l.status();
        check_radios = st.enabled && !st.peers.is_empty();
        lines.extend(link_lines(&st, now));
    }
    if let Some(error) = crate::peer_sync::board_sync_error() {
        lines.push(line(
            Mark::Bad,
            format!("Task sync failed: {error}. Consilium will retry."),
        ));
    }
    // The council's AIs, checked at the same time so a slow CLI doesn't hold up the others.
    let config = engine.config.clone();
    let members = config.get().members;
    let mut tasks = tokio::task::JoinSet::new();
    for (i, id) in members.iter().enumerate() {
        if let Some(agent) = crate::agents::by_id(id) {
            let access = config.access(agent.id);
            tasks.spawn(async move { (i, crate::agents::status(agent, true, access).await) });
        }
    }
    let mut ais = Vec::new();
    while let Some(Ok((i, info))) = tasks.join_next().await {
        let benched = engine.bench.until(&info.id, now);
        ais.push((i, agent_line(&info, benched, now)));
    }
    ais.sort_by_key(|(i, _)| *i);
    if ais.is_empty() {
        lines.push(line(Mark::Info, "AIs: nobody is in the council yet."));
    }
    lines.extend(ais.into_iter().map(|(_, l)| l));
    let blocking = tauri::async_runtime::spawn_blocking(move || {
        let mut l = Vec::new();
        if check_radios {
            l.push(radio_capability_line(&crate::radio_recovery::probe_capabilities()));
        }
        l.push(internet_line());
        if let Some(ws) = workspace {
            l.extend(crate::ci::for_workspace(&ws).iter().filter_map(ci_line));
        }
        l
    })
    .await
    .unwrap_or_default();
    lines.extend(blocking);
    if let Some(s) = crate::update::staged(data) {
        lines.push(line(Mark::Info, format!("Update Now · {} is ready to install (you have {}).", s.version, s.current)));
    }
    // AI and internet checks can be slow. Sample the short Signal report lease last.
    lines.insert(0, current_signal_line(waited));
    lines
}

/// Runs once per app start: waits for connections to settle, then posts and sends the report.
pub async fn run(engine: Arc<Engine>, data: PathBuf) {
    let started = std::time::Instant::now();
    tokio::time::sleep(MIN_WAIT).await;
    while started.elapsed() < SETTLE && !settled() {
        tokio::time::sleep(POLL).await;
    }
    // A computer that dropped moments ago is given a bounded extra wait. Everything else is
    // reported as it is now; if the cap passes, the report says "not connected" as before.
    let waiting_for = crate::link_handle().map(|l| recently_dropped(&l.status(), now_ms())).unwrap_or_default();
    if !waiting_for.is_empty() {
        let cap = started + SETTLE + EXTRA;
        while std::time::Instant::now() < cap && !extra_wait_over(&waiting_for) {
            tokio::time::sleep(POLL).await;
        }
    }
    let conv = engine.store.list().into_iter().find(|c| !crate::peer_sync::is_mirror(&c.id));
    let workspace = conv
        .as_ref()
        .and_then(|c| c.workspace.clone())
        .or_else(|| engine.config.get().default_workspace)
        .filter(|w| !w.is_empty())
        .map(PathBuf::from);
    let lines = gather(&engine, &data, workspace, !waiting_for.is_empty()).await;
    let report = render(&crate::signal_setup::device_name(), env!("CARGO_PKG_VERSION"), &lines);
    if let Some(c) = conv {
        let _ = engine.note(&c.id, &report);
    }
    if let Err(e) = tauri::async_runtime::spawn_blocking(move || crate::signal_chat::send_to_phone(&report))
        .await
        .unwrap_or_else(|e| Err(e.to_string()))
    {
        eprintln!("startup check: not sent to Signal: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::{LinkStatus, PeerView};

    fn peer(name: &str, connected: bool, queued: usize) -> PeerView {
        PeerView {
            rejected: 0, last_rejection: None, peer_clock_gap_ms: None,
            node_id: format!("node-{name}"),
            name: name.into(),
            connected,
            supports_lan_notes: false,
            route: connected.then(|| "192.168.1.157:8470".into()),
            local_interface: None,
            route_evidence: None,
            rtt_ms: connected.then_some(3),
            last_seen_ms: Some(1_000),
            queued,
            activity: vec![],
            work_activities: vec![],
            git: None,
            build: None,
            handshake: vec![],
            addrs: vec!["192.168.1.157:8470".into(), "192.168.1.170:8470".into()],
            radio_capabilities: None,
        }
    }

    fn status(enabled: bool, peers: Vec<PeerView>) -> LinkStatus {
        LinkStatus {
            enabled,
            node_id: "me".into(),
            name: "Mac".into(),
            port: 8470,
            addrs: vec![],
            pairing_code_expires_ms: None,
            peers,
            error: None,
            sync_pending: 0,
            sync_oldest_ms: 0,
            build: crate::build_id::Build::this(),
            follow: crate::follow::status(),
            radio_capabilities: crate::radio_recovery::cached_capabilities(),
        }
    }

    #[test]
    fn radio_capability_line_reports_states_and_recovery_cap() {
        use crate::radio_recovery::{
            MeshRadioCapabilities, RadioCapability, RadioKind, RadioPowerState, RecoveryOutcome,
            RecoverySnapshot, RecoverySupport,
        };

        let mut caps = MeshRadioCapabilities {
            os: "macos".into(),
            wifi: RadioCapability {
                kind: RadioKind::Wifi,
                power_state: RadioPowerState::On,
                auto_recovery: RecoverySupport::Automatic,
                enabled_in_app: true,
                detail: "ok".into(),
            },
            bluetooth: RadioCapability {
                kind: RadioKind::Bluetooth,
                power_state: RadioPowerState::On,
                auto_recovery: RecoverySupport::ManualOnly,
                enabled_in_app: true,
                detail: "ok".into(),
            },
            recovery: RecoverySnapshot {
                attempts_in_window: 0,
                max_attempts: 3,
                cooldown_secs: 30,
                cooldown_remaining_ms: 0,
                capped: false,
                last_attempt_ms: None,
                last_outcome: RecoveryOutcome::Idle,
                last_error: None,
            },
            updated_at: 1,
        };
        let healthy = radio_capability_line(&caps);
        assert_eq!(healthy.mark, Mark::Info);
        assert!(healthy.text.contains("Wi-Fi on (auto recovery)"));

        caps.wifi.power_state = RadioPowerState::Off;
        let off = radio_capability_line(&caps);
        assert_eq!(off.mark, Mark::Warn);
        assert!(off.text.contains("Wi-Fi off"));

        caps.recovery.attempts_in_window = 3;
        caps.recovery.capped = true;
        caps.recovery.last_outcome = RecoveryOutcome::Capped;
        caps.recovery.last_error = Some("CoreWLAN denied".into());
        let capped = radio_capability_line(&caps);
        assert_eq!(capped.mark, Mark::Warn);
        assert!(capped.text.contains("paused after 3/3 attempts"));
        assert!(capped.text.contains("CoreWLAN denied"));
    }

    #[test]
    fn report_counts_problems_and_marks_each_line() {
        let all_ok = render("Mac", "1.0", &[line(Mark::Ok, "Signal: connected."), line(Mark::Info, "x")]);
        assert!(all_ok.starts_with("Startup check on Mac (Consilium 1.0): everything is working."));
        assert!(all_ok.contains("\n✓ Signal: connected."));
        let warn = render("Mac", "1.0", &[line(Mark::Warn, "a")]);
        assert!(warn.contains("1 item(s) need attention"));
        let bad = render("Mac", "1.0", &[line(Mark::Bad, "a"), line(Mark::Bad, "b"), line(Mark::Warn, "c")]);
        assert!(bad.contains("2 problem(s) found."));
        assert!(bad.contains("\n✗ a\n✗ b\n! c"));
    }

    #[test]
    fn linked_computers_report_route_and_drops() {
        let now = 1_000 + 120_000;
        let lines = link_lines(&status(true, vec![peer("PC", true, 0), peer("Laptop", false, 2)]), now);
        assert_eq!(lines[0].mark, Mark::Ok);
        assert!(lines[0].text.contains("PC: connected via 192.168.1.157:8470 (3 ms), 2 routes known."));
        assert_eq!(lines[1].mark, Mark::Bad);
        assert!(lines[1].text.contains("not connected (last seen 2 min ago)"));
        assert!(lines[1].text.contains("2 message(s) waiting for it"));
        assert_eq!(link_lines(&status(true, vec![]), now)[0].mark, Mark::Info);
        assert_eq!(link_lines(&status(false, vec![peer("PC", false, 0)]), now)[0].mark, Mark::Warn);
    }

    #[test]
    fn failing_checks_are_problems_and_unknown_ones_are_left_out() {
        let mut s = crate::ci::CiStatus {
            project: "app".into(),
            path: "/x".into(),
            branch: "main".into(),
            commit: Some("abc1234".into()),
            state: "fail".into(),
            failed: vec!["CI › Rust (windows)".into()],
            runs: 1,
            url: None,
            detail: None,
            checked_at: 0,
        };
        let l = ci_line(&s).unwrap();
        assert_eq!(l.mark, Mark::Bad);
        assert!(l.text.contains("app main @abc1234: failing (CI › Rust (windows))"));
        s.state = "none".into();
        assert!(ci_line(&s).is_none());
    }

    #[test]
    fn only_computers_seen_moments_ago_get_the_extra_wait() {
        let now = 1_000_000;
        let mut pc = peer("PC", false, 0);
        pc.last_seen_ms = Some(now - 7_000);
        let mut gone = peer("Old", false, 0);
        gone.last_seen_ms = Some(now - 600_000);
        let mut never = peer("Never", false, 0);
        never.last_seen_ms = None;
        let st = status(true, vec![pc, peer("Up", true, 0), gone, never]);
        assert_eq!(recently_dropped(&st, now), vec!["node-PC".to_string()]);
        assert!(recently_dropped(&status(false, vec![peer("PC", false, 0)]), now).is_empty());
    }

    #[test]
    fn latched_wait_recognises_a_reconnect_after_last_seen_has_aged() {
        // Seen 7 s before the deadline, so latched then; it reconnects 40 s later, by which time
        // `last_seen` alone would no longer qualify. The latched list still ends the wait.
        let deadline = 1_000 + 7_000;
        let waiting_for = recently_dropped(&status(true, vec![peer("PC", false, 0)]), deadline);
        assert_eq!(waiting_for, vec!["node-PC".to_string()]);
        let later = deadline + 40_000;
        let still_down = status(true, vec![peer("PC", false, 0)]);
        assert!(recently_dropped(&still_down, later).is_empty());
        assert!(!reconnected(&still_down, &waiting_for));
        assert!(reconnected(&status(true, vec![peer("PC", true, 0)]), &waiting_for));
        assert!(reconnected(&still_down, &[]));
    }

    #[test]
    fn only_the_awaited_computer_s_down_report_ends_the_wait() {
        let a = vec!["node-A".to_string()];
        let b_down = vec![("node-B".to_string(), "B".to_string())];
        // A reconnected but hasn't reported; B's fresh `signal: false` must not end the wait.
        assert!(!extra_wait_done(true, false, &a, &b_down));
        // A reconnected before its first heartbeat, nobody reported: keep waiting.
        assert!(!extra_wait_done(true, false, &a, &[]));
        // A's own fresh `signal: false` ends it, as does a healthy relay or working local Signal.
        let a_down = vec![("node-A".to_string(), "A".to_string())];
        assert!(extra_wait_done(true, false, &a, &a_down));
        assert!(extra_wait_done(true, true, &a, &b_down));
        // Never before A is back on the link.
        assert!(!extra_wait_done(false, true, &a, &a_down));
    }

    #[test]
    fn startup_signal_line_reports_what_the_paired_computer_said() {
        let down = vec!["Windows PC".to_string()];
        // Reconnected and sent a fresh `signal: false`: say so, without blaming local signal-cli.
        let l = startup_signal_line(SignalState::NotConnected, SignalRelayReadiness::Unavailable, &down, true);
        assert_eq!(l.mark, Mark::Bad);
        assert!(l.text.contains("Windows PC reports Signal unavailable"));
        assert!(!l.text.contains("signal-cli"));
        // Reconnected but no heartbeat yet by the deadline: unverified, not a local failure.
        let l = startup_signal_line(SignalState::NotConnected, SignalRelayReadiness::Unavailable, &[], true);
        assert_eq!(l.mark, Mark::Warn);
        assert!(l.text.contains("relay status unverified"));
        assert!(!l.text.contains("signal-cli"));
        // No extra wait and no report: the local diagnosis stands as before.
        assert_eq!(startup_signal_line(SignalState::NotConnected, SignalRelayReadiness::Unavailable, &[], false), signal_line(SignalState::NotConnected));
        // A healthy relay or a working local connection wins.
        assert_eq!(startup_signal_line(SignalState::NotConnected, SignalRelayReadiness::Available("Windows PC"), &down, true).mark, Mark::Ok);
        assert_eq!(startup_signal_line(SignalState::Connected, SignalRelayReadiness::Unavailable, &down, true), signal_line(SignalState::Connected));
        // Other local states keep their own lines.
        assert_eq!(startup_signal_line(SignalState::Off, SignalRelayReadiness::Unavailable, &down, true), signal_line(SignalState::Off));
    }

    #[test]
    fn signal_lines_match_their_state() {
        assert_eq!(signal_line(SignalState::Connected).mark, Mark::Ok);
        assert_eq!(signal_line(SignalState::NotConnected).mark, Mark::Bad);
        assert_eq!(signal_line(SignalState::NotSetUp).mark, Mark::Info);
        assert_eq!(signal_line(SignalState::Unverified).mark, Mark::Warn);
        assert!(signal_line(SignalState::Unverified).text.contains("not verified"));
    }

    #[test]
    fn fresh_named_relay_replaces_local_setup_warnings_without_claiming_delivery() {
        for local in [SignalState::NotSetUp, SignalState::Unverified, SignalState::Off, SignalState::NotConnected] {
            let result = signal_line_with_relay(local, SignalRelayReadiness::Available("Windows PC"));
            assert_eq!(result.mark, Mark::Ok);
            assert!(result.text.contains("via Windows PC over encrypted PeerSync"));
            assert!(result.text.contains("reports its Signal connection active"));
            assert!(!result.text.contains("messages reach"));
        }
    }

    #[test]
    fn direct_readiness_wins_and_absent_relay_preserves_local_diagnostics() {
        for relay in [SignalRelayReadiness::Available("Windows PC"), SignalRelayReadiness::Multiple, SignalRelayReadiness::Unavailable] {
            assert_eq!(signal_line_with_relay(SignalState::Connected, relay), signal_line(SignalState::Connected));
        }
        for local in [SignalState::NotSetUp, SignalState::Unverified, SignalState::Off, SignalState::NotConnected] {
            assert_eq!(signal_line_with_relay(local, SignalRelayReadiness::Unavailable), signal_line(local));
        }
    }

    #[test]
    fn multiple_relays_are_a_warning_and_fresh_reports_finish_the_connection_wait() {
        let result = signal_line_with_relay(SignalState::NotConnected, SignalRelayReadiness::Multiple);
        assert_eq!(result.mark, Mark::Warn);
        assert!(result.text.contains("multiple paired computers"));
        assert!(result.text.contains("single relay cannot be identified"));
        assert!(!signal_settled(SignalState::NotConnected, SignalRelayReadiness::Unavailable));
        assert!(signal_settled(SignalState::NotConnected, SignalRelayReadiness::Available("Windows PC")));
        assert!(signal_settled(SignalState::NotConnected, SignalRelayReadiness::Multiple));
        for local in [SignalState::NotSetUp, SignalState::Unverified, SignalState::Off, SignalState::Connected] {
            assert!(signal_settled(local, SignalRelayReadiness::Unavailable));
        }
    }
}
