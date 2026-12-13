//! Crypto-miner evidence readers for the explicit Security Center, on Windows, macOS and Linux.
//!
//! It looks in four places: running processes (program names and command lines), established
//! connections to common mining-pool ports, startup entries (launch agents, systemd units, cron,
//! Run keys, scheduled tasks, startup folders) and miner programs left in a few writable folders.
//! The ordinary readers remain report-only. Separate strict selectors return only exact known-miner
//! process, user-startup and process-correlated pool-connection candidates; Security Center applies
//! its own administrator-owned, reversible quarantine/firewall boundary to those candidates.

use std::collections::BTreeSet;
use std::io::Read;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::startup_check::{Line, Mark};

/// Program names (file stem, lowercase) of common miners and of cryptojacking malware that
/// names itself after its miner.
const MINER_NAMES: &[&str] = &[
    "xmrig", "xmrig-notls", "xmrig-cuda", "xmr-stak", "xmr-stak-rx", "xmrstak", "cpuminer", "cpuminer-opt",
    "minerd", "cgminer", "bfgminer", "ccminer", "ethminer", "nbminer", "t-rex", "phoenixminer", "lolminer",
    "gminer", "teamredminer", "nanominer", "srbminer", "srbminer-multi", "kawpowminer",
    "wildrig", "wildrig-multi", "bminer", "kdevtmpfsi", "kinsing", "xmrminer", "moneroocean",
];

/// Text that only miner command lines and configurations contain: pool URLs, miner-only flags
/// and well-known pool domains.
const MINER_MARKERS: &[&str] = &[
    "stratum+tcp://", "stratum+ssl://", "stratum+tls://", "stratum2+tcp://", "stratum1+tcp://",
    "--donate-level", "--cpu-max-threads-hint", "--randomx-", "nicehash.com", "minexmr.com",
    "supportxmr.com", "moneroocean.stream", "nanopool.org", "2miners.com", "f2pool.com", "hashvault.pro",
    "herominers.com", "unmineable.com", "c3pool.com", "ethermine.org", "xmrpool.eu", "pool.hashvault",
];

/// Remote ports mining pools commonly listen on. A match is only a hint (other services use
/// some of these), so it is reported as a warning, never as a confirmed miner.
const POOL_PORTS: &[u16] = &[3333, 3334, 3357, 4444, 5555, 7777, 9999, 14433, 14444, 45560, 45700];

/// Programs whose command lines often contain other programs' words (searches, shells, editors),
/// so their command lines aren't treated as miner evidence. Their own names still are.
const TEXT_TOOLS: &[&str] = &[
    "grep", "egrep", "fgrep", "rg", "ag", "ack", "findstr", "sh", "bash", "zsh", "fish", "dash", "cmd",
    "powershell", "pwsh", "less", "more", "cat", "vim", "nvim", "nano", "code", "sed", "awk", "git",
    // AI command-line tools, whose arguments can quote miner names while discussing them.
    "node", "claude", "codex", "gemini", "python", "python3", "pythonw", "py",
];

// Cooperative budget between OS operations; an already blocked OS call
// cannot be interrupted by these checks.
const SCAN_TIMEOUT: Duration = Duration::from_secs(30);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_FILE_BYTES: u64 = 512 * 1024;
const MAX_ENTRIES: usize = 4000;
const FOLDER_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_SHOWN: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    /// A running miner, or a startup entry that launches one.
    Confirmed,
    /// Worth a look: a pool-port connection, or a miner program that isn't running.
    Suspicious,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Finding {
    kind: Kind,
    text: String,
}

/// A high-confidence automatic-remediation target. Pool ports, startup text, files that merely
/// share a miner-like name, and marker-only command lines remain evidence for human review.
#[derive(Debug, Clone)]
pub struct RemediationCandidate {
    pub path: PathBuf,
    pub reason: String,
    pub pid: Option<u32>,
}

/// One established outbound connection owned by an exact known miner process.  Common pool ports
/// alone remain low-confidence evidence and are never returned here.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
pub struct NetworkBlockCandidate {
    pub address: IpAddr,
    pub port: u16,
    pub reason: String,
}

fn stem(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name).to_ascii_lowercase();
    match base.strip_suffix(".exe") {
        Some(trimmed) => trimmed.to_string(),
        None => base,
    }
}

/// Whether a program name is a known miner.
fn is_miner_name(name: &str) -> bool {
    let s = stem(name);
    !s.is_empty() && MINER_NAMES.iter().any(|m| stem(m) == s)
}

/// The first miner marker in some text, compared case-insensitively. UTF-16 text (shortcuts,
/// registry exports) is searched too, by dropping its NUL bytes first.
fn marker_in(text: &[u8]) -> Option<&'static str> {
    let folded: Vec<u8> = text.iter().filter(|b| **b != 0).map(u8::to_ascii_lowercase).collect();
    let hay = String::from_utf8_lossy(&folded);
    MINER_MARKERS.iter().copied().find(|m| hay.contains(m)).or_else(|| {
        // A miner's program name as a separate word, e.g. a launch agent that runs ~/xmrig.
        hay.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '.' || c == '_'))
            .find_map(|w| MINER_NAMES.iter().copied().find(|m| stem(m) == stem(w)))
    })
}

fn short(text: &str) -> String {
    const MAX: usize = 120;
    let one = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() <= MAX {
        one
    } else {
        format!("{}…", one.chars().take(MAX).collect::<String>())
    }
}

