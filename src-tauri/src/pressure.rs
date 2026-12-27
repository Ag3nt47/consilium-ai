//! Samples live host CPU and memory pressure for the 0-100% header gauge.
//!
//! `sysinfo` uses the native host APIs on macOS, Windows and Linux. Keeping one sampler alive is
//! important: CPU utilization is the difference between two observations, and the UI requests a
//! fresh observation every two seconds.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use sysinfo::{CpuRefreshKind, MemoryRefreshKind, Pid, Process, ProcessStatus, ProcessesToUpdate, RefreshKind, System, MINIMUM_CPU_UPDATE_INTERVAL};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SystemPressure {
    /// Combined load score from 0 (completely idle) to 100 (maxed out).
    pub percent: u8,
    pub cpu_percent: u8,
    pub memory_percent: u8,
    pub cores: usize,
    /// Installed physical memory, rounded down to MiB. Exposed so the UI can explain why it
    /// selected a conservative profile without needing an OS-specific probe of its own.
    pub total_memory_mb: u64,
    pub available_memory_mb: u64,
    pub label: String,
    /// Baseline chosen from portable CPU/RAM facts: "conservative", "balanced" or "performance".
    pub hardware_profile: String,
    /// Runtime policy after current load is considered: "eco", "balanced" or "full".
    pub adaptive_mode: String,
    /// Maximum number of local AI CLI processes Consilium starts at once on this machine.
    pub recommended_parallel_agents: usize,
    /// Share of the whole machine (0-100) used by each AI's own CLI process and everything it started,
    /// keyed by agent id. AIs with no running process (idle, or API-based) are left out.
    #[serde(default)]
    pub agents: BTreeMap<String, u8>,
}

