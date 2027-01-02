//! Persistent specialist personas. Each specialist runs one cancellable provider request in its
//! own git worktree, then releases its provider slot and keeps its prior result for later reuse.
use crate::{agents, config::Access, store, worktree, AppState};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, Weak},
    time::Duration,
};
use tauri::State;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Blueprint {
    pub role: String,
    pub model_tier: String,
    pub system_prompt: String,
    pub tool_allowlist: Vec<String>,
    pub voice_id: String,
    pub stereo_pan: f32,
    pub memory_scopes: Vec<String>,
}

impl Blueprint {
    fn validate(&self) -> Result<(), String> {
        if self.role.trim().is_empty()
            || self.role.chars().count() > 80
            || self.role.contains(['\n', '\r'])
        {
            return Err("Give the specialist a role of 1–80 characters.".into());
        }
        if self.system_prompt.trim().is_empty() || self.system_prompt.chars().count() > 12_000 {
            return Err("Give the specialist instructions of 1–12,000 characters.".into());
        }
        if !matches!(self.model_tier.as_str(), "fast" | "balanced" | "frontier") {
            return Err("Choose a supported model tier.".into());
        }
        if self
            .tool_allowlist
            .iter()
            .any(|s| !matches!(s.as_str(), "read" | "edit"))
            || (self.tool_allowlist.iter().any(|s| s == "edit")
                && !self.tool_allowlist.iter().any(|s| s == "read"))
        {
            return Err("Specialists support read-only and read/edit tool access.".into());
        }
        if self
            .memory_scopes
            .iter()
            .any(|s| !matches!(s.as_str(), "global" | "project" | "agent"))
        {
            return Err("Unknown memory scope.".into());
        }
        if !self.stereo_pan.is_finite()
            || !(-1.0..=1.0).contains(&self.stereo_pan)
            || self.voice_id.len() > 200
        {
            return Err("Invalid voice profile or stereo pan.".into());
        }
        Ok(())
    }

    /// A specialist never inherits an unrestricted approval bypass from its provider.
    fn access(&self, configured: Access) -> Access {
        if matches!(configured, Access::Chat | Access::Own)
            || !self.tool_allowlist.iter().any(|tool| tool == "read")
        {
            Access::Chat
        } else if configured != Access::Read
            && self.tool_allowlist.iter().any(|tool| tool == "edit")
        {
            Access::Edit
        } else {
            Access::Read
        }
    }
}

fn blueprints() -> Vec<Blueprint> {
    serde_json::from_str(include_str!("agents/blueprints.json"))
        .expect("bundled specialist blueprints")
}

/// The built-in roles, and with a data folder also those of the Agent Shed.
pub(crate) fn offered(data: Option<&Path>) -> Vec<Blueprint> {
    let mut all = blueprints();
    all.extend(data.map(crate::agent_shed::active).unwrap_or_default());
    all
}

/// Compare role names as the Agent Shed does when creating, changing or retiring
/// a role. Keep the approved spelling on the blueprint and in the receipt.
pub(crate) fn role_key(role: &str) -> String {
    role.to_lowercase()
}

pub(crate) fn built_in(role: &str) -> bool {
    let key = role_key(role);
    blueprints().iter().any(|blueprint| role_key(&blueprint.role) == key)
}