fn process_findings(deadline: Instant) -> (Vec<Finding>, bool) {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, ThreadKind, UpdateKind};
    if Instant::now() >= deadline {
        return (Vec::new(), false);
    }
    let Ok(mut system) = System::new() else {
        return (Vec::new(), false);
    };
    if Instant::now() >= deadline {
        return (Vec::new(), false);
    }
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing()
            .with_cmd(UpdateKind::Always)
            .with_exe(UpdateKind::Always),
    );
    let own = std::process::id();
    let mut found = Vec::new();
    let mut complete = true;
    for (pid, process) in system.processes() {
        if Instant::now() >= deadline {
            return (found, false);
        }
        if pid.as_u32() == own {
            continue;
        }
        let name = process.name().to_string_lossy().into_owned();
        let exe = process.exe()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let args = process.cmd().iter().skip(1)
            .map(|a| a.to_string_lossy())
            .collect::<Vec<_>>().join(" ");
        let finding = classify_process(pid.as_u32(), &name, &exe, &args);
        complete &= process_metadata_complete(
            &name,
            process.exe().is_some(),
            !process.cmd().is_empty(),
            process.thread_kind() == Some(ThreadKind::Kernel),
            finding.is_some(),
        );
        if let Some(finding) = finding {
            found.push(finding);
        }
    }
    (found, complete && Instant::now() < deadline)
}

/// Re-runs only the strict selector after the evidence scan: a currently running executable whose
/// own file name exactly matches a known miner program. The caller still rejects protected paths,
/// links and signed system software before applying reversible quarantine.
pub fn remediation_candidates() -> Vec<RemediationCandidate> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let mut out = Vec::new();
    if let Ok(mut system) = System::new() {
        system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_exe(UpdateKind::Always),
        );
        for (pid, process) in system.processes() {
            let Some(executable) = process.exe() else {
                continue;
            };
            if executable
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(is_miner_name)
            {
                out.push(RemediationCandidate {
                    path: executable.to_path_buf(),
                    reason: format!(
                        "Running executable has an exact known miner program name (PID {})",
                        pid.as_u32()
                    ),
                    pid: Some(pid.as_u32()),
                });
            }
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out.dedup_by(|a, b| a.path == b.path);
    out
}

/// Startup files in the requesting user's own persistence folders whose bounded contents contain
/// an exact miner program name or mining-protocol marker.  System launch daemons are deliberately
/// excluded from automatic action even during an elevated scan; they remain evidence for review.
/// Security Center moves these files into its reversible administrator-owned vault.
pub fn startup_remediation_candidates() -> Vec<RemediationCandidate> {
    let Some(home) = home().and_then(|path| std::fs::canonicalize(path).ok()) else {
        return Vec::new();
    };
    let deadline = Instant::now() + FOLDER_TIMEOUT;
    let mut files = Vec::new();
    for root in startup_locations() {
        if Instant::now() >= deadline {
            break;
        }
        let Ok(root) = std::fs::canonicalize(root) else {
            continue;
        };
        if !root.starts_with(&home) {
            continue;
        }
        let _ = files_under_until(&root, 2, &mut files, deadline);
    }
    let mut out = Vec::new();
    for path in files {
        if Instant::now() >= deadline {
            break;
        }
        let Ok(metadata) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            continue;
        }
        let (bytes, complete) = read_limited_until(&path, deadline);
        if !complete {
            continue;
        }
        if let Some(marker) = marker_in(&bytes) {
            out.push(RemediationCandidate {
                path,
                reason: format!(
                    "User startup entry contains the exact miner indicator {}",
                    short(marker)
                ),
                pid: None,
            });
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out.dedup_by(|a, b| a.path == b.path);
    out
}

/// Correlates macOS `lsof` process records with established remote endpoints.  A firewall block is
/// proposed only when both sides of the strict rule match: the owning command is an exact known
/// miner name and the public remote endpoint uses a known mining-pool port.
#[cfg(target_os = "macos")]
pub fn network_remediation_candidates() -> Vec<NetworkBlockCandidate> {
    let Ok(bytes) = run_until(
        Path::new("/usr/sbin/lsof"),
        &["-nP", "-iTCP", "-sTCP:ESTABLISHED", "-Fpcn"],
        Instant::now() + COMMAND_TIMEOUT,
    ) else {
        return Vec::new();
    };
    parse_lsof_network_candidates(&String::from_utf8_lossy(&bytes))
}

#[cfg(any(target_os = "macos", test))]
fn parse_lsof_network_candidates(text: &str) -> Vec<NetworkBlockCandidate> {
    let mut command = String::new();
    let mut out = BTreeSet::new();
    for line in text.lines() {
        match line.chars().next() {
            Some('p') => command.clear(),
            Some('c') => command = line[1..].to_string(),
            Some('n') if is_miner_name(&command) => {
                let Some(remote) = line[1..].rsplit_once("->").map(|(_, remote)| remote) else {
                    continue;
                };
                let Some((address, port)) = split_address(remote) else {
                    continue;
                };
                if is_public(address) && POOL_PORTS.contains(&port) {
                    out.insert((address, port, command.clone()));
                }
            }
            _ => {}
        }
    }
    out.into_iter()
        .map(|(address, port, command)| NetworkBlockCandidate {
            address,
            port,
            reason: format!(
                "Known miner process {} has an established mining-pool connection",
                short(&command)
            ),
        })
        .collect()
}

#[cfg(not(target_os = "macos"))]
pub fn network_remediation_candidates() -> Vec<NetworkBlockCandidate> {
    Vec::new()
}

/// Whether this process supplied enough metadata to apply every process rule.
///
/// Ordinary processes have at least one command-line element even when they
/// have no arguments. An empty vector therefore means unavailable metadata,
/// except for Linux kernel threads. Text/AI tools intentionally do not have
/// their arguments inspected, but their executable is still required because
/// it can independently identify a miner. A confirmed finding cannot be hidden
/// by missing fields, so it does not make the process scan incomplete.
fn process_metadata_complete(
    name: &str,
    has_executable: bool,
    has_command: bool,
    kernel_thread: bool,
    confirmed: bool,
) -> bool {
    confirmed
        || kernel_thread
        || (has_executable
            && (has_command || TEXT_TOOLS.contains(&stem(name).as_str())))
}

fn classify_process(pid: u32, name: &str, exe: &str, args: &str) -> Option<Finding> {
    let label = if exe.is_empty() { name.to_string() } else { exe.to_string() };
    if is_miner_name(name) || (!exe.is_empty() && is_miner_name(exe)) {
        return Some(Finding { kind: Kind::Confirmed, text: format!("running miner {label} (PID {pid})") });
    }
    if TEXT_TOOLS.contains(&stem(name).as_str()) {
        return None;
    }
    let marker = MINER_MARKERS.iter().find(|m| args.to_ascii_lowercase().contains(*m))?;
    Some(Finding {
        kind: Kind::Confirmed,
        text: format!("{label} (PID {pid}) runs with miner setting \"{marker}\""),
    })
}

/// Captures a bounded amount of output without requiring the caller to join a
/// reader thread. A descendant retaining a pipe cannot extend the caller's wait.
fn capture_output(
    reader: impl Read + Send + 'static,
    limit: u64,
) -> std::sync::mpsc::Receiver<std::io::Result<Vec<u8>>> {
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let result = reader.take(limit + 1).read_to_end(&mut bytes).and_then(|_| {
            if bytes.len() as u64 > limit {
                Err(std::io::Error::other("command output limit exceeded"))
            } else {
                Ok(bytes)
            }
        });
        let _ = sender.send(result);
    });
    receiver
}

