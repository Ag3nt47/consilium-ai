//! Report-only crypto-miner check for the startup report, on Windows, macOS and Linux.
//!
//! It looks in four places: running processes (program names and command lines), established
//! connections to common mining-pool ports, startup entries (launch agents, systemd units, cron,
//! Run keys, scheduled tasks, startup folders) and miner programs left in a few writable folders.
//! It never stops, deletes, moves or quarantines anything: what it finds goes in the report and the
//! person decides what to do.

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
    "node", "claude", "codex", "gemini",
];

const COMMAND_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_FILE_BYTES: u64 = 512 * 1024;
const MAX_FILES: usize = 4000;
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

fn process_findings() -> Result<Vec<Finding>, String> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let mut system = System::new().map_err(|e| e.to_string())?;
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always).with_exe(UpdateKind::Always),
    );
    let own = std::process::id();
    let mut found = Vec::new();
    for (pid, process) in system.processes() {
        if pid.as_u32() == own {
            continue;
        }
        let name = process.name().to_string_lossy().into_owned();
        let exe = process.exe().map(|p| p.display().to_string()).unwrap_or_default();
        // Arguments only, so a program merely installed under a folder with a pool's name isn't flagged.
        let args = process.cmd().iter().skip(1).map(|a| a.to_string_lossy()).collect::<Vec<_>>().join(" ");
        if let Some(f) = classify_process(pid.as_u32(), &name, &exe, &args) {
            found.push(f);
        }
    }
    Ok(found)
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

