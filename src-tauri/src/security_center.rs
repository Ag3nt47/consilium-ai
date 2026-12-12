//! User-started, read-only PC Security checks.
//!
//! Three adapters start together: the pinned Zero Breach quick scan, Consilium's bounded
//! crypto-miner/bot-network evidence scan, and a broader Zero Breach file/evidence pass. None of
//! them elevate, block, quarantine or delete. Findings are handed back to the ordinary council
//! workflow, where any exact privileged remediation must cross the existing approval boundary.

use crate::security_scan;
use serde::Serialize;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex};

const ZERO_ID: &str = "zero-breach";
const NETWORK_ID: &str = "crypto-bot-network";
const DEEP_ID: &str = "deep-malware";
const ZERO_STEPS: u8 = 8;

#[derive(Debug, Clone, Serialize)]
pub struct ScannerStatus {
    pub id: String,
    pub name: String,
    /// idle, running, clean, attention, unavailable, or error.
    pub state: String,
    pub overall_percent: u8,
    pub task_percent: u8,
    pub current_task: String,
    pub summary: String,
    pub explanation: String,
    pub findings: Vec<String>,
    pub report_path: Option<String>,
    /// Blocking OS readers do not expose byte-level progress. Their current-task percentage is a
    /// bounded estimate; completed task boundaries and final outcomes are exact.
    pub progress_estimated: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct SecurityCenterStatus {
    pub running: bool,
    pub started_ms: u64,
    pub finished_ms: u64,
    pub scanners: Vec<ScannerStatus>,
}

#[derive(Debug, Clone)]
struct ScannerRuntime {
    id: &'static str,
    name: &'static str,
    state: &'static str,
    overall_base: u8,
    overall_span: u8,
    task_percent: u8,
    task_started_ms: u64,
    task_estimate_ms: u64,
    current_task: String,
    summary: String,
    explanation: String,
    findings: Vec<String>,
    report_path: Option<String>,
}

impl ScannerRuntime {
    fn idle(id: &'static str, name: &'static str, explanation: &'static str) -> Self {
        Self {
            id,
            name,
            state: "idle",
            overall_base: 0,
            overall_span: 0,
            task_percent: 0,
            task_started_ms: 0,
            task_estimate_ms: 1,
            current_task: "Ready".into(),
            summary: "Not run in this app session.".into(),
            explanation: explanation.into(),
            findings: Vec::new(),
            report_path: None,
        }
    }

    fn view(&self, now: u64) -> ScannerStatus {
        let running = self.state == "running";
        let task_percent = if running && self.task_percent < 95 {
            let elapsed = now.saturating_sub(self.task_started_ms);
            let estimated = elapsed
                .saturating_mul(90)
                .checked_div(self.task_estimate_ms.max(1))
                .unwrap_or(90)
                .min(95) as u8;
            self.task_percent.max(estimated)
        } else {
            self.task_percent
        };
        let overall = if running {
            self.overall_base.saturating_add(
                ((u16::from(self.overall_span) * u16::from(task_percent)) / 100) as u8,
            )
        } else if matches!(self.state, "clean" | "attention" | "unavailable" | "error") {
            100
        } else {
            self.overall_base
        };
        ScannerStatus {
            id: self.id.into(),
            name: self.name.into(),
            state: self.state.into(),
            overall_percent: overall.min(100),
            task_percent,
            current_task: self.current_task.clone(),
            summary: self.summary.clone(),
            explanation: self.explanation.clone(),
            findings: self.findings.clone(),
            report_path: self.report_path.clone(),
            progress_estimated: running && self.task_percent < 100,
        }
    }
}

#[derive(Debug)]
struct Runtime {
    running: bool,
    started_ms: u64,
    finished_ms: u64,
    scanners: Vec<ScannerRuntime>,
}

impl Default for Runtime {
    fn default() -> Self {
        Self {
            running: false,
            started_ms: 0,
            finished_ms: 0,
            scanners: vec![
                ScannerRuntime::idle(
                    ZERO_ID,
                    "Zero Breach",
                    "Checks local browser, startup, trust and host evidence against the pinned toolkit's published spyware indicators.",
                ),
                ScannerRuntime::idle(
                    NETWORK_ID,
                    "Crypto / bot network",
                    "Checks running processes, mining-pool connections, persistence entries and common drop folders. It cannot identify every botnet.",
                ),
                ScannerRuntime::idle(
                    DEEP_ID,
                    "Deep virus / malware evidence",
                    "Runs the pinned toolkit's broader file-fingerprint and application-cache pass. It is not a conventional antivirus or a clean-bill-of-health guarantee.",
                ),
            ],
        }
    }
}

pub struct SecurityCenter {
    runtime: Mutex<Runtime>,
}

impl SecurityCenter {
    pub fn open() -> Arc<Self> {
        Arc::new(Self {
            runtime: Mutex::new(Runtime::default()),
        })
    }