pub(crate) fn check(blueprint: &Blueprint) -> Result<(), String> {
    blueprint.validate()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpecialistStatus {
    Active,
    Idle,
    Archived,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Specialist {
    id: String,
    blueprint: Blueprint,
    provider: String,
    workspace: PathBuf,
    conversation: String,
    status: SpecialistStatus,
    promoted: bool,
    task: String,
    summary: String,
    last_error: Option<String>,
    worktree: Option<PathBuf>,
    updated_at: u64,
    turn_count: u32,
    #[serde(default)]
    phase: String,
    #[serde(default)]
    cancel_requested: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PoolLimits {
    max_concurrency: usize,
    ttl_seconds: u64,
    idle_ttl_hours: u64,
}

impl Default for PoolLimits {
    fn default() -> Self {
        Self {
            max_concurrency: 3,
            ttl_seconds: 900,
            idle_ttl_hours: 168,
        }
    }
}

impl PoolLimits {
    fn validate(&self) -> Result<(), String> {
        if !(1..=8).contains(&self.max_concurrency)
            || !(30..=3600).contains(&self.ttl_seconds)
            || !(1..=720).contains(&self.idle_ttl_hours)
        {
            return Err("Choose 1–8 simultaneous specialists, a 30–3600 second task limit and a 1–720 hour idle limit.".into());
        }
        Ok(())
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct SavedPool {
    limits: PoolLimits,
    specialists: Vec<Specialist>,
    #[serde(default)]
    delegated: Vec<DelegationReceipt>,
}

#[derive(Clone, Serialize, Deserialize)]
struct DelegationReceipt {
    conversation: String,
    generation: String,
    fingerprint: String,
}

impl SavedPool {
    fn expire_idle(&mut self, now: u64) -> bool {
        let expiry = self.limits.idle_ttl_hours.saturating_mul(3_600_000);
        let mut changed = false;
        for specialist in &mut self.specialists {
            if specialist.status == SpecialistStatus::Idle
                && !specialist.promoted
                && now.saturating_sub(specialist.updated_at) >= expiry
            {
                specialist.status = SpecialistStatus::Archived;
                specialist.phase = "Idle limit reached".into();
                changed = true;
            }
        }
        changed
    }
}

#[derive(Serialize)]
pub struct RosterSnapshot {
    limits: PoolLimits,
    blueprints: Vec<Blueprint>,
    specialists: Vec<Specialist>,
}

struct PoolState {
    saved: SavedPool,
    running: HashMap<String, CancellationToken>,
    branch_operations: HashSet<String>,
}

struct PoolOwner {
    file: std::fs::File,
    creator_pid: u32,
}

impl Drop for PoolOwner {
    fn drop(&mut self) {
        if self.creator_pid == std::process::id() {
            // A parallel fork can temporarily retain our file descriptor even after drop.
            // Only the process that acquired the lease may explicitly release it.
            let _ = self.file.unlock();
        }
    }
}

pub struct AgentPoolManager {
    path: PathBuf,
    inner: Mutex<PoolState>,
    // Only one desktop/terminal process can hold the profile's active specialist pool. An OS
    // file lease disappears on crash, so an old worker cannot be mistaken for a live worker.
    _owner: PoolOwner,
}

impl AgentPoolManager {
    fn open(path: PathBuf) -> Result<Self, String> {
        let owner = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path.with_extension("lock"))
            .map_err(|e| e.to_string())?;
        owner.try_lock().map_err(|_| "Another Consilium process is managing this profile's specialists. Try again after its tasks have completed.")?;
        let owner = PoolOwner {
            file: owner,
            creator_pid: std::process::id(),
        };
        let mut saved: SavedPool = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|e| format!("Couldn't read the specialist roster: {e}"))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => SavedPool::default(),
            Err(e) => return Err(e.to_string()),
        };
        saved.limits.validate()?;
        let mut changed = false;
        // A provider process is never considered running after the owning Consilium has exited.
        for specialist in &mut saved.specialists {
            if specialist.status == SpecialistStatus::Active {
                specialist.status = if specialist.cancel_requested {
                    SpecialistStatus::Archived
                } else {
                    SpecialistStatus::Idle
                };
                specialist.last_error = Some("Consilium closed during the previous request. Inspect the worktree before continuing.".into());
                specialist.phase = "Interrupted".into();
                specialist.cancel_requested = false;
                specialist.updated_at = store::now_ms();
                changed = true;
            }
        }
        let pool = Self {
            path,
            _owner: owner,
            inner: Mutex::new(PoolState {
                saved,
                running: HashMap::new(),
                branch_operations: HashSet::new(),
            }),
        };
        if changed {
            pool.save(&pool.inner.lock().unwrap().saved)?;
        }
        Ok(pool)
    }

    fn save(&self, saved: &SavedPool) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(saved).map_err(|e| e.to_string())?;
        store::write_atomic(&self.path, &bytes)
            .map_err(|e| format!("Couldn't save the specialist roster: {e}"))
    }

    fn snapshot(&self) -> Result<RosterSnapshot, String> {
        let mut state = self.inner.lock().unwrap();
        let mut next = state.saved.clone();
        if next.expire_idle(store::now_ms()) {
            self.save(&next)?;
            state.saved = next;
        }
        Ok(RosterSnapshot {
            limits: state.saved.limits.clone(),
            blueprints: offered(self.path.parent()),
            specialists: state.saved.specialists.clone(),
        })
    }

    fn configure(&self, limits: PoolLimits) -> Result<(), String> {
        limits.validate()?;
        let mut state = self.inner.lock().unwrap();
        let mut next = state.saved.clone();
        next.limits = limits;
        self.save(&next)?;
        state.saved = next;
        Ok(())
    }

    fn edit(&self, id: &str, blueprint: Blueprint) -> Result<(), String> {
        blueprint.validate()?;
        self.change(id, |specialist| {
            specialist.blueprint = blueprint;
            Ok(())
        })
    }

    fn promote(&self, id: &str) -> Result<(), String> {
        self.change(id, |specialist| {
            if specialist.status == SpecialistStatus::Archived {
                return Err("Clone an archived specialist to reuse its persona.".into());
            }
            specialist.promoted = !specialist.promoted;
            Ok(())
        })
    }

    fn change(
        &self,
        id: &str,
        update: impl FnOnce(&mut Specialist) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut state = self.inner.lock().unwrap();
        let mut next = state.saved.clone();
        let specialist = find(&mut next, id)?;
        if specialist.status == SpecialistStatus::Active {
            return Err("Wait until the specialist is idle to change its persona.".into());
        }
        update(specialist)?;
        specialist.updated_at = store::now_ms();
        self.save(&next)?;
        state.saved = next;
        Ok(())
    }

    fn clone_persona(&self, id: &str) -> Result<String, String> {
        let mut state = self.inner.lock().unwrap();
        let mut next = state.saved.clone();
        let original = find(&mut next, id)?.clone();
        // Copy the blueprint, not the private scratchpad, previous result or git branch.
        let clone = new_specialist(
            original.blueprint,
            original.provider,
            original.workspace,
            original.conversation,
        );
        let id = clone.id.clone();
        next.specialists.push(clone);
        self.save(&next)?;
        state.saved = next;
        Ok(id)
    }

    fn terminate(&self, id: &str) -> Result<(), String> {
        let mut state = self.inner.lock().unwrap();
        let mut next = state.saved.clone();
        let specialist = find(&mut next, id)?;
        if specialist.status == SpecialistStatus::Active {
            specialist.cancel_requested = true;
            specialist.phase = "Stopping…".into();
        } else {
            specialist.status = SpecialistStatus::Archived;
            specialist.phase = "Terminated".into();
        }
        specialist.updated_at = store::now_ms();
        self.save(&next)?;
        state.saved = next;
        if let Some(token) = state.running.get(id) {
            token.cancel();
        }
        Ok(())
    }

    fn prepare_run(
        &self,
        blueprint: Blueprint,
        provider: String,
        workspace: PathBuf,
        conversation: String,
        task: String,
        id: Option<String>,
    ) -> Result<(Specialist, CancellationToken, u64), String> {
        self.prepare_with_receipt(blueprint, provider, workspace, conversation, task, id, None)
    }

    #[allow(clippy::too_many_arguments)]
    fn prepare_with_receipt(
        &self,
        blueprint: Blueprint,
        provider: String,
        workspace: PathBuf,
        conversation: String,
        task: String,
        id: Option<String>,
        delegated: Option<DelegationReceipt>,
    ) -> Result<(Specialist, CancellationToken, u64), String> {
        blueprint.validate()?;
        if task.trim().is_empty() || task.chars().count() > 24_000 {
            return Err("Enter a task of 1–24,000 characters.".into());
        }
        let mut state = self.inner.lock().unwrap();
        if state.running.len() >= state.saved.limits.max_concurrency {
            return Err("The specialist pool is at its concurrency limit. Wait for a slot or terminate a request.".into());
        }
        let mut next = state.saved.clone();
        next.expire_idle(store::now_ms());
        if let Some(receipt) = delegated {
            let prior: Vec<_> = next
                .delegated
                .iter()
                .filter(|old| {
                    old.conversation == receipt.conversation && old.generation == receipt.generation
                })
                .collect();
            if prior
                .iter()
                .any(|old| old.fingerprint == receipt.fingerprint)
            {
                return Err(
                    "This specialist task was already delegated for the current user message."
                        .into(),
                );
            }
            if prior.len() >= next.limits.max_concurrency.min(3) {
                return Err("The delegation budget for this user message has been used.".into());
            }
            next.delegated.push(receipt);
        }
        let index = if let Some(id) = id {
            if state.branch_operations.contains(&id) {
                return Err("A branch operation for this specialist is still running.".into());
            }
            let index = next
                .specialists
                .iter()
                .position(|spec| spec.id == id)
                .ok_or("Specialist not found.")?;
            let specialist = &next.specialists[index];
            if specialist.status != SpecialistStatus::Idle {
                return Err("Only an idle specialist can be woken.".into());
            }
            if specialist.blueprint != blueprint
                || specialist.provider != provider
                || specialist.workspace != workspace
            {
                return Err(
                    "The specialist's persona or workspace changed. Refresh and retry.".into(),
                );
            }
            Some(index)
        } else {
            next.specialists
                .iter()
                .enumerate()
                .filter(|(_, spec)| {
                    spec.status == SpecialistStatus::Idle
                        && spec.provider == provider
                        && spec.workspace == workspace
                        && spec.blueprint == blueprint
                        && !state.branch_operations.contains(&spec.id)
                })
                .max_by_key(|(_, spec)| (spec.promoted, spec.updated_at))
                .map(|(i, _)| i)
        };
        let index = index.unwrap_or_else(|| {
            next.specialists.push(new_specialist(
                blueprint,
                provider,
                workspace,
                conversation.clone(),
            ));
            next.specialists.len() - 1
        });
        let specialist = &mut next.specialists[index];
        specialist.conversation = conversation;
        specialist.task = task;
        specialist.status = SpecialistStatus::Active;
        specialist.last_error = None;
        specialist.phase = "Preparing isolated worktree".into();
        specialist.cancel_requested = false;
        specialist.updated_at = store::now_ms();
        specialist.turn_count = specialist.turn_count.saturating_add(1);
        let specialist = specialist.clone();
        self.save(&next)?;
        state.saved = next;
        let token = CancellationToken::new();
        state.running.insert(specialist.id.clone(), token.clone());
        Ok((specialist, token, state.saved.limits.ttl_seconds))
    }

    fn phase(&self, id: &str, phase: String) {
        let mut state = self.inner.lock().unwrap();
        if let Ok(specialist) = find(&mut state.saved, id) {
            if specialist.status == SpecialistStatus::Active && !specialist.cancel_requested {
                specialist.phase = phase;
            }
        }
    }

    fn record_worktree(&self, id: &str, path: PathBuf) -> Result<(), String> {
        let mut state = self.inner.lock().unwrap();
        let specialist = find(&mut state.saved, id)?;
        specialist.worktree = Some(path);
        if !specialist.cancel_requested {
            specialist.phase = "Waiting for provider".into();
        }
        // Save the worktree path before inference so it can be reviewed even after a crash.
        self.save(&state.saved)
    }

    fn finish(&self, id: &str, result: &Result<String, String>) -> Result<(), String> {
        let mut state = self.inner.lock().unwrap();
        state.running.remove(id);
        let specialist = find(&mut state.saved, id)?;
        specialist.status = if specialist.cancel_requested {
            SpecialistStatus::Archived
        } else {
            SpecialistStatus::Idle
        };
        specialist.phase = if specialist.cancel_requested {
            "Terminated"
        } else if result.is_ok() {
            "Hibernating"
        } else {
            "Interrupted"
        }
        .into();
        specialist.updated_at = store::now_ms();
        specialist.cancel_requested = false;
        match result {
            Ok(text) => specialist.summary = text.chars().take(12_000).collect(),
            Err(error) => specialist.last_error = Some(error.clone()),
        }
        self.save(&state.saved)
    }
}

fn find<'a>(saved: &'a mut SavedPool, id: &str) -> Result<&'a mut Specialist, String> {
    saved
        .specialists
        .iter_mut()
        .find(|s| s.id == id)
        .ok_or_else(|| "Specialist not found.".into())
}

