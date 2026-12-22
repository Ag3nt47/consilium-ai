//! Owner-approved executable policies. Consilium checks matching running instances while the
//! app is open and stops only an executable whose stable native identity still matches the rule.
//! The policy changes our own monitoring behavior; it never installs OS-wide execution rules.

use crate::pressure::ProcessInventoryEntry;
use crate::process_control_native::{
    self, ExecutableIdentity, ProcessIdentity, ProcessTarget, StopOutcome,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const SCAN_INTERVAL: Duration = Duration::from_secs(5);
const RETRY_INTERVAL: Duration = Duration::from_secs(120);
const MAX_ATTEMPTS_PER_SCAN: usize = 2;
const MAX_HASHES_PER_SCAN: usize = 4;
pub(crate) const MAX_POLICIES: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Decision {
    Allow,
    Block,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PolicyAction {
    Allow,
    Block,
    Undo,
}

impl PolicyAction {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Allow => "Allow",
            Self::Block => "Block",
            Self::Undo => "Undo",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PublicRule {
    pub executable: ExecutableIdentity,
    pub decision: Decision,
    pub previous: Option<Decision>,
    pub revision: u64,
    pub last_enforcement: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct PolicyReview {
    pub executable: ExecutableIdentity,
    pub identity: Option<ProcessIdentity>,
    pub rule: Option<PublicRule>,
    pub registry_revision: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Proposal {
    pub action: PolicyAction,
    pub executable: ExecutableIdentity,
    pub identity: Option<ProcessIdentity>,
    pub expected_revision: Option<u64>,
    /// Binds an absent rule to the snapshot that actually showed it absent, so a
    /// create-and-remove cycle cannot make an earlier review current again.
    pub expected_registry_revision: u64,
    pub previous: Option<Decision>,
}

impl Proposal {
    pub(crate) fn for_review(action: PolicyAction, review: PolicyReview) -> Self {
        Self {
            action,
            executable: review.executable,
            identity: review.identity,
            expected_revision: review.rule.as_ref().map(|rule| rule.revision),
            expected_registry_revision: review.registry_revision,
            previous: review.rule.as_ref().and_then(|rule| rule.previous),
        }
    }
    pub(crate) fn resulting_decision(&self) -> Option<Decision> {
        match self.action {
            PolicyAction::Allow => Some(Decision::Allow),
            PolicyAction::Block => Some(Decision::Block),
            PolicyAction::Undo => self.previous,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct RuleRecord {
    executable: ExecutableIdentity,
    /// Each entry is one human-approved change; Undo removes the most recent change.
    history: Vec<Decision>,
    revision: u64,
}

impl RuleRecord {
    fn public(&self, last_enforcement: Option<String>) -> Option<PublicRule> {
        Some(PublicRule {
            executable: self.executable.clone(),
            decision: *self.history.last()?,
            previous: self.history.iter().rev().nth(1).copied(),
            revision: self.revision,
            last_enforcement,
        })
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Registry {
    revision: u64,
    rules: BTreeMap<String, RuleRecord>,
}

struct PolicyState {
    path: PathBuf,
    registry: Registry,
    enforcement: HashMap<String, String>,
    attempted: HashMap<String, Attempt>,
    nonmatching: HashMap<String, (u32, u64)>,
    unavailable: HashMap<(u32, u64), Instant>,
}

/// Policy decisions must survive an interrupted write without replacing a prior approved rule
/// with a partial file. Use the strict rename helper rather than its in-place-write fallback.
fn persist_registry(path: &Path, registry: &Registry) -> Result<(), String> {
    let bytes = serde_json::to_vec(registry).map_err(|error| error.to_string())?;
    let temp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| -> std::io::Result<()> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        crate::store::rename_into_place(&temp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result.map_err(|error| error.to_string())
}

struct Attempt {
    rule: String,
    process: (u32, u64),
    retry_at: Option<Instant>,
    accepted_without_exit: bool,
}

impl Attempt {
    fn waiting(&self) -> bool {
        self.retry_at.is_none_or(|time| time > Instant::now())
    }
}

static STATE: OnceLock<Mutex<PolicyState>> = OnceLock::new();
static CHANGED: tokio::sync::Notify = tokio::sync::Notify::const_new();

pub(crate) fn valid_executable(executable: &ExecutableIdentity) -> bool {
    executable.key.len() == 64
        && executable
            .key
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        && !executable.name.trim().is_empty()
        && executable.name.chars().count() <= 160
        && !executable.name.chars().any(char::is_control)
}

impl PolicyState {
    fn open(data: &Path) -> Result<Self, String> {
        let path = data.join("process-executable-policy.json");
        let registry: Registry = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|error| format!("Invalid executable policy: {error}"))?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Registry::default(),
            Err(error) => return Err(error.to_string()),
        };
        if registry.rules.len() > MAX_POLICIES
            || registry.rules.iter().any(|(key, rule)| {
                key != &rule.executable.key
                    || !valid_executable(&rule.executable)
                    || rule.history.is_empty()
                    || rule.revision == 0
                    || rule.revision > registry.revision
            })
        {
            return Err("The stored executable policy has an invalid identity or revision.".into());
        }
        Ok(Self {
            path,
            registry,
            enforcement: HashMap::new(),
            attempted: HashMap::new(),
            nonmatching: HashMap::new(),
            unavailable: HashMap::new(),
        })
    }

    fn public_rule(&self, key: &str) -> Option<PublicRule> {
        self.registry
            .rules
            .get(key)?
            .public(self.enforcement.get(key).cloned())
    }

    fn check(&self, proposal: &Proposal, capability: bool) -> Result<(), String> {
        if !valid_executable(&proposal.executable) {
            return Err("Invalid executable identity.".into());
        }
        let current = self.public_rule(&proposal.executable.key);
        if current.as_ref().map(|rule| rule.revision) != proposal.expected_revision {
            return Err(
                "The executable rule changed while it was being reviewed. Refresh its policy."
                    .into(),
            );
        }
        if proposal.expected_registry_revision > self.registry.revision
            || (current.is_none()
                && (proposal.expected_registry_revision != self.registry.revision
                    || proposal.previous.is_some()))
            || current
                .as_ref()
                .is_some_and(|rule| rule.revision > proposal.expected_registry_revision)
        {
            return Err(
                "The executable rule changed while it was being reviewed. Refresh its policy."
                    .into(),
            );
        }
        if current.as_ref().is_some_and(|rule| {
            rule.executable != proposal.executable || rule.previous != proposal.previous
        }) {
            return Err("The reviewed executable rule no longer matches the stored policy.".into());
        }
        if current.is_none() && proposal.identity.is_none() {
            return Err("Select a verified running executable or an existing rule.".into());
        }
        if current.is_none() && self.registry.rules.len() >= MAX_POLICIES {
            return Err(
                "Executable policy list is full. Undo an existing rule before adding another."
                    .into(),
            );
        }
        if proposal.action == PolicyAction::Undo && current.is_none() {
            return Err("There is no executable rule to undo.".into());
        }
        if proposal.action == PolicyAction::Block && !capability {
            return Err("Exact-executable enforcement is unavailable on this computer.".into());
        }
        Ok(())
    }

    fn apply(
        &mut self,
        proposal: &Proposal,
        capability: bool,
    ) -> Result<Option<PublicRule>, String> {
        self.check(proposal, capability)?;
        let key = &proposal.executable.key;
        if proposal.action != PolicyAction::Undo
            && self
                .public_rule(key)
                .is_some_and(|rule| Some(rule.decision) == proposal.resulting_decision())
        {
            return Ok(self.public_rule(key));
        }
        let mut updated = self.registry.clone();
        updated.revision = updated
            .revision
            .checked_add(1)
            .ok_or("Executable policy revision limit reached.")?;
        let revision = updated.revision;
        let rule = updated
            .rules
            .entry(key.clone())
            .or_insert_with(|| RuleRecord {
                executable: proposal.executable.clone(),
                history: Vec::new(),
                revision,
            });
        rule.revision = revision;
        match proposal.action {
            PolicyAction::Allow => rule.history.push(Decision::Allow),
            PolicyAction::Block => rule.history.push(Decision::Block),
            PolicyAction::Undo => {
                let _ = rule.history.pop();
            }
        }
        if rule.history.is_empty() {
            updated.rules.remove(key);
        }
        persist_registry(&self.path, &updated)?;
        self.registry = updated;
        self.enforcement.remove(key);
        self.attempted.retain(|_, attempt| &attempt.rule != key);
        self.nonmatching.clear();
        self.unavailable.clear();
        Ok(self.public_rule(key))
    }
}

pub(crate) fn initialize(data: &Path) -> Result<(), String> {
    let state = PolicyState::open(data)?;
    if STATE.set(Mutex::new(state)).is_err() {
        return Ok(());
    }
    tauri::async_runtime::spawn(async {
        loop {
            if !has_active_blocks() {
                CHANGED.notified().await;
                continue;
            }
            let _ = tokio::task::spawn_blocking(enforce).await;
            tokio::select! {
                _ = tokio::time::sleep(SCAN_INTERVAL) => {},
                _ = CHANGED.notified() => {},
            }
        }
    });
    Ok(())
}

pub(crate) fn supported() -> bool {
    STATE.get().is_some() && process_control_native::policy_supported()
}

fn has_active_blocks() -> bool {
    supported()
        && STATE.get().is_some_and(|state| {
            state
                .lock()
                .unwrap()
                .registry
                .rules
                .values()
                .any(|rule| rule.history.last() == Some(&Decision::Block))
        })
}

pub(crate) fn snapshot() -> Vec<PublicRule> {
    let Some(state) = STATE.get() else {
        return Vec::new();
    };
    let state = state.lock().unwrap();
    state
        .registry
        .rules
        .keys()
        .filter_map(|key| state.public_rule(key))
        .collect()
}

pub(crate) fn review_process(target: &ProcessTarget) -> Result<PolicyReview, String> {
    if !supported() {
        return Err("Exact-executable enforcement is unavailable on this computer.".into());
    }
    let identity = process_control_native::inspect(target)?;
    let executable = process_control_native::executable_identity(&identity)?;
    let state = STATE
        .get()
        .ok_or("Executable policy storage is unavailable.")?
        .lock()
        .unwrap();
    let rule = state.public_rule(&executable.key);
    Ok(PolicyReview {
        identity: Some(identity),
        executable,
        rule,
        registry_revision: state.registry.revision,
    })
}

pub(crate) fn review_rule(key: &str, revision: u64) -> Result<PolicyReview, String> {
    if key.len() != 64
        || !key
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        || revision == 0
    {
        return Err("Invalid executable rule identity.".into());
    }
    let state = STATE
        .get()
        .ok_or("Executable policy storage is unavailable.")?
        .lock()
        .unwrap();
    let rule = state
        .public_rule(key)
        .filter(|rule| rule.revision == revision)
        .ok_or("The executable policy changed. Refresh its rules.")?;
    Ok(PolicyReview {
        executable: rule.executable.clone(),
        identity: None,
        rule: Some(rule),
        registry_revision: state.registry.revision,
    })
}

pub(crate) fn check_proposal(proposal: &Proposal) -> Result<(), String> {
    if let Some(identity) = &proposal.identity {
        if process_control_native::executable_identity(identity)? != proposal.executable {
            return Err(
                "The running executable changed before review. Refresh the inventory.".into(),
            );
        }
    }
    let state = STATE
        .get()
        .ok_or("Executable policy storage is unavailable.")?
        .lock()
        .unwrap();
    state.check(proposal, supported())
}

pub(crate) fn apply(proposal: &Proposal) -> Result<Option<PublicRule>, String> {
    check_proposal(proposal)?;
    let state = STATE
        .get()
        .ok_or("Executable policy storage is unavailable.")?;
    let result = state.lock().unwrap().apply(proposal, supported());
    if result.is_ok() {
        CHANGED.notify_one();
    }
    result
}

fn enforce() {
    if !supported() {
        return;
    }
    let Some(state) = STATE.get() else {
        return;
    };
    let (blocked, revision) = {
        let state = state.lock().unwrap();
        (
            state
                .registry
                .rules
                .values()
                .filter(|rule| rule.history.last() == Some(&Decision::Block))
                .map(|rule| rule.executable.clone())
                .collect::<Vec<_>>(),
            state.registry.revision,
        )
    };
    if blocked.is_empty() {
        return;
    }
    // Reuse the ordinary host sampler, refreshing once only if its observation is stale.
    let Ok(inventory) = crate::pressure::fresh_process_inventory() else {
        return;
    };
    enforce_rows(state, &blocked, revision, &inventory.processes);
}

fn unavailable_candidate(
    state: &Mutex<PolicyState>,
    blocked: &[ExecutableIdentity],
    revision: u64,
    row: &ProcessInventoryEntry,
    process: (u32, u64),
    error: &str,
) {
    let mut state = state.lock().unwrap();
    if state.registry.revision != revision {
        return;
    }
    state.unavailable.insert(process, Instant::now());
    let detail = format!(
        "Candidate PID {} could not be verified: {} No stop was performed.",
        row.pid,
        crate::redact::scrub(error)
    );
    let detail: String = detail
        .chars()
        .filter(|c| !c.is_control())
        .take(500)
        .collect();
    for rule in blocked
        .iter()
        .filter(|rule| rule.name.eq_ignore_ascii_case(&row.name))
    {
        state.enforcement.insert(rule.key.clone(), detail.clone());
    }
}

fn enforce_rows(
    state: &Mutex<PolicyState>,
    blocked: &[ExecutableIdentity],
    revision: u64,
    rows: &[ProcessInventoryEntry],
) {
    let live: HashSet<_> = rows
        .iter()
        .filter_map(|row| row.start_time_secs.map(|start| (row.pid, start)))
        .collect();
    {
        let mut state = state.lock().unwrap();
        // Keep a stop whose exit was unconfirmed even across a missing inventory sample.
        // Consilium must never repeat an accepted signal for the same exact instance.
        state
            .attempted
            .retain(|_, attempt| attempt.accepted_without_exit || live.contains(&attempt.process));
        state
            .nonmatching
            .retain(|_, process| live.contains(process));
        state
            .unavailable
            .retain(|process, time| live.contains(process) && time.elapsed() < RETRY_INTERVAL);
    }
    let candidate_names: HashSet<_> = blocked
        .iter()
        .map(|rule| rule.name.to_lowercase())
        .collect();
    let mut attempts = 0;
    let mut hashes = 0;
    for row in rows {
        if attempts >= MAX_ATTEMPTS_PER_SCAN || hashes >= MAX_HASHES_PER_SCAN {
            break;
        }
        // The name is a cheap candidate filter only. The stable executable key and exact
        // native process object, rechecked by stop_if_executable, authorize the actual stop.
        if !candidate_names.contains(&row.name.to_lowercase()) {
            continue;
        }
        let Some(start_time_secs) = row.start_time_secs else {
            continue;
        };
        let process = (row.pid, start_time_secs);
        if state.lock().unwrap().unavailable.contains_key(&process) {
            continue;
        }
        let target = ProcessTarget {
            pid: row.pid,
            name: row.name.clone(),
            start_time_secs,
        };
        let identity = match process_control_native::inspect(&target) {
            Ok(identity) => identity,
            Err(error) => {
                unavailable_candidate(state, blocked, revision, row, process, &error);
                continue;
            }
        };
        {
            let state = state.lock().unwrap();
            if state
                .attempted
                .get(&identity.token)
                .is_some_and(Attempt::waiting)
                || state.nonmatching.contains_key(&identity.token)
            {
                continue;
            }
        }
        hashes += 1;
        let executable = match process_control_native::executable_identity(&identity) {
            Ok(executable) => executable,
            Err(error) => {
                unavailable_candidate(state, blocked, revision, row, process, &error);
                continue;
            }
        };
        if !blocked.contains(&executable) {
            let mut state = state.lock().unwrap();
            if state.registry.revision == revision {
                state.nonmatching.insert(identity.token, process);
            }
            continue;
        }
        let mut state = state.lock().unwrap();
        // Hold the policy lock through the native action, so an Allow or Undo cannot return
        // successfully while a newly started stop still relies on the superseded Block rule.
        if !state
            .public_rule(&executable.key)
            .is_some_and(|rule| rule.decision == Decision::Block && rule.executable == executable)
        {
            continue;
        }
        if state
            .attempted
            .get(&identity.token)
            .is_some_and(Attempt::waiting)
        {
            continue;
        }
        attempts += 1;
        let outcome = process_control_native::stop_if_executable(&identity, &executable);
        let retry_at = outcome.is_err().then(|| Instant::now() + RETRY_INTERVAL);
        let accepted_without_exit = matches!(&outcome, Ok(StopOutcome::StopRequested));
        state.attempted.insert(
            identity.token,
            Attempt {
                rule: executable.key.clone(),
                process,
                retry_at,
                accepted_without_exit,
            },
        );
        let detail = match outcome {
            Ok(StopOutcome::Stopped) => format!("PID {}: process exit confirmed.", identity.pid),
            Ok(StopOutcome::StopRequested) => {
                format!("PID {}: stop requested; exit unconfirmed.", identity.pid)
            }
            Err(error) => format!("PID {}: {}", identity.pid, crate::redact::scrub(&error)),
        };
        state.enforcement.insert(
            executable.key,
            detail
                .chars()
                .filter(|c| !c.is_control())
                .take(500)
                .collect(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proposal(
        action: PolicyAction,
        executable: &ExecutableIdentity,
        rule: Option<&PublicRule>,
    ) -> Proposal {
        Proposal {
            action,
            executable: executable.clone(),
            identity: Some(ProcessIdentity {
                pid: 100,
                name: executable.name.clone(),
                start_time_secs: 123,
                token: "fixture".into(),
            }),
            expected_revision: rule.map(|rule| rule.revision),
            expected_registry_revision: rule.map_or(0, |rule| rule.revision),
            previous: rule.and_then(|rule| rule.previous),
        }
    }

    #[test]
    fn policy_changes_and_undo_are_persistent_and_revision_bound() {
        let dir = std::env::temp_dir().join(format!(
            "consilium-executable-policy-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let executable = ExecutableIdentity {
            key: "a".repeat(64),
            name: "Synthetic executable".into(),
        };
        let mut state = PolicyState::open(&dir).unwrap();
        let initial = proposal(PolicyAction::Block, &executable, None);
        let blocked = state.apply(&initial, true).unwrap().unwrap();
        assert_eq!(blocked.decision, Decision::Block);
        let allowed = state
            .apply(
                &proposal(PolicyAction::Allow, &executable, Some(&blocked)),
                true,
            )
            .unwrap()
            .unwrap();
        assert_eq!(allowed.previous, Some(Decision::Block));
        assert!(state
            .apply(
                &proposal(PolicyAction::Undo, &executable, Some(&blocked)),
                true
            )
            .is_err());
        let mut restarted = PolicyState::open(&dir).unwrap();
        let mut undo = proposal(PolicyAction::Undo, &executable, Some(&allowed));
        undo.identity = None; // Existing policy can be reviewed even after the process exits.
        let restored = restarted.apply(&undo, false).unwrap().unwrap(); // Undo preserves the stored policy even while capability is unavailable.
        assert_eq!(restored.decision, Decision::Block);
        assert!(
            restarted.apply(&undo, true).is_err(),
            "old revision cannot undo twice"
        );
        let mut undo_first = proposal(PolicyAction::Undo, &executable, Some(&restored));
        undo_first.identity = None;
        assert!(restarted.apply(&undo_first, false).unwrap().is_none());
        assert!(
            restarted.apply(&initial, true).is_err(),
            "a stale absence cannot re-create a rule that a newer review removed"
        );
        let mut fresh = initial;
        fresh.expected_registry_revision = restarted.registry.revision;
        assert!(restarted.apply(&fresh, true).unwrap().is_some());
        let refreshed = restarted.public_rule(&executable.key).unwrap();
        let mut clear = proposal(PolicyAction::Undo, &executable, Some(&refreshed));
        clear.identity = None;
        assert!(restarted.apply(&clear, false).unwrap().is_none());
        assert!(PolicyState::open(&dir)
            .unwrap()
            .public_rule(&executable.key)
            .is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn only_a_synthetic_matching_executable_is_stopped_until_allowed_or_undone() {
        use std::process::{Child, Command, Stdio};
        use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

        if !process_control_native::policy_supported() {
            return;
        }
        struct OwnedChild(Child);
        impl Drop for OwnedChild {
            fn drop(&mut self) {
                if matches!(self.0.try_wait(), Ok(None)) {
                    let _ = self.0.kill();
                    let _ = self.0.wait();
                }
            }
        }
        impl OwnedChild {
            fn row(&self) -> ProcessInventoryEntry {
                let pid = Pid::from_u32(self.0.id());
                let mut system = System::new().unwrap();
                system.refresh_processes_specifics(
                    ProcessesToUpdate::Some(&[pid]),
                    true,
                    ProcessRefreshKind::nothing().without_tasks(),
                );
                let process = system.process(pid).unwrap();
                ProcessInventoryEntry {
                    pid: self.0.id(),
                    parent_pid: Some(std::process::id()),
                    name: process.name().to_string_lossy().into_owned(),
                    start_time_secs: Some(process.start_time()),
                    cpu_percent: None,
                    cpu_interval_ms: None,
                    memory_bytes: None,
                    io_read_bytes: None,
                    io_write_bytes: None,
                    io_interval_ms: None,
                    status: None,
                }
            }
            fn confirm_exit(&mut self) {
                let deadline = Instant::now() + Duration::from_secs(5);
                while self.0.try_wait().unwrap().is_none() {
                    assert!(
                        Instant::now() < deadline,
                        "the test-owned executable did not stop"
                    );
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        }
        fn spawn(image: &Path) -> OwnedChild {
            let mut command = Command::new(image);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                command
                    .creation_flags(0x08000000)
                    .args(["/D", "/Q", "/C", "set /p consilium_policy_fixture="])
                    .stdin(Stdio::piped());
            }
            #[cfg(target_os = "linux")]
            command.arg("40").stdin(Stdio::null());
            command.stdout(Stdio::null()).stderr(Stdio::null());
            // Concurrent test processes can briefly inherit the just-copied executable's
            // writable descriptor on Linux. Only retry that bounded exec admission failure.
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                match command.spawn() {
                    Ok(child) => {
                        let child = OwnedChild(child);
                        process_control_native::wait_for_exec(child.0.id(), image);
                        return child;
                    }
                    Err(error)
                        if error.kind() == std::io::ErrorKind::ExecutableFileBusy
                            && Instant::now() < deadline =>
                    {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    Err(error) => panic!("Could not spawn synthetic policy fixture: {error}"),
                }
            }
        }

        let dir = std::env::temp_dir().join(format!(
            "consilium-enforcement-fixture-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        #[cfg(windows)]
        let source = PathBuf::from(std::env::var_os("SystemRoot").unwrap())
            .join("System32")
            .join("cmd.exe");
        #[cfg(target_os = "linux")]
        let source = PathBuf::from("/bin/sleep");
        let image = dir.join(if cfg!(windows) {
            "policy-fixture.exe"
        } else {
            "policy-fixture"
        });
        std::fs::copy(source, &image).unwrap();
        let mut first = spawn(&image);
        let first_row = first.row();
        let first_target = ProcessTarget {
            pid: first_row.pid,
            name: first_row.name.clone(),
            start_time_secs: first_row.start_time_secs.unwrap(),
        };
        let instance = process_control_native::inspect(&first_target).unwrap();
        let executable = process_control_native::executable_identity(&instance).unwrap();
        let mut policy = PolicyState::open(&dir).unwrap();
        let mut block = proposal(PolicyAction::Block, &executable, None);
        block.identity = Some(instance);
        let blocked = policy.apply(&block, true).unwrap().unwrap();
        let state = Mutex::new(policy);
        // Pass only this test-owned child. The test never scans or operates on real host processes.
        enforce_rows(
            &state,
            std::slice::from_ref(&executable),
            blocked.revision,
            &[first_row],
        );
        first.confirm_exit();
        assert!(state
            .lock()
            .unwrap()
            .public_rule(&executable.key)
            .unwrap()
            .last_enforcement
            .is_some());

        let mut second = spawn(&image);
        let second_row = second.row();
        let mut allow = proposal(PolicyAction::Allow, &executable, Some(&blocked));
        allow.identity = None;
        let allowed = state.lock().unwrap().apply(&allow, true).unwrap().unwrap();
        // An obsolete worker snapshot cannot override the already-committed Allow.
        enforce_rows(
            &state,
            std::slice::from_ref(&executable),
            blocked.revision,
            std::slice::from_ref(&second_row),
        );
        assert!(second.0.try_wait().unwrap().is_none());

        let mut undo = proposal(PolicyAction::Undo, &executable, Some(&allowed));
        undo.identity = None;
        let restored = state.lock().unwrap().apply(&undo, true).unwrap().unwrap();
        enforce_rows(
            &state,
            std::slice::from_ref(&executable),
            restored.revision,
            &[second_row],
        );
        second.confirm_exit();

        let mut undo_block = proposal(PolicyAction::Undo, &executable, Some(&restored));
        undo_block.identity = None;
        assert!(state
            .lock()
            .unwrap()
            .apply(&undo_block, true)
            .unwrap()
            .is_none());
        let mut third = spawn(&image);
        enforce_rows(
            &state,
            std::slice::from_ref(&executable),
            restored.revision,
            &[third.row()],
        );
        assert!(third.0.try_wait().unwrap().is_none());
        drop(third);
        drop(second);
        drop(first);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
