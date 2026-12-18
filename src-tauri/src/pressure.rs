//! Samples live host CPU and memory pressure for the 0-100% header gauge.
//!
//! `sysinfo` uses the native host APIs on macOS, Windows and Linux. Keeping one sampler alive is
//! important: CPU utilization is the difference between two observations, and the UI requests a
//! fresh observation every two seconds.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;
use sysinfo::{Pid, Process, ProcessStatus, ProcessesToUpdate, System, MINIMUM_CPU_UPDATE_INTERVAL};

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
    // Reuse the allocation and record the OS-reported identities before each refresh.
    // A missing PID or changed start time has no comparable CPU/I/O baseline.
    previous_processes: HashMap<(Pid, u64), ProcessCounters>,
}

#[derive(Clone, Copy)]
struct ProcessCounters {
    cpu_ms: u64,
    read_bytes: u64,
    written_bytes: u64,
}

impl From<&Process> for ProcessCounters {
    fn from(process: &Process) -> Self {
        let io = process.disk_usage();
        Self {
            cpu_ms: process.accumulated_cpu_time(),
            read_bytes: io.total_read_bytes,
            written_bytes: io.total_written_bytes,
        }
    }
}

struct ProcessObservation {
    at: Instant,
    at_ms: u64,
    interval_ms: Option<u64>,
}

static HOST: OnceLock<Mutex<HostSampler>> = OnceLock::new();

pub fn sample() -> SystemPressure {
    sample_with(HOST.get_or_init(|| Mutex::new(HostSampler::default())), System::new_all)
}