fn new_specialist(
    blueprint: Blueprint,
    provider: String,
    workspace: PathBuf,
    conversation: String,
) -> Specialist {
    Specialist {
        id: format!("specialist-{}", uuid::Uuid::new_v4()),
        blueprint,
        provider,
        workspace,
        conversation,
        status: SpecialistStatus::Idle,
        promoted: false,
        task: String::new(),
        summary: String::new(),
        last_error: None,
        worktree: None,
        updated_at: store::now_ms(),
        turn_count: 0,
        phase: "Ready".into(),
        cancel_requested: false,
    }
}

/// The GUI is single-instance per profile. Separate data folders get independent pools.
fn pool(data: &Path) -> Result<Arc<AgentPoolManager>, String> {
    static POOLS: OnceLock<Mutex<HashMap<PathBuf, Weak<AgentPoolManager>>>> = OnceLock::new();
    let mut pools = POOLS.get_or_init(Mutex::default).lock().unwrap();
    if let Some(pool) = pools.get(data).and_then(Weak::upgrade) {
        return Ok(pool);
    }
    let pool = Arc::new(AgentPoolManager::open(data.join("agent-roster.json"))?);
    pools.insert(data.to_owned(), Arc::downgrade(&pool));
    Ok(pool)
}

/// Keep branch review actions and specialist execution mutually exclusive. A merge/discard
/// request holds this lease until git exits, while a running specialist holds its pool slot.
pub(crate) struct BranchLease {
    pool: Arc<AgentPoolManager>,
    id: String,
}