fn collected_output(
    receiver: std::sync::mpsc::Receiver<std::io::Result<Vec<u8>>>,
    program: &str,
    deadline: Instant,
) -> Result<Vec<u8>, String> {
    receiver
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .map_err(|_| format!("{program}: output did not finish before deadline"))?
        .map_err(|error| format!("{program}: {error}"))
}

/// Runs only the read-only command requested by the scanner. Failed commands,
/// unreadable output and timeouts all mean incomplete scan coverage.
#[cfg(test)]
fn run(program: &str, args: &[&str]) -> Result<Vec<u8>, String> {
    run_until(Path::new(program), args, Instant::now() + COMMAND_TIMEOUT)
}

fn run_until(
    program: &Path,
    args: &[&str],
    scan_deadline: Instant,
) -> Result<Vec<u8>, String> {
    const MAX_COMMAND_BYTES: u64 = 8 * 1024 * 1024;

    let label = program.display().to_string();
    let deadline = scan_deadline.min(Instant::now() + COMMAND_TIMEOUT);
    if Instant::now() >= deadline {
        return Err(format!("{label} timed out before launch"));
    }

    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }

    let mut child = command.spawn().map_err(|error| format!("{label}: {error}"))?;
    let stdout = capture_output(
        child.stdout.take().expect("piped command stdout"),
        MAX_COMMAND_BYTES,
    );
    let stderr = capture_output(
        child.stderr.take().expect("piped command stderr"),
        MAX_COMMAND_BYTES,
    );

    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{label}: {error}"));
            }
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("{label} timed out"));
        }
        std::thread::sleep(
            Duration::from_millis(25)
                .min(deadline.saturating_duration_since(Instant::now())),
        );
    };

    let output = collected_output(stdout, &label, deadline)?;
    let errors = collected_output(stderr, &label, deadline)?;
    if !status.success() {
        return Err(format!(
            "{label}: {status}: {}",
            short(&String::from_utf8_lossy(&errors)),
        ));
    }
    Ok(output)
}

/// A native OS tool used by the scan. Security checks must not execute a same-named program
/// from the working directory or a writable PATH entry.
#[cfg(windows)]
fn system_tool(name: &str) -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

    let mut directory = vec![0_u16; 32_768];
    // SAFETY: `directory` is writable for the length passed to the Windows API.
    let length = unsafe { GetSystemDirectoryW(directory.as_mut_ptr(), directory.len() as u32) };
    let length = usize::try_from(length).ok()?;
    if length == 0 || length >= directory.len() {
        return None;
    }
    Some(PathBuf::from(OsString::from_wide(&directory[..length])).join(name))
}

#[cfg(target_os = "macos")]
fn system_tool(name: &str) -> Option<PathBuf> {
    Some(Path::new("/usr/sbin").join(name))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn system_tool(_name: &str) -> Option<PathBuf> {
    None
}

fn run_system_tool(
    name: &str,
    args: &[&str],
    deadline: Instant,
) -> Result<Vec<u8>, String> {
    let program = system_tool(name).ok_or_else(|| format!("couldn't locate system {name}"))?;
    run_until(&program, args, deadline)
}

/// The remote IP address and port in a netstat address, in any of the forms
/// `1.2.3.4:443`, `[2001:db8::1]:443` (Windows) and `1.2.3.4.443`, `2001:db8::1.443` (macOS/BSD).
fn split_address(address: &str) -> Option<(IpAddr, u16)> {
    let (host, port) = if let Some(rest) = address.strip_prefix('[') {
        let (host, port) = rest.split_once("]:")?;
        (host, port)
    } else if address.matches(':').count() == 1 {
        address.split_once(':')?
    } else {
        address.rsplit_once('.')?
    };
    let host = host.split('%').next()?;
    Some((host.parse().ok()?, port.parse().ok()?))
}

/// Established remote endpoints in `netstat` output (Windows `-ano`, macOS `-an`).
fn parse_netstat(text: &str) -> Vec<(IpAddr, u16)> {
    text.lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let state = fields.iter().position(|f| f.eq_ignore_ascii_case("ESTABLISHED"))?;
            split_address(fields.get(state.checked_sub(1)?)?)
        })
        .collect()
}