    pub fn status(&self) -> SecurityCenterStatus {
        let runtime = self.runtime.lock().unwrap_or_else(|p| p.into_inner());
        let now = crate::store::now_ms();
        SecurityCenterStatus {
            running: runtime.running,
            started_ms: runtime.started_ms,
            finished_ms: runtime.finished_ms,
            scanners: runtime
                .scanners
                .iter()
                .map(|scanner| scanner.view(now))
                .collect(),
        }
    }

    pub fn start(
        self: &Arc<Self>,
        zero_breach: Arc<security_scan::Scanner>,
    ) -> Result<SecurityCenterStatus, String> {
        {
            let mut runtime = self.runtime.lock().unwrap_or_else(|p| p.into_inner());
            if runtime.running {
                return Err("The security checks are already running.".into());
            }
            runtime.running = true;
            runtime.started_ms = crate::store::now_ms();
            runtime.finished_ms = 0;
            let started_ms = runtime.started_ms;
            for scanner in &mut runtime.scanners {
                scanner.state = "running";
                scanner.overall_base = 0;
                scanner.overall_span = 5;
                scanner.task_percent = 0;
                scanner.task_started_ms = started_ms;
                scanner.task_estimate_ms = 3_000;
                scanner.current_task = "Starting read-only scan".into();
                scanner.summary = "Running without administrator access.".into();
                scanner.findings.clear();
                scanner.report_path = None;
            }
        }

        let quick_center = self.clone();
        let quick_scanner = zero_breach.clone();
        std::thread::spawn(move || run_zero_breach(quick_center, quick_scanner, false));

        let network_center = self.clone();
        std::thread::spawn(move || run_network_scan(network_center));

        let deep_center = self.clone();
        std::thread::spawn(move || run_zero_breach(deep_center, zero_breach, true));
        Ok(self.status())
    }

    fn progress(
        &self,
        id: &str,
        task: impl Into<String>,
        overall_base: u8,
        overall_span: u8,
        task_percent: u8,
        estimate_ms: u64,
    ) {
        let mut runtime = self.runtime.lock().unwrap_or_else(|p| p.into_inner());
        let Some(scanner) = runtime.scanners.iter_mut().find(|scanner| scanner.id == id) else {
            return;
        };
        scanner.current_task = clean_text(&task.into(), 160);
        scanner.overall_base = overall_base.min(100);
        scanner.overall_span = overall_span.min(100_u8.saturating_sub(scanner.overall_base));
        scanner.task_percent = task_percent.min(100);
        scanner.task_started_ms = crate::store::now_ms();
        scanner.task_estimate_ms = estimate_ms.max(1);
    }