impl Drop for BranchLease {
    fn drop(&mut self) {
        self.pool
            .inner
            .lock()
            .unwrap()
            .branch_operations
            .remove(&self.id);
    }
}

pub(crate) fn reserve_worktree(data: &Path, id: &str) -> Result<Option<BranchLease>, String> {
    if !id.starts_with("specialist-") {
        return Ok(None);
    }
    let pool = pool(data)?;
    {
        let mut state = pool.inner.lock().unwrap();
        if state.running.contains_key(id) || !state.branch_operations.insert(id.to_owned()) {
            return Err("Wait for the specialist or its branch operation to finish before merging or discarding its branch.".into());
        }
    }
    Ok(Some(BranchLease {
        pool,
        id: id.to_owned(),
    }))
}

#[derive(Clone)]
pub(crate) struct Runtime {
    pub data: PathBuf,
    pub store: Arc<store::Store>,
    pub config: Arc<crate::config::Config>,
    pub bench: Arc<crate::bench::Bench>,
    pub memory: Arc<crate::memory::Memory>,
    pub ui: Arc<dyn crate::engine::Ui>,
    pub slot_dir: PathBuf,
    pub slot_limit: usize,
}

#[derive(Clone, Serialize)]
pub struct SpecialistVoiceResult {
    conversation: String,
    id: String,
    agent: String,
    role: String,
    voice_id: String,
    stereo_pan: f32,
    text: String,
}

impl Runtime {
    fn note(&self, conversation: &str, text: &str) -> Result<(), String> {
        let event = self.store.append(
            conversation,
            crate::council::CONSILIUM,
            "system",
            vec![],
            text,
        )?;
        self.ui.event(&event);
        Ok(())
    }
}

fn conversation_workspace(engine: &Runtime, conversation: &str) -> Result<PathBuf, String> {
    let meta = engine.store.meta(conversation)?;
    let folder = meta
        .workspace
        .or_else(|| engine.config.get().default_workspace)
        .ok_or("Set this conversation's project folder first.")?;
    // The existing branch drawer hashes this exact, stored path. Preserve it so the parent
    // checkout can list and review a specialist's branch, including older saved profiles.
    let workspace = PathBuf::from(folder);
    if !workspace.is_dir() || worktree::repos(&workspace).is_empty() {
        return Err("Specialists need a project containing a git checkout for isolation.".into());
    }
    Ok(workspace)
}

fn choose_provider(
    engine: &Runtime,
    conversation: &str,
    blueprint: &Blueprint,
    requested: Option<&str>,
) -> Result<String, String> {
    let config = engine.config.get();
    let eligible = |id: &str| {
        config.members.iter().any(|member| member == id)
            && !crate::switched::is_off(engine.store.dir(), conversation, id)
            && engine.bench.until(id, store::now_ms()).is_none()
            && !crate::localpower::is_powered_off(id)
            && agents::by_id(id).is_some_and(agents::installed)
    };
    if let Some(id) = requested.filter(|s| !s.is_empty()) {
        return if eligible(id) {
            Ok(id.into())
        } else {
            Err("The selected council provider is unavailable or powered off.".into())
        };
    }
    let wants_local = blueprint.model_tier == "fast";
    config
        .members
        .iter()
        .filter(|id| !crate::red_team::specialist(id) && eligible(id))
        .min_by_key(|id| {
            let mismatch = agents::is_local_id(id) != wants_local;
            let api_for_edit = blueprint.tool_allowlist.iter().any(|tool| tool == "edit")
                && agents::by_id(id).is_some_and(|agent| agents::provider_of(agent).is_some());
            (api_for_edit, mismatch)
        })
        .cloned()
        .ok_or_else(|| "No available council provider can run the specialist.".into())
}

fn spawn_turn(
    pool: Arc<AgentPoolManager>,
    engine: Runtime,
    specialist: Specialist,
    token: CancellationToken,
    ttl: u64,
) {
    tauri::async_runtime::spawn(async move {
        let _ = run_specialist(pool, engine, specialist, token, ttl, None, None).await;
    });
}