#[derive(Default)]
struct HostSampler {
    system: Option<System>,
    generation: u64,
    observation: Option<ProcessObservation>,
    // Preserve the last measurable counter change for each live process identity.
    process_counters: HashMap<(Pid, u64), ProcessCounterTrack>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CounterDelta {
    amount: u64,
    interval_ms: u64,
}

#[derive(Default)]
struct CounterTrack {
    baseline: Option<(u64, Instant)>,
    latest: Option<CounterDelta>,
}

fn comparable_interval(at: Instant, now: Instant) -> Option<u64> {
    let elapsed = now.saturating_duration_since(at);
    let interval_ms = elapsed.as_millis() as u64;
    (interval_ms > 0 && elapsed >= MINIMUM_CPU_UPDATE_INTERVAL).then_some(interval_ms)
}

impl CounterTrack {
    fn observe(&mut self, current: u64, now: Instant) {
        self.latest = None;
        if let Some((previous, at)) = self.baseline {
            // sysinfo may leave a failed refresh's cumulative counter unchanged. An
            // equal value does not establish freshness. Retain the older timestamp
            // so a later increase is measured over the entire comparable span.
            if current == previous {
                return;
            }
            if let Some(amount) = current.checked_sub(previous) {
                // Too soon to measure: keep the older baseline so the next sample covers
                // the whole span, instead of starving behind samples that arrive too fast.
                let Some(interval_ms) = comparable_interval(at, now) else { return };
                self.latest = Some(CounterDelta { amount, interval_ms });
            }
        }
        // Zero may be an unsupported counter. A decrease or zero starts a new
        // baseline without claiming a measurement across the reset.
        self.baseline = (current != 0).then_some((current, now));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct IoTotals {
    read_bytes: u64,
    write_bytes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct IoDelta {
    amounts: IoTotals,
    interval_ms: u64,
}

#[derive(Default)]
struct IoCounterTrack {
    baseline: Option<(IoTotals, Instant)>,
    latest: Option<IoDelta>,
}

impl IoCounterTrack {
    fn observe(&mut self, totals: IoTotals, now: Instant) {
        self.latest = None;
        if let Some((previous, at)) = self.baseline {
            if totals == previous {
                return;
            }
            // Each supported host reads the pair from one OS I/O observation. An
            // increase in either total establishes a change; its unchanged
            // companion has a comparable zero delta over the same interval.
            if let (Some(read_bytes), Some(write_bytes)) = (
                totals.read_bytes.checked_sub(previous.read_bytes),
                totals.write_bytes.checked_sub(previous.write_bytes),
            ) {
                // As for CPU: a too-short interval keeps the older baseline.
                let Some(interval_ms) = comparable_interval(at, now) else { return };
                self.latest = Some(IoDelta { amounts: IoTotals { read_bytes, write_bytes }, interval_ms });
            }
        }
        self.baseline = (totals.read_bytes != 0 || totals.write_bytes != 0).then_some((totals, now));
    }
}

#[derive(Default)]
struct ProcessCounterTrack {
    cpu: CounterTrack,
    io: IoCounterTrack,
}

impl ProcessCounterTrack {
    fn observe(&mut self, process: &Process, now: Instant) {
        let io = process.disk_usage();
        self.cpu.observe(process.accumulated_cpu_time(), now);
        self.io.observe(IoTotals { read_bytes: io.total_read_bytes, write_bytes: io.total_written_bytes }, now);
    }
}

struct ProcessObservation {
    at: Instant,
    at_ms: u64,
    interval_ms: Option<u64>,
}

static HOST: OnceLock<Mutex<HostSampler>> = OnceLock::new();
const MAX_INVENTORY_AGE: Duration = Duration::from_secs(15);

pub fn sample() -> SystemPressure {
    sample_with(HOST.get_or_init(|| Mutex::new(HostSampler::default())), System::new_all)
}

fn sample_with(host: &Mutex<HostSampler>, initialize: impl FnOnce() -> Result<System, sysinfo::Error>) -> SystemPressure {
    let mut sampler = host.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if sampler.system.is_none() {
        sampler.system = initialize().ok();
    }
    let HostSampler { system, generation, observation, process_counters } = &mut *sampler;
    let Some(host) = system.as_mut() else {
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        let mut unavailable = from_parts(0, 0, 0, cores, 0);
        unavailable.label = "Unavailable".into();
        return unavailable;
    };
    host.refresh_cpu_all();
    host.refresh_memory();
    host.refresh_processes(ProcessesToUpdate::All, true);
    let now = Instant::now();
    // Remove exited/recycled processes before comparing any new observations.
    process_counters.retain(|(pid, start), _| host.process(*pid).is_some_and(|p| p.start_time() == *start && p.thread_kind().is_none()));
    for (pid, process) in host.processes() {
        if process.start_time() != 0 && process.thread_kind().is_none() {
            process_counters.entry((*pid, process.start_time())).or_default().observe(process, now);
        }
    }
    let interval_ms = observation.as_ref()
        .map(|previous| now.saturating_duration_since(previous.at))
        .filter(|elapsed| *elapsed >= MINIMUM_CPU_UPDATE_INTERVAL)
        .map(|elapsed| elapsed.as_millis() as u64);
    *observation = Some(ProcessObservation {
        at: now,
        at_ms: crate::store::now_ms(),
        interval_ms,
    });
    *generation = generation.saturating_add(1);

    let cpu_percent = bounded(host.global_cpu_usage() as f64);
    // On Apple Silicon this is the unified physical-memory pool. Available memory is preferable to
    // "used" memory because reclaimable caches should not make an idle machine look saturated.
    let memory_percent = if host.total_memory() == 0 {
        0
    } else {
        bounded(100.0 * (1.0 - host.available_memory() as f64 / host.total_memory() as f64))
    };
    // A fully saturated CPU or exhausted memory pool must read 100%, rather than being hidden by a
    // weighted average with the other resource.
    let percent = cpu_percent.max(memory_percent);

    let cores = host.cpus().len().max(1);
    let total_memory_mb = host.total_memory() / (1024 * 1024);
    let mut p = from_parts(percent, cpu_percent, memory_percent, cores, total_memory_mb);
    p.available_memory_mb = host.available_memory() / (1024 * 1024);
    p.agents = per_agent(host, cores);
    p
}

/// The last ordinary System Status sample, read without another OS process refresh.
/// No process arguments, environment, executable paths or account data are serialized.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProcessInventory {
    pub generation: u64,
    pub sampled_at_ms: u64,
    pub interval_ms: Option<u64>,
    pub io_scope: String,
    /// True only when this host can review and stop an exact OS process instance.
    #[serde(default)]
    pub supports_stop: bool,
    #[serde(default)]
    pub supports_policy: bool,
    #[serde(default)]
    pub policy_rules: Vec<crate::process_policy::PublicRule>,
    pub processes: Vec<ProcessInventoryEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProcessInventoryEntry {
    pub pid: u32,
    pub parent_pid: Option<u32>,
    pub name: String,
    /// Unix seconds as reported by the OS, or None if unavailable.
    pub start_time_secs: Option<u64>,
    /// Percentage of the whole machine, not percentage of one logical CPU.
    pub cpu_percent: Option<f32>,
    pub cpu_interval_ms: Option<u64>,
    pub memory_bytes: Option<u64>,
    /// Byte deltas and their shared comparable interval. Windows reports all I/O.
    pub io_read_bytes: Option<u64>,
    pub io_write_bytes: Option<u64>,
    pub io_interval_ms: Option<u64>,
    pub status: Option<String>,
}

pub fn process_inventory() -> Result<ProcessInventory, String> {
    let sampler = HOST.get_or_init(|| Mutex::new(HostSampler::default()));
    let sampler = sampler.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    inventory_from(&sampler)
}

/// Returns a fresh process inventory snapshot, sampling once if no recent System Status sample exists.
pub fn fresh_process_inventory() -> Result<ProcessInventory, String> {
    fresh_inventory_with(HOST.get_or_init(|| Mutex::new(HostSampler::default())), System::new_all)
}

fn fresh_inventory_with(
    host: &Mutex<HostSampler>,
    initialize: impl FnOnce() -> Result<System, sysinfo::Error>,
) -> Result<ProcessInventory, String> {
    {
        let sampler = host.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Ok(inventory) = inventory_from(&sampler) {
            return Ok(inventory);
        }
    }
    let _ = sample_with(host, initialize);
    let sampler = host.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    inventory_from(&sampler)
}

fn inventory_from(sampler: &HostSampler) -> Result<ProcessInventory, String> {
    let (Some(host), Some(observed)) = (&sampler.system, &sampler.observation) else {
        return Err("The first System Status sample is not available yet.".into());
    };
    if observed.at.elapsed() > MAX_INVENTORY_AGE {
        return Err("The most recent System Status sample is stale.".into());
    }
    let cores = host.cpus().len().max(1);
    let mut processes: Vec<_> = host.processes().iter()
        // sysinfo can also enumerate Linux tasks. Do not list threads as separate processes.
        .filter(|(_, process)| process.thread_kind().is_none())
        .map(|(pid, process)| {
            let start = process.start_time();
            let memory = process.memory();
            let tracked = sampler.process_counters.get(&(*pid, start));
            let cpu = tracked.and_then(|track| track.cpu.latest);
            let io = tracked.and_then(|track| track.io.latest);
            ProcessInventoryEntry {
                pid: pid.as_u32(),
                parent_pid: process.parent().map(|parent| parent.as_u32()),
                name: process.name().to_string_lossy().chars().filter(|c| !c.is_control()).take(160).collect(),
                start_time_secs: (start != 0).then_some(start),
                cpu_percent: cpu.map(|delta| (100.0 * delta.amount as f64 / (delta.interval_ms as f64 * cores as f64)).clamp(0.0, 100.0) as f32),
                cpu_interval_ms: cpu.map(|delta| delta.interval_ms),
                memory_bytes: (memory != 0).then_some(memory),
                io_read_bytes: io.map(|delta| delta.amounts.read_bytes),
                io_write_bytes: io.map(|delta| delta.amounts.write_bytes),
                io_interval_ms: io.map(|delta| delta.interval_ms),
                status: match process.status() {
                    ProcessStatus::Unknown(_) => None,
                    known => Some(format!("{known:?}")),
                },
            }
        })
        .collect();
    processes.sort_unstable_by_key(|process| process.pid);
    Ok(ProcessInventory {
        generation: sampler.generation,
        sampled_at_ms: observed.at_ms,
        interval_ms: observed.interval_ms,
        io_scope: if cfg!(windows) { "all_io" } else { "disk_io" }.into(),
        supports_stop: crate::process_control_native::stop_supported(),
        supports_policy: crate::process_policy::supported(),
        policy_rules: crate::process_policy::snapshot(),
        processes,
    })
}

/// Which AI a CLI process belongs to, from its name or command line.
fn agent_of(command: &str) -> Option<&'static str> {
    let c = command.to_ascii_lowercase();
    let words = c.split(|ch: char| ch == '/' || ch == '\\' || ch.is_whitespace());
    for w in words {
        match w.trim_end_matches(".exe") {
            "codex" => return Some("gpt"),
            "claude" => return Some("claude"),
            "agy" => return Some("gemini"),
            _ => {}
        }
    }
    None
}

/// Sums CPU and memory of every process under each AI's CLI (a direct child of Consilium).
fn per_agent(host: &System, cores: usize) -> BTreeMap<String, u8> {
    let me = Pid::from_u32(std::process::id());
    let procs = host.processes();
    let mut owner: HashMap<Pid, &'static str> = HashMap::new();
    for (pid, p) in procs {
        if p.parent() == Some(me) {
            let mut cmd = p.name().to_string_lossy().into_owned();
            for part in p.cmd().iter().take(2) {
                cmd.push(' ');
                cmd.push_str(&part.to_string_lossy());
            }
            if let Some(a) = agent_of(&cmd) {
                owner.insert(*pid, a);
            }
        }
    }
    let total_mem = host.total_memory().max(1) as f64;
    let mut use_by: HashMap<&'static str, (f64, f64)> = HashMap::new();
    for (pid, p) in procs {
        // Walk up the parent chain until we reach an AI's CLI or run out (bounded against cycles).
        let mut cur = Some(*pid);
        let mut found = None;
        for _ in 0..32 {
            let Some(c) = cur else { break };
            if let Some(a) = owner.get(&c) {
                found = Some(*a);
                break;
            }
            cur = procs.get(&c).and_then(|x| x.parent());
        }
        if let Some(a) = found {
            let e = use_by.entry(a).or_default();
            e.0 += p.cpu_usage() as f64 / cores as f64;
            e.1 += 100.0 * p.memory() as f64 / total_mem;
        }
    }
    use_by.into_iter().map(|(a, (cpu, mem))| (a.to_string(), bounded(cpu.max(mem)))).collect()
}

fn bounded(value: f64) -> u8 {
    value.round().clamp(0.0, 100.0) as u8
}

fn capacity(cores: usize, total_memory_mb: u64) -> (&'static str, usize) {
    // These deliberately err on the cautious side. Provider CLIs are browser-class processes;
    // starting three of them together on a 4-core/8-GiB computer can force the OS into swap.
    if cores <= 2 || total_memory_mb <= 4 * 1024 {
        ("conservative", 1)
    } else if cores <= 4 || total_memory_mb <= 8 * 1024 {
        ("balanced", 2)
    } else {
        ("performance", 3)
    }
}

/// Baseline process limit used by the engine on macOS, Windows and Linux. An environment override
/// is useful for managed workstations, but is bounded so a typo cannot create an unbounded fork.
pub fn parallel_agent_limit() -> usize {
    if let Ok(raw) = std::env::var("CONSILIUM_MAX_PARALLEL_AGENTS") {
        if let Ok(value) = raw.parse::<usize>() {
            return value.clamp(1, 8);
        }
    }
    // Only the core count and the memory size are wanted. Reading everything also reads every
    // process with its command line, a fifth of a second at startup on a busy computer.
    let wanted = RefreshKind::nothing()
        .with_cpu(CpuRefreshKind::nothing())
        .with_memory(MemoryRefreshKind::nothing().with_ram());
    let Ok(host) = System::new_with_specifics(wanted) else { return 1 };
    capacity(host.cpus().len().max(1), host.total_memory() / (1024 * 1024)).1
}

/// Whether nearly all of this computer's memory is in use, for work that can wait. Asked often,
/// so only the memory is read, and at most every ten seconds.
pub fn short_of_memory() -> bool {
    static LAST: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some((_, short)) = last.filter(|(at, _)| at.elapsed() < Duration::from_secs(10)) {
        return short;
    }
    let wanted = RefreshKind::nothing().with_memory(MemoryRefreshKind::nothing().with_ram());
    let short = System::new_with_specifics(wanted).is_ok_and(|host| host.total_memory() > 0 && host.available_memory() < host.total_memory() / 10);
    *last = Some((Instant::now(), short));
    short
}

fn from_parts(percent: u8, cpu_percent: u8, memory_percent: u8, cores: usize, total_memory_mb: u64) -> SystemPressure {
    let label = match percent {
        90..=100 => "Saturated",
        70..=89 => "Heavy",
        40..=69 => "Moderate",
        _ => "Low",
    };
    let (hardware_profile, recommended_parallel_agents) = capacity(cores, total_memory_mb);
    let adaptive_mode = if percent >= 90 || hardware_profile == "conservative" {
        "eco"
    } else if percent >= 70 || hardware_profile == "balanced" {
        "balanced"
    } else {
        "full"
    };
    SystemPressure {
        percent,
        cpu_percent,
        memory_percent,
        cores,
        total_memory_mb,
        available_memory_mb: 0,
        label: label.to_string(),
        hardware_profile: hardware_profile.to_string(),
        adaptive_mode: adaptive_mode.to_string(),
        recommended_parallel_agents,
        agents: BTreeMap::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_light_read_of_cores_and_memory_matches_the_full_one() {
        // The startup limit is worked out from a read that leaves processes alone. It must see
        // the same computer as the full read it replaced.
        let wanted = RefreshKind::nothing()
            .with_cpu(CpuRefreshKind::nothing())
            .with_memory(MemoryRefreshKind::nothing().with_ram());
        let (light, full) = (System::new_with_specifics(wanted).unwrap(), System::new_all().unwrap());
        assert!(!light.cpus().is_empty());
        assert_eq!(light.cpus().len(), full.cpus().len());
        assert_eq!(light.total_memory(), full.total_memory());
        assert!(light.total_memory() > 0);
    }

    use std::collections::HashSet;

    #[test]
    fn sample_returns_reasonable_bounds() {
        let p = sample();
        assert!(p.percent <= 100);
        assert!(p.cpu_percent <= 100);
        assert!(p.memory_percent <= 100);
        assert!(p.cores >= 1);
        assert!(p.total_memory_mb > 0);
        assert!((1..=8).contains(&p.recommended_parallel_agents));
        assert!(!p.label.is_empty());
    }

    #[test]
    fn failed_initialization_is_conservative_and_a_later_sample_can_recover() {
        let host = Mutex::new(HostSampler::default());
        let unavailable = sample_with(&host, || Err(sysinfo::Error::Unsupported));
        assert_eq!(unavailable.label, "Unavailable");
        assert_eq!(unavailable.hardware_profile, "conservative");
        assert_eq!(unavailable.adaptive_mode, "eco");
        assert_eq!(unavailable.recommended_parallel_agents, 1);
        assert!(unavailable.agents.is_empty());
        assert!(host.lock().unwrap().system.is_none());

        let recovered = sample_with(&host, System::new_all);
        assert!(recovered.total_memory_mb > 0);
        let cached = sample_with(&host, || { panic!("the live sampler must be reused") });
        assert_eq!(cached.total_memory_mb, recovered.total_memory_mb);
    }

    #[test]
    fn inventory_reuses_the_status_sample_and_requires_a_comparable_process_identity() {
        let host = Mutex::new(HostSampler::default());
        assert!(inventory_from(&host.lock().unwrap()).is_err());
        sample_with(&host, System::new_all);
        let first = inventory_from(&host.lock().unwrap()).unwrap();
        assert_eq!(first.generation, 1);
        assert!(first.interval_ms.is_none());
        assert!(!first.processes.is_empty());
        let expected_process_count = host.lock().unwrap().system.as_ref().unwrap()
            .processes().values().filter(|process| process.thread_kind().is_none()).count();
        assert_eq!(first.processes.len(), expected_process_count);
        assert!(first.processes.iter().all(|row| {
            row.cpu_percent.is_none() && row.io_read_bytes.is_none() && row.io_write_bytes.is_none()
        }));
        assert_eq!(inventory_from(&host.lock().unwrap()).unwrap(), first);
        let self_pid = std::process::id();
        let self_row = first.processes.iter().find(|row| row.pid == self_pid).unwrap();
        assert!(self_row.memory_bytes.is_some());
        let json = serde_json::to_value(self_row).unwrap();
        let fields: HashSet<_> = json.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(fields, HashSet::from([
            "pid", "parent_pid", "name", "start_time_secs", "cpu_percent", "cpu_interval_ms", "memory_bytes",
            "io_read_bytes", "io_write_bytes", "io_interval_ms", "status",
        ]));

        std::thread::sleep(MINIMUM_CPU_UPDATE_INTERVAL + std::time::Duration::from_millis(20));
        sample_with(&host, || panic!("inventory must reuse the live sampler"));
        let second = inventory_from(&host.lock().unwrap()).unwrap();
        assert_eq!(second.generation, 2);
        assert!(second.interval_ms.is_some());
        let current = second.processes.iter().find(|row| row.pid == self_pid).unwrap();
        assert!(current.cpu_percent.is_none_or(|cpu| (0.0..=100.0).contains(&cpu)));
        let mut state = host.lock().unwrap();
        if let Some(start) = current.start_time_secs {
            let tracked = state.process_counters.get(&(Pid::from_u32(self_pid), start)).unwrap();
            assert_eq!(current.cpu_interval_ms, tracked.cpu.latest.map(|delta| delta.interval_ms));
            assert_eq!(current.io_read_bytes, tracked.io.latest.map(|delta| delta.amounts.read_bytes));
            assert_eq!(current.io_write_bytes, tracked.io.latest.map(|delta| delta.amounts.write_bytes));
            assert_eq!(current.io_interval_ms, tracked.io.latest.map(|delta| delta.interval_ms));
        }
        assert_eq!(current.cpu_percent.is_some(), current.cpu_interval_ms.is_some());
        assert_eq!(current.io_read_bytes.is_some(), current.io_interval_ms.is_some());
        assert_eq!(current.io_write_bytes.is_some(), current.io_interval_ms.is_some());
        // A recycled or unidentifiable PID may have a memory measurement, but no delta.
        state.process_counters.retain(|(pid, _), _| pid.as_u32() != self_pid);
        let changed = inventory_from(&state).unwrap();
        let row = changed.processes.iter().find(|row| row.pid == self_pid).unwrap();
        assert!(row.cpu_percent.is_none() && row.io_read_bytes.is_none() && row.io_write_bytes.is_none());
        state.observation.as_mut().unwrap().at = Instant::now() - (MAX_INVENTORY_AGE + Duration::from_secs(1));
        assert!(inventory_from(&state).unwrap_err().contains("stale"));
    }

    #[test]
    fn fresh_inventory_samples_only_when_missing_or_stale() {
        let host = Mutex::new(HostSampler::default());
        assert!(fresh_inventory_with(&host, || Err(sysinfo::Error::Unsupported)).is_err());

        let initial = fresh_inventory_with(&host, System::new_all).unwrap();
        assert_eq!(initial.generation, 1);
        assert!(!initial.processes.is_empty());

        let cached = fresh_inventory_with(&host, || panic!("fresh cache must not re-initialize")).unwrap();
        assert_eq!(cached.generation, 1);

        let encoded = serde_json::to_string(&cached).unwrap();
        let decoded: ProcessInventory = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, cached);

        host.lock().unwrap().observation.as_mut().unwrap().at =
            Instant::now() - (MAX_INVENTORY_AGE + Duration::from_secs(1));
        let refreshed = fresh_inventory_with(&host, || panic!("stale host keeps existing System")).unwrap();
        assert_eq!(refreshed.generation, 2);
    }

    #[test]
    fn cumulative_counters_use_the_full_span_across_unknown_refreshes() {
        use std::time::Duration;
        let now = Instant::now();
        let mut counter = CounterTrack::default();
        let mut observe = |value, seconds| {
            counter.observe(value, now + Duration::from_secs(seconds));
            counter.latest
        };
        assert_eq!(observe(0, 0), None);
        assert_eq!(observe(100, 1), None);
        assert_eq!(observe(150, 2), Some(CounterDelta { amount: 50, interval_ms: 1000 }));
        // Failed refresh and real idle activity both leave an ambiguous equal value.
        assert_eq!(observe(150, 3), None);
        assert_eq!(observe(150, 4), None);
        assert_eq!(observe(300, 5), Some(CounterDelta { amount: 150, interval_ms: 3000 }));
        assert_eq!(observe(5, 6), None);
        assert_eq!(observe(25, 7), Some(CounterDelta { amount: 20, interval_ms: 1000 }));
        assert_eq!(observe(0, 8), None);
        assert_eq!(observe(20, 9), None);
        assert_eq!(observe(25, 9), None, "an instantaneous change is not a measurable rate");
        assert_eq!(observe(50, 10), Some(CounterDelta { amount: 30, interval_ms: 1000 }), "the too-soon sample kept the baseline");
    }

    #[test]
    fn paired_io_counters_preserve_real_zero_and_recover_over_the_full_span() {
        use std::time::Duration;
        let now = Instant::now();
        let mut io = IoCounterTrack::default();
        let mut observe = |read_bytes, write_bytes, seconds| {
            io.observe(IoTotals { read_bytes, write_bytes }, now + Duration::from_secs(seconds));
            io.latest
        };
        let delta = |read_bytes, write_bytes, interval_ms| Some(IoDelta {
            amounts: IoTotals { read_bytes, write_bytes }, interval_ms,
        });
        assert_eq!(observe(0, 0, 0), None);
        assert_eq!(observe(400, 0, 1), None);
        assert_eq!(observe(400, 0, 2), None);
        assert_eq!(observe(600, 0, 3), delta(200, 0, 2000));
        assert_eq!(observe(600, 400, 4), delta(0, 400, 1000));
        assert_eq!(observe(500, 500, 5), None, "a reset invalidates both deltas");
        assert_eq!(observe(600, 700, 6), delta(100, 200, 1000));
    }

    #[test]
    fn samples_faster_than_the_minimum_interval_keep_the_baseline() {
        use std::time::Duration;
        let now = Instant::now();
        let half = MINIMUM_CPU_UPDATE_INTERVAL / 2 + Duration::from_millis(1);
        let ms = (half * 2).as_millis() as u64;
        let mut counter = CounterTrack::default();
        counter.observe(100, now);
        counter.observe(110, now + half);
        assert_eq!(counter.latest, None, "too soon to measure");
        counter.observe(120, now + half * 2);
        assert_eq!(counter.latest, Some(CounterDelta { amount: 20, interval_ms: ms }));
        counter.observe(5, now + half * 3);
        assert_eq!(counter.latest, None, "a decrease still resets");
        counter.observe(9, now + half * 4);
        assert_eq!(counter.latest, None);
        counter.observe(15, now + half * 5);
        assert_eq!(counter.latest, Some(CounterDelta { amount: 10, interval_ms: ms }));

        let mut io = IoCounterTrack::default();
        io.observe(IoTotals { read_bytes: 100, write_bytes: 0 }, now);
        io.observe(IoTotals { read_bytes: 150, write_bytes: 10 }, now + half);
        assert_eq!(io.latest, None, "too soon to measure");
        io.observe(IoTotals { read_bytes: 200, write_bytes: 10 }, now + half * 2);
        assert_eq!(io.latest, Some(IoDelta { amounts: IoTotals { read_bytes: 100, write_bytes: 10 }, interval_ms: ms }));
    }

    #[test]
    fn the_busier_resource_sets_the_total_pressure() {
        assert_eq!(from_parts(100, 100, 12, 8, 16_384).percent, 100);
        assert_eq!(from_parts(91, 20, 91, 8, 16_384).label, "Saturated");
        assert_eq!(from_parts(22, 22, 10, 8, 16_384).label, "Low");
    }

    #[test]
    fn cli_processes_map_to_their_agent() {
        assert_eq!(agent_of("codex exec --json"), Some("gpt"));
        assert_eq!(agent_of("/opt/node/bin/claude -p"), Some("claude"));
        assert_eq!(agent_of("node /opt/node/bin/claude -p"), Some("claude"));
        assert_eq!(agent_of("C:\\tools\\agy.exe --print"), Some("gemini"));
        assert_eq!(agent_of("cargo test"), None);
        assert_eq!(agent_of("claude-helper"), None);
    }

    #[test]
    fn percentages_are_bounded_and_rounded() {
        assert_eq!(bounded(-1.0), 0);
        assert_eq!(bounded(42.6), 43);
        assert_eq!(bounded(140.0), 100);
    }

    #[test]
    fn hardware_capacity_is_portable_and_conservative() {
        assert_eq!(capacity(2, 32_768), ("conservative", 1));
        assert_eq!(capacity(16, 4_096), ("conservative", 1));
        assert_eq!(capacity(4, 8_192), ("balanced", 2));
        assert_eq!(capacity(8, 16_384), ("performance", 3));
        assert_eq!(from_parts(92, 92, 40, 12, 32_768).adaptive_mode, "eco");
        assert_eq!(from_parts(30, 30, 20, 12, 32_768).adaptive_mode, "full");
    }
}