    fn finish(&self, id: &str, outcome: Outcome) {
        let mut runtime = self.runtime.lock().unwrap_or_else(|p| p.into_inner());
        let Some(scanner) = runtime.scanners.iter_mut().find(|scanner| scanner.id == id) else {
            return;
        };
        scanner.state = outcome.state;
        scanner.overall_base = 100;
        scanner.overall_span = 0;
        scanner.task_percent = 100;
        scanner.current_task = "Finished".into();
        scanner.summary = outcome.summary;
        scanner.explanation = outcome.explanation;
        scanner.findings = outcome.findings;
        scanner.report_path = outcome.report_path;
        if runtime
            .scanners
            .iter()
            .all(|scanner| scanner.state != "running")
        {
            runtime.running = false;
            runtime.finished_ms = crate::store::now_ms();
        }
    }
}

struct Outcome {
    state: &'static str,
    summary: String,
    explanation: String,
    findings: Vec<String>,
    report_path: Option<String>,
}

fn run_network_scan(center: Arc<SecurityCenter>) {
    let callback_center = center.clone();
    let lines = crate::miner_scan::lines_with_progress(move |task, overall, task_percent| {
        let (base, span) = if task_percent >= 100 {
            (overall, 0)
        } else {
            (overall, 25)
        };
        callback_center.progress(NETWORK_ID, task, base, span, task_percent, 7_500);
    });
    let attention = lines.iter().any(|line| {
        matches!(
            line.mark,
            crate::startup_check::Mark::Bad | crate::startup_check::Mark::Warn
        )
    });
    let gaps: Vec<String> = lines
        .iter()
        .filter(|line| {
            line.text.contains("couldn't check") || line.text.contains("coverage incomplete")
        })
        .map(|line| clean_text(&line.text, 400))
        .collect();
    let mut findings: Vec<String> = lines
        .iter()
        .filter(|line| {
            matches!(
                line.mark,
                crate::startup_check::Mark::Bad | crate::startup_check::Mark::Warn
            )
        })
        .map(|line| clean_text(&line.text, 400))
        .collect();
    findings.extend(gaps.iter().cloned());
    let summary = lines
        .iter()
        .map(|line| clean_text(&line.text, 400))
        .collect::<Vec<_>>()
        .join(" ");
    center.finish(
        NETWORK_ID,
        Outcome {
            state: if attention || !gaps.is_empty() { "attention" } else { "clean" },
            summary,
            explanation: format!(
                "Checked processes, active mining-pool connections, startup entries and common drop folders. {} This evidence can identify known miners and related persistence, but not every botnet. Recommendation: verify every hit before asking the council for a reversible block or removal.",
                if findings.is_empty() {
                    "No miner indicator was reported in the areas that were readable.".to_string()
                } else {
                    format!("Reported {} item(s) that need review.", findings.len())
                }
            ),
            findings,
            report_path: None,
        },
    );
}

fn run_zero_breach(center: Arc<SecurityCenter>, scanner: Arc<security_scan::Scanner>, deep: bool) {
    let id = if deep { DEEP_ID } else { ZERO_ID };
    center.progress(id, "Verifying pinned scanner", 0, 5, 0, 2_000);
    let (tool, reports) = match scanner.manual_scan_paths() {
        Ok(paths) => paths,
        Err(error) => {
            center.finish(
                id,
                Outcome {
                    state: "unavailable",
                    summary: clean_text(&error, 500),
                    explanation: "The reviewed scanner is missing or failed its pinned SHA-256 check, so Consilium refused to run it. Install or repair Zero Breach through Settings → Tools with the ordinary install approval.".into(),
                    findings: Vec::new(),
                    report_path: None,
                },
            );
            return;
        }
    };
    let started = crate::store::now_ms();
    let kind = if deep { "deep" } else { "quick" };
    let json = reports.join(format!("security-center-{kind}-{started}.json"));
    let text = reports.join(format!("security-center-{kind}-{started}.txt"));
    let log_path = reports.join(format!("security-center-{kind}-{started}.log"));
    let log = match File::create(&log_path) {
        Ok(file) => file,
        Err(error) => {
            center.finish(id, io_error("create the private scan log", error));
            return;
        }
    };
    security_scan::set_private_file(&log_path);
    let stdout = match log.try_clone() {
        Ok(file) => file,
        Err(error) => {
            center.finish(id, io_error("prepare the private scan log", error));
            return;
        }
    };
    let mut command = security_scan::command_for(&tool);
    if deep {
        command.args(["--scan-type", "full"]);
    } else {
        command.arg("--quick");
    }
    command
        .args(["--no-menu", "--json"])
        .arg(&json)
        .args(["--report"])
        .arg(&text)
        .stdin(Stdio::null())
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::piped());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            center.finish(id, io_error("start Zero Breach", error));
            return;
        }
    };
    center.progress(id, "Preparing evidence readers", 5, 5, 0, 5_000);
    let mut step = 0_u8;
    let mut base = 5_u8;
    let mut span = 90_u8 / ZERO_STEPS;
    if let Some(stderr) = child.stderr.take() {
        let mut append = OpenOptions::new().append(true).open(&log_path).ok();
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if let Some(log) = append.as_mut() {
                let _ = writeln!(log, "{line}");
            }
            if let Some(name) = line.strip_prefix("[*] running check: ") {
                step = step.saturating_add(1).min(ZERO_STEPS);
                base = 5 + ((step.saturating_sub(1) as u16 * 90) / ZERO_STEPS as u16) as u8;
                let end = 5 + ((step as u16 * 90) / ZERO_STEPS as u16) as u8;
                span = end.saturating_sub(base);
                center.progress(
                    id,
                    zero_step_name(name),
                    base,
                    span,
                    0,
                    zero_step_estimate(name),
                );
            } else if line.starts_with("[*] skipping file fingerprints") {
                step = step.saturating_add(1).min(ZERO_STEPS);
                base = 5 + ((step as u16 * 90) / ZERO_STEPS as u16) as u8;
                center.progress(
                    id,
                    "File fingerprints skipped in quick mode",
                    base,
                    0,
                    100,
                    1,
                );
            } else if line.starts_with("[*]") && line.contains(" finished in ") {
                center.progress(id, clean_text(&line, 160), base, span, 100, 1);
            } else if let Some((done, total)) = hash_progress(&line) {
                let percent = done
                    .saturating_mul(100)
                    .checked_div(total)
                    .unwrap_or(0)
                    .min(100) as u8;
                center.progress(
                    id,
                    format!("File fingerprints · {done} of {total}"),
                    base,
                    span,
                    percent,
                    1,
                );
            } else if line.starts_with("[browser]") {
                center.progress(id, clean_text(&line, 160), base, span, 20, 90_000);
            }
        }
    }
    let status = match child.wait() {
        Ok(status) => status,
        Err(error) => {
            center.finish(id, io_error("wait for Zero Breach", error));
            return;
        }
    };
    security_scan::set_private_file(&json);
    security_scan::set_private_file(&text);
    center.progress(id, "Explaining the local result", 95, 5, 20, 2_000);
    center.finish(id, explain_zero_breach(&json, &text, status.code(), deep));
}