/// Council-initiated work is awaited by the parent turn, including cancellation and cleanup.
async fn run_specialist(
    pool: Arc<AgentPoolManager>,
    engine: Runtime,
    specialist: Specialist,
    token: CancellationToken,
    ttl: u64,
    requester: Option<&str>,
    parent_cancel: Option<&CancellationToken>,
) -> Result<(), String> {
    let title = format!(
        "{} specialist ({})",
        specialist.blueprint.role, specialist.provider
    );
    let _ = engine.note(
        &specialist.conversation,
        &format!(
            "{title} started a task in an isolated worktree (turn {}).",
            specialist.turn_count
        ),
    );
    // Hold the maintenance lease through specialist result persistence, not just its CLI call.
    let mut _maintenance_lease = None;
    let work = async {
        crate::cli_updates::wait_startup(&token).await;
        _maintenance_lease = Some(crate::cli_updates::wait_shared(&token).await?);
        run_turn(&pool, &engine, &specialist, &token, requester).await
    };
    tokio::pin!(work);
    let parent_stopped = async {
        if let Some(cancel) = parent_cancel {
            cancel.cancelled().await;
        } else {
            std::future::pending::<()>().await;
        }
    };
    let result = tokio::select! {
        result = &mut work => result,
        _ = tokio::time::sleep(Duration::from_secs(ttl)) => {
            token.cancel();
            // Keep the concurrency slot until the normal provider runner has cleaned up.
            let _ = work.await;
            Err(format!("The {ttl}-second request time limit expired."))
        }
        _ = parent_stopped => {
            token.cancel();
            let _ = work.await;
            Err("The parent council request was stopped.".into())
        }
    };
    let save_error = pool.finish(&specialist.id, &result).err();
    let report = match &result {
        Ok(text) if token.is_cancelled() => {
            format!("{title} stopped after producing a result.\n\n{text}")
        }
        Ok(text) => format!("{title} completed its task and is reusable.\n\n{text}"),
        Err(error) => format!("{title} stopped. {error}"),
    };
    let _ = engine.note(&specialist.conversation, &report);
    if let Ok(text) = &result {
        if !text.trim().is_empty() && !token.is_cancelled() {
            engine.ui.specialist_voice(&SpecialistVoiceResult {
                conversation: specialist.conversation.clone(),
                id: format!("{}-{}", specialist.id, specialist.turn_count),
                agent: specialist.id.clone(),
                role: specialist.blueprint.role.clone(),
                voice_id: specialist.blueprint.voice_id.clone(),
                stereo_pan: specialist.blueprint.stereo_pan,
                text: text.clone(),
            });
        }
    }
    if let Some(error) = save_error {
        let _ = engine.note(&specialist.conversation, &error);
    }
    result.map(|_| ())
}

async fn run_turn(
    pool: &Arc<AgentPoolManager>,
    engine: &Runtime,
    specialist: &Specialist,
    token: &CancellationToken,
    requester: Option<&str>,
) -> Result<String, String> {
    let agent = agents::by_id(&specialist.provider).ok_or("The selected provider was removed.")?;
    let _working = crate::link::working(&format!("{} specialist", specialist.blueprint.role));
    // Worktree creation is blocking git/filesystem I/O. Never fall back to the primary checkout.
    let data = engine.data.clone();
    let workspace = specialist.workspace.clone();
    let id = specialist.id.clone();
    let isolated = tokio::task::spawn_blocking(move || worktree::prepare(&data, &workspace, &id))
        .await
        .map_err(|e| e.to_string())??
        .ok_or("No isolated git worktree could be created.")?;
    pool.record_worktree(&specialist.id, isolated.dir.clone())?;
    if token.is_cancelled() {
        return Err("Stopped.".into());
    }
    let _slot = if agents::provider_of(agent).is_none() {
        crate::engine::wait_for_agent_slot(engine.slot_dir.clone(), engine.slot_limit, token)
            .await?
    } else {
        None
    };
    let _asking = crate::auto_power::global().busy(agent.id);
    if crate::localpower::is_powered_off(agent.id) {
        return Err("The selected local provider was switched off.".into());
    }
    let mut access = specialist.blueprint.access(engine.config.access(agent.id));
    if let Some(requester) = requester {
        // API requesters can delegate according to their configured Council permissions but
        // cannot use a specialist to bypass the requesting AI's explicitly selected access.
        let ceiling = specialist.blueprint.access(engine.config.access(requester));
        access = cap_access(access, ceiling);
    }
    let visible_access = agents::prompt_access(agents::effective_kind(agent), access);
    let workspace_note = if visible_access == Access::Chat {
        format!("An isolated worktree is reserved at {}. Your current provider permissions allow chat only; report recommendations and state which file changes need execution by a permitted agent.", isolated.dir.display())
    } else {
        isolated.note
    };
    let system = format!("You are a specialist named {}. {}\n\n{}\nYour task has separate scope from other council members. Report a concise outcome, changed files, verification and any unfinished work to the council. Do not push or merge the worktree into the main checkout.\nTool access: {:?}.", specialist.blueprint.role, specialist.blueprint.system_prompt, workspace_note, visible_access);
    let mut prompt = String::new();
    let scopes = &specialist.blueprint.memory_scopes;
    if scopes.iter().any(|scope| scope == "global") {
        if let Some(memory) = engine.memory.for_prompt() {
            prompt.push_str(&format!("Shared council memory:\n{memory}\n\n"));
        }
    }
    if scopes.iter().any(|scope| scope == "project") {
        if let Some(notes) =
            crate::memory::project_notes(&specialist.workspace, agents::is_local(agent))
        {
            prompt.push_str(&format!("Project notes:\n{notes}\n\n"));
        }
    }
    if scopes.iter().any(|scope| scope == "agent") && !specialist.summary.is_empty() {
        prompt.push_str(&format!(
            "Your prior task result (may be superseded by the current request):\n{}\n\n",
            specialist.summary
        ));
    }
    let scoped_project = engine
        .config
        .get()
        .project_memory
        .then(|| specialist.workspace.to_string_lossy());
    let allowed: Vec<String> = scopes
        .iter()
        .filter(|scope| scope.as_str() != "project" || scoped_project.is_some())
        .cloned()
        .collect();
    if !allowed.is_empty() {
        prompt.push_str(&crate::scoped_memory::for_prompt_scopes(
            &engine.data,
            scoped_project.as_deref(),
            &specialist.id,
            &specialist.task,
            3_000,
            &allowed,
        ));
    }
    prompt.push_str(&format!("Current task:\n{}", specialist.task));
    let id = specialist.id.clone();
    let owner = pool.clone();
    let activity: agents::ActivitySink = Arc::new(move |signal| {
        owner.phase(
            &id,
            crate::redact::scrub(&signal.label)
                .chars()
                .take(120)
                .collect(),
        );
    });
    let local_window = match agents::provider_of(agent) {
        Some(provider) => tokio::select! {
            value = crate::apiagent::routed_local_window(agent.id, provider) => value,
            _ = token.cancelled() => return Err("Stopped.".into()),
        },
        None => None,
    };
    let chosen = engine.config.model(agent.id);
    if let Some(why) = crate::limits::sits_out(&engine.data, &engine.store, engine.ui.as_ref(), &specialist.conversation, agent) { return Err(why); }
    let files = crate::attach::Files::default();
    let work = agents::run_with_files_observed(
        agent,
        access,
        Some(&isolated.dir),
        &system,
        &prompt,
        &files,
        token,
        Some(activity),
        Vec::new(),
        chosen.as_deref(),
        local_window,
    );
    let reply = crate::live_runs::beside(&engine.data, &specialist.conversation, agent.id, token, work).await?;
    // Keep provider quota accounting in the same conversation store as ordinary council turns.
    let _ = engine
        .store
        .append_hidden_usage(&specialist.conversation, agent.id, reply.usage);
    if token.is_cancelled() {
        return Err("Stopped.".into());
    }
    let memory_notes = crate::scoped_memory::after_reply_scopes(
        &engine.data,
        scoped_project.as_deref(),
        &specialist.id,
        &reply.text,
        &allowed,
    );
    let public = crate::redact::scrub(&crate::scoped_memory::strip_directives(&reply.text));
    if !memory_notes.is_empty() {
        let _ = engine.note(&specialist.conversation, &format!("{} specialist processed {} scoped memory action(s). Review their status in the Memory Inspector.", specialist.blueprint.role, memory_notes.len()));
    }
    Ok(public)
}