/// Runs a read-only system command with a time limit and returns its output. Stops only the
/// process it started, and only if it runs past the limit.
fn run(program: &str, args: &[&str]) -> Result<Vec<u8>, String> {
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let mut child = command.spawn().map_err(|e| format!("{program}: {e}"))?;
    let mut stdout = child.stdout.take().ok_or("no output")?;
    let reader = std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = stdout.read_to_end(&mut out);
        out
    });
    let deadline = Instant::now() + COMMAND_TIMEOUT;
    loop {
        if child.try_wait().map_err(|e| e.to_string())?.is_some() {
            break;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("{program} timed out"));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    reader.join().map_err(|_| format!("{program}: output unreadable"))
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

fn connection_findings() -> Result<Vec<Finding>, String> {
    let endpoints = if cfg!(target_os = "linux") {
        let mut all = Vec::new();
        for file in ["/proc/net/tcp", "/proc/net/tcp6"] {
            if let Ok(text) = std::fs::read_to_string(file) {
                all.extend(parse_proc_net(&text));
            }
        }
        all
    } else if cfg!(windows) {
        parse_netstat(&String::from_utf8_lossy(&run("netstat", &["-an", "-p", "TCP"])?))
            .into_iter()
            .chain(parse_netstat(&String::from_utf8_lossy(&run("netstat", &["-an", "-p", "TCPv6"]).unwrap_or_default())))
            .collect()
    } else {
        parse_netstat(&String::from_utf8_lossy(&run("netstat", &["-an", "-p", "tcp"])?))
    };
    Ok(pool_connections(&endpoints))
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

/// Every regular file under `root` up to `depth` folders deep. The root itself may be a link
/// (macOS `/tmp` is); nothing below it is followed. Only a linked root is resolved, so Windows
/// paths aren't turned into `\\?\` form in the report.
fn files_under(root: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let linked = std::fs::symlink_metadata(root).is_ok_and(|m| m.file_type().is_symlink());
    let root = if linked { std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf()) } else { root.to_path_buf() };
    walk(&root, depth, out);
}

fn walk(path: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if out.len() >= MAX_FILES {
        return;
    }
    let Ok(meta) = std::fs::symlink_metadata(path) else { return };
    if meta.is_file() {
        out.push(path.to_path_buf());
    } else if meta.is_dir() && depth > 0 {
        if let Ok(entries) = std::fs::read_dir(path) {
            for entry in entries.flatten() {
                walk(&entry.path(), depth - 1, out);
            }
        }
    }
}

fn read_limited(path: &Path) -> Option<Vec<u8>> {
    let file = std::fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// Findings in startup entries, and the parts that couldn't be read.
fn startup_findings() -> (Vec<Finding>, Vec<&'static str>) {
    let mut unread = Vec::new();
    let mut files = Vec::new();
    // A separate budget per location, so a crowded systemd folder can't hide cron or autostart.
    for location in startup_locations() {
        let mut here = Vec::new();
        files_under(&location, 3, &mut here);
        files.extend(here);
    }
    let mut found: Vec<Finding> = files
        .iter()
        .filter_map(|path| {
            let marker = marker_in(&read_limited(path)?)?;
            Some(Finding {
                kind: Kind::Confirmed,
                text: format!("startup entry {} mentions \"{marker}\"", path.display()),
            })
        })
        .collect();
    if cfg!(windows) {
        for key in [
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\RunOnce",
            r"HKLM\Software\Microsoft\Windows\CurrentVersion\Run",
            r"HKLM\Software\Microsoft\Windows\CurrentVersion\RunOnce",
            r"HKLM\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
            r"HKLM\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\RunOnce",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Policies\Explorer\Run",
            r"HKLM\Software\Microsoft\Windows\CurrentVersion\Policies\Explorer\Run",
        ] {
            // A missing key only makes `reg` print an error; a failure here means reg couldn't run.
            match run("reg", &["query", key]) {
                Ok(out) => found.extend(String::from_utf8_lossy(&out).lines().filter_map(|l| {
                    let marker = marker_in(l.as_bytes())?;
                    Some(Finding { kind: Kind::Confirmed, text: format!("Run key {key} mentions \"{marker}\": {}", short(l)) })
                })),
                Err(_) if !unread.contains(&"Run keys") => unread.push("Run keys"),
                Err(_) => {}
            }
        }
        match run("schtasks", &["/query", "/fo", "csv", "/v", "/nh"]) {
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

fn file_findings() -> Vec<Finding> {
    let mut files = Vec::new();
    // A separate budget per folder, so a busy temp folder can't hide Downloads.
    for (location, depth) in drop_locations() {
        let mut here = Vec::new();
        files_under(&location, depth, &mut here);
        files.extend(here);
    }
    files
        .into_iter()
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(is_miner_name))
        .map(|p| Finding { kind: Kind::Suspicious, text: format!("miner program at {}", p.display()) })
        .collect()
}

/// The report line(s) for a finished scan. `unread` names the parts that couldn't be checked.
fn summarize(mut findings: Vec<Finding>, unread: &[&str]) -> Vec<Line> {
    findings.sort();
    findings.dedup();
    let scope = "processes, pool connections, startup entries, common folders";
    let mut lines = Vec::new();
    if findings.is_empty() {
        lines.push(Line { mark: Mark::Ok, text: format!("Crypto-miner scan: nothing found ({scope}).") });
    } else {
        let confirmed = findings.iter().any(|f| f.kind == Kind::Confirmed);
        let shown: Vec<&str> = findings.iter().take(MAX_SHOWN).map(|f| f.text.as_str()).collect();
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

/// Runs the whole scan. Blocking; call it off the async runtime.
pub fn lines() -> Vec<Line> {
    let mut findings = Vec::new();
    let mut unread = Vec::new();
    match process_findings() {
        Ok(f) => findings.extend(f),
        Err(_) => unread.push("running processes"),
    }
    match connection_findings() {
        Ok(f) => findings.extend(f),
        Err(_) => unread.push("network connections"),
    }
    let (startup, startup_unread) = startup_findings();
    findings.extend(startup);
    unread.extend(startup_unread);
    findings.extend(file_findings());
    summarize(findings, &unread)
}

#[cfg(test)]
mod tests {
    use super::*;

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
    }
}
