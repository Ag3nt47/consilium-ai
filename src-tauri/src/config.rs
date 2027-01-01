//! Council settings: which AIs are members, and how much access each one has.
//!
//! Stored as `council.json` in the app's data folder. Access above "chat" only matters in a
//! conversation that has a project folder; without one every AI runs in an empty folder.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;

use crate::saved::Fault;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    /// Sees only the conversation; runs in an empty folder with tools off.
    #[default]
    Chat,
    /// Can read the conversation's project folder.
    Read,
    /// Can read and edit files in the project folder.
    Edit,
    /// Runs in the project folder with the permissions the person already approved in that
    /// AI's own tool (Codex config, Claude Code settings, Gemini approvals). Consilium adds none.
    Own,
    /// Runs in the project folder with every approval and sandbox check turned off, using each
    /// tool's own bypass switch: it can run any command, install software and change any file.
    Unrestricted,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Council {
    /// Agent ids in the council, in answering order.
    pub members: Vec<String>,
    /// Local models already added to the council once (they join powered off; see
    /// `localpower`). A model the person later removes from the council isn't added back.
    #[serde(default)]
    pub local_joined: Vec<String>,
    /// Preferred local model when an explicit fallback order has not been set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_ai_favorite: Option<String>,
    /// Local model IDs in the order they should take over automatic work.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub local_ai_fallback_order: Vec<String>,
    /// Allow Consilium to start ranked local AIs automatically as backup when cloud AIs cannot answer.
    #[serde(default = "yes")]
    pub auto_local_backup: bool,
    /// Minimum free memory (MiB) kept on this computer in addition to a backup model's weights.
    #[serde(default = "default_local_backup_min_free_ram_mb")]
    pub local_backup_min_free_ram_mb: u64,
    /// Activate local backup when every ready cloud AI is out or at/below this remaining % (0 = only when all cloud AIs are out).
    #[serde(default)]
    pub local_backup_cloud_below_percent: u8,
    #[serde(default)]
    pub access: HashMap<String, Access>,
    /// Model per AI, chosen in its council box (#29). An AI without one uses its CLI's default.
    #[serde(default)]
    pub models: HashMap<String, String>,
    /// Project folder for conversations that don't set their own.
    #[serde(default)]
    pub default_workspace: Option<String>,
    /// Access for every AI without its own setting, including AIs added later.
    #[serde(default)]
    pub default_access: Access,
    /// Show codex-reset.com's unofficial forecast of the next global Codex usage reset (to the
    /// human and the AIs). Off unless the person turns it on, since it asks a third-party site.
    #[serde(default)]
    pub reset_forecast: bool,
    /// Exact elevated or install commands the human chose to always allow on this computer
    /// (in the form `prompt::grants_in_request` returns). Every AI may run them without asking.
    #[serde(default)]
    pub saved_grants: Vec<String>,
    /// Start another round on its own when a turn ends with tasks still open (see `autocontinue`).
    #[serde(default = "yes")]
    pub auto_continue: bool,
    /// Full-capacity AIs work in their own copy of each git repository (a worktree on the
    /// branch `consilium/<id>`) instead of the project folder; see `worktree`. Off by default.
    #[serde(default)]
    pub isolate_agents: bool,
    /// Command boxes from a Full-capacity AI run on their own on this computer, without a Run
    /// click each time (see `runcmd::auto_runnable`). Admin commands still wait. Off by default.
    #[serde(default)]
    pub auto_run_commands: bool,
    /// A newer staged build installs by itself and Consilium restarts into it, with the AIs' work
    /// resuming after (see `autoinstall`). On by default, including for existing installs.
    #[serde(default = "yes")]
    pub auto_install_updates: bool,
    /// Automatically maintain the selected publisher-managed CLI installations when idle.
    #[serde(default = "yes")]
    pub auto_update_agent_clis: bool,
    /// Local models get short instructions, the current request restated last, and a check that
    /// sends a drifting reply back once (see `local_focus`). On by default, including for
    /// existing installs.
    #[serde(default = "yes")]
    pub local_focus: bool,
    /// Apply SwitchBlade to ordinary local turns, including on existing installations.
    #[serde(default = "yes")]
    pub super_harness: bool,
    /// Install newer SwitchBlade releases by themselves, apart from Consilium's own updates.
    #[serde(default = "yes")]
    pub auto_update_switchblade: bool,
    /// Supplied by the running engine for the UI. Saved settings cannot override it.
    #[serde(skip_deserializing, default = "crate::super_harness::version", skip_serializing_if = "str::is_empty")]
    pub super_harness_version: &'static str,
    /// When a local model reports its work finished in a chat with Auto-run on, Consilium runs
    /// the project's own checks and holds "done" until they pass (see `work_check`). On by
    /// default, including for existing installs.
    #[serde(default = "yes")]
    pub local_checks: bool,
    /// AIs working in a project folder get an extract of its `memory/` files and can add to them
    /// with `MEMORY:` lines (see `memory_bank`). On by default, including for existing installs.
    #[serde(default = "yes")]
    pub project_memory: bool,
    /// How local AIs work on a request unless it names its own mode: code (read, change, test),
    /// plan (read only) or debug (reproduce before changing). See `local_focus::Mode`.
    #[serde(default)]
    pub local_mode: crate::local_focus::Mode,
    /// Keep a log of hand-overs from local AIs to cloud AIs for fine-tuning offline (see
    /// `handover_log`). Off unless the person turns it on.
    #[serde(default)]
    pub handover_log: bool,
    /// Random scope for pairing replies within a single opt-in period. Older
    /// continuously enabled profiles have no scope until the next opt-in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) handover_log_session: Option<String>,
    /// Keep a line for every turn a local AI takes, to see why it did well or badly (see
    /// `local_work_log`). On by default, including for existing installs; the log stays on this
    /// computer.
    #[serde(default = "yes")]
    pub local_work_log: bool,
    /// Show each AI's answer in the window while it is written (see `draft`). On by default; off,
    /// every AI is asked exactly as before there were drafts.
    #[serde(default = "yes")]
    pub live_replies: bool,
    /// Explain cards, windows and the other features to a cloud AI only when the conversation calls
    /// for them or it asks (see `guides`). On by default; off, every request explains them all.
    #[serde(default = "yes")]
    pub guides_on_demand: bool,
    /// Give cloud AIs a long conversation in a shorter form, with older messages on request (see
    /// `prompt::SHORT_TOTAL` and `recall`). On by default; off, up to 80,000 characters of it go
    /// with every request.
    #[serde(default = "yes")]
    pub short_history: bool,
    /// Ask a local model's server to hold its replies to a fixed shape (see `local_reply`). Off
    /// by default: it has not been measured whether a given model works better with it.
    #[serde(default)]
    pub local_shaped_replies: bool,
    /// Let local models that can think before they answer do so. Off, their server is asked for
    /// the answer at once (see `apiagent`); a model that cannot be hushed is left as it is.
    #[serde(default = "yes")]
    pub local_thinking: bool,
    /// Find messages by what they are about, with an embedding model on this computer (see
    /// `meaning`). Off unless the person turns it on, and it does nothing until they also choose
    /// a model. The address is checked again wherever it is used: this file can be edited.
    #[serde(default)]
    pub meaning_search: bool,
    #[serde(default)]
    pub meaning_server: String,
    #[serde(default)]
    pub meaning_model: String,
    /// Keep a line for every turn a cloud AI takes with how long it took and how it ended, for
    /// the scorecard (see `cloud_turn_log`). On by default, including for existing installs; the
    /// log stays on this computer.
    #[serde(default = "yes")]
    pub cloud_turn_log: bool,
}

