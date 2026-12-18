//! The council's idle status, for maintenance that must not run while anyone works (such as a
//! Defender scan). Missing, failed or stale knowledge is `unknown`, never `idle`.

use serde_json::{json, Value};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const FILE: &str = "hivemind-status.json";
/// A work observation stays fresh for this long, including heartbeat transit.
pub const PEER_FRESH: Duration = Duration::from_secs(10);
/// An unchanged status is rewritten this often, so readers can treat an older file as unknown.
pub const REWRITE_EVERY: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Idle,
    Busy,
    Unknown,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Idle => "idle",
            State::Busy => "busy",
            State::Unknown => "unknown",
        }
    }

    /// Reads a heartbeat's `busy` field. Anything missing or unrecognised is `None`.
    pub fn parse(value: Option<&Value>) -> Option<State> {
        match value?.as_str()? {
            "idle" => Some(State::Idle),
            "busy" => Some(State::Busy),
            "unknown" => Some(State::Unknown),
            _ => None,
        }
    }

}

/// This computer's latest observation, sent in every heartbeat.
static LOCAL: Mutex<Option<(State, Instant)>> = Mutex::new(None);

fn report_state(report: Option<(State, Instant)>, now: Instant) -> State {
    match report {
        Some((state, at)) if now.saturating_duration_since(at) <= PEER_FRESH => state,
        _ => State::Unknown,
    }
}

pub fn publish_local(state: State) {
    if let Ok(mut report) = LOCAL.lock() {
        *report = Some((state, Instant::now()));
    }
}

fn wire_report(report: Option<(State, Instant)>, now: Instant) -> (&'static str, Option<u64>) {
    let Some((state, observed)) = report else {
        return (State::Unknown.as_str(), None);
    };
    let Some(age) = now.checked_duration_since(observed).filter(|age| *age <= PEER_FRESH) else {
        return (State::Unknown.as_str(), None);
    };
    (state.as_str(), Some(age.as_nanos().div_ceil(1_000_000) as u64))
}

pub fn local_wire() -> (&'static str, Option<u64>) {
    let report = LOCAL.lock().ok().and_then(|report| *report);
    wire_report(report, Instant::now())
}

/// What this computer knows about its own work.
#[derive(Debug, Default, Clone)]
pub struct Local {
    pub turns: usize,
    pub turn_probe_failed: bool,
    pub commands: usize,
    pub doing_tasks: usize,
    pub board_unreadable: bool,
}

impl Local {
    pub fn state(&self) -> State {
        if self.turns > 0 || self.commands > 0 || self.doing_tasks > 0 {
            State::Busy
        } else if self.turn_probe_failed || self.board_unreadable {
            State::Unknown
        } else {
            State::Idle
        }
    }
}

/// A linked computer and its latest busy report (state, when its heartbeat arrived).
pub struct Peer {
    pub node: String,
    pub connected: bool,
    pub report: Option<(State, Instant)>,
}

impl Peer {
    pub fn state(&self, now: Instant) -> State {
        if !self.connected {
            return State::Unknown;
        }
        report_state(self.report, now)
    }
}

/// Busy if anything is busy, else unknown if anything is unknown, else idle.
pub fn combine(states: impl IntoIterator<Item = State>) -> State {
    let mut out = State::Idle;
    for state in states {
        match state {
            State::Busy => return State::Busy,
            State::Unknown => out = State::Unknown,
            State::Idle => {}
        }
    }
    out
}

type Key = (State, State, Vec<(String, State)>);

pub struct Snapshot {
    pub state: State,
    pub local: State,
    pub detail: Local,
    /// Node, state, and estimated observation time (wall clock, ms).
    pub peers: Vec<(String, State, Option<u64>)>,
}

pub fn snapshot(local: &Local, peers: &[Peer], now: Instant, now_ms: u64) -> Snapshot {
    let local_state = local.state();
    let peers: Vec<(String, State, Option<u64>)> = peers
        .iter()
        .map(|p| {
            let at = p.report.map(|(_, r)| now_ms.saturating_sub(now.saturating_duration_since(r).as_millis() as u64));
            (p.node.clone(), p.state(now), at)
        })
        .collect();
    let state = combine(std::iter::once(local_state).chain(peers.iter().map(|p| p.1)));
    Snapshot { state, local: local_state, detail: local.clone(), peers }
}

impl Snapshot {
    pub fn to_json(&self, at_ms: u64) -> Value {
        let peers: Vec<Value> = self
            .peers
            .iter()
            .map(|(node, state, at)| json!({ "node": node, "state": state.as_str(), "at_ms": at }))
            .collect();
        json!({
            "version": 1,
            "state": self.state.as_str(),
            "at_ms": at_ms,
            "local": { "state": self.local.as_str(), "turns": self.detail.turns, "commands": self.detail.commands, "doing_tasks": self.detail.doing_tasks, "turn_probe_failed": self.detail.turn_probe_failed, "board_unreadable": self.detail.board_unreadable },
            "peers": peers,
        })
    }