fn cap_access(access: Access, ceiling: Access) -> Access {
    match (access, ceiling) {
        (Access::Chat, _) | (_, Access::Chat) => Access::Chat,
        (Access::Read, _) | (_, Access::Read) => Access::Read,
        _ => Access::Edit,
    }
}

pub(crate) const DELEGATION_PROMPT: &str = "\nIf an independent specialist would add substantive value to this project task, ask for one specialist with a single JSON line:\nSPECIALIST: {\"role\":\"Reviewer\",\"task\":\"Review these specific risks in the project\",\"provider\":null}\nRoles: Orchestrator, Architect, Coder, Reviewer. Provider is an optional configured council AI id; null selects by model tier. Specialists use isolated worktrees, capped Council permissions and a finite per-user-message budget. Delegate a narrowly scoped task once, not work already assigned to another AI. Their report will appear in the conversation.\n";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Delegation {
    role: String,
    task: String,
    provider: Option<String>,
}

fn take_delegation(reply: &str) -> (String, Option<Result<Delegation, String>>) {
    let mut public = String::new();
    let mut found = None;
    let mut fenced = false;
    for line in reply.split_inclusive('\n') {
        let trim = line.trim();
        if fenced {
            fenced = !crate::runcmd::fenced_block_end(trim);
        } else if crate::runcmd::fenced_block_start(trim).is_some() {
            fenced = true;
        } else if let Some(json) = trim.strip_prefix("SPECIALIST:") {
            if found.is_none() {
                found = Some(serde_json::from_str(json.trim()).map_err(|_| "Use one valid SPECIALIST JSON object with role, task and optional provider.".into()));
            }
            continue;
        }
        public.push_str(line);
    }
    (public, found)
}