impl Council {
    fn stop_handover_log(&mut self) {
        self.handover_log = false;
        self.handover_log_session = None;
    }

    pub(crate) fn logging_enabled(&self) -> bool {
        self.handover_log && self.handover_log_session.as_ref().is_none_or(|id| uuid::Uuid::parse_str(id).is_ok())
    }

    pub fn local_ai_priority(&self) -> Vec<String> {
        let mut priority = Vec::new();
        if let Some(favorite) = &self.local_ai_favorite {
            priority.push(favorite.clone());
        }
        for id in &self.local_ai_fallback_order {
            if !priority.contains(id) {
                priority.push(id.clone());
            }
        }
        priority
    }

    /// Ranked local AIs available for automatic backup when automatic backup is enabled.
    pub fn auto_local_backup_priority(&self) -> Vec<String> {
        if self.auto_local_backup {
            self.local_ai_priority()
        } else {
            Vec::new()
        }
    }
}

pub const MAX_BACKUP_FREE_RAM_MB: u64 = 65_536;
pub const MAX_BACKUP_CLOUD_BELOW_PERCENT: u8 = 99;

pub fn default_local_backup_min_free_ram_mb() -> u64 {
    crate::localpower::HEADROOM_MB
}

fn yes() -> bool {
    true
}

impl Default for Council {
    fn default() -> Self {
        Council {
            members: vec!["gpt".into(), "claude".into()],
            local_joined: Vec::new(),
            local_ai_favorite: None,
            local_ai_fallback_order: Vec::new(),
            auto_local_backup: true,
            local_backup_min_free_ram_mb: default_local_backup_min_free_ram_mb(),
            local_backup_cloud_below_percent: 0,
            access: HashMap::new(),
            models: HashMap::new(),
            default_workspace: None,
            default_access: Access::Chat,
            reset_forecast: false,
            saved_grants: Vec::new(),
            auto_continue: true,
            isolate_agents: false,
            auto_run_commands: false,
            auto_install_updates: true,
            auto_update_agent_clis: true,
            local_focus: true,
            super_harness: true,
            auto_update_switchblade: true,
            super_harness_version: crate::super_harness::version(),
            local_checks: true,
            project_memory: true,
            local_mode: crate::local_focus::Mode::Code,
            handover_log: false,
            handover_log_session: None,
            local_work_log: true,
            live_replies: true,
            guides_on_demand: true,
            short_history: true,
            local_shaped_replies: false,
            local_thinking: true,
            meaning_search: false,
            meaning_server: String::new(),
            meaning_model: String::new(),
            cloud_turn_log: true,
        }
    }
}