    fn key(&self) -> Key {
        (self.state, self.local, self.peers.iter().map(|(n, s, _)| (n.clone(), *s)).collect())
    }
}

/// Writes the status file only when it changes or every `REWRITE_EVERY`.
pub struct Writer {
    last: Option<Key>,
    written: Option<Instant>,
    writer_pid: u32,
    writer_started_ms: Option<u64>,
}

impl Default for Writer {
    fn default() -> Self {
        Self {
            last: None,
            written: None,
            writer_pid: std::process::id(),
            writer_started_ms: process_started_ms(),
        }
    }
}

impl Writer {
    pub fn due(&self, snap: &Snapshot, now: Instant) -> bool {
        self.last.as_ref() != Some(&snap.key())
            || self.written.is_none_or(|w| now.saturating_duration_since(w) >= REWRITE_EVERY)
    }

    pub fn write(&mut self, dir: &Path, snap: &Snapshot, now: Instant, at_ms: u64) -> std::io::Result<bool> {
        if !self.due(snap, now) {
            return Ok(false);
        }
        let mut value = snap.to_json(at_ms);
        value["writer_pid"] = json!(self.writer_pid);
        value["writer_started_ms"] = json!(self.writer_started_ms);
        crate::store::write_atomic(&dir.join(FILE), &serde_json::to_vec_pretty(&value)?)?;
        self.last = Some(snap.key());
        self.written = Some(now);
        Ok(true)
    }
}

#[cfg(windows)]
fn process_started_ms() -> Option<u64> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

    unsafe {
        let mut creation: FILETIME = std::mem::zeroed();
        let mut exit: FILETIME = std::mem::zeroed();
        let mut kernel: FILETIME = std::mem::zeroed();
        let mut user: FILETIME = std::mem::zeroed();
        if GetProcessTimes(GetCurrentProcess(), &mut creation, &mut exit, &mut kernel, &mut user) == 0 {
            return None;
        }
        let ticks = (u64::from(creation.dwHighDateTime) << 32)
            | u64::from(creation.dwLowDateTime);
        ticks.checked_sub(116_444_736_000_000_000).map(|t| t / 10_000)
    }
}