/// Established remote endpoints in Linux `/proc/net/tcp` or `/proc/net/tcp6`.
fn parse_proc_net(text: &str) -> Vec<(IpAddr, u16)> {
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.get(3) != Some(&"01") {
                return None;
            }
            let (host, port) = fields.get(2)?.split_once(':')?;
            let port = u16::from_str_radix(port, 16).ok()?;
            let ip = match host.len() {
                8 => IpAddr::from(u32::from_str_radix(host, 16).ok()?.swap_bytes().to_be_bytes()),
                32 => {
                    let mut bytes = [0u8; 16];
                    for (i, chunk) in bytes.chunks_mut(4).enumerate() {
                        let word = u32::from_str_radix(&host[i * 8..i * 8 + 8], 16).ok()?;
                        chunk.copy_from_slice(&word.swap_bytes().to_be_bytes());
                    }
                    IpAddr::from(bytes)
                }
                _ => return None,
            };
            Some((ip, port))
        })
        .collect()
}

/// Whether an address is on the public internet (pools are; LAN devices such as adb on 5555 aren't).
fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let shared = v4.octets()[0] == 100 && (64..128).contains(&v4.octets()[1]);
            !(v4.is_private() || v4.is_loopback() || v4.is_link_local() || v4.is_unspecified() || shared)
        }
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => is_public(IpAddr::V4(v4)),
            None => {
                let first = v6.segments()[0];
                !(v6.is_loopback() || v6.is_unspecified() || first & 0xfe00 == 0xfc00 || first & 0xffc0 == 0xfe80)
            }
        },
    }
}

fn pool_connections(endpoints: &[(IpAddr, u16)]) -> Vec<Finding> {
    let unique: BTreeSet<_> =
        endpoints.iter().filter(|(ip, port)| POOL_PORTS.contains(port) && is_public(*ip)).collect();
    unique
        .into_iter()
        .map(|(ip, port)| Finding {
            kind: Kind::Suspicious,
            text: format!("connection to {ip} on port {port}, a common mining-pool port"),
        })
        .collect()
}

fn connection_findings(deadline: Instant) -> (Vec<Finding>, bool) {
    let mut endpoints = Vec::new();
    let mut complete = true;
    if cfg!(target_os = "linux") {
        for file in ["/proc/net/tcp", "/proc/net/tcp6"] {
            let (bytes, source_complete) = read_limited_until(Path::new(file), deadline);
            complete &= source_complete;
            endpoints.extend(parse_proc_net(&String::from_utf8_lossy(&bytes)));
        }
    } else {
        let protocols: &[&str] = if cfg!(windows) {
            &["TCP", "TCPv6"]
        } else {
            &["tcp"]
        };
        let program = if cfg!(windows) { "netstat.exe" } else { "netstat" };
        for &protocol in protocols {
            match run_system_tool(program, &["-an", "-p", protocol], deadline) {
                Ok(bytes) => {
                    endpoints.extend(parse_netstat(&String::from_utf8_lossy(&bytes)));
                }
                Err(_) => complete = false,
            }
        }
    }
    let findings = pool_connections(&endpoints);
    (findings, complete && Instant::now() < deadline)
}

fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from)
}

/// Folders and files that start programs automatically.
fn startup_locations() -> Vec<PathBuf> {
    let home = home();
    let in_home = |p: &str| home.as_ref().map(|h| h.join(p));
    let mut out: Vec<Option<PathBuf>> = Vec::new();
    if cfg!(target_os = "macos") {
        out.extend([
            in_home("Library/LaunchAgents"),
            Some("/Library/LaunchAgents".into()),
            Some("/Library/LaunchDaemons".into()),
        ]);
    } else if cfg!(windows) {
        out.extend([
            env_path("APPDATA").map(|p| p.join(r"Microsoft\Windows\Start Menu\Programs\Startup")),
            env_path("ProgramData").map(|p| p.join(r"Microsoft\Windows\Start Menu\Programs\StartUp")),
        ]);
    } else {
        out.extend([
            in_home(".config/autostart"),
            in_home(".config/systemd/user"),
            in_home(".bashrc"),
            in_home(".profile"),
            Some("/etc/systemd/system".into()),
            Some("/etc/cron.d".into()),
            Some("/etc/crontab".into()),
            Some("/etc/rc.local".into()),
            Some("/var/spool/cron".into()),
            Some("/etc/xdg/autostart".into()),
        ]);
    }
    out.into_iter().flatten().collect()
}

/// Regular files within the requested depth. Bounds count directories and failed
/// entries too. A false result means the requested coverage was incomplete.
/// The root may be a link; links encountered underneath it are not followed.
#[cfg(test)]
fn files_under(root: &Path, depth: usize, out: &mut Vec<PathBuf>) -> bool {
    files_under_until(root, depth, out, Instant::now() + FOLDER_TIMEOUT)
}

fn files_under_until(
    root: &Path,
    depth: usize,
    out: &mut Vec<PathBuf>,
    deadline: Instant,
) -> bool {
    let mut budget = WalkBudget {
        remaining: MAX_ENTRIES,
        deadline: deadline.min(Instant::now() + FOLDER_TIMEOUT),
    };
    if !budget.available() {
        return false;
    }
    let root = match std::fs::symlink_metadata(root) {
        Ok(meta) if meta.file_type().is_symlink() => {
            match std::fs::canonicalize(root) {
                Ok(path) => path,
                Err(_) => return false,
            }
        }
        Ok(_) => root.to_path_buf(),
        Err(error) => return error.kind() == std::io::ErrorKind::NotFound,
    };
    walk(&root, depth, out, &mut budget)
}

struct WalkBudget {
    remaining: usize,
    deadline: Instant,
}

impl WalkBudget {
    fn available(&self) -> bool {
        self.remaining > 0 && Instant::now() < self.deadline
    }
}