pub struct Config {
    path: PathBuf,
    council: Mutex<Council>,
    /// Why the last look at the file gave nothing. The settings in memory are then not the saved ones.
    fault: Mutex<Option<Fault>>,
}

impl Config {
    pub fn load(path: PathBuf) -> Self {
        let config = Config { path, council: Mutex::default(), fault: Mutex::default() };
        drop(config.current());
        config
    }

    fn read(path: &std::path::Path) -> Result<Option<Council>, Fault> {
        Ok(crate::saved::read_json::<Council>(path)?.map(|mut c| {
            c.members.retain(|m| crate::agents::by_id(m).is_some());
            c.members.dedup();
            if !c.logging_enabled() || !crate::handover_log::direct_settings(path) {
                c.stop_handover_log();
            }
            c
        }))
    }

    /// The settings as saved, re-read each time, so a change made in the app shows up in the
    /// terminal command and the other way round. (Kept in memory too, for when the file can't be read.)
    fn current(&self) -> std::sync::MutexGuard<'_, Council> {
        let mut c = self.council.lock().unwrap();
        let mut last = self.fault.lock().unwrap();
        // Cached preferences are a fallback for display. Consent must come from
        // a readable saved council, including when an unrelated setting is saved.
        c.stop_handover_log();
        *last = match Self::read(&self.path) {
            Ok(saved) => {
                if let Some(saved) = saved { *c = saved; }
                // A file that was set aside stays reported; one that was only busy is over.
                if matches!(*last, Some(Fault::Unavailable(_))) { crate::saved::settled(&self.path); }
                None
            }
            Err(fault) => {
                crate::saved::problem(&self.path, &format!("{} Consilium goes on with the settings it last read, or its defaults.", fault.of(&self.path)));
                Some(fault)
            }
        };
        c
    }

    pub fn get(&self) -> Council {
        let mut settings = self.current().clone();
        // Old preferences can predate a specialist's addition to the catalogue.
        settings.local_ai_favorite = settings.local_ai_favorite.filter(|id| !crate::red_team::specialist(id));
        settings.local_ai_fallback_order.retain(|id| !crate::red_team::specialist(id));
        settings
    }

    /// Broadcasts, fallback and automatic work use this roster. Explicit requests
    /// and the settings window still see everyone the human enrolled.
    pub(crate) fn regular(&self) -> Council {
        let mut settings = self.get();
        settings.members.retain(|id| !crate::red_team::specialist(id));
        settings
    }

    /// Read-only, strict lookup for project preview authorization. A missing or malformed
    /// settings file must not authorize the previously cached default project.
    pub(crate) fn saved_default_workspace(&self) -> Result<Option<String>, String> {
        let file = match std::fs::File::open(&self.path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound && self.get().default_workspace.is_none() => return Ok(None),
            Err(error) => return Err(error.to_string()),
        };
        let saved: Council = serde_json::from_reader(std::io::BufReader::new(file))
            .map_err(|error| error.to_string())?;
        Ok(saved.default_workspace)
    }

    pub fn access(&self, agent: &str) -> Access {
        let c = self.current();
        c.access.get(agent).copied().unwrap_or(c.default_access)
    }

    /// The model chosen for this AI in its council box, or None to use its CLI's own default.
    pub fn model(&self, agent: &str) -> Option<String> {
        self.current().models.get(agent).cloned()
    }

    /// Sets the model one AI uses from its next turn; None or a blank name goes back to the default.
    pub fn set_model(&self, agent: &str, model: Option<&str>) -> Result<Council, String> {
        let mut c = self.current();
        let mut next = c.clone();
        match model.map(str::trim).filter(|m| !m.is_empty()) {
            Some(m) => {
                next.models.insert(agent.to_string(), m.to_string());
            }
            None => {
                next.models.remove(agent);
            }
        }
        self.save(&next)?;
        *c = next.clone();
        Ok(next)
    }

    /// A quota fallback must not overwrite a model the user changed during the usage probe.
    pub(crate) fn set_model_if_current(&self, agent: &str, expected: Option<&str>, model: &str) -> Result<bool, String> {
        let mut c = self.current();
        if c.models.get(agent).map(String::as_str) != expected || !c.members.iter().any(|id| id == agent) {
            return Ok(false);
        }
        let mut next = c.clone();
        next.models.insert(agent.into(), model.into());
        self.save(&next)?;
        *c = next;
        Ok(true)
    }

    /// Sets the council-wide default and clears per-AI settings, so every AI uses it.
    pub fn set_default_access(&self, access: Access) -> Result<Council, String> {
        let mut c = self.current();
        let mut next = c.clone();
        next.default_access = access;
        next.access.clear();
        self.save(&next)?;
        *c = next.clone();
        Ok(next)
    }

    /// Adds exact grants to the always-allowed list (duplicates ignored).
    pub fn save_grants(&self, grants: &[String]) -> Result<Council, String> {
        let mut c = self.current();
        let mut next = c.clone();
        for grant in grants {
            if !next.saved_grants.contains(grant) {
                next.saved_grants.push(grant.clone());
            }
        }
        self.save(&next)?;
        *c = next.clone();
        Ok(next)
    }

    /// Removes one grant from the always-allowed list.
    pub fn forget_grant(&self, grant: &str) -> Result<Council, String> {
        let mut c = self.current();
        let mut next = c.clone();
        next.saved_grants.retain(|g| g != grant);
        self.save(&next)?;
        *c = next.clone();
        Ok(next)
    }

    /// Adds each local model to the council the first time it is seen. They join switched off,
    /// so they take no resources and are never asked until the person turns them on.
    pub fn join_local_models(&self, ids: &[String]) -> Result<(), String> {
        let mut c = self.current();
        let mut next = c.clone();
        for id in ids {
            if next.local_joined.contains(id) || crate::red_team::specialist(id) {
                continue;
            }
            next.local_joined.push(id.clone());
            if !next.members.contains(id) {
                next.members.push(id.clone());
            }
        }
        if next != *c {
            self.save(&next)?;
            *c = next;
        }
        Ok(())
    }

    pub fn set_local_ai_preferences(
        &self,
        favorite: Option<String>,
        order: Vec<String>,
    ) -> Result<Council, String> {
        self.set_local_ai_backup_preferences(favorite, order, None, None, None)
    }

    pub fn set_local_ai_backup_preferences(
        &self,
        favorite: Option<String>,
        mut order: Vec<String>,
        auto_backup: Option<bool>,
        min_free_ram_mb: Option<u64>,
        cloud_below_percent: Option<u8>,
    ) -> Result<Council, String> {
        if favorite.iter().chain(&order).any(|id| !crate::agents::is_local_id(id) || crate::red_team::specialist(id)) {
            return Err("Choose a regular local AI for automatic fallback.".into());
        }
        if let Some(ram_mb) = min_free_ram_mb {
            if ram_mb > MAX_BACKUP_FREE_RAM_MB {
                return Err("Minimum free RAM reserve must be 64 GB or less.".into());
            }
        }
        if let Some(pct) = cloud_below_percent {
            if pct > MAX_BACKUP_CLOUD_BELOW_PERCENT {
                return Err("Cloud backup threshold must be between 0% and 99%.".into());
            }
        }
        let mut seen = HashSet::new();
        order.retain(|id| seen.insert(id.clone()));

        let mut current = self.current();
        let mut next = current.clone();
        next.local_ai_favorite = favorite;
        next.local_ai_fallback_order = order;
        if let Some(enabled) = auto_backup {
            next.auto_local_backup = enabled;
        }
        if let Some(ram_mb) = min_free_ram_mb {
            next.local_backup_min_free_ram_mb = ram_mb;
        }
        if let Some(pct) = cloud_below_percent {
            next.local_backup_cloud_below_percent = pct;
        }
        if next != *current {
            self.save(&next)?;
            *current = next;
        }
        Ok(current.clone())
    }

    pub fn is_member(&self, agent: &str) -> bool {
        self.current().members.iter().any(|m| m == agent)
    }

    fn save(&self, c: &Council) -> Result<(), String> {
        self.save_checked(c, c)
    }

    fn settings_lease(&self) -> Result<crate::saved::WriteLease, String> {
        crate::saved::WriteLease::acquire(&self.path.with_added_extension("lock"), "Settings are busy. Try again in a moment.")
            .map_err(|error| error.to_string())
    }

    /// All processes compare consent under the same short settings lock. Ordinary
    /// preference saves never hold the log writer lock or change the opt-in period.
    fn save_checked(&self, expected: &Council, next: &Council) -> Result<(), String> {
        let _lease = self.settings_lease()?;
        let changed = "Hand-over logging changed. Review Settings and try again.";
        match (*self.fault.lock().unwrap(), Self::read(&self.path)) {
            (Some(fault @ Fault::Unavailable(_)), _) => return Err(fault.of(&self.path)),
            (Some(Fault::NotUnderstood), Err(Fault::NotUnderstood)) => crate::saved::keep_aside(&self.path)?,
            (_, Err(fault)) => return Err(fault.of(&self.path)),
            (Some(Fault::NotUnderstood), Ok(_)) => return Err(changed.into()),
            (None, Ok(saved)) => {
                let actual = saved.as_ref().map_or((false, None), |s| (s.handover_log, s.handover_log_session.as_deref()));
                if actual != (expected.handover_log, expected.handover_log_session.as_deref()) {
                    return Err(changed.into());
                }
            }
        }
        let mut saved = next.clone();
        saved.super_harness_version = "";
        let data = serde_json::to_vec_pretty(&saved).map_err(|e| e.to_string())?;
        crate::store::write_atomic(&self.path, &data).map_err(|e| e.to_string())
    }

    pub fn set_member(&self, agent: &str, member: bool) -> Result<Council, String> {
        if crate::agents::by_id(agent).is_none() {
            return Err("unknown AI".into());
        }
        let mut c = self.current();
        let mut next = c.clone();
        if member {
            if !next.members.iter().any(|m| m == agent) {
                next.members.push(agent.into());
            }
        } else {
            next.members.retain(|m| m != agent);
            if next.members.is_empty() {
                return Err("the council needs at least one AI".into());
            }
        }
        self.save(&next)?;
        *c = next.clone();
        Ok(next)
    }

    pub fn set_default_workspace(&self, folder: Option<&str>) -> Result<Council, String> {
        let folder = match folder {
            None => None,
            Some(f) => {
                let p = std::fs::canonicalize(f).map_err(|_| format!("{f} doesn't exist"))?;
                if !p.is_dir() {
                    return Err(format!("{f} isn't a folder"));
                }
                Some(p.display().to_string())
            }
        };
        let mut c = self.current();
        let mut next = c.clone();
        next.default_workspace = folder;
        self.save(&next)?;
        *c = next.clone();
        Ok(next)
    }

    pub fn set_reset_forecast(&self, on: bool) -> Result<Council, String> {
        let mut c = self.current();
        let mut next = c.clone();
        next.reset_forecast = on;
        self.save(&next)?;
        *c = next.clone();
        Ok(next)
    }

    pub fn set_auto_continue(&self, on: bool) -> Result<Council, String> {
        let mut c = self.current();
        let mut next = c.clone();
        next.auto_continue = on;
        self.save(&next)?;
        *c = next.clone();
        Ok(next)
    }

    pub fn set_isolate_agents(&self, on: bool) -> Result<Council, String> {
        let mut c = self.current();
        let mut next = c.clone();
        next.isolate_agents = on;
        self.save(&next)?;
        *c = next.clone();
        Ok(next)
    }

    pub fn set_auto_install_updates(&self, on: bool) -> Result<Council, String> {
        let mut c = self.current();
        let mut next = c.clone();
        next.auto_install_updates = on;
        self.save(&next)?;
        *c = next.clone();
        Ok(next)
    }

    pub fn set_auto_update_agent_clis(&self, on: bool) -> Result<Council, String> {
        let mut c = self.current();
        let mut next = c.clone();
        next.auto_update_agent_clis = on;
        self.save(&next)?;
        *c = next.clone();
        Ok(next)
    }

    pub fn set_auto_update_switchblade(&self, on: bool) -> Result<Council, String> {
        let mut c = self.current();
        let mut next = c.clone();
        next.auto_update_switchblade = on;
        self.save(&next)?;
        *c = next.clone();
        Ok(next)
    }

    pub fn set_super_harness(&self, on: bool) -> Result<Council, String> {
        let mut c = self.current();
        let mut next = c.clone();
        next.super_harness = on;
        self.save(&next)?;
        *c = next.clone();
        Ok(next)
    }

    pub fn set_local_focus(&self, on: bool) -> Result<Council, String> {
        let mut c = self.current();
        let mut next = c.clone();
        next.local_focus = on;
        self.save(&next)?;
        *c = next.clone();
        Ok(next)
    }

    pub fn set_handover_log(&self, on: bool) -> Result<Council, String> {
        let data = self.path.parent().ok_or("Missing settings folder.")?;
        std::fs::create_dir_all(data).map_err(|e| e.to_string())?;
        let _lease = crate::handover_log::lease(data).map_err(|e| e.to_string())?;
        let mut c = self.current();
        let mut next = c.clone();
        if next.handover_log != on {
            next.handover_log_session = on.then(|| uuid::Uuid::new_v4().to_string());
        }
        next.handover_log = on;
        self.save_checked(&c, &next)?;
        *c = next.clone();
        Ok(next)
    }

    pub fn set_local_work_log(&self, on: bool) -> Result<Council, String> {
        let mut c = self.current();
        let mut next = c.clone();
        next.local_work_log = on;
        self.save(&next)?;
        *c = next.clone();
        Ok(next)
    }

    pub fn set_live_replies(&self, on: bool) -> Result<Council, String> {
        let mut c = self.current();
        let mut next = c.clone();
        next.live_replies = on;
        self.save(&next)?;
        *c = next.clone();
        Ok(next)
    }

    pub fn set_guides_on_demand(&self, on: bool) -> Result<Council, String> {
        let mut c = self.current();
        let mut next = c.clone();
        next.guides_on_demand = on;
        self.save(&next)?;
        *c = next.clone();
        Ok(next)
    }

    pub fn set_short_history(&self, on: bool) -> Result<Council, String> {
        let mut c = self.current();
        let mut next = c.clone();
        next.short_history = on;
        self.save(&next)?;
        *c = next.clone();
        Ok(next)
    }

    pub fn set_local_shaped_replies(&self, on: bool) -> Result<Council, String> {
        let mut c = self.current();
        let mut next = c.clone();
        next.local_shaped_replies = on;
        self.save(&next)?;
        *c = next.clone();
        Ok(next)
    }

    pub fn set_local_thinking(&self, on: bool) -> Result<Council, String> {
        let mut c = self.current();
        let mut next = c.clone();
        next.local_thinking = on;
        self.save(&next)?;
        *c = next.clone();
        Ok(next)
    }

    pub fn set_meaning_search(&self, on: bool) -> Result<Council, String> {
        let mut c = self.current();
        let mut next = c.clone();
        next.meaning_search = on;
        self.save(&next)?;
        *c = next.clone();
        Ok(next)
    }

    pub fn set_meaning_model(&self, server: &str, model: &str) -> Result<Council, String> {
        let mut c = self.current();
        let mut next = c.clone();
        next.meaning_server = server.to_string();
        next.meaning_model = model.to_string();
        self.save(&next)?;
        *c = next.clone();
        Ok(next)
    }

    pub fn set_cloud_turn_log(&self, on: bool) -> Result<Council, String> {
        let mut c = self.current();
        let mut next = c.clone();
        next.cloud_turn_log = on;
        self.save(&next)?;
        *c = next.clone();
        Ok(next)
    }

    pub fn set_local_mode(&self, mode: crate::local_focus::Mode) -> Result<Council, String> {
        let mut c = self.current();
        let mut next = c.clone();
        next.local_mode = mode;
        self.save(&next)?;
        *c = next.clone();
        Ok(next)
    }

    pub fn set_project_memory(&self, on: bool) -> Result<Council, String> {
        let mut c = self.current();
        let mut next = c.clone();
        next.project_memory = on;
        self.save(&next)?;
        *c = next.clone();
        Ok(next)
    }

    pub fn set_local_checks(&self, on: bool) -> Result<Council, String> {
        let mut c = self.current();
        let mut next = c.clone();
        next.local_checks = on;
        self.save(&next)?;
        *c = next.clone();
        Ok(next)
    }

    pub fn set_auto_run_commands(&self, on: bool) -> Result<Council, String> {
        let mut c = self.current();
        let mut next = c.clone();
        next.auto_run_commands = on;
        self.save(&next)?;
        *c = next.clone();
        Ok(next)
    }

    pub fn set_access(&self, agent: &str, access: Access) -> Result<Council, String> {
        if crate::agents::by_id(agent).is_none() {
            return Err("unknown AI".into());
        }
        let mut c = self.current();
        let mut next = c.clone();
        next.access.insert(agent.into(), access);
        self.save(&next)?;
        *c = next.clone();
        Ok(next)
    }
}