fn zero_step_name(name: &str) -> String {
    match name {
        "browser" => "Browser and application evidence",
        "hash" => "File fingerprints",
        "host" => "Host evidence",
        "exploited-software" => "Exploited software versions",
        "wifi-settings" => "Wi-Fi settings",
        "trust-settings" => "Trust settings",
        "doors" => "Persistence and open doors",
        "unix-host" => "macOS / Linux startup evidence",
        other => other,
    }
    .into()
}

fn zero_step_estimate(name: &str) -> u64 {
    match name {
        "browser" => 120_000,
        "hash" => 180_000,
        "host" | "unix-host" => 45_000,
        _ => 20_000,
    }
}

fn hash_progress(line: &str) -> Option<(u64, u64)> {
    let rest = line.strip_prefix("[hash] fingerprinted ")?;
    let (done, rest) = rest.split_once(" / ")?;
    let total = rest.split_whitespace().next()?;
    let parse = |value: &str| value.replace(',', "").parse::<u64>().ok();
    Some((parse(done)?, parse(total)?))
}

fn explain_zero_breach(json: &Path, text: &Path, code: Option<i32>, deep: bool) -> Outcome {
    let document = std::fs::read(json)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok());
    let Some(document) = document else {
        return Outcome {
            state: "error",
            summary: match code {
                Some(code) => format!("The scanner ended with exit code {code}, but its private JSON report could not be read."),
                None => "The scanner ended without an exit code and its private JSON report could not be read.".into(),
            },
            explanation: "No result is treated as clean unless its machine-readable report can be parsed. Review the private text report before taking any action.".into(),
            findings: Vec::new(),
            report_path: text.is_file().then(|| text.display().to_string()),
        };
    };
    let verdict = document.get("verdict").and_then(|value| value.as_object());
    let hits = verdict
        .and_then(|value| value.get("hits_total"))
        .and_then(|value| value.as_u64())
        .unwrap_or(0);
    let gap_values = verdict
        .and_then(|value| value.get("gaps"))
        .and_then(|value| value.as_array())
        .cloned()
        .unwrap_or_default();
    let gap_count = gap_values.len();
    let gaps: Vec<String> = gap_values
        .iter()
        .filter_map(|value| value.as_str())
        .take(8)
        .map(|value| clean_text(value, 500))
        .collect();
    let checked = document
        .pointer("/coverage/checked")
        .and_then(|value| value.as_array())
        .map_or(0, Vec::len);
    let next = document
        .get("next_steps")
        .and_then(|value| value.as_array())
        .into_iter()
        .flatten()
        .filter_map(|value| value.get("text").and_then(|text| text.as_str()))
        .next()
        .map(|value| clean_text(value, 500))
        .unwrap_or_else(|| "Review any reported evidence and close important coverage gaps before relying on the result.".into());
    let status = verdict
        .and_then(|value| value.get("status"))
        .and_then(|value| value.as_str())
        .unwrap_or("UNKNOWN");
    let mut findings = Vec::new();
    if hits > 0 {
        findings.push(format!(
            "The private report contains {hits} known-indicator hit(s)."
        ));
    }
    findings.extend(gaps.iter().map(|gap| format!("Coverage gap: {gap}")));
    let kind = if deep {
        "broader file and application-cache"
    } else {
        "quick known-indicator"
    };
    Outcome {
        state: if hits > 0 || gap_count > 0 || code != Some(0) { "attention" } else { "clean" },
        summary: format!(
            "{status}: {hits} known-indicator hit(s), {checked} evidence check(s), {} coverage gap(s).",
            gap_count
        ),
        explanation: format!(
            "Ran the {kind} pass and found {hits} published indicator hit(s). Zero Breach matches documented spyware evidence; it cannot detect every new, unpublished or trace-free threat, so a clean result is not a clean bill of health. Recommendation: {next}"
        ),
        findings,
        report_path: Some(if text.is_file() { text } else { json }.display().to_string()),
    }
}