fn walk(
    path: &Path,
    depth: usize,
    out: &mut Vec<PathBuf>,
    budget: &mut WalkBudget,
) -> bool {
    if !budget.available() {
        return false;
    }
    budget.remaining -= 1;
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(error) => return error.kind() == std::io::ErrorKind::NotFound,
    };
    if meta.file_type().is_symlink() {
        return true;
    }
    if meta.is_file() {
        out.push(path.to_path_buf());
        return true;
    }
    if !meta.is_dir() || depth == 0 {
        return true;
    }
    let mut entries = match std::fs::read_dir(path) {
        Ok(entries) => entries,
        Err(_) => return false,
    };
    let mut complete = true;
    loop {
        // Check before advancing the iterator, including after a child
        // exhausts the shared budget.
        if !budget.available() {
            return false;
        }
        let Some(entry) = entries.next() else {
            return complete;
        };
        match entry {
            Ok(entry) => {
                if !walk(&entry.path(), depth - 1, out, budget) {
                    complete = false;
                }
            }
            Err(_) => {
                budget.remaining -= 1;
                complete = false;
            }
        }
    }
}

#[cfg(test)]
#[allow(dead_code)]
fn read_limited(path: &Path) -> Option<Vec<u8>> {
    let (bytes, complete) =
        read_limited_until(path, Instant::now() + FOLDER_TIMEOUT);
    complete.then_some(bytes)
}