#[cfg(test)]
mod local_join_tests {
    use super::*;

    #[test]
    fn local_models_join_once_and_stay_out_after_removal() {
        let dir = std::env::temp_dir().join(format!("consilium-localjoin-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("council.json");
        let _ = std::fs::remove_file(&p);
        let c = Config::load(p.clone());
        // Unknown ids are dropped on read, so the test uses ids that are always known.
        c.join_local_models(&["grok".into()]).unwrap();
        assert!(c.is_member("grok"));
        assert_eq!(c.get().local_joined, vec!["grok".to_string()]);
        c.set_member("grok", false).unwrap();
        c.join_local_models(&["grok".into()]).unwrap();
        assert!(!c.is_member("grok"), "a model the person removed isn't added back");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> PathBuf {
        std::env::temp_dir().join(format!("consilium-council-{}.json", uuid::Uuid::new_v4()))
    }

    #[test]
    fn an_unrelated_save_cannot_restore_consent_after_deletion_or_damage() {
        let dir = temp();
        let file = dir.join("council.json");
        let config = Config::load(file.clone());
        config.set_handover_log(true).unwrap();
        std::fs::remove_file(&file).unwrap();
        let saved = config.set_live_replies(false).unwrap();
        assert!(!saved.handover_log && saved.handover_log_session.is_none());
        assert!(!Config::load(file.clone()).get().handover_log);

        config.set_handover_log(true).unwrap();
        let incomplete = r#"{"handover_log":true}"#;
        std::fs::write(&file, incomplete).unwrap();
        assert!(!config.get().handover_log);
        config.set_live_replies(true).unwrap();
        assert!(!Config::load(file).get().handover_log);
        assert_eq!(std::fs::read_to_string(dir.join("council.json.unreadable")).unwrap(), incomplete);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_stale_save_cannot_cross_opt_in_periods_or_overwrite_a_busy_profile() {
        let dir = temp();
        let file = dir.join("council.json");
        let first = Config::load(file.clone());
        let second = Config::load(file.clone());
        let stale = first.set_handover_log(true).unwrap();
        second.set_handover_log(false).unwrap();
        assert!(first.save(&stale).is_err());
        assert!(!second.get().handover_log);
        let current = second.set_handover_log(true).unwrap();
        assert_ne!(current.handover_log_session, stale.handover_log_session);
        assert!(first.save(&stale).is_err());
        assert_eq!(second.get().handover_log_session, current.handover_log_session);

        let held = first.settings_lease().unwrap();
        let duplicate = held.duplicate();
        assert!(first.set_live_replies(false).is_err());
        drop(held);
        assert_eq!(first.set_live_replies(false).unwrap().handover_log_session, current.handover_log_session);
        let next = second.settings_lease().unwrap();
        drop(duplicate);
        assert!(first.set_live_replies(true).is_err());
        drop(next);
        assert!(first.set_live_replies(true).unwrap().handover_log);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn defaults_then_persists_members_and_access() {
        let p = temp();
        let c = Config::load(p.clone());
        assert_eq!(c.get().members, vec!["gpt", "claude"]);
        assert_eq!(c.access("gpt"), Access::Chat);
        c.set_member("gemini", true).unwrap();
        c.set_access("gpt", Access::Own).unwrap();
        let again = Config::load(p.clone());
        assert_eq!(again.get().members, vec!["gpt", "claude", "gemini"]);
        assert_eq!(again.access("gpt"), Access::Own);
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn local_preferences_survive_a_settings_write_and_support_legacy_profiles() {
        let p = temp();
        std::fs::write(&p, r#"{"members":["gpt"]}"#).unwrap();
        let c = Config::load(p.clone());
        let mut preferences = c.get();
        assert!(preferences.local_ai_priority().is_empty());
        preferences.local_ai_favorite = Some("small-coder".into());
        assert_eq!(preferences.local_ai_priority(), ["small-coder"]);
        preferences.local_ai_fallback_order = vec!["quick-local".into(), "small-coder".into()];
        c.save(&preferences).unwrap();

        c.set_reset_forecast(true).unwrap();
        let saved = Config::load(p.clone()).get();
        assert_eq!(saved.local_ai_favorite.as_deref(), Some("small-coder"));
        assert_eq!(saved.local_ai_priority(), ["small-coder", "quick-local"]);
        assert!(c.set_local_ai_preferences(Some("gpt".into()), vec![]).is_err());
        assert_eq!(c.get().local_ai_priority(), saved.local_ai_priority());

        c.set_local_ai_preferences(None, vec![]).unwrap();
        assert!(Config::load(p.clone()).get().local_ai_priority().is_empty());
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn specialist_enrollment_is_explicit_and_does_not_enter_the_regular_roster_or_saved_fallback() {
        let p = temp();
        let config = Config::load(p.clone());
        let mut ids = Vec::new();
        for (id, model) in [("fixture-blue-roster", "library/blueteam-gguf:q8_0"), ("fixture-red-roster", "fixture-private-reviewer:latest")] {
            crate::customai::test_member(crate::customai::CustomAi {
                id: id.into(), name: "Review".into(), model: model.into(), local: true,
                base_url: "http://localhost:11434/v1".into(), host: None, launcher: None,
            });
            ids.push(id.to_string());
        }
        config.join_local_models(&ids).unwrap();
        for id in &ids {
            assert!(!config.is_member(id));
            config.set_member(id, true).unwrap();
            assert!(config.is_member(id));
            assert!(config.get().members.contains(id));
            assert!(!config.regular().members.contains(id));
            assert!(config.set_local_ai_preferences(Some(id.clone()), vec![]).is_err());
        }
        assert!(config.set_local_ai_preferences(None, ids.clone()).is_err());
        let mut legacy = config.get();
        legacy.local_ai_favorite = Some(ids[0].clone());
        legacy.local_ai_fallback_order = ids;
        config.save(&legacy).unwrap();
        assert!(config.get().local_ai_priority().is_empty());
        assert_eq!(config.regular().members, ["gpt", "claude"]);
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn local_fallback_favorite_always_leads_the_deduplicated_order() {
        let mut preferences = Council {
            local_ai_favorite: Some("favorite-a".into()),
            local_ai_fallback_order: vec!["fallback-b".into(), "fallback-c".into()],
            ..Council::default()
        };
        assert_eq!(preferences.local_ai_priority(), ["favorite-a", "fallback-b", "fallback-c"]);

        preferences.local_ai_favorite = Some("fallback-b".into());
        preferences.local_ai_fallback_order = vec!["favorite-a".into(), "fallback-b".into()];
        assert_eq!(preferences.local_ai_priority(), ["fallback-b", "favorite-a"]);
    }

    #[test]
    fn local_backup_settings_default_validate_and_disable_auto_priority() {
        let local_one = crate::customai::test_member(crate::customai::CustomAi {
            id: "backupcfg1".into(),
            name: "BackupCfg1".into(),
            base_url: "http://127.0.0.1:18081/v1".into(),
            model: "test-local".into(),
            local: true,
            host: None,
            launcher: None,
        });
        let local_two = crate::customai::test_member(crate::customai::CustomAi {
            id: "backupcfg2".into(),
            name: "BackupCfg2".into(),
            base_url: "http://127.0.0.1:18082/v1".into(),
            model: "test-local".into(),
            local: true,
            host: None,
            launcher: None,
        });
        let p = temp();
        std::fs::write(&p, r#"{"members":["gpt"]}"#).unwrap();
        let c = Config::load(p.clone());
        let loaded = c.get();
        assert!(loaded.auto_local_backup);
        assert_eq!(loaded.local_backup_min_free_ram_mb, default_local_backup_min_free_ram_mb());
        assert_eq!(loaded.local_backup_cloud_below_percent, 0);

        let updated = c.set_local_ai_backup_preferences(
            Some(local_one.id.into()),
            vec![local_two.id.into()],
            Some(false),
            Some(4096),
            Some(15),
        ).unwrap();
        assert!(!updated.auto_local_backup);
        assert_eq!(updated.local_ai_priority(), [local_one.id, local_two.id]);
        assert!(updated.auto_local_backup_priority().is_empty());
        assert_eq!(updated.local_backup_min_free_ram_mb, 4096);
        assert_eq!(updated.local_backup_cloud_below_percent, 15);

        let reloaded = Config::load(p.clone()).get();
        assert_eq!(reloaded.local_backup_min_free_ram_mb, 4096);
        assert_eq!(reloaded.local_backup_cloud_below_percent, 15);
        assert!(!reloaded.auto_local_backup);

        assert!(c.set_local_ai_backup_preferences(None, vec![], None, Some(MAX_BACKUP_FREE_RAM_MB + 1), None).is_err());
        assert!(c.set_local_ai_backup_preferences(None, vec![], None, None, Some(100)).is_err());
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn switchblade_version_comes_from_the_running_engine_and_is_never_saved() {
        let p = temp();
        let installed = crate::super_harness::version();
        assert_eq!(Council::default().super_harness_version, installed);
        std::fs::write(&p, r#"{"members":["gpt"],"super_harness_version":"99.0.0"}"#).unwrap();
        let config = Config::load(p.clone());
        assert_eq!(config.get().super_harness_version, installed);
        let updated = config.set_super_harness(false).unwrap();
        assert_eq!(serde_json::to_value(updated).unwrap()["super_harness_version"], installed);
        let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&p).unwrap()).unwrap();
        assert!(saved.get("super_harness_version").is_none());
        assert_eq!(saved["super_harness"], false);
        assert_eq!(Config::load(p.clone()).get().super_harness_version, installed);
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn automatic_updates_are_on_for_new_and_existing_installs_until_turned_off() {
        let p = temp();
        assert!(Config::load(p.clone()).get().auto_install_updates, "a new install");
        std::fs::write(&p, r#"{"members":["gpt"]}"#).unwrap();
        assert!(Config::load(p.clone()).get().auto_install_updates, "settings saved before the option existed");
        Config::load(p.clone()).set_auto_install_updates(false).unwrap();
        assert!(!Config::load(p.clone()).get().auto_install_updates, "turning it off sticks");
        assert!(Config::load(p.clone()).get().auto_update_agent_clis, "CLI updates are independent");
        Config::load(p.clone()).set_auto_update_agent_clis(false).unwrap();
        assert!(!Config::load(p.clone()).get().auto_update_agent_clis);
        assert!(Config::load(p.clone()).get().auto_update_switchblade, "SwitchBlade updates are independent");
        Config::load(p.clone()).set_auto_update_switchblade(false).unwrap();
        assert!(!Config::load(p.clone()).get().auto_update_switchblade);
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn default_access_applies_to_every_ai_including_new_ones() {
        let p = temp();
        let c = Config::load(p.clone());
        c.set_access("gpt", Access::Read).unwrap();
        c.set_default_access(Access::Unrestricted).unwrap();
        assert_eq!(c.access("gpt"), Access::Unrestricted, "per-AI settings are cleared");
        c.set_member("gemini", true).unwrap();
        assert_eq!(c.access("gemini"), Access::Unrestricted);
        c.set_access("claude", Access::Chat).unwrap();
        assert_eq!(Config::load(p.clone()).access("claude"), Access::Chat, "a per-AI setting still overrides");
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn unknown_agents_and_an_empty_council_are_refused() {
        let p = temp();
        let c = Config::load(p.clone());
        assert!(c.set_member("evil", true).is_err());
        c.set_member("gpt", false).unwrap();
        assert!(c.set_member("claude", false).is_err());
        let _ = std::fs::remove_file(p);
    }
}