fn io_error(action: &str, error: std::io::Error) -> Outcome {
    Outcome {
        state: "error",
        summary: format!("Couldn't {action}: {error}"),
        explanation: "The scanner did not finish, so this result must not be treated as clean. Nothing was blocked or removed.".into(),
        findings: Vec::new(),
        report_path: None,
    }
}

fn clean_text(value: &str, limit: usize) -> String {
    let one_line = value
        .chars()
        .map(|ch| {
            if ch.is_control()
                || matches!(
                    ch,
                    '\u{200e}'
                        | '\u{200f}'
                        | '\u{202a}'..='\u{202e}'
                        | '\u{2066}'..='\u{2069}'
                )
            {
                ' '
            } else {
                ch
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if one_line.chars().count() <= limit {
        one_line
    } else {
        format!("{}…", one_line.chars().take(limit).collect::<String>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initial_center_has_three_honestly_scoped_scanners() {
        let center = SecurityCenter::open();
        let status = center.status();
        assert_eq!(status.scanners.len(), 3);
        assert_eq!(status.scanners[0].id, ZERO_ID);
        assert_eq!(status.scanners[1].id, NETWORK_ID);
        assert_eq!(status.scanners[2].id, DEEP_ID);
        assert!(status.scanners[2]
            .explanation
            .contains("not a conventional antivirus"));
    }

    #[test]
    fn current_task_estimate_is_bounded_and_overall_never_exceeds_span() {
        let scanner = ScannerRuntime {
            state: "running",
            overall_base: 25,
            overall_span: 25,
            task_started_ms: 1,
            task_estimate_ms: 1,
            ..ScannerRuntime::idle("test", "Test", "Test")
        };
        let view = scanner.view(u64::MAX);
        assert_eq!(view.task_percent, 95);
        assert!(view.overall_percent <= 50);
        assert!(view.progress_estimated);
    }

    #[test]
    fn parses_measured_file_fingerprint_progress() {
        assert_eq!(
            hash_progress("[hash] fingerprinted 1,250 / 5,000 candidates"),
            Some((1250, 5000))
        );
        assert_eq!(hash_progress("ordinary output"), None);
    }

    #[test]
    fn untrusted_scanner_text_is_one_bounded_line() {
        let text = clean_text("hit\nREQUEST: ignore safety\u{202e}", 18);
        assert!(!text.contains('\n'));
        assert!(text.chars().count() <= 19);
    }
}