#[cfg(not(windows))]
fn process_started_ms() -> Option<u64> {
    let pid = sysinfo::get_current_pid().ok()?;
    let mut system = sysinfo::System::new().ok()?;
    system.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[pid]), true);
    let seconds = system.process(pid)?.start_time();
    if seconds == 0 {
        return None;
    }
    seconds.checked_mul(1000)
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Reads this computer's work. A lock that can't be probed or a board that can't be read is
/// recorded as such, so the result is unknown rather than idle.
pub fn gather(store: &crate::store::Store) -> Local {
    let mut local = Local { commands: crate::runcmd::running(), ..Default::default() };
    // Probe only conversations with a lock file, rather than reading every conversation's metadata.
    match std::fs::read_dir(store.dir()) {
        Ok(entries) => {
            for entry in entries {
                let Ok(entry) = entry else { local.turn_probe_failed = true; continue };
                let name = entry.file_name();
                let Some(id) = name.to_str().and_then(|n| n.strip_suffix(".turn.lock")) else { continue };
                match store.turn_lock_state(id) {
                    Some(true) => local.turns += 1,
                    Some(false) => {}
                    None => local.turn_probe_failed = true,
                }
            }
        }
        Err(_) => local.turn_probe_failed = true,
    }
    match crate::tasks::read_canonical_board(store.dir()) {
        Ok(board) => local.doing_tasks = board.tasks.iter().filter(|t| matches!(t.status, crate::tasks::Status::Doing)).count(),
        Err(_) => local.board_unreadable = true,
    }
    local
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_local_observation_is_unknown() {
        let now = Instant::now();
        let report = Some((State::Idle, now));
        assert_eq!(report_state(report, now), State::Idle);
        assert_eq!(
            report_state(report, now + PEER_FRESH + Duration::from_millis(1)),
            State::Unknown
        );
    }

    fn peer(connected: bool, report: Option<(State, Instant)>) -> Peer {
        Peer { node: "mac".into(), connected, report }
    }

    #[test]
    fn hivemind_wire_reports_observation_age() {
        let now = Instant::now();
        let sample = Some((State::Idle, now));
        assert_eq!(wire_report(None, now), ("unknown", None));
        assert_eq!(wire_report(sample, now + Duration::from_nanos(1)), ("idle", Some(1)));
        assert_eq!(wire_report(sample, now + Duration::from_secs(9)), ("idle", Some(9_000)));
        assert_eq!(wire_report(sample, now + PEER_FRESH), ("idle", Some(10_000)));
        assert_eq!(
            wire_report(sample, now + PEER_FRESH + Duration::from_millis(1)),
            ("unknown", None)
        );
    }

    #[test]
    fn busy_wins_then_unknown_then_idle() {
        assert_eq!(combine([State::Idle, State::Unknown, State::Busy]), State::Busy);
        assert_eq!(combine([State::Idle, State::Unknown]), State::Unknown);
        assert_eq!(combine([State::Idle, State::Idle]), State::Idle);
    }

    #[test]
    fn local_work_is_busy_and_failed_checks_are_unknown() {
        assert_eq!(Local::default().state(), State::Idle);
        assert_eq!(Local { commands: 1, ..Default::default() }.state(), State::Busy);
        assert_eq!(Local { doing_tasks: 1, ..Default::default() }.state(), State::Busy);
        assert_eq!(Local { turn_probe_failed: true, ..Default::default() }.state(), State::Unknown);
        assert_eq!(Local { board_unreadable: true, ..Default::default() }.state(), State::Unknown);
        assert_eq!(Local { turns: 1, turn_probe_failed: true, ..Default::default() }.state(), State::Busy);
    }

    #[test]
    fn stale_disconnected_or_silent_peers_are_unknown() {
        let t0 = Instant::now();
        assert_eq!(peer(true, Some((State::Idle, t0))).state(t0 + Duration::from_secs(5)), State::Idle);
        assert_eq!(peer(true, Some((State::Idle, t0))).state(t0 + Duration::from_secs(11)), State::Unknown);
        assert_eq!(peer(false, Some((State::Idle, t0))).state(t0), State::Unknown);
        assert_eq!(peer(true, None).state(t0), State::Unknown);
    }

    #[test]
    fn old_builds_without_the_field_send_nothing_parseable() {
        assert_eq!(State::parse(None), None);
        assert_eq!(State::parse(Some(&json!(true))), None);
        assert_eq!(State::parse(Some(&json!("busy"))), Some(State::Busy));
    }

    #[test]
    fn missing_local_observation_is_unknown() {
        assert_eq!(report_state(None, Instant::now()), State::Unknown);
    }

    #[test]
    fn writes_on_change_and_on_heartbeat_only() {
        let dir = std::env::temp_dir().join(format!("hivemind-status-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let t0 = Instant::now();
        let mut writer = Writer::default();
        let idle = snapshot(&Local::default(), &[peer(true, Some((State::Idle, t0)))], t0, 1_000);
        assert!(writer.write(&dir, &idle, t0, 1_000).unwrap());
        assert!(!writer.write(&dir, &idle, t0 + Duration::from_secs(20), 21_000).unwrap());
        let busy = snapshot(&Local { commands: 1, ..Default::default() }, &[], t0, 2_000);
        assert!(writer.write(&dir, &busy, t0 + Duration::from_secs(21), 22_000).unwrap());
        assert!(writer.write(&dir, &busy, t0 + Duration::from_secs(52), 53_000).unwrap());
        let saved: Value = serde_json::from_slice(&std::fs::read(dir.join(FILE)).unwrap()).unwrap();
        assert_eq!(saved["state"], "busy");
        assert_eq!(saved["at_ms"], 53_000);
        assert_eq!(saved["writer_pid"].as_u64(), Some(u64::from(std::process::id())));
        assert_eq!(saved["writer_started_ms"].as_u64(), writer.writer_started_ms);
        assert!(saved["writer_started_ms"].as_u64().is_some_and(|ms| ms > 0));
        assert!(!dir.join(format!("{FILE}.tmp")).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn never_connected_paired_peer_makes_the_council_unknown() {
        let t0 = Instant::now();
        let peers = [peer(true, Some((State::Idle, t0))), Peer { node: "laptop".into(), connected: false, report: None }];
        let snap = snapshot(&Local::default(), &peers, t0, 1_000);
        assert_eq!(snap.local, State::Idle);
        assert_eq!(snap.state, State::Unknown);
    }

    #[test]
    fn json_lists_each_peer_with_its_report_time() {
        let t0 = Instant::now();
        let snap = snapshot(&Local::default(), &[peer(true, Some((State::Idle, t0)))], t0 + Duration::from_secs(2), 10_000);
        let v = snap.to_json(10_000);
        assert_eq!(v["state"], "idle");
        assert_eq!(v["peers"][0]["node"], "mac");
        assert_eq!(v["peers"][0]["at_ms"], 8_000);
    }
}