/// Retain inspected bytes even when the size, time or read limit is reached.
fn read_limited_until(path: &Path, deadline: Instant) -> (Vec<u8>, bool) {
    let mut bytes = Vec::new();
    if Instant::now() >= deadline {
        return (bytes, false);
    }
    let Ok(mut file) = std::fs::File::open(path) else {
        return (bytes, false);
    };
    let mut buffer = [0_u8; 8192];
    loop {
        if Instant::now() >= deadline {
            return (bytes, false);
        }
        let room = ((MAX_FILE_BYTES + 1) - bytes.len() as u64)
            .min(buffer.len() as u64) as usize;
        match file.read(&mut buffer[..room]) {
            Ok(0) => return (bytes, Instant::now() < deadline),
            Ok(count) => {
                bytes.extend_from_slice(&buffer[..count]);
                if bytes.len() as u64 > MAX_FILE_BYTES {
                    bytes.truncate(MAX_FILE_BYTES as usize);
                    return (bytes, false);
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return (bytes, false),
        }
    }
}

/// Findings in startup entries, and the parts that couldn't be read.
fn startup_findings(deadline: Instant) -> (Vec<Finding>, Vec<&'static str>) {
    let mut unread = Vec::new();
    let mut files = Vec::new();
    // A separate budget per location, so a crowded systemd folder can't hide cron or autostart.
    for location in startup_locations() {
        let mut here = Vec::new();
        if !files_under_until(&location, 3, &mut here, deadline)
            && !unread.contains(&"startup folders (limit reached or unreadable path)")
        {
            unread.push("startup folders (limit reached or unreadable path)");
        }
        files.extend(here);
    }
    let mut found = Vec::new();
    for path in &files {
        if Instant::now() >= deadline {
            if !unread.contains(&"startup files (limit reached or unreadable file)") {
                unread.push("startup files (limit reached or unreadable file)");
            }
            break;
        }
        let (bytes, complete) = read_limited_until(path, deadline);
        if !complete
            && !unread.contains(&"startup files (limit reached or unreadable file)")
        {
            unread.push("startup files (limit reached or unreadable file)");
        }
        if let Some(marker) = marker_in(&bytes) {
            found.push(Finding {
                kind: Kind::Confirmed,
                text: format!("startup entry {} mentions \"{marker}\"", path.display()),
            });
        }
    }
    #[cfg(windows)]
    {
        let (entries, complete) = crate::miner_scan_registry::entries(deadline);
        for (label, bytes) in entries {
            if let Some(marker) = marker_in(&bytes) {
                found.push(Finding {
                    kind: Kind::Confirmed,
                    text: format!("Run key {label} mentions \"{marker}\""),
                });
            }
        }
        if !complete {
            unread.push("Run keys");
        }
        match run_system_tool("schtasks.exe", &["/query", "/fo", "csv", "/v", "/nh"], deadline) {
            Ok(out) => found.extend(String::from_utf8_lossy(&out).lines().filter_map(|l| {
                let marker = marker_in(l.as_bytes())?;
                let task = l.split("\",\"").nth(1).unwrap_or("?");
                Some(Finding { kind: Kind::Confirmed, text: format!("scheduled task {task} mentions \"{marker}\"") })
            })),
            Err(_) => unread.push("scheduled tasks"),
        }
    }
    (found, unread)
}

/// Writable folders where downloaded or dropped miners usually sit.
/// Each with how many folders deep to look; the home folder itself only at its top level.
fn drop_locations() -> Vec<(PathBuf, usize)> {
    let home = home();
    let mut out: Vec<(Option<PathBuf>, usize)> =
        vec![(Some(std::env::temp_dir()), 2), (home.clone(), 1), (home.as_ref().map(|h| h.join("Downloads")), 2)];
    if cfg!(windows) {
        out.extend([
            (env_path("APPDATA"), 2),
            (env_path("LOCALAPPDATA"), 2),
            (env_path("PUBLIC"), 2),
            (env_path("ProgramData"), 2),
        ]);
    } else {
        out.extend([(Some("/tmp".into()), 2), (Some("/var/tmp".into()), 2), (Some("/dev/shm".into()), 2)]);
    }
    let mut seen = BTreeSet::new();
    out.into_iter().filter_map(|(p, depth)| Some((p?, depth))).filter(|(p, _)| seen.insert(p.clone())).collect()
}

fn file_findings(deadline: Instant) -> (Vec<Finding>, bool) {
    let mut files = Vec::new();
    let mut complete = true;
    // Each location has its own budget, so crowded TEMP cannot hide Downloads.
    for (location, depth) in drop_locations() {
        let mut here = Vec::new();
        if !files_under_until(&location, depth, &mut here, deadline) {
            complete = false;
        }
        files.extend(here);
    }
    let findings = files
        .into_iter()
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(is_miner_name))
        .map(|p| Finding {
            kind: Kind::Suspicious,
            text: format!("miner program at {}", p.display()),
        })
        .collect();
    (findings, complete)
}

/// The report line(s) for a finished scan. `unread` names the parts that couldn't be checked.
fn summarize(mut findings: Vec<Finding>, unread: &[&str]) -> Vec<Line> {
    findings.sort();
    findings.dedup();
    let scope = "processes, pool connections, startup entries, common folders";
    let mut lines = Vec::new();
    if findings.is_empty() {
        if unread.is_empty() {
            lines.push(Line {
                mark: Mark::Ok,
                text: format!("Crypto-miner scan: nothing found ({scope})."),
            });
        } else {
            lines.push(Line {
                mark: Mark::Info,
                text: "Crypto-miner scan: no indicators found in checked areas; coverage incomplete.".into(),
            });
        }
    } else {
        let confirmed = findings.iter().any(|f| f.kind == Kind::Confirmed);
        // Process names, task names and paths are untrusted local text. Keep them on one bounded
        // report line so a crafted name cannot inject a fake startup-check result.
        let shown: Vec<String> = findings.iter().take(MAX_SHOWN).map(|f| short(&f.text)).collect();
        let more = findings.len().saturating_sub(MAX_SHOWN);
        let more = if more > 0 { format!("; and {more} more") } else { String::new() };
        lines.push(Line {
            mark: if confirmed { Mark::Bad } else { Mark::Warn },
            text: format!(
                "Crypto-miner scan: {} {} found: {}{more}. Nothing was stopped or removed.",
                findings.len(),
                if confirmed { "sign(s) of a miner" } else { "item(s) to check" },
                shown.join("; ")
            ),
        });
    }
    if !unread.is_empty() {
        lines.push(Line { mark: Mark::Info, text: format!("Crypto-miner scan couldn't check: {}.", unread.join(", ")) });
    }
    lines
}

#[cfg(test)]
fn lines_until(deadline: Instant) -> Vec<Line> {
    lines_until_with_progress(deadline, &mut |_, _, _| {})
}

/// Runs the bounded read-only scan and reports which evidence source is active. The OS readers do
/// not expose byte-level progress, so current-task progress moves at each evidence boundary.
pub fn lines_with_progress(mut progress: impl FnMut(&str, u8, u8)) -> Vec<Line> {
    lines_until_with_progress(Instant::now() + SCAN_TIMEOUT, &mut progress)
}

fn lines_until_with_progress(
    deadline: Instant,
    progress: &mut impl FnMut(&str, u8, u8),
) -> Vec<Line> {
    let mut findings = Vec::new();
    let mut unread = Vec::new();

    progress("Running processes", 0, 0);
    let (processes, processes_complete) = process_findings(deadline);
    findings.extend(processes);
    if !processes_complete {
        unread.push("running processes");
    }
    progress("Running processes", 25, 100);

    progress("Active network connections", 25, 0);
    let (connections, connections_complete) = connection_findings(deadline);
    findings.extend(connections);
    if !connections_complete {
        unread.push("network connections");
    }
    progress("Active network connections", 50, 100);

    progress("Startup and persistence entries", 50, 0);
    let (startup, startup_unread) = startup_findings(deadline);
    findings.extend(startup);
    unread.extend(startup_unread);
    progress("Startup and persistence entries", 75, 100);

    progress("Common drop folders", 75, 0);
    let (files, files_complete) = file_findings(deadline);
    findings.extend(files);
    if !files_complete {
        unread.push("common folders (limit reached or unreadable path)");
    }
    if Instant::now() >= deadline {
        unread.push("scan time budget reached");
    }
    progress("Common drop folders", 100, 100);
    summarize(findings, &unread)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_blocks_require_both_a_known_miner_owner_and_pool_endpoint() {
        let candidates = parse_lsof_network_candidates(
            "p10\ncxmrig\nn127.0.0.1:50000->203.0.113.8:3333\n\
             p11\ncSafari\nn127.0.0.1:50001->203.0.113.9:3333\n\
             p12\ncxmrig\nn127.0.0.1:50002->203.0.113.10:443\n",
        );
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].address.to_string(), "203.0.113.8");
        assert_eq!(candidates[0].port, 3333);
    }

    #[test]
    fn expired_scan_reports_incomplete_coverage() {
        let report = lines_until(Instant::now());
        assert_eq!(report[0].mark, Mark::Info);
        assert!(report[0].text.contains("coverage incomplete"));
        assert!(report.iter().all(|line| line.mark != Mark::Ok));
        assert!(report.iter().any(|line| line.text.contains("scan time budget")));
    }

    #[test]
    fn limited_reads_retain_indicators_and_report_incomplete_coverage() {
        let temp = std::env::temp_dir();
        let path = temp.join(format!(
            "miner-scan-read-{}-{}.tmp",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(),
        ));
        assert_eq!(path.parent(), Some(temp.as_path()));
        let mut content = b"stratum+tcp://pool.example:3333\n".to_vec();
        content.resize(MAX_FILE_BYTES as usize + 1, b' ');
        std::fs::write(&path, &content).unwrap();

        let (bytes, complete) =
            read_limited_until(&path, Instant::now() + Duration::from_secs(30));
        assert!(!complete);
        assert_eq!(bytes.len(), MAX_FILE_BYTES as usize);
        assert!(marker_in(&bytes).is_some());

        let (expired_bytes, expired_complete) =
            read_limited_until(&path, Instant::now());
        assert!(!expired_complete);
        assert!(expired_bytes.is_empty());

        std::fs::write(&path, b"ordinary startup entry").unwrap();
        let (small, small_complete) =
            read_limited_until(&path, Instant::now() + Duration::from_secs(30));
        assert!(small_complete);
        assert_eq!(small, b"ordinary startup entry");
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn command_capture_rejects_truncated_and_unreadable_output() {
        let small = capture_output(std::io::Cursor::new(b"abc".to_vec()), 4);
        assert_eq!(
            small.recv_timeout(Duration::from_secs(5)).unwrap().unwrap(),
            b"abc",
        );

        let oversized = capture_output(std::io::Cursor::new(b"abcde".to_vec()), 4);
        assert!(oversized
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .is_err());

        struct BrokenReader;
        impl Read for BrokenReader {
            fn read(&mut self, _buffer: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("deliberate read failure"))
            }
        }
        let broken = capture_output(BrokenReader, 4);
        assert!(broken
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .is_err());
    }

    #[test]
    fn failed_command_is_not_treated_as_an_empty_success() {
        #[cfg(windows)]
        let result = run(
            "cmd.exe",
            &["/d", "/c", "echo scanner-test-failure 1>&2 & exit /b 7"],
        );
        #[cfg(not(windows))]
        let result = run(
            "sh",
            &["-c", "printf scanner-test-failure >&2; exit 7"],
        );
        let error = result.unwrap_err();
        assert!(error.contains("7"), "{error}");
        assert!(error.contains("scanner-test-failure"), "{error}");
    }

    #[test]
    fn expired_command_deadline_prevents_launch() {
        let error = run_until(
            Path::new("consilium-nonexistent-deadline-test-program"),
            &[],
            Instant::now(),
        ).unwrap_err();
        assert!(error.contains("timed out before launch"), "{error}");
    }

    #[test]
    fn system_tools_do_not_use_the_process_search_path() {
        if cfg!(any(windows, target_os = "macos")) {
            let tool = system_tool(if cfg!(windows) { "netstat.exe" } else { "netstat" })
                .expect("native system directory");
            assert!(tool.is_absolute(), "{tool:?}");
        }
    }

    #[test]
    fn empty_directories_exhaust_budget_without_hiding_other_locations() {
        let temp = std::env::temp_dir();
        let base = temp.join(format!(
            "miner-scan-bounds-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        assert_eq!(base.parent(), Some(temp.as_path()));
        std::fs::create_dir(&base).unwrap();
        let crowded = base.join("crowded");
        let other = base.join("other");
        std::fs::create_dir(&crowded).unwrap();
        std::fs::create_dir(&other).unwrap();
        for index in 0..16 {
            std::fs::create_dir(crowded.join(format!("empty-{index}"))).unwrap();
        }
        std::fs::write(other.join("xmrig"), b"").unwrap();

        let mut found = Vec::new();
        let mut budget = WalkBudget {
            remaining: 4,
            deadline: Instant::now() + Duration::from_secs(30),
        };
        assert!(!walk(&crowded, 2, &mut found, &mut budget));
        assert_eq!(budget.remaining, 0);
        assert!(found.is_empty());

        let mut expired = WalkBudget {
            remaining: 100,
            deadline: Instant::now(),
        };
        assert!(!walk(&other, 2, &mut found, &mut expired));
        assert_eq!(expired.remaining, 100);
        assert!(found.is_empty());

        let mut fresh = WalkBudget {
            remaining: 100,
            deadline: Instant::now() + Duration::from_secs(30),
        };
        assert!(walk(&other, 2, &mut found, &mut fresh));
        assert_eq!(found, vec![other.join("xmrig")]);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn miner_names_match_across_platform_spellings() {
        assert!(is_miner_name("xmrig"));
        assert!(is_miner_name("XMRig.exe"));
        assert!(is_miner_name(r"D:\Games\Cache\xmrig.exe"));
        assert!(is_miner_name("/tmp/kdevtmpfsi"));
        assert!(!is_miner_name("Consilium"));
        assert!(!is_miner_name("xmrig-notes.txt"));
        assert!(!is_miner_name(""));
    }

    #[test]
    fn processes_are_flagged_by_name_or_miner_arguments_but_not_searches() {
        assert_eq!(classify_process(7, "xmrig", "/opt/xmrig", "").unwrap().kind, Kind::Confirmed);
        let hidden = classify_process(8, "svchost.exe", "", "-o stratum+tcp://pool.example:3333 -u wallet");
        assert!(hidden.unwrap().text.contains("stratum+tcp://"));
        // Someone searching for miners, or an AI grepping the source, isn't a miner.
        assert!(classify_process(9, "rg", "/usr/bin/rg", "stratum+tcp:// src").is_none());
        assert!(classify_process(10, "bash", "/bin/bash", "-c grep --donate-level x").is_none());
        assert!(classify_process(12, "python3", "", "server.py --port 3333").is_none());
        for name in ["python.exe", "python3", "pythonw.exe", "py.exe"] {
            assert!(classify_process(
                13, name, "", "-c print('stratum+tcp://pool.example:3333')"
            ).is_none(), "{name}");
        }
        assert_eq!(
            classify_process(14, "xmrig.exe", "", "").unwrap().kind,
            Kind::Confirmed
        );
    }

    #[test]
    fn unavailable_process_metadata_makes_coverage_incomplete_except_exempt_cases() {
        assert!(!process_metadata_complete("worker", true, false, false, false));
        assert!(!process_metadata_complete("worker", false, true, false, false));
        // One command-line element is a legitimate process with no arguments.
        assert!(process_metadata_complete("worker", true, true, false, false));
        // Linux kernel threads legitimately have neither executable nor command line.
        assert!(process_metadata_complete("kworker", false, false, true, false));
        // Text-tool arguments are intentionally excluded from miner-marker matching,
        // but its executable can still independently identify a miner.
        assert!(process_metadata_complete("python3", true, false, false, false));
        let complete = process_metadata_complete("python3", false, true, false, false);
        assert!(!complete);
        let unread = if complete { Vec::new() } else { vec!["running processes"] };
        let report = summarize(Vec::new(), &unread);
        assert_eq!(report[0].mark, Mark::Info);
        assert!(report[0].text.contains("coverage incomplete"));
        assert!(!report[0].text.contains("nothing found"));
        // A known miner is already detected even when protected metadata is absent.
        assert!(process_metadata_complete("xmrig", false, false, false, true));
    }

    #[test]
    fn markers_are_found_in_plain_and_utf16_text() {
        assert_eq!(marker_in(b"<string>/opt/.x/xmrig</string>"), Some("xmrig"));
        assert_eq!(marker_in(b"ExecStart=/usr/bin/foo -o STRATUM+TCP://p:1"), Some("stratum+tcp://"));
        let utf16: Vec<u8> = "C:\\t\\XMRig.exe".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(marker_in(&utf16), Some("xmrig"));
        assert_eq!(marker_in(b"ProgramArguments /usr/bin/backupd --daily"), None);
        assert_eq!(marker_in(b"a miner, miners and mining are words, not programs"), None);
    }

    #[test]
    fn netstat_addresses_parse_on_windows_and_macos() {
        let windows = "  TCP    192.168.1.5:50312      45.9.1.2:3333        ESTABLISHED     4120\n  \
                       TCP    [2001:db8::5]:50313   [2a01:4f8::1]:14444  ESTABLISHED     4121\n  \
                       TCP    0.0.0.0:135            0.0.0.0:0              LISTENING       900\n";
        assert_eq!(
            parse_netstat(windows),
            vec![("45.9.1.2".parse().unwrap(), 3333), ("2a01:4f8::1".parse().unwrap(), 14444)]
        );
        let mac = "tcp4       0      0  192.168.1.5.50312      45.9.1.2.4444          ESTABLISHED\n\
                   tcp6       0      0  fe80::1%lo0.52000      2a01:4f8::1.7777       ESTABLISHED\n\
                   tcp4       0      0  *.22                   *.*                    LISTEN\n";
        assert_eq!(
            parse_netstat(mac),
            vec![("45.9.1.2".parse().unwrap(), 4444), ("2a01:4f8::1".parse().unwrap(), 7777)]
        );
    }

    #[test]
    fn linux_proc_net_tcp_parses_established_ipv4_and_ipv6() {
        let tcp = "  sl  local_address rem_address   st\n   \
                   0: 0100007F:0CEA 0201092D:0D05 01 00000000:00000000\n   \
                   1: 0100007F:0CEA 0201092D:0D05 0A 00000000:00000000\n";
        assert_eq!(parse_proc_net(tcp), vec![("45.9.1.2".parse().unwrap(), 3333)]);
        let tcp6 = "  sl  local remote st\n   \
                    0: 00000000000000000000000001000000:1F90 0000000000000000FFFF00000201092D:115C 01 0\n";
        assert_eq!(parse_proc_net(tcp6), vec![("::ffff:45.9.1.2".parse().unwrap(), 4444)]);
    }

    #[test]
    fn only_public_pool_port_connections_are_reported() {
        let endpoints = [
            ("45.9.1.2".parse().unwrap(), 3333),
            ("45.9.1.2".parse().unwrap(), 3333),
            ("192.168.1.20".parse().unwrap(), 5555),
            ("100.64.0.7".parse().unwrap(), 4444),
            ("::1".parse().unwrap(), 7777),
            ("8.8.8.8".parse().unwrap(), 443),
        ];
        let found = pool_connections(&endpoints);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].kind, Kind::Suspicious);
        assert!(found[0].text.contains("45.9.1.2 on port 3333"));
    }

    #[test]
    fn linked_roots_are_scanned_but_links_inside_are_not_followed() {
        let base = std::env::temp_dir().join(format!("miner-scan-test-{}", std::process::id()));
        let real = base.join("real");
        std::fs::create_dir_all(real.join("sub")).unwrap();
        std::fs::write(real.join("sub").join("xmrig"), b"").unwrap();
        let mut found = Vec::new();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&real, base.join("root-link")).unwrap();
            std::os::unix::fs::symlink(real.join("sub"), real.join("inner-link")).unwrap();
            files_under(&base.join("root-link"), 2, &mut found);
            assert_eq!(found.len(), 1, "{found:?}");
        }
        #[cfg(not(unix))]
        {
            files_under(&real, 2, &mut found);
            assert_eq!(found.len(), 1, "{found:?}");
        }
        assert!(found[0].ends_with("xmrig"));
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn summary_marks_severity_caps_details_and_never_claims_removal() {
        let clean = summarize(Vec::new(), &[]);
        assert_eq!(clean.len(), 1);
        assert_eq!(clean[0].mark, Mark::Ok);

        let partial = summarize(Vec::new(), &["common folders"]);
        assert_eq!(partial[0].mark, Mark::Info);
        assert!(partial[0].text.contains("coverage incomplete"));
        assert!(partial[1].text.contains("common folders"));

        let hint = summarize(vec![Finding { kind: Kind::Suspicious, text: "x".into() }], &["network connections"]);
        assert_eq!(hint[0].mark, Mark::Warn);
        assert_eq!(hint[1].mark, Mark::Info);
        assert!(hint[1].text.contains("network connections"));

        let many: Vec<Finding> =
            (0..6).map(|i| Finding { kind: Kind::Confirmed, text: format!("item {i}") }).collect();
        let bad = summarize(many, &[]);
        assert_eq!(bad[0].mark, Mark::Bad);
        assert!(bad[0].text.contains("6 sign(s)"));
        assert!(bad[0].text.contains("and 2 more"));
        assert!(bad[0].text.contains("Nothing was stopped or removed."));

        let injected = summarize(vec![Finding {
            kind: Kind::Confirmed,
            text: "miner path\n\u{2713} fake clean result".into(),
        }], &[]);
        assert!(!injected[0].text.contains('\n'));
        assert!(injected[0].text.contains("miner path \u{2713} fake clean result"));
    }
}