fn sample_with(host: &Mutex<HostSampler>, initialize: impl FnOnce() -> Result<System, sysinfo::Error>) -> SystemPressure {
    let mut sampler = host.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if sampler.system.is_none() {
        sampler.system = initialize().ok();
    }
    let HostSampler { system, generation, observation, previous_processes } = &mut *sampler;
    let Some(host) = system.as_mut() else {
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        let mut unavailable = from_parts(0, 0, 0, cores, 0);
        unavailable.label = "Unavailable".into();
        return unavailable;
    };
    previous_processes.clear();
    if observation.is_some() {
        previous_processes.extend(
            host.processes().iter()
                .filter(|(_, process)| process.start_time() != 0 && process.thread_kind().is_none())
                .map(|(pid, process)| ((*pid, process.start_time()), ProcessCounters::from(process))),
        );
    }
    host.refresh_cpu_all();
    host.refresh_memory();
    host.refresh_processes(ProcessesToUpdate::All, true);
    let now = Instant::now();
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
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ProcessInventory {
    pub generation: u64,
    pub sampled_at_ms: u64,
    pub interval_ms: Option<u64>,
    pub io_scope: &'static str,
    pub processes: Vec<ProcessInventoryEntry>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ProcessInventoryEntry {
    pub pid: u32,
    pub parent_pid: Option<u32>,
    pub name: String,
    /// Unix seconds as reported by the OS, or None if unavailable.
    pub start_time_secs: Option<u64>,
    /// Percentage of the whole machine, not percentage of one logical CPU.
    pub cpu_percent: Option<f32>,
    pub memory_bytes: Option<u64>,
    /// Byte deltas over the last comparable sample interval. Windows reports all I/O.
    pub io_read_bytes: Option<u64>,
    pub io_write_bytes: Option<u64>,
    pub status: Option<String>,
}

pub fn process_inventory() -> Result<ProcessInventory, String> {
    let sampler = HOST.get_or_init(|| Mutex::new(HostSampler::default()));
    let sampler = sampler.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    inventory_from(&sampler)
}

// A zero cumulative baseline can mean the process has never recorded activity or the
// OS did not supply a counter. Wait for a positive baseline before claiming a delta.
// Deriving from totals also prevents a failed sysinfo refresh from replaying its old delta.
fn observed_delta(previous: u64, current: u64) -> Option<u64> {
    if previous == 0 {
        return None;
    }
    current.checked_sub(previous)
}

fn interval_measurements(
    previous: Option<ProcessCounters>,
    current: ProcessCounters,
    interval_ms: Option<u64>,
    cores: usize,
) -> (Option<f32>, Option<u64>, Option<u64>) {
    let Some((previous, interval)) = previous.zip(interval_ms).filter(|(_, interval)| *interval > 0) else {
        return (None, None, None);
    };
    let cpu_percent = observed_delta(previous.cpu_ms, current.cpu_ms)
        .map(|cpu| (100.0 * cpu as f64 / (interval as f64 * cores.max(1) as f64)).clamp(0.0, 100.0) as f32);
    (
        cpu_percent,
        observed_delta(previous.read_bytes, current.read_bytes),
        observed_delta(previous.written_bytes, current.written_bytes),
    )
}

fn inventory_from(sampler: &HostSampler) -> Result<ProcessInventory, String> {
    let (Some(host), Some(observed)) = (&sampler.system, &sampler.observation) else {
        return Err("The first System Status sample is not available yet.".into());
    };
    let cores = host.cpus().len().max(1);
    let mut processes: Vec<_> = host.processes().iter()
        // sysinfo can also enumerate Linux tasks. Do not list threads as separate processes.
        .filter(|(_, process)| process.thread_kind().is_none())
        .map(|(pid, process)| {
            let start = process.start_time();
            let memory = process.memory();
            let (cpu_percent, io_read_bytes, io_write_bytes) = interval_measurements(
                sampler.previous_processes.get(&(*pid, start)).copied(),
                ProcessCounters::from(process),
                observed.interval_ms,
                cores,
            );
            ProcessInventoryEntry {
                pid: pid.as_u32(),
                parent_pid: process.parent().map(|parent| parent.as_u32()),
                name: process.name().to_string_lossy().chars().filter(|c| !c.is_control()).take(160).collect(),
                start_time_secs: (start != 0).then_some(start),
                cpu_percent,
                memory_bytes: (memory != 0).then_some(memory),
                io_read_bytes,
                io_write_bytes,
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
        io_scope: if cfg!(windows) { "all_io" } else { "disk_io" },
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
    let Ok(host) = System::new_all() else { return 1 };
    capacity(host.cpus().len().max(1), host.total_memory() / (1024 * 1024)).1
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
            "pid", "parent_pid", "name", "start_time_secs", "cpu_percent", "memory_bytes",
            "io_read_bytes", "io_write_bytes", "status",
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
            let current_counters = ProcessCounters::from(state.system.as_ref().unwrap().process(Pid::from_u32(self_pid)).unwrap());
            let previous = state.previous_processes.get(&(Pid::from_u32(self_pid), start)).copied();
            assert_eq!(
                (current.cpu_percent, current.io_read_bytes, current.io_write_bytes),
                interval_measurements(previous, current_counters, second.interval_ms, state.system.as_ref().unwrap().cpus().len())
            );
        }
        // A recycled or unidentifiable PID may have a memory measurement, but no delta.
        state.previous_processes.retain(|(pid, _), _| pid.as_u32() != self_pid);
        let changed = inventory_from(&state).unwrap();
        let row = changed.processes.iter().find(|row| row.pid == self_pid).unwrap();
        assert!(row.cpu_percent.is_none() && row.io_read_bytes.is_none() && row.io_write_bytes.is_none());
    }

    #[test]
    fn cumulative_process_counters_avoid_stale_deltas_and_unavailable_baselines() {
        let before = ProcessCounters { cpu_ms: 100, read_bytes: 400, written_bytes: 0 };
        let after = ProcessCounters { cpu_ms: 150, read_bytes: 400, written_bytes: 900 };
        assert_eq!(interval_measurements(Some(before), after, Some(250), 2), (Some(10.0), Some(0), None));
        // A failed update can leave cached totals unchanged. Never re-use the old positive delta.
        assert_eq!(interval_measurements(Some(after), after, Some(1000), 2), (Some(0.0), Some(0), Some(0)));
        let reset = ProcessCounters { cpu_ms: 5, read_bytes: 10, written_bytes: 1 };
        assert_eq!(interval_measurements(Some(after), reset, Some(500), 2), (None, None, None));
        assert_eq!(interval_measurements(None, after, Some(500), 2), (None, None, None));
        assert_eq!(interval_measurements(Some(before), after, None, 2), (None, None, None));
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