/// Execute at most one structured request from the ordinary Council host. Specialist replies
/// themselves never enter this parser, so specialist recursion cannot create new work.
pub(crate) async fn delegate(
    engine: Runtime,
    conversation: &str,
    generation: Option<&str>,
    requester: &str,
    reply: &str,
    cancel: &CancellationToken,
) -> String {
    use sha2::{Digest, Sha256};
    let (mut public, request) = take_delegation(reply);
    let Some(request) = request else {
        return public;
    };
    let result = async {
        if cancel.is_cancelled() {
            return Err("The parent council request was stopped.".to_owned());
        }
        let generation = generation.ok_or("A specialist request needs a current human message.")?;
        if !engine.config.is_member(requester) {
            return Err("Only a council member can delegate a specialist.".into());
        }
        let request = request?;
        let workspace = conversation_workspace(&engine, conversation)?;
        let key = role_key(request.role.trim());
        let blueprint = offered(Some(&engine.data))
            .into_iter()
            .find(|blueprint| role_key(&blueprint.role) == key)
            .ok_or("Use one of the built-in specialist roles, or one that is in use in the Agent Shed.")?;
        let provider = choose_provider(
            &engine,
            conversation,
            &blueprint,
            request.provider.as_deref(),
        )?;
        let normalized = request
            .task
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        let fingerprint = Sha256::digest(format!("{}\n{normalized}", blueprint.role).as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        let receipt = DelegationReceipt {
            conversation: conversation.into(),
            generation: generation.into(),
            fingerprint,
        };
        let pool = pool(&engine.data)?;
        let role = blueprint.role.clone();
        let (specialist, token, ttl) = pool.prepare_with_receipt(
            blueprint,
            provider,
            workspace,
            conversation.into(),
            request.task,
            None,
            Some(receipt),
        )?;
        run_specialist(
            pool,
            engine,
            specialist,
            token,
            ttl,
            Some(requester),
            Some(cancel),
        )
        .await?;
        Ok::<String, String>(format!(
            "The {role} specialist completed its request. Its report is posted above."
        ))
    }
    .await;
    if !public.trim_end().is_empty() {
        public.push_str("\n\n");
    }
    match result {
        Ok(note) => public.push_str(&note),
        Err(error) => public.push_str(&format!("Specialist request ended: {error}")),
    }
    public
}

#[tauri::command]
pub fn roster_list(state: State<'_, AppState>) -> Result<RosterSnapshot, String> {
    pool(&state.engine.data)?.snapshot()
}

#[tauri::command]
pub fn roster_configure(state: State<'_, AppState>, limits: PoolLimits) -> Result<(), String> {
    pool(&state.engine.data)?.configure(limits)
}

#[tauri::command]
pub fn roster_spawn(
    state: State<'_, AppState>,
    conversation: String,
    blueprint: Blueprint,
    provider: Option<String>,
    task: String,
) -> Result<String, String> {
    let engine = state.engine.specialist_runtime();
    let workspace = conversation_workspace(&engine, &conversation)?;
    let provider = choose_provider(&engine, &conversation, &blueprint, provider.as_deref())?;
    let pool = pool(&engine.data)?;
    let (specialist, token, ttl) =
        pool.prepare_run(blueprint, provider, workspace, conversation, task, None)?;
    let id = specialist.id.clone();
    spawn_turn(pool, engine, specialist, token, ttl);
    Ok(id)
}

#[tauri::command]
pub fn roster_wake(
    state: State<'_, AppState>,
    id: String,
    conversation: String,
    task: String,
) -> Result<String, String> {
    let engine = state.engine.specialist_runtime();
    let workspace = conversation_workspace(&engine, &conversation)?;
    let pool = pool(&engine.data)?;
    let specialist = pool
        .snapshot()?
        .specialists
        .into_iter()
        .find(|s| s.id == id)
        .ok_or("Specialist not found.")?;
    if workspace != specialist.workspace {
        return Err("Switch to the specialist's project before waking it.".into());
    }
    choose_provider(
        &engine,
        &conversation,
        &specialist.blueprint,
        Some(&specialist.provider),
    )?;
    let (specialist, token, ttl) = pool.prepare_run(
        specialist.blueprint,
        specialist.provider,
        workspace,
        conversation,
        task,
        Some(id.clone()),
    )?;
    spawn_turn(pool, engine, specialist, token, ttl);
    Ok(id)
}

#[tauri::command]
pub fn roster_clone(state: State<'_, AppState>, id: String) -> Result<String, String> {
    pool(&state.engine.data)?.clone_persona(&id)
}

#[tauri::command]
pub fn roster_edit(
    state: State<'_, AppState>,
    id: String,
    blueprint: Blueprint,
) -> Result<(), String> {
    pool(&state.engine.data)?.edit(&id, blueprint)
}

#[tauri::command]
pub fn roster_promote(state: State<'_, AppState>, id: String) -> Result<(), String> {
    pool(&state.engine.data)?.promote(&id)
}

#[tauri::command]
pub fn roster_terminate(state: State<'_, AppState>, id: String) -> Result<(), String> {
    pool(&state.engine.data)?.terminate(&id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> PathBuf {
        let path = std::env::temp_dir().join(format!("consilium-roster-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn prepare(
        pool: &AgentPoolManager,
        role: &Blueprint,
        workspace: &Path,
    ) -> Result<(Specialist, CancellationToken, u64), String> {
        pool.prepare_run(
            role.clone(),
            "gpt".into(),
            workspace.to_owned(),
            "chat".into(),
            "new task".into(),
            None,
        )
    }

    #[test]
    fn specialists_reuse_only_matching_idle_personas_and_workspace() {
        let dir = temp();
        let path = dir.join("roster.json");
        let pool = AgentPoolManager::open(path.clone()).unwrap();
        let role = &blueprints()[0];
        let (first, _, _) = prepare(&pool, role, &dir).unwrap();
        let (second, second_token, _) = prepare(&pool, role, &dir).unwrap();
        assert_ne!(first.id, second.id);
        pool.finish(&first.id, &Ok("Prior result".into())).unwrap();
        let (reused, _, _) = prepare(&pool, role, &dir).unwrap();
        assert_eq!(first.id, reused.id);
        assert_eq!(reused.summary, "Prior result");
        pool.finish(&reused.id, &Ok("New result".into())).unwrap();
        let (other, _, _) = prepare(&pool, role, &dir.join("other project")).unwrap();
        assert_ne!(other.id, first.id);
        pool.terminate(&second.id).unwrap();
        assert!(second_token.is_cancelled());
        pool.finish(&second.id, &Err("Stopped".into())).unwrap();
        let clone = pool.clone_persona(&first.id).unwrap();
        let snapshot = pool.snapshot().unwrap();
        assert!(snapshot
            .specialists
            .iter()
            .any(|s| s.id == clone && s.summary.is_empty() && s.worktree.is_none()));
        assert!(snapshot
            .specialists
            .iter()
            .any(|s| s.id == second.id && s.status == SpecialistStatus::Archived));
        drop(pool);
        let reopened = AgentPoolManager::open(path).unwrap().snapshot().unwrap();
        assert!(reopened
            .specialists
            .iter()
            .any(|s| s.id == first.id && s.summary == "New result"));
        assert!(reopened.specialists.iter().any(|s| s.id == other.id
            && s.status == SpecialistStatus::Idle
            && s.last_error.is_some()));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_the_pool_owner_releases_an_inherited_profile_lease() {
        let dir = temp();
        let path = dir.join("roster.json");
        let pool = AgentPoolManager::open(path.clone()).unwrap();
        let inherited = PoolOwner {
            file: pool._owner.file.try_clone().unwrap(),
            creator_pid: pool._owner.creator_pid.wrapping_add(1),
        };
        drop(inherited);
        assert!(AgentPoolManager::open(path.clone()).is_err());

        let still_open = pool._owner.file.try_clone().unwrap();
        drop(pool);
        let reopened = AgentPoolManager::open(path)
            .expect("the creator's drop releases the lease even with an inherited file");
        drop(reopened);
        drop(still_open);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn limit_and_cancellation_hold_slot_until_cleanup_and_promotion_retains_persona() {
        let dir = temp();
        let pool = AgentPoolManager::open(dir.join("roster.json")).unwrap();
        pool.configure(PoolLimits {
            max_concurrency: 1,
            ttl_seconds: 30,
            idle_ttl_hours: 1,
        })
        .unwrap();
        let role = &blueprints()[1];
        let (first, token, ttl) = prepare(&pool, role, &dir).unwrap();
        assert_eq!(ttl, 30);
        assert!(prepare(&pool, role, &dir).is_err());
        pool.terminate(&first.id).unwrap();
        assert!(token.is_cancelled());
        assert!(prepare(&pool, role, &dir).is_err());
        pool.finish(&first.id, &Err("Stopped".into())).unwrap();
        let (second, _, _) = prepare(&pool, role, &dir).unwrap();
        pool.finish(&second.id, &Ok("Finished".into())).unwrap();
        pool.promote(&second.id).unwrap();
        let clone = pool.clone_persona(&second.id).unwrap();
        let mut saved = pool.inner.lock().unwrap().saved.clone();
        let now = store::now_ms() + 3_600_000;
        assert!(saved.expire_idle(now));
        assert_eq!(
            find(&mut saved, &second.id).unwrap().status,
            SpecialistStatus::Idle
        );
        assert_eq!(
            find(&mut saved, &clone).unwrap().status,
            SpecialistStatus::Archived
        );
        drop(pool);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn persona_never_elevates_existing_provider_access() {
        let templates = blueprints();
        for template in &templates {
            template.validate().unwrap();
        }
        let coder = templates
            .iter()
            .find(|template| template.role == "Coder")
            .unwrap();
        assert_eq!(coder.access(Access::Chat), Access::Chat);
        assert_eq!(coder.access(Access::Own), Access::Chat);
        assert_eq!(coder.access(Access::Read), Access::Read);
        assert_eq!(coder.access(Access::Unrestricted), Access::Edit);
        let reviewer = templates
            .iter()
            .find(|template| template.role == "Reviewer")
            .unwrap();
        assert_eq!(reviewer.access(Access::Unrestricted), Access::Read);
    }

    #[test]
    fn branch_review_and_waking_a_specialist_are_mutually_exclusive() {
        let dir = temp();
        let pool = pool(&dir).unwrap();
        let role = blueprints()[0].clone();
        let (first, _, _) = prepare(&pool, &role, &dir).unwrap();
        assert!(reserve_worktree(&dir, &first.id).is_err());
        pool.finish(&first.id, &Ok("Done".into())).unwrap();
        let lease = reserve_worktree(&dir, &first.id).unwrap().unwrap();
        assert!(pool
            .prepare_run(
                role.clone(),
                "gpt".into(),
                dir.clone(),
                "chat".into(),
                "next".into(),
                Some(first.id.clone())
            )
            .is_err());
        drop(lease);
        assert!(pool
            .prepare_run(
                role,
                "gpt".into(),
                dir.clone(),
                "chat".into(),
                "next".into(),
                Some(first.id.clone())
            )
            .is_ok());
        pool.finish(&first.id, &Ok("Done again".into())).unwrap();
        drop(pool);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn council_delegation_is_structured_and_budgeted_per_human_message() {
        let reply = "I can delegate the review.\n```\nSPECIALIST: example\n```\nSPECIALIST: {\"role\":\"Reviewer\",\"task\":\"Review the diff\"}\nSPECIALIST: {\"role\":\"Coder\",\"task\":\"Other task\"}\n";
        let (public, request) = take_delegation(reply);
        assert_eq!(
            public,
            "I can delegate the review.\n```\nSPECIALIST: example\n```\n"
        );
        assert_eq!(request.unwrap().unwrap().role, "Reviewer");
        let dir = temp();
        let path = dir.join("roster.json");
        let pool = AgentPoolManager::open(path.clone()).unwrap();
        assert!(AgentPoolManager::open(path).is_err());
        pool.configure(PoolLimits {
            max_concurrency: 2,
            ..PoolLimits::default()
        })
        .unwrap();
        let blueprint = blueprints()[0].clone();
        let delegate = |generation: &str, fingerprint: &str| {
            pool.prepare_with_receipt(
                blueprint.clone(),
                "gpt".into(),
                dir.clone(),
                "chat".into(),
                "task".into(),
                None,
                Some(DelegationReceipt {
                    conversation: "chat".into(),
                    generation: generation.into(),
                    fingerprint: fingerprint.into(),
                }),
            )
        };
        let (first, _, _) = delegate("human-1", "task-a").unwrap();
        pool.finish(&first.id, &Ok("Done".into())).unwrap();
        assert!(delegate("human-1", "task-a").is_err());
        let (second, _, _) = delegate("human-1", "task-b").unwrap();
        pool.finish(&second.id, &Ok("Done".into())).unwrap();
        assert!(delegate("human-1", "task-c").is_err());
        assert!(delegate("human-2", "task-a").is_ok());
        assert_eq!(cap_access(Access::Edit, Access::Read), Access::Read);
        assert_eq!(cap_access(Access::Read, Access::Chat), Access::Chat);
        drop(pool);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
