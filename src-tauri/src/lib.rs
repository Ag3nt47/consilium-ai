//! Consilium's back end: conversations, agents, and turn-taking, exposed to the UI as Tauri commands.
//! The same binary is also the `consilium` terminal command (see `cli`); both run turns through
//! `engine`, on one shared data folder.

mod agents;
mod app_harness;
mod approvals;
mod agent_roster;
mod agent_updates;
mod github_updates;
mod chat_workspace;
mod cleanup_report;
mod cli_updates;
mod api_stream;
mod apiagent;
mod attach;
mod clipboard_draft;
mod aurelia_scene;
mod aurelia_wire;
#[doc(hidden)]
pub use aurelia_wire::serve_aurelia_provider_stdio;
mod autocontinue;
mod completion_audit;
mod computer_control;
mod azure_speech;
mod catch_up;
mod bench;
mod bluetooth;
mod build_id;
mod ci;
pub mod auto_run;
mod cloud_review;
pub mod bridge;
pub mod cli;
mod file_cache;
mod config;
mod conversation_cleanup;
mod customai;
pub mod auto_power;
mod council;
#[cfg(windows)]
mod crash_guardian;
mod draft;
mod engine;
mod environment_audit;
mod ethernet_helper;
mod follow;
mod link;
mod link_firewall;
mod lan_notes;
mod live_turns;
mod local_edit;
mod listening;
mod local_focus;
mod super_harness;
mod local_health;
mod local_scout;
mod model_archive;
mod model_redownload;
mod red_team;
mod localpower;
mod local_power_status;
mod liveui;
mod ui_request;
#[cfg(any(target_os = "macos", test))]
mod mac_signing;
mod materials;
mod mcp;
mod mcp_client;
mod guides;
mod handover_log;
#[cfg(test)]
mod hot_path_cost_tests;
#[cfg(test)]
mod seam_faults_tests;
#[cfg(test)]
mod local_trial_tests;
mod local_reply;
mod local_work_log;
mod cloud_turn_log;
mod meaning;
mod meaning_embed;
mod meaning_index;
mod scorecard;
mod memory;
mod memory_bank;
mod scoped_memory;
mod training;
mod voice_packs;
mod modules;
mod module_connectors;
mod module_packages;
mod network_displays;
mod offload;
mod offline_update;
pub mod ollama;
mod ollama_down;
mod ollama_window;
mod one_shot;
pub mod peer_protocol;
pub mod resources;
mod peer_sync;
mod peer_model;
mod peer_voice;
mod peer_processes;
mod process_actions;
mod process_control_native;
mod process_policy;
mod pressure;
mod quick_prompt;
mod wifi;
#[cfg(windows)]
mod windows_job;
#[cfg(any(windows, test))]
mod windows_powershell;
#[cfg(windows)]
mod profile_instance;
#[cfg(not(windows))]
#[path = "profile_instance_unix.rs"]
mod profile_instance;
mod process_audio;
mod projects;
mod project_tree;
mod project_workspace;
pub mod watchdog;
mod prompt;
mod reaper;
mod recall;
mod restart;
mod repo;
mod runcmd;
mod search;
mod mission;
mod night_copy;
mod night_list;
mod night_shift;
mod saved;
mod redact;
mod restore;
mod resume;
mod rulebooks;
mod setup;
mod skills;
mod stall;
mod phone_launch;
mod signal_chat;
mod signal_hive;
mod signal_watchdog;
#[cfg(windows)]
mod signal_watchdog_host;
mod signal_setup;
#[cfg(test)]
mod miner_scan;
#[cfg(all(test, windows))]
mod miner_scan_registry;
mod startup_check;
mod safety;
mod searchpath;
mod store;
mod strata;
mod tasks;
mod task_balance;
mod task_reservations;
mod runbooks;
mod toolbox;
mod transcription;
mod update;
mod update_source;
mod utf8_pieces;
mod web_answer;
#[cfg(unix)]
mod unix_handoff;
mod startup_receipt;
#[cfg(any(target_os = "linux", test))]
mod linux_update;
#[cfg(any(target_os = "macos", test))]
mod mac_update;
mod watchdog_power;
mod watchdog_sleep;
mod usage;
mod claude_resets;
mod held;
mod switched;
mod hivemind_status;
mod waiting;
pub mod wallpaper;
mod web_downloads;
mod web_panes;
mod full_screen;
mod practice;
mod work_check;
mod file_check;
#[cfg(test)]
mod file_check_tests;
#[cfg(windows)]
mod windows_taskbar;
mod worktree;
// The seams that optional features plug into. Each holds a table to add a line to.
mod background;
mod feature_approval;
mod features;
#[cfg(test)]
mod feature_seams_tests;
mod prompt_sections;
#[cfg(test)]
mod test_support;
mod turn_facts;
mod turn_hooks;
// New modules go under the lane they belong to, one per line, so that work done side by side
// does not touch the same line.
// lane: safety-exec
mod command_guard;
mod freeze;
mod isolation;
mod live_runs;
mod oscillation;
// lane: deconstruct-agents
mod chat_commands;
mod deconstruct;
mod proposals;
mod skill_vault;
mod tool_wrapper;
mod agent_shed;
mod ai_onboarding;
// lane: routing-eval
mod prompt_bench;
mod edge_cases;
mod mentor;
mod self_profile;
mod preflight;
mod own_files;
mod decisions;
mod eval_tasks;
mod evals;
mod request_kind;
mod ratings;
mod ballot;
mod limits;
mod council_rounds;
// lane: retrieval-proofs
mod library;
mod library_files;
mod peer_library;
mod proofs;
mod rehearsal;
mod speculation;
// lane: mesh-storage
mod device_power;
mod device_power_os;
mod fleet_votes;
mod mesh;
mod provider_session;
mod workers;
mod mirror_journal;
// lane: bridges-vault
mod api_clients;
mod gateway;
#[cfg(test)]
mod fake_web;
mod messenger;
mod vault;
mod window_engine;
// lane: ui-browser-spatial
mod council_changes;
mod screen_shot;
mod spatial;
mod web_agent;
// lane: security-compliance
mod defence_drills;
mod evidence_components;
mod evidence_pack;
mod repair_loop;
mod change_review;
mod one_answer;
mod project_rules;
mod review_readers;
// lane: self-improvement
mod candidate;
mod evolve;
mod file_claims;
mod idle_maintenance;
mod night_checkpoint;
mod release_times;
mod syntax_programs;
mod project_ignore;
mod handoff_check;
mod stale_files;
mod repair_feedback;
mod step_times;
mod update_proposal;

use config::Access;
use engine::{Engine, TurnState};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use store::{ConversationMeta, Event};
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};

/// The app's bundle identifier; its data folder is named after it (see `data_dir`).
pub const IDENTIFIER: &str = "io.github.ag3nt47.consilium";

// GUI callers share the canonical profile selected before any engine or window starts.
// Terminal commands never initialize this cell or take the GUI's lifetime lock.
static GUI_DATA: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

#[cfg(windows)]
static ADMITTED_PROFILE: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Where conversations, settings and memory live: the same folder for the app and the terminal
/// command. (This is how Tauri names an app's data folder.) CONSILIUM_DATA points both at another
/// folder, for trying things out without touching real conversations.
pub fn data_dir() -> Option<std::path::PathBuf> {
    if let Some(data) = GUI_DATA.get() {
        return Some(data.clone());
    }
    #[cfg(windows)]
    if let Some(data) = ADMITTED_PROFILE.get() {
        return Some(data.clone());
    }
    data_override().or_else(|| dirs::data_dir().map(|d| d.join(IDENTIFIER)))
}

fn data_override() -> Option<std::path::PathBuf> {
    std::env::var_os("CONSILIUM_DATA").filter(|v| !v.is_empty()).map(std::path::PathBuf::from)
}

/// Whether this launch should also use the legacy default-profile plugin.
#[cfg(windows)]
fn is_default_profile(instance: &profile_instance::Instance) -> std::io::Result<bool> {
    match dirs::data_dir() {
        Some(data) => instance.matches_existing_folder(&data.join(IDENTIFIER)),
        None => Ok(false),
    }
}

#[cfg(not(windows))]
fn is_default_profile() -> bool {
    let Some(chosen) = data_override() else { return true };
    let Some(default) = dirs::data_dir().map(|d| d.join(IDENTIFIER)) else { return false };
    same_folder(&chosen, &default)
}

#[cfg(not(windows))]
fn same_folder(a: &std::path::Path, b: &std::path::Path) -> bool {
    let norm = |p: &std::path::Path| {
        let p = std::fs::canonicalize(p)
            .or_else(|_| std::path::absolute(p))
            .unwrap_or_else(|_| p.to_path_buf());
        p.to_string_lossy().trim_end_matches(['\\', '/']).to_string()
    };
    norm(a) == norm(b)
}

struct AppState {
    engine: Arc<Engine>,
    transcription: Arc<transcription::Transcriber>,
    /// What the window was last told about each running turn (see `live_turn`).
    live: Arc<live_turns::LiveTurns>,
}

/// `None` while the startup inbox replay runs; afterwards the conversations it added to. The
/// window asks once its listener is registered, in case the completion signal came first.
#[tauri::command]
fn inbox_replay_result() -> Option<Vec<String>> {
    peer_sync::inbox_replay_result()
}

/// Whether the pinned local Whisper model is ready (and model-download progress, if any).
#[tauri::command]
async fn transcription_status(state: State<'_, AppState>) -> Result<transcription::Status, String> {
    state.transcription.status().await
}

/// Explicit one-time install. Recording and transcription themselves never use the network.
#[tauri::command]
async fn transcription_install_model(state: State<'_, AppState>) -> Result<transcription::Status, String> {
    state.transcription.install_model().await
}

/// Transcribes normalized mono PCM supplied by the webview's shared microphone capture.
#[tauri::command]
async fn transcribe_pcm(
    state: State<'_, AppState>,
    request_id: String,
    samples: Vec<f32>,
    sample_rate: u32,
) -> Result<transcription::Transcript, String> {
    state.transcription.transcribe(request_id, samples, sample_rate).await
}

/// Stops one queued or running transcription without affecting microphone capture or other work.
#[tauri::command]
fn cancel_transcription(state: State<'_, AppState>, request_id: String) -> bool {
    state.transcription.cancel(&request_id)
}

/// Shows what the engine does in the app's window. The newest turn and activity updates are also
/// kept, for a window that wasn't listening when they were sent.
struct Window(AppHandle, Arc<live_turns::LiveTurns>);

impl engine::Ui for Window {
    fn event(&self, e: &Event) {
        self.1.answered(&e.conversation, &e.sender);
        let _ = self.0.emit(EVENT, e);
        peer_sync::share(e);
        if let Some(state) = self.0.try_state::<AppState>() {
            auto_run_commands(state.engine.clone(), e);
        }
    }
    fn turn(&self, t: TurnState) {
        link::note_turn(&t);
        self.1.turn(&t);
        let _ = self.0.emit(TURN, t);
    }
    fn activity(&self, activity: &engine::AgentActivity) {
        link::note_activity(activity);
        self.1.activity(activity);
        let _ = self.0.emit(ACTIVITY, activity);
    }
    /// Only the window is told: linked computers get the finished message.
    fn draft(&self, draft: &engine::AgentDraft) {
        self.1.draft(draft);
        let _ = self.0.emit(DRAFT, draft);
    }
    fn task_board_changed(&self) {
        let _ = self.0.emit(TASK_BOARD_CHANGED, ());
    }
    fn conversations_cleared(&self, ids: &[String]) {
        let handle = self.0.clone();
        let ids = ids.to_vec();
        let _ = self.0.run_on_main_thread(move || {
            let _ = handle.emit("consilium://conversations-cleared", ids);
        });
    }
    fn specialist_voice(&self, result: &agent_roster::SpecialistVoiceResult) {
        let _ = self.0.emit("specialist-voice-result", result);
    }
    fn signal(&self, topic: &str, payload: &serde_json::Value) {
        let _ = self.0.emit(engine::SIGNAL, engine::Signal { topic, payload });
    }
    fn is_window(&self) -> bool { true }
}

const EVENT: &str = "consilium://event";
const TURN: &str = "consilium://turn";
const ACTIVITY: &str = "consilium://activity";
const DRAFT: &str = "consilium://draft";
const TASK_BOARD_CHANGED: &str = "consilium://task-board-changed";

/// Every known AI with its install and sign-in state, council membership and access level.
#[tauri::command]
async fn agents_status(state: State<'_, AppState>) -> Result<Vec<agents::AgentInfo>, String> {
    let config = state.engine.config.clone();
    let locals = customai::local_power_entries();
    // Every AI is checked at the same time, so a slow CLI doesn't hold up the others.
    let mut tasks = tokio::task::JoinSet::new();
    for agent in agents::all().into_iter() {
        let member = config.is_member(agent.id);
        let access = config.access(agent.id);
        tasks.spawn(async move { agents::status(agent, member, access).await });
    }
    let mut out = Vec::new();
    let now = store::now_ms();
    while let Some(result) = tasks.join_next().await {
        let mut info = result.map_err(|e| format!("AI status check failed: {e}"))?;
        info.benched_until = state.engine.bench.until(&info.id, now);
        info.reset_known = info.benched_until.is_some() && state.engine.bench.reset_known(&info.id);
        info.gemini_lowest_retry = info.id == "gemini" && state.engine.bench.gemini_retry_active(now);
        info.model = config.model(&info.id);
        if let Some(entry) = locals.iter().find(|entry| entry.id == info.id) {
            info.red_team = red_team::member_id(entry).map(str::to_owned);
            if info.local_power.is_some() && model_archive::local_ollama(entry) {
                info.ollama_tag = Some(entry.model.clone());
            }
        }
        out.push(info);
    }
    sort_agents(&mut out, &config.get().members, |a| a.id.as_str());
    Ok(out)
}

/// Members first, in council order; then everyone else in the fixed catalogue order, since the
/// parallel status checks finish in whatever order they happen to.
fn sort_agents<T>(items: &mut [T], members: &[String], id: impl Fn(&T) -> &str) {
    let catalogue = |id: &str| agents::all().into_iter().position(|a| a.id == id).unwrap_or(usize::MAX);
    items.sort_by_key(|a| {
        let id = id(a);
        (members.iter().position(|m| m == id).unwrap_or(usize::MAX), catalogue(id))
    });
}

#[cfg(test)]
mod open_app_tests {
    use super::valid_app_name;

    #[test]
    fn app_names_cannot_carry_flags_paths_or_shell_syntax() {
        assert!(valid_app_name("Safari"));
        assert!(valid_app_name("Visual Studio Code"));
        assert!(valid_app_name("Notepad++"));
        assert!(!valid_app_name(""));
        assert!(!valid_app_name("-n Safari"));
        assert!(!valid_app_name("/bin/sh"));
        assert!(!valid_app_name("Safari; rm -rf ~"));
        assert!(!valid_app_name("x' -Verb RunAs"));
        assert!(!valid_app_name("calc & del"));
        assert!(!valid_app_name("x$(id)"));
        assert!(!valid_app_name(&"a".repeat(61)));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn quick_summon_leaves_finder_search_alone() {
        use tauri_plugin_global_shortcut::{Code, Modifiers, Shortcut};

        let finder = Modifiers::SUPER | Modifiers::ALT;
        let space = |modifiers| Shortcut::new(Some(modifiers), Code::Space);
        assert_ne!(super::quick_summon_shortcut(true), space(finder));
        assert_eq!(super::quick_summon_shortcut(true), space(finder | Modifiers::SHIFT));
        assert_eq!(super::quick_summon_shortcut(false), space(Modifiers::CONTROL | Modifiers::ALT));
    }

    #[test]
    fn deleting_scopes_by_sequence_so_a_newer_message_is_never_stopped() {
        let dir = std::env::temp_dir().join(format!("delete-scope-{}", uuid::Uuid::new_v4()));
        let store = crate::store::Store::new(dir.clone()).unwrap();
        let c = store.create("scope").unwrap().id;
        let gone = store.append(&c, "human", "message", vec![], "old ask").unwrap();
        store.append(&c, "consilium", "system", vec![], "Tasks: Claude added #7 Old thing.").unwrap();
        store.retract(&c, &gone.id).unwrap();
        // Arrived while the deletion was in flight: the old snapshot would have called the
        // deleted message the newest one and stopped this turn.
        store.append(&c, "human", "message", vec![], "new ask").unwrap();
        store.append(&c, "consilium", "system", vec![], "Tasks: Claude added #8 New thing.").unwrap();
        let (later, started) = super::deletion_scope(&store.load(&c).unwrap(), &gone);
        assert!(later, "the newer human message is seen after the tombstone");
        assert_eq!(started, vec![7], "only tasks before the next human message are dropped");

        let only = store.create("only").unwrap().id;
        let last = store.append(&only, "human", "message", vec![], "solo").unwrap();
        store.retract(&only, &last.id).unwrap();
        store.append(&only, "consilium", "system", vec![], "Tasks: Claude added #9 Late note.").unwrap();
        assert_eq!(super::deletion_scope(&store.load(&only).unwrap(), &last), (false, vec![9]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_task_from_the_deleted_messages_answer_is_dropped_even_after_a_newer_message() {
        let dir = std::env::temp_dir().join(format!("delete-provenance-{}", uuid::Uuid::new_v4()));
        let store = crate::store::Store::new(dir.clone()).unwrap();
        let c = store.create("provenance").unwrap().id;
        let old = store.append(&c, "human", "message", vec![], "old ask").unwrap();
        let new = store.append(&c, "human", "message", vec![], "new ask").unwrap();
        // The answer to the old ask finishes after the new ask was sent; then the newer turn.
        store.append_note_about(&c, "consilium", "Tasks: Claude added #7 Old thing.", vec![old.id.clone()]).unwrap();
        store.append_note_about(&c, "consilium", "Tasks: Claude added #8 New thing.", vec![new.id.clone()]).unwrap();
        store.retract(&c, &old.id).unwrap();
        let (later, started) = super::deletion_scope(&store.load(&c).unwrap(), &old);
        assert!(later);
        assert_eq!(started, vec![7], "the old answer's task goes; the newer request's task stays");
        // Deleting the newer ask drops only its own task.
        store.retract(&c, &new.id).unwrap();
        assert_eq!(super::deletion_scope(&store.load(&c).unwrap(), &new), (false, vec![8]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn startup_stress_retries_only_when_a_drop_left_nothing_tested() {
        use crate::link::{RouteSwitch, StressReport};
        let report = |routes: Vec<RouteSwitch>| StressReport { node_id: "n".into(), computer: "PC".into(), routes, restored: None };
        let failed = RouteSwitch {
            addr: "192.168.1.157:8470".into(),
            kind: "IP route".into(),
            ok: false,
            ms: None,
            requested_source: None,
            local_interface: None,
            local_addr: None,
            route_evidence: None,
            detail: "timed out".into(),
        };
        // The peer dropped before the test: retry.
        assert!(super::stress_tested_nothing(&[report(vec![])]));
        // A real route failure was measured: post it, don't retry.
        assert!(!super::stress_tested_nothing(&[report(vec![failed.clone()])]));
        // One peer tested, another disconnected: post.
        assert!(!super::stress_tested_nothing(&[report(vec![]), report(vec![failed])]));
        // Nothing in scope at all: nothing to wait for.
        assert!(!super::stress_tested_nothing(&[]));
    }

    #[test]
    fn auto_run_event_eligibility_allows_local_events_and_skips_relayed_via() {
        let now = 200_000;
        let mut local = crate::store::Event {
            id: "1".into(),
            seq: 1,
            ts: now - 1_000,
            conversation: "c".into(),
            sender: "gemini".into(),
            kind: "message".into(),
            to: vec![],
            text: "```powershell\nGet-Date\n```".into(),
            requests: vec![],
            add_ai: vec![],
            seen: vec![],
            usage: None,
            attachments: vec![],
            via: None,
            source_event: None,
            trigger: None,
            signal_group: None,
            harness: false, harness_scope: None,
        };
        assert!(super::should_auto_run_event(&local, now));
        local.via = Some("Lukes-MBP".into());
        local.source_event = Some("ev:mac-node/original-event".into());
        assert!(!super::should_auto_run_event(&local, now), "remote relayed events must run on their own computer");
        local.via = None;
        assert!(!super::should_auto_run_event(&local, now), "a linked source cannot qualify even without a display label");
        local.source_event = None;
        local.ts = now - 120_001;
        assert!(!super::should_auto_run_event(&local, now), "old events wait for manual Run or catch-up");
    }

    #[test]
    fn chat_auto_run_policy_holds_off_local_models_and_protected_boxes() {
        let native = if cfg!(windows) { "powershell" } else { "bash" };
        let block = |code: &str| crate::runcmd::Block { lang: native.into(), code: code.into(), closed: true };
        assert!(super::chat_auto_run_box_policy(true, false, false, &block("git status")));
        assert!(!super::chat_auto_run_box_policy(true, true, false, &block("git status")));
        assert!(!super::chat_auto_run_box_policy(true, false, true, &block("git status")), "previously stored invalid local batches wait for review");
        assert!(super::invalid_local_batch(&[block("git status"), block("git commit")]));
        for code in ["git push origin task", "git -C repo push origin task", "rm -rf build"] {
            assert!(!super::chat_auto_run_box_policy(true, false, false, &block(code)));
            assert!(super::chat_auto_run_box_policy(false, true, true, &block(code)));
        }
        for code in ["npm install --global tool", "sudo whoami", "Start-Process -Verb RunAs cmd.exe"] {
            assert!(!super::chat_auto_run_box_policy(true, false, false, &block(code)));
            assert!(!super::chat_auto_run_box_policy(false, false, false, &block(code)));
        }
    }

    #[test]
    fn catch_up_selects_only_safe_active_local_boxes_and_keeps_cloud_policy() {
        let shell = if std::env::consts::OS == "windows" { "powershell" } else { "bash" };
        let now = 1000;
        let message = |id: &str, sender: &str, commands: &[&str]| crate::store::Event {
            id: id.into(), seq: 1, ts: now - 1, conversation: "c".into(), sender: sender.into(),
            kind: "message".into(), to: vec![],
            text: commands.iter().map(|command| format!("```{shell}\n{command}\n```")).collect::<Vec<_>>().join("\n"),
            requests: vec![], add_ai: vec![], seen: vec![], usage: None, attachments: vec![], via: None,
            source_event: None, trigger: None, signal_group: None, harness: false, harness_scope: None,
        };
        let events = vec![
            message("off", "localoff", &["git status"]),
            message("batch", "local", &["git status", "git branch"]),
            message("push", "local", &["git push origin work"]),
            message("single", "local", &["git status"]),
            message("cloud-push", "cloud", &["git push origin work"]),
            message("cloud-install", "cloud", &["npm install --global tool"]),
        ];
        let picks = crate::autocontinue::waiting_boxes_where(&events, 0, now, 100, |event, blocks, block| {
            super::chat_auto_run_box_policy(event.sender.starts_with("local"), event.sender == "localoff", super::invalid_local_batch(blocks), block)
        });
        assert_eq!(picks, vec![("single".to_string(), 0), ("cloud-push".to_string(), 0)]);
    }

    #[test]
    fn agents_sort_members_first_then_catalogue_order() {
        let members = vec!["claude".to_string(), "gpt".to_string()];
        // Arrival order of the parallel checks varies; the result must not.
        for start in [
            ["gemini", "gpt", "claude"],
            ["gpt", "claude", "gemini"],
            ["claude", "gemini", "gpt"],
        ] {
            let mut ids: Vec<&str> = start.to_vec();
            super::sort_agents(&mut ids, &members, |s| *s);
            assert_eq!(ids, ["claude", "gpt", "gemini"]);
        }
        // With no members, the catalogue order (gpt, claude, gemini) applies.
        let mut ids = vec!["gemini", "claude", "gpt"];
        super::sort_agents(&mut ids, &[], |s| *s);
        assert_eq!(ids, ["gpt", "claude", "gemini"]);
    }
}

/// Remaining plan usage for each council member that reports it, keyed by AI id. Separate from
/// `agents_status` so the slow usage probes never delay sign-in state.
#[tauri::command]
async fn agents_usage(state: State<'_, AppState>) -> Result<HashMap<String, agents::UsageStatus>, String> {
    // Saved for the AIs too, and for the terminal command (see `usage`).
    Ok(usage::refresh(&state.engine).await.agents)
}

/// claude-resets.com's history of Claude Code resets, when the reset-forecast setting is on.
#[tauri::command]
fn claude_reset_history(state: State<AppState>) -> Option<claude_resets::ClaudeResets> {
    if !state.engine.config.get().reset_forecast {
        return None;
    }
    usage::load(&state.engine.data).claude_resets
}

/// codex-reset.com's forecast of the next global Codex reset, when that setting is on.
#[tauri::command]
fn reset_forecast(state: State<AppState>) -> Option<usage::Forecast> {
    if !state.engine.config.get().reset_forecast {
        return None;
    }
    usage::load(&state.engine.data).forecast
}

/// "Always allow" on a REQUEST: saves the exact elevated/install command(s) it names, so every AI
/// may run them on this computer from now on without asking again. Only the human's click reaches
/// this; requests without a machine-readable command are refused.
#[tauri::command]
fn save_approval(state: State<AppState>, request: String) -> Result<config::Council, String> {
    let grants = prompt::grants_in_request(request.trim());
    if grants.is_empty() {
        return Err("this request has no exact command to remember".into());
    }
    state.engine.config.save_grants(&grants)
}

/// Settings → Tools: the catalog of not-bundled tools, with install state and pinned commands.
#[tauri::command]
async fn tool_catalog() -> Result<Vec<toolbox::CatalogEntry>, String> {
    ui_request::blocking(|| Ok(toolbox::catalog_checked())).await
}

/// Settings → Tools → Network displays: the human's saved TVs, monitors and other screens.
#[tauri::command]
fn network_displays_list() -> Result<Vec<network_displays::Display>, String> {
    display_store()?.list()
}

#[tauri::command]
fn network_display_add(name: String, kind: String, host: String, method: String) -> Result<Vec<network_displays::Display>, String> {
    display_store()?.add(&name, &kind, &host, &method)
}

#[tauri::command]
fn network_display_remove(id: String) -> Result<Vec<network_displays::Display>, String> {
    display_store()?.remove(&id)
}

/// Whether a saved display answers on the network. Probes a few well-known ports, nothing else.
#[tauri::command]
async fn network_display_check(id: String) -> Result<network_displays::Reachability, String> {
    let display = display_store()?.get(&id)?;
    tokio::task::spawn_blocking(move || network_displays::check(&display)).await.map_err(|e| e.to_string())
}

/// Whether this computer can send its desktop to a network display (Sunshine, virtual monitor).
#[tauri::command]
async fn network_display_host() -> Result<network_displays::HostStatus, String> {
    tokio::task::spawn_blocking(network_displays::host_status).await.map_err(|e| e.to_string())
}

/// One shared store, so its lock serialises every add and remove.
fn display_store() -> Result<&'static network_displays::Store, String> {
    static STORE: std::sync::OnceLock<Option<network_displays::Store>> = std::sync::OnceLock::new();
    STORE
        .get_or_init(|| data_dir().map(|d| network_displays::Store::open(&d)))
        .as_ref()
        .ok_or_else(|| "Consilium's data folder isn't available".into())
}

#[tauri::command]
async fn local_tool_inventory() -> Vec<String> {
    toolbox::inventory().into_iter().map(|(name, _)| name).collect()
}

#[tauri::command]
fn forget_approval(state: State<AppState>, grant: String) -> Result<config::Council, String> {
    state.engine.config.forget_grant(&grant)
}

#[tauri::command]
fn set_auto_continue(state: State<AppState>, on: bool) -> Result<(), String> {
    state.engine.config.set_auto_continue(on)?;
    if on {
        // Returning to Auto-continue must also resume saved Auto-run chats that were waiting
        // while it was disabled, even when their window is not currently selected.
        for meta in state.engine.store.list() {
            state.engine.schedule_auto_run_recheck(&meta.id);
        }
    }
    Ok(())
}

/// Switches an AI on or off in one conversation (the Start/Stop button in its council box).
#[tauri::command]
fn set_ai_on(state: State<AppState>, conversation: String, agent: String, on: bool) -> Result<Vec<String>, String> {
    let off = state.engine.set_ai_on(&conversation, &agent, on)?;
    if agents::is_local_id(&agent) { state.engine.schedule_auto_run_recheck(&conversation); }
    Ok(off)
}

/// A host-specific per-chat switch request, acknowledged only by its originating computer.
#[tauri::command]
fn set_linked_ai_on(conversation: String, peer_node: String, agent: String, on: bool) -> Result<(), String> {
    peer_sync::set_linked_ai_on(&conversation, &peer_node, &agent, on)
}

#[tauri::command]
fn linked_ai_switches(conversation: String) -> Vec<peer_sync::LinkedSwitchView> {
    peer_sync::linked_ai_switches(&conversation)
}

/// "Auto-run this chat" on or off for one conversation (after the warning). A note tells the AIs.
#[tauri::command]
async fn set_chat_auto_run(window: tauri::Webview, state: State<'_, AppState>, conversation: String, on: bool, full_capacity_workspace: Option<String>) -> Result<auto_run::Status, String> {
    let main_window = window.label() == "main";
    let engine = state.engine.clone();
    let id = conversation.clone();
    let (was_on, now, full_capacity) = ui_request::blocking(move || {
        let dir = engine.store.dir();
        let _lock = project_workspace::lock_edits(&engine.data)?;
        let project = if let Some(requested) = full_capacity_workspace.filter(|_| on) {
            if !main_window {
                return Err("Grant Full capacity in the main Consilium window.".into());
            }
            let selected = engine.store.saved_workspace(&id)?;
            let folder = Path::new(&requested);
            if selected.as_deref() != Some(requested.as_str()) || !folder.is_absolute() || !folder.is_dir() {
                return Err("Select this chat's project folder again before granting Full capacity.".into());
            }
            if night_shift::is_job(&engine.data, &id) {
                return Err("Night Shift jobs use their own access limits.".into());
            }
            Some(folder.canonicalize().map_err(|error| error.to_string())?)
        } else {
            None
        };
        let was_on = auto_run::is_on(dir, &id);
        let full_capacity = project.is_some();
        let now = auto_run::set_with_project(dir, &id, on, project)?;
        Ok((was_on, now, full_capacity))
    }).await?;
    if !now { peer_sync::revoke_owner_review(&conversation); }
    let text = if full_capacity {
        "Auto-run is on with Full capacity for this chat's project on this computer. Native administrator commands and installations outside the project still require exact approval."
    } else if now && was_on {
        "Auto-run is on with the access levels from Settings."
    } else if now {
        "Auto-run is on in this chat. Install and administrator commands wait for review. Local AIs must be active, and their risky and Git-publishing commands also wait for review. The human can turn Auto-run off with the red badge."
    } else {
        "Auto-run is off in this chat: command boxes wait for the human's Run click again."
    };
    let _ = state.engine.note(&conversation, text);
    if now && !was_on {
        state.engine.let_go(&conversation);
        catch_up_chat_auto_run(state.engine.clone(), conversation.clone());
    }
    Ok(auto_run::Status { on: now, full_capacity })
}

/// Whether "Auto-run this chat" is on for `conversation`.
#[tauri::command]
async fn chat_auto_run(state: State<'_, AppState>, conversation: String) -> Result<auto_run::Status, String> {
    let store = state.engine.store.clone();
    ui_request::blocking(move || {
        let workspace = store.saved_workspace(&conversation).ok().flatten();
        Ok(auto_run::status(store.dir(), &conversation, workspace.as_deref().map(Path::new)))
    }).await
}

/// Gives an already-enabled Auto-run chat another chance to approve an ordinary request.
///
/// The window calls this when it actually sees a pending local request. That closes the small
/// race where the answer reaches the window after startup catch-up ran, or while the turn that
/// produced it is still winding down. `auto_continue` replays durable approval receipts, so
/// repeated calls are harmless and human-only/install/elevation requests remain manual.
#[tauri::command]
fn recheck_chat_auto_run(state: State<AppState>, conversation: String) {
    // The GUI owns this check, even if a terminal process currently holds the turn lease.
    state.engine.schedule_auto_run_recheck(&conversation);
}

/// The AIs switched off in one conversation.
#[tauri::command]
fn switched_off(state: State<AppState>, conversation: String) -> Vec<String> {
    state.engine.switched_off(&conversation)
}

#[tauri::command]
fn set_auto_run_commands(state: State<AppState>, on: bool) -> Result<(), String> {
    state.engine.config.set_auto_run_commands(on).map(|_| ())
}

#[tauri::command]
fn set_super_harness(state: State<AppState>, on: bool) -> Result<(), String> {
    state.engine.config.set_super_harness(on).map(|_| ())
}

#[tauri::command]
fn set_auto_update_switchblade(state: State<AppState>, on: bool) -> Result<(), String> {
    state.engine.config.set_auto_update_switchblade(on).map(|_| ())
}

#[tauri::command]
fn switchblade_status() -> super_harness::updates::Status {
    super_harness::updates::status()
}

/// Installs a newer SwitchBlade release now, whether or not that happens automatically.
#[tauri::command]
async fn check_switchblade_update() -> Result<super_harness::updates::Status, String> {
    super_harness::updates::check_now(&data_dir().ok_or("no data dir")?).await
}

#[tauri::command]
fn set_local_focus(state: State<AppState>, on: bool) -> Result<(), String> {
    state.engine.config.set_local_focus(on).map(|_| ())
}

#[tauri::command]
fn set_handover_log(state: State<AppState>, on: bool) -> Result<(), String> {
    state.engine.config.set_handover_log(on).map(|_| ())
}

#[tauri::command]
fn set_local_work_log(state: State<AppState>, on: bool) -> Result<(), String> {
    state.engine.config.set_local_work_log(on).map(|_| ())
}

/// Whether cloud AIs get a long conversation in a shorter form (`prompt`, `recall`).
#[tauri::command]
fn set_short_history(state: State<AppState>, on: bool) -> Result<(), String> {
    state.engine.config.set_short_history(on).map(|_| ())
}

/// Whether features are explained to cloud AIs only when needed (`guides`).
#[tauri::command]
fn set_guides_on_demand(state: State<AppState>, on: bool) -> Result<(), String> {
    state.engine.config.set_guides_on_demand(on).map(|_| ())
}

/// Whether each AI's answer is shown while it is written (`draft`).
#[tauri::command]
fn set_live_replies(state: State<AppState>, on: bool) -> Result<(), String> {
    state.engine.config.set_live_replies(on).map(|_| ())
}

/// Whether local models are asked for replies in a fixed shape (see `local_reply`).
#[tauri::command]
fn set_local_shaped_replies(state: State<AppState>, on: bool) -> Result<(), String> {
    state.engine.config.set_local_shaped_replies(on).map(|_| ())
}

/// Whether local models that can think before they answer do so (see `apiagent`).
#[tauri::command]
fn set_local_thinking(state: State<AppState>, on: bool) -> Result<(), String> {
    state.engine.config.set_local_thinking(on).map(|_| ())
}

/// "Search by meaning" (see `meaning`): the switch.
#[tauri::command]
fn set_meaning_search(meaning: State<Arc<meaning::Meaning>>, on: bool) -> Result<(), String> {
    meaning.set_on(on)
}

/// Whether it is on, which model it uses and how far the index is.
#[tauri::command]
fn meaning_status(meaning: State<Arc<meaning::Meaning>>) -> meaning::Status {
    meaning.status()
}

/// The models on this computer that could be used for it.
#[tauri::command]
async fn find_meaning_models(meaning: State<'_, Arc<meaning::Meaning>>) -> Result<Vec<meaning_embed::Found>, String> {
    meaning.find_models().await
}

/// Tries a model with a short test text and, when it answers, uses it.
#[tauri::command]
async fn choose_meaning_model(meaning: State<'_, Arc<meaning::Meaning>>, server: String, model: String) -> Result<meaning::Status, String> {
    meaning.choose(&server, &model).await
}

/// Stops or continues the indexing until Consilium restarts.
#[tauri::command]
fn pause_meaning_index(meaning: State<Arc<meaning::Meaning>>, paused: bool) {
    meaning.pause(paused);
}

/// Deletes the index and turns the switch off, after the human confirmed it.
#[tauri::command]
async fn delete_meaning_index(meaning: State<'_, Arc<meaning::Meaning>>) -> Result<(), String> {
    let meaning = meaning.inner().clone();
    meaning.delete().await
}

/// Messages about what the query is about, nearest first. Nothing with the switch off.
#[tauri::command]
async fn search_by_meaning(meaning: State<'_, Arc<meaning::Meaning>>, query: String) -> Result<meaning::Found, String> {
    let meaning = meaning.inner().clone();
    meaning.search(&query).await
}

/// The local work log for the Local AIs window: the newest turns, and whether it is on.
#[tauri::command]
async fn read_local_work_log(state: State<'_, AppState>) -> Result<local_work_log::View, String> {
    let (data, on) = (state.engine.data.clone(), state.engine.config.get().local_work_log);
    ui_request::blocking(move || Ok(local_work_log::read(&data, on))).await
}

/// Deletes the local work log, after the human confirmed it in the Local AIs window.
#[tauri::command]
async fn clear_local_work_log(state: State<'_, AppState>) -> Result<(), String> {
    let data = state.engine.data.clone();
    ui_request::blocking(move || local_work_log::clear(&data)).await
}

/// The scorecard: what each AI did on this computer since `from`, counted from the records kept
/// here. `id` is the open conversation, whose project gets counts of its own. The front end
/// supplies the day's start because Rust has no UI timezone.
#[tauri::command]
async fn read_scorecard(state: State<'_, AppState>, id: Option<String>, from: u64) -> Result<scorecard::Report, String> {
    let engine = state.engine.clone();
    ui_request::blocking(move || Ok(scorecard::build(&engine.store, &engine.data, &engine.config.get(), id.as_deref(), from))).await
}

#[tauri::command]
fn set_cloud_turn_log(state: State<AppState>, on: bool) -> Result<(), String> {
    state.engine.config.set_cloud_turn_log(on).map(|_| ())
}

/// Deletes the log of how long cloud AIs took, after the human confirmed it in the scorecard.
#[tauri::command]
async fn clear_cloud_turn_log(state: State<'_, AppState>) -> Result<(), String> {
    let data = state.engine.data.clone();
    ui_request::blocking(move || cloud_turn_log::clear(&data)).await
}

/// Opens the folder the local work log is in, in the system's file manager.
#[tauri::command]
fn open_local_work_log_folder(app: AppHandle, state: State<AppState>) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let folder = local_work_log::folder(&state.engine.data);
    // Nothing may have been logged yet; an empty folder still shows where the log will be.
    std::fs::create_dir_all(&folder).map_err(|e| format!("couldn't make the log's folder: {e}"))?;
    app.opener().open_path(folder.to_string_lossy(), None::<&str>).map_err(|e| e.to_string())
}

#[tauri::command]
fn set_local_mode(state: State<AppState>, mode: String) -> Result<(), String> {
    let mode = local_focus::Mode::parse(&mode).ok_or_else(|| format!("unknown mode: {mode}"))?;
    state.engine.config.set_local_mode(mode).map(|_| ())
}

#[tauri::command]
fn set_project_memory(state: State<AppState>, on: bool) -> Result<(), String> {
    state.engine.config.set_project_memory(on).map(|_| ())
}

#[tauri::command]
fn set_local_checks(state: State<AppState>, on: bool) -> Result<(), String> {
    state.engine.config.set_local_checks(on).map(|_| ())
}

#[tauri::command]
fn set_isolate_agents(state: State<AppState>, on: bool) -> Result<(), String> {
    state.engine.config.set_isolate_agents(on).map(|_| ())
}

/// The project folder a conversation uses (its own, else the council default).
fn workspace_for(state: &AppState, conversation: Option<String>) -> Result<std::path::PathBuf, String> {
    conversation
        .and_then(|c| state.engine.store.meta(&c).ok())
        .and_then(|m| m.workspace)
        .or_else(|| state.engine.config.get().default_workspace)
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_dir())
        .ok_or_else(|| "no project folder is set".to_string())
}

#[tauri::command]
async fn read_environment_audit(state: State<'_, AppState>, conversation: Option<String>) -> Result<environment_audit::EnvironmentAudit, String> {
    let workspace = workspace_for(&state, conversation).ok();
    tokio::task::spawn_blocking(move || environment_audit::sample(workspace.as_deref()))
        .await.map_err(|error| error.to_string())
}

/// Each AI's isolated copy of the project and what merging it would bring in.
#[tauri::command]
async fn agent_branches(state: State<'_, AppState>, conversation: Option<String>) -> Result<Vec<worktree::BranchInfo>, String> {
    let ws = workspace_for(&state, conversation)?;
    let data = state.engine.data.clone();
    tokio::task::spawn_blocking(move || worktree::list(&data, &ws)).await.map_err(|e| e.to_string())
}

/// Merges an AI's branch into the person's checkout. The UI asks first.
#[tauri::command]
async fn merge_agent_branch(state: State<'_, AppState>, conversation: Option<String>, repo: String, agent: String) -> Result<String, String> {
    let ws = workspace_for(&state, conversation)?;
    let _specialist_lease = agent_roster::reserve_worktree(&state.engine.data, &agent)?;
    tokio::task::spawn_blocking(move || worktree::merge(&ws, &repo, &agent)).await.map_err(|e| e.to_string())?
}

/// Deletes an AI's copy and branch, unmerged work included. The UI asks first.
#[tauri::command]
async fn discard_agent_branch(state: State<'_, AppState>, conversation: Option<String>, repo: String, agent: String) -> Result<(), String> {
    let ws = workspace_for(&state, conversation)?;
    let _specialist_lease = agent_roster::reserve_worktree(&state.engine.data, &agent)?;
    let data = state.engine.data.clone();
    tokio::task::spawn_blocking(move || worktree::discard(&data, &ws, &repo, &agent)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
fn set_reset_forecast(state: State<AppState>, on: bool) -> Result<(), String> {
    state.engine.config.set_reset_forecast(on).map(|_| ())
}

/// Adds an AI to the council or removes it. The UI asks the person to confirm first, since a new
/// member receives the conversations it is addressed in.
#[tauri::command]
fn set_member(state: State<AppState>, agent: String, member: bool) -> Result<(), String> {
    let e = &state.engine;
    let joined = member && !e.config.get().members.contains(&agent);
    e.config.set_member(&agent, member)?;
    // A new AI: tell the council in the most recently used conversation, and, if no reset
    // forecast is known for it, ask one AI to look for one on the web.
    if joined && !red_team::specialist(&agent) {
        if let (Some(a), Some(c)) = (agents::by_id(&agent), e.store.list().into_iter().next()) {
            let text = usage::join_note(&agent, a.name);
            let _ = if usage::forecast_source(&agent).is_some() { e.note(&c.id, &text) } else { e.note_for_council(&c.id, &text) };
        }
    }
    Ok(())
}

/// Lets an AI that ran out of usage be asked again now, without waiting for its reset time.
#[tauri::command]
fn unbench(state: State<AppState>, agent: String) {
    if agent == "gemini" { state.engine.bench.reset_gemini_retry(); }
    state.engine.bench.clear(&agent);
}

#[tauri::command]
fn set_access(state: State<AppState>, agent: String, access: Access) -> Result<(), String> {
    // A waiting Antigravity process was started with the old access; it would never be used.
    agents::drop_spares();
    state.engine.config.set_access(&agent, access).map(|_| ())
}

/// The model one AI uses from its next turn (#29); None goes back to its CLI's default.
#[tauri::command]
async fn set_model(state: State<'_, AppState>, agent: String, model: Option<String>) -> Result<(), String> {
    agents::drop_spares();
    let chosen = model.as_deref().map(str::trim).filter(|m| !m.is_empty());
    if let Some(m) = chosen {
        let a = agents::by_id(&agent).ok_or_else(|| format!("unknown AI {agent}"))?;
        let offered = agents::list_models(a).await;
        if m.starts_with('-') || (!offered.is_empty() && !offered.iter().any(|c| c.id == m)) {
            return Err(format!("{m} isn't a model {} offers", a.name));
        }
    }
    let before = state.engine.config.model(&agent);
    state.engine.config.set_model(&agent, chosen)?;
    if agent == "gemini" && before.as_deref() != chosen {
        state.engine.bench.reset_gemini_retry();
    }
    Ok(())
}

/// The models one AI's CLI offers, for its council-box picker (#29).
#[tauri::command]
async fn list_models(agent: String) -> Result<Vec<agents::ModelChoice>, String> {
    let a = agents::by_id(&agent).ok_or_else(|| format!("unknown AI {agent}"))?;
    Ok(agents::list_models(a).await)
}

#[tauri::command]
fn set_default_access(state: State<AppState>, access: Access) -> Result<(), String> {
    state.engine.config.set_default_access(access).map(|_| ())
}

#[tauri::command]
fn get_council(state: State<AppState>) -> config::Council {
    state.engine.config.get()
}

#[tauri::command]
fn set_local_ai_preferences(
    state: State<AppState>,
    favorite: Option<String>,
    order: Vec<String>,
    auto_backup: Option<bool>,
    min_free_ram_mb: Option<u64>,
    cloud_below_percent: Option<u8>,
) -> Result<config::Council, String> {
    state.engine.config.set_local_ai_backup_preferences(
        favorite,
        order,
        auto_backup,
        min_free_ram_mb,
        cloud_below_percent,
    )
}

#[tauri::command]
async fn set_default_workspace(state: State<'_, AppState>, folder: Option<String>) -> Result<Option<String>, String> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _lock = project_workspace::lock_edits(&engine.data)?;
        let workspace = engine.config.set_default_workspace(folder.as_deref())?.default_workspace;
        project_workspace::revoke_all();
        Ok(workspace)
    }).await.map_err(|error| error.to_string())?
}

#[tauri::command]
fn get_default_workspace(state: State<AppState>) -> Option<String> {
    state.engine.config.get().default_workspace
}

#[tauri::command]
fn get_memory(state: State<AppState>) -> String {
    state.engine.memory.read()
}

#[tauri::command]
fn set_memory(state: State<AppState>, text: String) -> Result<(), String> {
    state.engine.memory.write(&text)
}

#[tauri::command]
async fn set_workspace(state: State<'_, AppState>, id: String, folder: Option<String>) -> Result<ConversationMeta, String> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _lock = project_workspace::lock_edits(&engine.data)?;
        let meta = engine.store.set_workspace(&id, folder.as_deref())?;
        project_workspace::revoke_conversation(&id);
        Ok(meta)
    }).await.map_err(|error| error.to_string())?
}

/// Provider-reported token totals for the open conversation and across all conversations since
/// local midnight. The front end supplies its local-day boundary because Rust has no UI timezone.
#[tauri::command]
async fn token_usage_report(
    state: State<'_, AppState>,
    id: String,
    day_start: u64,
) -> Result<store::TokenUsageReport, String> {
    let engine = state.engine.clone();
    ui_request::blocking(move || engine.store.token_usage_report(&id, day_start)).await
}

#[tauri::command]
async fn list_conversations(state: State<'_, AppState>) -> Result<Vec<ConversationMeta>, String> {
    let engine = state.engine.clone();
    ui_request::blocking(move || Ok(engine.store.list())).await
}

/// Messages on this computer that hold every word of `query`, grouped by conversation.
#[tauri::command]
async fn search_conversations(state: State<'_, AppState>, query: String) -> Result<search::SearchOutcome, String> {
    let engine = state.engine.clone();
    ui_request::blocking(move || Ok(search::search(&engine.store, &query))).await
}

/// This conversation's missions, newest first.
#[tauri::command]
async fn missions(state: State<'_, AppState>, id: String, handoff_to: Option<String>) -> Result<Vec<mission::View>, String> {
    let engine = state.engine.clone();
    ui_request::blocking(move || {
        if let Some(to) = handoff_to {
            return mission::for_handoff(&engine, &id, &to);
        }
        // A claim that was being checked when Consilium closed is looked at now.
        if !engine.busy(&id) {
            engine.review_mission(&id);
        }
        mission::list(&engine.data, &id)
    }).await
}

#[tauri::command]
async fn start_mission(state: State<'_, AppState>, id: String, goal: String, done_when: Vec<String>, targets: Vec<String>, resume_from: Option<[String; 2]>) -> Result<mission::View, String> {
    let engine = state.engine.clone();
    ui_request::blocking(move || {
        if let Some([source, mission_id]) = resume_from {
            let candidates = mission::for_handoff(&engine, &source, &id)?;
            if !candidates.iter().any(|m| m.id == mission_id) {
                return Err("That checkpoint is no longer available. Review the project again.".into());
            }
        }
        engine.start_mission(&id, &goal, &done_when, targets)
    }).await
}

#[tauri::command]
async fn night_shift(state: State<'_, AppState>, clock: i32) -> Result<night_shift::View, String> {
    let engine = state.engine.clone();
    ui_request::blocking(move || engine.night_view(Some(clock))).await
}

#[tauri::command]
async fn night_items(state: State<'_, AppState>, id: String) -> Result<Vec<night_list::Item>, String> {
    let engine = state.engine.clone();
    ui_request::blocking(move || engine.night_items(&id)).await
}

#[tauri::command]
async fn night_settings(state: State<'_, AppState>, id: String, settings: night_shift::Settings, clock: i32) -> Result<(), String> {
    let engine = state.engine.clone();
    ui_request::blocking(move || engine.night_settings(&id, settings, clock)).await
}

#[tauri::command]
async fn night_add(state: State<'_, AppState>, id: String, title: String, detail: String, done_when: Vec<String>, key: Option<String>) -> Result<(), String> {
    let engine = state.engine.clone();
    ui_request::blocking(move || engine.night_add(&id, &title, &detail, done_when, key)).await
}

/// "merge", "retry" or "remove", for one job.
#[tauri::command]
async fn night_job(state: State<'_, AppState>, job: String, action: String) -> Result<(), String> {
    let engine = state.engine.clone();
    ui_request::blocking(move || engine.night_job(&job, &action)).await
}

#[tauri::command]
async fn night_changes(state: State<'_, AppState>, job: String) -> Result<night_shift::Changes, String> {
    let engine = state.engine.clone();
    ui_request::blocking(move || engine.night_changes(&job)).await
}

/// Starts a shift now, or ends the one that runs.
#[tauri::command]
async fn night_run(state: State<'_, AppState>, on: bool) -> Result<(), String> {
    let engine = state.engine.clone();
    ui_request::blocking(move || if on { engine.night_begin(None, store::now_ms()) } else { engine.night_end("You stopped it.") }).await
}

#[tauri::command]
async fn night_forget_lessons(state: State<'_, AppState>) -> Result<(), String> {
    let engine = state.engine.clone();
    ui_request::blocking(move || engine.night_forget_lessons()).await
}

#[tauri::command]
async fn stop_mission(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.engine.stop_mission(&id).await
}

/// Puts back the files one ended mission changed.
#[tauri::command]
async fn undo_mission(state: State<'_, AppState>, id: String, mission: String) -> Result<restore::Undone, String> {
    let engine = state.engine.clone();
    ui_request::blocking(move || engine.undo_mission(&id, &mission)).await
}

/// Everything that waits for the person, in every conversation on this computer.
#[tauri::command]
async fn waiting_approvals(state: State<'_, AppState>) -> Result<approvals::Waiting, String> {
    let engine = state.engine.clone();
    ui_request::blocking(move || Ok(approvals::waiting(&engine, store::now_ms()))).await
}

/// What happened in every conversation after `since` (milliseconds since the epoch).
#[tauri::command]
async fn catch_up_since(state: State<'_, AppState>, since: u64) -> Result<catch_up::CatchUp, String> {
    let engine = state.engine.clone();
    ui_request::blocking(move || Ok(catch_up::since(&engine, since, store::now_ms()))).await
}

#[tauri::command]
fn new_conversation(state: State<AppState>) -> Result<ConversationMeta, String> {
    state.engine.store.create("New conversation")
}

#[tauri::command]
async fn load_conversation(state: State<'_, AppState>, id: String) -> Result<Vec<Event>, String> {
    let engine = state.engine.clone();
    ui_request::blocking(move || {
        let events = load_reconciled_conversation(&engine, &id)?;
        offline_update::note_conversation_loaded(&engine.data);
        Ok(events)
    })
    .await
}

#[tauri::command]
fn rename_conversation(state: State<AppState>, id: String, title: String) -> Result<ConversationMeta, String> {
    state.engine.store.rename(&id, &title)
}

#[tauri::command]
async fn delete_conversation(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let engine = state.engine.clone();
    ui_request::blocking(move || {
        let _lock = project_workspace::lock_edits(&engine.data)?;
        if engine.busy(&id) {
            return Err("stop the conversation before deleting it".into());
        }
        let deleted = engine.store.delete(&id);
        project_workspace::revoke_conversation(&id);
        if deleted.is_ok() {
            own_files::forget_conversation(&engine.data, &id);
        }
        deleted
    }).await
}

/// Deletes one of the human's messages: it leaves the window and every AI's transcript, the turn
/// answering it stops if it is the newest, unfinished tasks it started are dropped, and a note
/// tells the AIs to disregard it without repeating what it said.
#[tauri::command]
async fn delete_message(state: State<'_, AppState>, id: String, event: String) -> Result<(), String> {
    if !store::valid_id(&id) {
        return Err("Unknown conversation.".into());
    }
    let engine = state.engine.clone();
    ui_request::blocking(move || {
        let gone = engine.store.retract(&id, &event)?;
        peer_sync::share_retraction(&id, &gone);
        apply_deletion(&engine, &id, &gone)
    }).await
}

/// After `gone` is tombstoned here (by the human on this computer or a linked one): stop the turn
/// answering it (see `Engine::stop_for_deleted`; a newer message it had taken in is restarted), drop unfinished tasks it started, and tell
/// the AIs to disregard it. Decided from the journal reloaded after the tombstone, by sequence
/// number, so a message that arrived while deleting is never mistaken for the deleted one.
fn apply_deletion(engine: &Arc<engine::Engine>, id: &str, gone: &Event) -> Result<(), String> {
    let finishing = engine.clone();
    let conv = id.to_string();
    let seq = gone.seq;
    let deleted = gone.clone();
    engine.stop_for_deleted(id, seq, Box::new(move |stopped| {
        if let Err(error) = finish_deletion(&finishing, &conv, &deleted, stopped) {
            eprintln!("delete message: {error}");
        }
    }));
    Ok(())
}

/// Runs once the turn answering the deleted message (if any) has stopped.
fn finish_deletion(engine: &Arc<engine::Engine>, id: &str, gone: &Event, stopped: bool) -> Result<(), String> {
    // Reload after stopping: task notes written while the turn wound down count too.
    let (_, started) = deletion_scope(&engine.store.load(id)?, gone);
    let dropped = tasks::cancel_for_deleted_message(engine.store.dir(), &started)?;
    engine.note(id, &deleted_message_note(stopped))?;
    if let Some(note) = dropped {
        engine.ui.task_board_changed();
        engine.note(id, &note)?;
        peer_sync::share_board(id);
    }
    Ok(())
}

/// For the deleted message `gone`: whether a newer human message exists, and the task numbers
/// its turns added. A task note that records which message its turn answered (see
/// `Store::append_note_about`) counts exactly when that is `gone`, wherever it sits in the
/// journal: an answer to `gone` that finished after a newer message still counts, and an answer
/// to the newer message never does. Notes without that record (older ones, or copies from a
/// linked computer) count when they fall between `gone` and the next human message.
fn deletion_scope(events: &[Event], gone: &Event) -> (bool, Vec<u32>) {
    let seq = gone.seq;
    let human = |e: &Event| e.sender == "human" && e.kind == "message";
    let next = events.iter().filter(|e| e.seq > seq && human(e)).map(|e| e.seq).min();
    // A copy of a message from a linked computer is known there by its original id.
    let is_gone = |about: &String| {
        *about == gone.id || gone.source_event.as_deref().is_some_and(|source| source.ends_with(&format!("/{about}")))
    };
    let started = events.iter()
        .filter(|e| e.seq > seq && e.kind == "system")
        .filter(|e| if e.seen.is_empty() { next.is_none_or(|n| e.seq < n) } else { e.seen.iter().any(is_gone) })
        .flat_map(|e| tasks::added_in_note(&e.text))
        .collect();
    (next.is_some(), started)
}

fn deleted_message_note(stopped: bool) -> String {
    let mut note = String::from(
        "The human deleted one of their messages. Disregard it completely: don't act on it, answer \
         it, or continue any work it asked for. Replies that only answered it no longer apply.",
    );
    if stopped {
        note.push_str(" The turn answering it was stopped.");
    }
    note
}

#[tauri::command]
async fn prepare_delete_all_conversations(state: State<'_, AppState>, operation_id: String) -> Result<conversation_cleanup::CleanupPreview, String> {
    let store = state.engine.store.clone();
    ui_request::blocking(move || {
        let targets = the_link()?.cleanup_targets();
        conversation_cleanup::prepare(&store, &operation_id, targets)
    }).await
}

#[tauri::command]
async fn delete_all_conversations(state: State<'_, AppState>, operation_id: Option<String>) -> Result<usize, String> {
    conversation_cleanup::confirm(&state.engine, operation_id).await
}

/// Voice chat changes how every AI should answer, so switching it posts a Consilium note that all
/// of them read. The UI works out whether voice is on from the latest of these notes.
const VOICE_ON: &str = "Voice chat is on: the human hears your replies read aloud and speaks their messages, \
which arrive transcribed and may contain recognition mistakes. Answer in short, natural spoken sentences, \
under about 80 words unless asked for more. Don't use markdown, code blocks, tables, lists or URLs; \
describe code and file changes in words. Keep REQUEST: lines short yes/no questions.";
const VOICE_OFF: &str = "Voice chat is off: the human is reading and typing again. Write normally.";

#[tauri::command]
fn set_voice(state: State<AppState>, id: String, on: bool) -> Result<Event, String> {
    let text = if on { VOICE_ON } else { VOICE_OFF };
    state.engine.note(&id, text)
}

/// The network-wide task board, returned through any existing conversation.
#[tauri::command]
async fn tasks_get(state: State<'_, AppState>, id: String) -> Result<tasks::Board, String> {
    if !store::valid_id(&id) {
        return Err("Unknown conversation.".into());
    }
    let engine = state.engine.clone();
    ui_request::blocking(move || Ok(tasks::load(engine.store.dir(), &id))).await
}

/// A change the human made to the task board; Consilium notes it in the conversation.
#[tauri::command]
async fn tasks_apply(state: State<'_, AppState>, id: String, op: tasks::Op) -> Result<tasks::Board, String> {
    if !store::valid_id(&id) {
        return Err("Unknown conversation.".into());
    }
    let engine = state.engine.clone();
    ui_request::blocking(move || {
        let dir = engine.store.dir();
        if let Some(note) = tasks::apply(dir, &id, "human", &[op])? {
            engine.ui.task_board_changed();
            engine.note(&id, &note)?;
            peer_sync::share_board(&id);
            engine.board_changed(Some(&id));
        }
        Ok(tasks::load(dir, &id))
    }).await
}

#[tauri::command]
async fn tasks_stage_plan(
    state: State<'_, AppState>, id: String, plan: String, priority: tasks::Priority,
) -> Result<tasks::PlanReceipt, String> {
    if !store::valid_id(&id) {
        return Err("Unknown conversation.".into());
    }
    let engine = state.engine.clone();
    ui_request::blocking(move || {
        engine.store.meta(&id)?;
        let (receipt, note) = tasks::stage_plan(engine.store.dir(), &id, &plan, priority)?;
        if let Some(note) = note {
            engine.ui.task_board_changed();
            peer_sync::share_board(&id);
            let _ = engine.note(&id, &note);
        }
        Ok(receipt)
    }).await
}

#[tauri::command]
fn export_markdown(state: State<AppState>, id: String) -> Result<String, String> {
    let meta = state.engine.store.meta(&id)?;
    let mut md = format!("# {}\n\n", meta.title);
    for e in state.engine.store.load(&id)?.iter().filter(|e| e.kind == "message") {
        md.push_str(&format!("**{}:**\n\n{}\n\n---\n\n", prompt::label(&e.sender), e.text));
    }
    Ok(md)
}

/// Records the human's message, then asks the addressed council members (see `Engine::send`).
/// Sending while the AIs are answering doesn't interrupt them; Stop is what interrupts.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn send_message(
    state: State<'_, AppState>,
    id: String,
    text: String,
    targets: Vec<String>,
    rounds: u32,
    interrupt: Option<bool>,
    attachments: Option<Vec<attach::Attachment>>,
    use_local_fallback: Option<bool>,
    request_key: Option<String>,
) -> Result<Event, String> {
    // `interrupt` is accepted from older UIs and ignored: sending never interrupts.
    let _ = interrupt;
    state.engine.send_from_composer(
        &id, &text, attachments.unwrap_or_default(), targets, rounds, use_local_fallback.unwrap_or(false), request_key.as_deref(),
    )
}

/// Recheck the selected provider, including sign-in, before reserving a harness turn.
#[tauri::command]
async fn run_council_harness(
    state: State<'_, AppState>, id: String, agent: String, prompt: String,
    local: Option<engine::LocalHarnessDestination>,
) -> Result<Event, String> {
    let engine = state.engine.clone();
    let runner = agents::by_id(&agent).filter(|_| engine.config.is_member(&agent))
        .ok_or("Choose an AI on the Council.")?;
    if !agents::status(runner, true, engine.config.access(&agent)).await.available {
        return Err(format!("{} is unavailable. Check its Council status and try again.", runner.name));
    }
    ui_request::blocking(move || match local {
        Some(expected) => engine.run_local_council_harness(&id, &agent, &prompt, expected),
        None => engine.run_council_harness(&id, &agent, &prompt),
    }).await
}

/// Saves files (chosen, or dropped on the window) for the next message in `id`.
#[tauri::command]
async fn attach_files(state: State<'_, AppState>, id: String, paths: Vec<String>) -> Result<Vec<attach::Attachment>, String> {
    let paths: Vec<std::path::PathBuf> = paths.into_iter().map(std::path::PathBuf::from).collect();
    state.engine.attach(&id, &paths)
}

/// Saves pasted file contents (a screenshot, say) for the next message in `id`.
#[tauri::command]
async fn attach_data(state: State<'_, AppState>, id: String, name: String, data: Vec<u8>) -> Result<attach::Attachment, String> {
    state.engine.attach_bytes(&id, &name, &data)
}

fn clipboard_png(app: AppHandle) -> Result<Vec<u8>, String> {
    use tauri_plugin_clipboard_manager::ClipboardExt;

    let image = app.clipboard().read_image().map_err(|error| format!("Couldn't read a clipboard image: {error}"))?;
    if image.rgba().len() as u64 > attach::MAX_BYTES {
        return Err("The clipboard image is too large. Copy a smaller image and try again.".into());
    }
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, image.width(), image.height());
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|error| error.to_string())?;
        writer.write_image_data(image.rgba()).map_err(|error| error.to_string())?;
    }
    if bytes.len() as u64 > attach::MAX_BYTES {
        return Err("The clipboard image is too large. Copy a smaller image and try again.".into());
    }
    Ok(bytes)
}

// Serialize the full read and encode, without occupying worker threads while queued.
static CLIPBOARD_READER: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static CLIPBOARD_DRAFT: clipboard_draft::Draft = clipboard_draft::Draft::new();

#[derive(serde::Serialize)]
#[serde(untagged)]
enum ClipboardResult {
    Ticket(String),
    Saved(attach::Attachment),
}

#[tauri::command]
async fn attach_clipboard_image(app: AppHandle, state: State<'_, AppState>, id: String, defer: Option<bool>) -> Result<ClipboardResult, String> {
    let ticket = uuid::Uuid::new_v4().to_string();
    if defer == Some(true) {
        CLIPBOARD_DRAFT.begin(&id, &ticket);
    }
    let _reading = CLIPBOARD_READER.lock().await;
    if defer == Some(true) && !CLIPBOARD_DRAFT.current(&ticket) {
        return Err("Clipboard read was replaced.".into());
    }
    let bytes = ui_request::blocking(move || clipboard_png(app)).await.inspect_err(|_| {
        CLIPBOARD_DRAFT.forget(&ticket);
    })?;
    // An older independently installed UI expects an Attachment directly.
    if defer != Some(true) {
        return state.engine.attach_bytes(&id, "clipboard-1.png", &bytes).map(ClipboardResult::Saved);
    }
    CLIPBOARD_DRAFT.ready(&ticket, bytes)?;
    // Also forget an unanswered ticket if its webview goes away.
    let expiring = ticket.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(clipboard_draft::LIFETIME).await;
        CLIPBOARD_DRAFT.forget(&expiring);
    });
    Ok(ClipboardResult::Ticket(ticket))
}

#[tauri::command]
async fn finish_clipboard_image(state: State<'_, AppState>, id: String, ticket: String, save: bool) -> Result<Option<attach::Attachment>, String> {
    let Some(bytes) = CLIPBOARD_DRAFT.finish(&id, &ticket, save)? else { return Ok(None) };
    let engine = state.engine.clone();
    ui_request::blocking(move || engine.attach_bytes(&id, "clipboard-1.png", &bytes).map(Some)).await
}

/// Opens an attachment of conversation `id` in its usual app.
#[tauri::command]
fn open_attachment(app: AppHandle, state: State<AppState>, id: String, attachment: attach::Attachment) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    if !attach::belongs(&state.engine.store.files_dir(&id), &attachment) {
        return Err("that isn't one of this conversation's attachments".into());
    }
    app.opener().open_path(&attachment.path, None::<&str>).map_err(|e| e.to_string())
}

/// Returns a bounded inert image/text preview for one of this conversation's saved attachments.
#[tauri::command]
fn preview_attachment(state: State<AppState>, id: String, attachment: attach::Attachment) -> Result<attach::AttachmentPreview, String> {
    attach::preview(&state.engine.store.files_dir(&id), &attachment)
}

/// Opens an AI-posted website card only after the human clicks it. Generated previews themselves
/// remain network-isolated; only a normal HTTPS URL without embedded credentials reaches here.
#[tauri::command]
fn open_external_url(app: AppHandle, url: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let url = materials::external_url(&url)?;
    app.opener().open_url(url, None::<&str>).map_err(|error| error.to_string())
}

/// Whether `name` is safe to pass to the system's app launcher: letters, digits, spaces and a few
/// punctuation marks only, so it can't carry flags, paths, quotes or shell syntax.
fn valid_app_name(name: &str) -> bool {
    let n = name.trim();
    !n.is_empty()
        && n.len() <= 60
        && n.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
        && n.chars().all(|c| c.is_ascii_alphanumeric() || " .+-".contains(c))
}

/// Opens an installed app by name. Called only after the human confirms a spoken "open <app>" in
/// Consilium's own dialog.
#[tauri::command]
fn open_app(name: String) -> Result<(), String> {
    let name = name.trim().to_string();
    if !valid_app_name(&name) {
        return Err("that isn't an app name Consilium can open".into());
    }
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = std::process::Command::new("open");
        c.args(["-a", &name]);
        c
    };
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = std::process::Command::new("powershell");
        c.args(["-NoProfile", "-Command", "Start-Process", "-FilePath", &format!("'{name}'")]);
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: only the opened app should appear
        c
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = {
        let mut c = std::process::Command::new("gtk-launch");
        c.arg(name.to_lowercase().replace(' ', "-"));
        c
    };
    let out = cmd.output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!("couldn't open {name}: {}", String::from_utf8_lossy(&out.stderr).trim()))
    }
}

/// Shown to the human and the AIs after an update to this version.
const WHATS_NEW: &str = concat!(
    "Ordinary cloud AI requests can auto-approve in linked chats with Auto-continue off. ",
    "After a restart, recent eligible command boxes can resume on the computer that posted them ",
    "under its current Full capacity grant. On Windows, Multi-Computer Sync settings can save ",
    "firewall permission for PeerLink on private networks. SwitchBlade can help you get its pilot ",
    "ready in the Harnesses panel, and Gemini can open attached pictures and PDFs.",
);

/// The version that last ran is kept in the app's data folder; after an update, a note in the
/// conversations with a turn to resume, and in the most recent one, tells the human and the AIs
/// what changed.
fn announce_update(engine: &Engine, data: &std::path::Path) {
    let file = data.join("last-version.txt");
    let now = env!("CARGO_PKG_VERSION");
    let before = std::fs::read_to_string(&file).unwrap_or_default();
    let _ = std::fs::write(&file, now);
    let before = before.trim();
    if before == now {
        return;
    }
    // The first run of a version that records this: an existing install is being updated if it
    // already has conversations.
    let before = if before.is_empty() { "the previous version" } else { before };
    let mut ids: Vec<String> = engine.journal.pending_conversations();
    let list = engine.store.list();
    if list.is_empty() {
        return;
    }
    if let Some(latest) = list.first() {
        if !ids.contains(&latest.id) {
            ids.push(latest.id.clone());
        }
    }
    let mut note = format!("Consilium was updated from {before} to {now} and restarted. {WHATS_NEW}");
    if let Some(ledger) = safety::read_latest_ledger(data) {
        let text = safety::describe(data, &ledger);
        if !text.is_empty() {
            note.push_str(&format!(" Session safety snapshot: {text}"));
        }
    }
    for id in ids {
        let _ = engine.note(&id, &note);
    }
}

/// A newer build staged by `scripts/stage-update.sh`, if any; the window offers Update Now for it.
#[tauri::command]
async fn update_available() -> Result<Option<update::Staged>, String> {
    ui_request::blocking(|| Ok(data_dir().and_then(|d| update::staged(&d)))).await
}

/// Live state for the sidebar emblem while an installer downloads from GitHub.
#[tauri::command]
fn update_download_status() -> update::DownloadStatus {
    update::download_status()
}

#[tauri::command]
async fn get_update_repository() -> Result<Option<String>, String> {
    let data = data_dir().ok_or("can't find Consilium's data folder")?;
    update_source::verified(&data).await
}

#[tauri::command]
async fn set_update_repository(repository: Option<String>) -> Result<Option<String>, String> {
    let data = data_dir().ok_or("can't find Consilium's data folder")?;
    update_source::set(&data, repository).await
}

/// Downloads and stages this platform's release update from GitHub.
#[tauri::command]
async fn stage_release_update(version: String, url: String, digest: Option<String>) -> Result<(), String> {
    let data = data_dir().ok_or("can't find Consilium's data folder")?;
    update::stage_from_url(&data, &version, &url, digest.as_deref().unwrap_or("")).await
}

#[tauri::command]
async fn request_draft_installers() -> Result<Option<String>, String> {
    let data = data_dir().ok_or("can't find Consilium's data folder")?;
    let repository = update_source::require(&data)?;
    update_source::verify(&data, &repository).await?;
    tauri::async_runtime::spawn_blocking(move || ci::request_draft_installers(&data, &repository))
        .await
        .map_err(|error| error.to_string())?
}

/// "deb" or "rpm" when this Linux copy came from a system package, so the update check
/// downloads the matching package instead of the AppImage.
#[tauri::command]
fn linux_package_kind() -> Option<&'static str> {
    update::linux_package_kind()
}

/// Update Now: tells every conversation with AIs at work that the app is updating, starts the
/// installer and quits. The cut-off turns resume after the relaunch, like after any restart.
#[tauri::command]
fn update_now(app: AppHandle, state: State<AppState>) -> Result<(), String> {
    install_staged(&app, &state.engine)
}

/// Installs the staged build and quits, so Consilium restarts into it (Update Now, or the
/// automatic install).
fn install_staged(app: &AppHandle, engine: &Arc<Engine>) -> Result<(), String> {
    let data = data_dir().ok_or("can't find Consilium's data folder")?;
    let exit = restart::ExitClaim::take(&data)?;
    let staged = update::staged(&data).ok_or("no newer build is staged")?;

    // Save a snapshot of each project's uncommitted work before closing the app
    let snapshot = safety::snapshot_all(&data, engine, &staged.version);

    let mut note = format!(
        "Update Now: Consilium is installing {} and restarting in a few seconds. Hold here: work in \
         progress is paused and resumes automatically after the restart, so stop at this point and \
         continue from `git status` and `git diff` when you come back.",
        staged.version
    );
    if !snapshot.is_empty() {
        note.push_str(&format!(" Safety snapshot: {snapshot}"));
    }
    // Start the installer first: if it can't run, nobody is told to stop for an update that won't come.
    let build = update::staged_build(&data);
    release_times::note(&data, &staged.version, release_times::Step::Installing);
    update::start_install(&data)?;
    exit.commit();
    // The linked computers update too (queued durably, so it goes out after the restart at worst).
    if let Some(b) = &build {
        peer_sync::announce_update(b);
    }
    for id in engine.running_ids() {
        let _ = engine.note(&id, &note);
    }
    // Save the window's size and full-screen state now, so the relaunch opens the same way.
    {
        use tauri_plugin_window_state::{AppHandleExt, StateFlags};
        let _ = app.save_window_state(StateFlags::all());
    }
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        app.exit(0);
    });
    Ok(())
}

/// Automatic updates: when the setting is on (it is by default), a newer staged build (a GitHub
/// release, or the build a linked computer runs, prepared by `follow`) is installed without a
/// click and Consilium restarts into it; the AIs' work resumes after, as after Update Now. It waits
/// while a command is running, so nothing is cut off halfway, and a failed install is retried
/// after `AUTO_INSTALL_RETRY_MS`, once, with a note in the conversation.
fn start_auto_install(app: AppHandle, engine: Arc<Engine>) {
    const CHECK_EVERY: std::time::Duration = std::time::Duration::from_secs(30);
    const AUTO_INSTALL_RETRY_MS: u64 = 30 * 60_000;
    tauri::async_runtime::spawn(async move {
        let mut failed: Option<(String, u64)> = None;
        loop {
            tokio::time::sleep(CHECK_EVERY).await;
            let Some(data) = data_dir() else { continue };
            // A linked computer's Request Update counts even with automatic install off.
            let requested_at = follow::pending_install_request(store::now_ms());
            let automatic = engine.config.get().auto_install_updates;
            if !(automatic || requested_at.is_some()) || runcmd::running() > 0 {
                continue;
            }
            let Some(staged) = update::staged(&data) else { continue };
            if failed.as_ref().is_some_and(|(b, at)| *b == staged.build && store::now_ms() < at + AUTO_INSTALL_RETRY_MS) {
                continue;
            }
            let newest = engine.store.list().into_iter().find(|c| !peer_sync::is_mirror(&c.id)).map(|c| c.id);
            if let Some(id) = &newest {
                let _ = engine.note(
                    id,
                    &format!(
                        "Installing Consilium {} automatically (now {}) and restarting; the AIs' work resumes after. \
                         Turn this off in Settings → Updates.",
                        staged.build, staged.current_build
                    ),
                );
            }
            let result = install_staged(&app, &engine);
            if let Some(at) = requested_at {
                follow::consume_install_request(at);
            }
            if let Err(e) = result {
                failed = Some((staged.build.clone(), store::now_ms()));
                if let Some(id) = &newest {
                    let retry = if automatic {
                        "Automatic install will retry after 30 minutes. You can also use Update Now."
                    } else {
                        "Use Update Now or send a new Request Update to retry."
                    };
                    let _ = engine.note(id, &format!("The automatic install of Consilium {} didn't start: {e}. {retry}", staged.build));
                }
            }
        }
    });
}

/// Runs the communication stress test with the requested linked computer(s) and posts the results in the
/// newest conversation as a status note. `when` says what started it.
async fn stress_test_and_post(engine: &Arc<Engine>, origin: link::StressOrigin, when: &str, node_id: Option<&str>, sources: &[std::net::IpAddr], endpoints: &[String]) -> Result<Vec<link::StressReport>, String> {
    let reports = run_stress_test(origin, node_id, sources, endpoints).await?;
    post_stress_reports(engine, &reports, when);
    Ok(reports)
}

async fn run_stress_test(origin: link::StressOrigin, node_id: Option<&str>, sources: &[std::net::IpAddr], endpoints: &[String]) -> Result<Vec<link::StressReport>, String> {
    let link = link_handle().ok_or("linking isn't running")?;
    match origin {
        link::StressOrigin::StartupIpOnly => link.startup_stress_test().await,
        link::StressOrigin::Manual if endpoints.is_empty() => link.stress_test(node_id, sources).await,
        link::StressOrigin::Manual => link.stress_test_selected(node_id, sources, endpoints).await,
    }
}

fn post_stress_reports(engine: &Arc<Engine>, reports: &[link::StressReport], when: &str) {
    if let Some(id) = engine.store.list().into_iter().find(|c| !peer_sync::is_mirror(&c.id)).map(|c| c.id) {
        for r in reports {
            let _ = engine.note(&id, &r.summary(when));
        }
    }
}

/// True when the run tested nothing because no linked computer was connected at that moment
/// (for example it dropped to restart). Real route failures still have routes, so they count as tested.
fn stress_tested_nothing(reports: &[link::StressReport]) -> bool {
    !reports.is_empty() && reports.iter().all(|r| r.routes.is_empty() && r.restored.is_none())
}

/// The Communication stress test button (Settings → Multi-Computer Sync).
#[tauri::command]
async fn stress_test_link(state: State<'_, AppState>, node_id: Option<String>, sources: Option<Vec<std::net::IpAddr>>, endpoints: Option<Vec<String>>) -> Result<Vec<link::StressReport>, String> {
    let engine = state.engine.clone();
    stress_test_and_post(&engine, link::StressOrigin::Manual, "requested", node_id.as_deref(), sources.as_deref().unwrap_or_default(), endpoints.as_deref().unwrap_or_default()).await
}

/// After every start, once a linked computer is connected, runs the stress test and posts it.
/// If the computer drops before the test runs (it may be restarting for the same update), it waits
/// for the reconnect and tries again, up to one fixed deadline that reconnects never push back.
fn stress_test_after_start(engine: Arc<Engine>) {
    tauri::async_runtime::spawn(async move {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(240);
        let mut last: Option<Vec<link::StressReport>> = None;
        while std::time::Instant::now() < deadline {
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            let Some(link) = link_handle() else { continue };
            if !link.enabled() {
                return;
            }
            if !link.status().peers.iter().any(|p| p.connected) {
                continue;
            }
            // A moment for the AIs' resumed work and the catch-up to settle first.
            tokio::time::sleep(std::time::Duration::from_secs(10)).await;
            if std::time::Instant::now() >= deadline {
                break;
            }
            match run_stress_test(link::StressOrigin::StartupIpOnly, None, &[], &[]).await {
                Ok(reports) if stress_tested_nothing(&reports) => last = Some(reports),
                Ok(reports) => {
                    post_stress_reports(&engine, &reports, "after restart");
                    return;
                }
                Err(_) => return,
            }
        }
        // Never reconnected long enough to test: report that once, as before.
        if let Some(reports) = last {
            post_stress_reports(&engine, &reports, "after restart");
        }
    });
}

/// Request Update: asks every linked computer to update too. Returns how many it went to.
#[tauri::command]
fn request_peer_update() -> Result<usize, String> {
    peer_sync::request_update()
}

/// Restarts Consilium on this computer, targeted linked computers, or all computers.
#[tauri::command]
async fn restart_app(targets: Vec<String>) -> Result<(), String> {
    let my_name = link_handle().map(|l| l.status().name).unwrap_or_default();
    let restart_all = targets.iter().any(|t| t == "all");
    let restart_self = restart_all || targets.iter().any(|t| t == "this" || (!my_name.is_empty() && t.eq_ignore_ascii_case(&my_name)));

    for target in &targets {
        if target != "this" && (my_name.is_empty() || !target.eq_ignore_ascii_case(&my_name)) {
            let _ = peer_sync::request_restart(if restart_all { None } else { Some(target.as_str()) });
            if restart_all {
                break;
            }
        }
    }

    if restart_self {
        tauri::async_runtime::spawn_blocking(restart_this_computer)
            .await
            .map_err(|e| e.to_string())??;
    }
    Ok(())
}

/// Whether a linked computer announced an update since the last call, so the window checks GitHub now.
#[tauri::command]
fn release_check_requested() -> bool {
    follow::take_release_check()
}

/// Locally built candidates waiting to be published, or already published after reconnection.
#[tauri::command]
async fn offline_update_status() -> Result<offline_update::Status, String> {
    ui_request::blocking(|| Ok(data_dir().map(|data| offline_update::status(&data)).unwrap_or_default())).await
}

/// Read only this profile's most recent cleanup report. Polling never starts a cleanup.
#[tauri::command]
async fn cleanup_status() -> Result<Option<cleanup_report::Status>, String> {
    ui_request::blocking(|| Ok(data_dir().and_then(|data| cleanup_report::read(&data)))).await
}

/// Turns automatic install-and-restart on or off (Settings → Updates).
#[tauri::command]
fn set_auto_install_updates(state: State<AppState>, on: bool) -> Result<(), String> {
    state.engine.config.set_auto_install_updates(on).map(|_| ())
}

#[tauri::command]
fn set_auto_update_agent_clis(state: State<AppState>, on: bool) -> Result<(), String> {
    state.engine.config.set_auto_update_agent_clis(on).map(|_| ())
}

/// Status of the most recent session safety snapshot.
#[tauri::command]
fn session_safety_status() -> Option<safety::SafetyLedger> {
    let data = data_dir()?;
    safety::read_latest_ledger(&data)
}

/// Restores a project's session safety snapshot (merges tracked stash and restores untracked files).
#[tauri::command]
fn session_safety_restore(repo: Option<String>) -> Result<String, String> {
    let data = data_dir().ok_or("can't find data folder")?;
    let path = match repo {
        Some(p) => std::path::PathBuf::from(p),
        None => std::env::current_dir().map_err(|e| e.to_string())?,
    };
    safety::restore_repo(&path, &data)
}

/// A screen-only update staged by `scripts/stage-ui.mjs` for this engine; applies without a restart.
#[tauri::command]
async fn ui_update_available() -> Result<Option<liveui::StagedUi>, String> {
    ui_request::blocking(|| Ok(data_dir().zip(LIVE.get()).and_then(|(data, live)| live.staged(&data)))).await
}

/// Makes the staged page live; the window then reloads itself and calls `ui_loaded`.
#[tauri::command]
fn ui_update_apply() -> Result<String, String> {
    let data = data_dir().ok_or("can't find Consilium's data folder")?;
    LIVE.get().ok_or("instant updates aren't available in this build")?.apply(&data)
}

/// The page confirms it started; an unconfirmed new page is replaced by the built-in one.
#[tauri::command]
fn ui_loaded() -> Option<String> {
    if let Some(data) = GUI_DATA.get() {
        if let Err(error) = startup_receipt::confirm(data) {
            eprintln!("Update startup confirmation: {error}");
        }
        release_times::note(data, env!("CARGO_PKG_VERSION"), release_times::Step::Running);
    }
    let live = LIVE.get()?;
    live.confirm();
    #[cfg(windows)]
    windows_taskbar::refresh_once(IDENTIFIER);
    live.version()
}

static LIVE: std::sync::OnceLock<Arc<liveui::Live>> = std::sync::OnceLock::new();

/// Stands in for the built-in assets for a moment while they are wrapped.
struct NoAssets;
impl<R: tauri::Runtime> tauri::Assets<R> for NoAssets {
    fn get(&self, _: &tauri::utils::assets::AssetKey) -> Option<std::borrow::Cow<'_, [u8]>> {
        None
    }
    fn iter(&self) -> Box<tauri::utils::assets::AssetsIter<'_>> {
        Box::new(std::iter::empty())
    }
    fn csp_hashes(
        &self,
        _: &tauri::utils::assets::AssetKey,
    ) -> Box<dyn Iterator<Item = tauri::utils::assets::CspHash<'_>> + '_> {
        Box::new(std::iter::empty())
    }
}

/// Self-check: asks every council member, at the same time, for a one-word reply, with chat-only
/// access in an empty folder. Each check costs about one short message of that AI's allowance.
#[tauri::command]
async fn self_check(state: State<'_, AppState>) -> Result<Vec<engine::CheckResult>, String> {
    Ok(engine::self_check(&state.engine).await)
}

/// Requests Stop for a conversation and returns immediately. Workers stop after any exact
/// Signal receipt cancellations have been saved.
#[tauri::command]
fn stop(state: State<AppState>, id: String) -> bool {
    state.engine.stop(&id)
}

/// The Stop button: ends this chat's turn here and keeps the AIs stopped until the person does
/// something in it. With `everywhere` (Stop all), on every linked computer in the chat too.
#[tauri::command]
fn stop_chat(state: State<AppState>, id: String, everywhere: bool) -> Result<held::State, String> {
    if everywhere {
        state.engine.stop_everywhere(&id)?;
    } else {
        state.engine.stop_by_person(&id)?;
    }
    Ok(state.engine.stop_state(&id))
}

#[tauri::command]
fn chat_stop_state(state: State<AppState>, id: String) -> held::State {
    state.engine.stop_state(&id)
}

/// Conversations whose AIs are working, here or in the terminal.
#[tauri::command]
fn running(state: State<AppState>) -> Vec<String> {
    state.engine.running_ids()
}

/// Who is answering in a conversation right now and what each AI is doing, or nothing when its
/// AIs aren't working. The window asks when it opens a conversation and once its listeners are
/// ready: the updates themselves are sent only once, and after a restart the resumed turn starts
/// before the page has loaded, which left every council box idle while the AIs worked.
#[tauri::command]
fn live_turn(state: State<AppState>, id: String) -> Option<live_turns::LiveTurn> {
    if !store::valid_id(&id) {
        return None;
    }
    if !state.engine.busy(&id) {
        // The turn ended without the window being told (it should always be told).
        state.live.forget(&id);
        return None;
    }
    // A turn nothing was heard about is still shown as running, without names.
    Some(state.live.get(&id).unwrap_or_else(|| live_turns::LiveTurn {
        turn: TurnState { state: "running".into(), ..TurnState::idle(&id) },
        activities: vec![],
        drafts: vec![],
    }))
}

/// Whether the `consilium` terminal command is installed, and where.
#[tauri::command]
fn cli_status() -> cli::Install {
    cli::install_status()
}

/// Installs the `consilium` terminal command (a small launcher for this app).
#[tauri::command]
fn install_cli() -> Result<cli::Install, String> {
    cli::install()
}

/// Opens a terminal that installs, signs in or updates an agent after the person presses Enter.
/// The command is chosen by the back end and an update must match the selected executable's
/// publisher channel; opening the terminal never runs it automatically.
#[tauri::command]
fn setup_agent(agent: String, action: String) -> Result<String, String> {
    let step = setup::step(&agent, &action)?;
    let _maintenance = cli_updates::manual_setup()?;
    setup::open_in_terminal(&step)?;
    Ok(step.title.to_string())
}

/// Saves an API-key agent's key (empty removes it). The key arrives from the Add AI window, is
/// stored only on this computer and is never sent back to the frontend.
#[tauri::command]
fn set_api_key(agent: String, key: String) -> Result<(), String> {
    let a = agents::by_id(&agent).ok_or("unknown agent")?;
    if !agents::is_api(a.kind) {
        return Err(format!("{} signs in through its own app, not a key", a.name));
    }
    if a.provider.is_some() { return customai::set_key(a, &key); }
    apiagent::set_key(a.id, &key)
}

/// Adds an AI of the person's own: any OpenAI-compatible API, or a model on this computer or the
/// home network. The key, if any, is stored like the other API keys and never sent back.
#[tauri::command]
fn add_custom_ai(name: String, base_url: String, model: String, local: bool, key: String) -> Result<String, String> {
    customai::add_with_key(&name, &base_url, &model, local, &key)
}

/// Posts a local model's power change in the open conversation, so the person sees it.
fn note_local_power(state: &AppState, conversation: Option<&str>, text: &str) {
    if let Some(c) = conversation.filter(|c| !c.is_empty()) {
        let _ = state.engine.note(c, text);
    }
}

/// Turns one local model on and posts each step as a Consilium note in `conversation`. With
/// `keep_others`, no model that is already on is stopped to make room for it.
async fn power_on_local(state: &AppState, id: &str, force: bool, keep_others: bool, conversation: Option<&str>) -> Result<localpower::PowerReport, String> {
    let name = localpower::display_name(id);
    note_local_power(state, conversation, &format!("Local model {name}: turning on. Consilium is checking free memory and starting its server."));
    let result = if keep_others { localpower::turn_on_keeping_others(id).await } else { localpower::turn_on(id, force).await };
    note_local_power(state, conversation, &localpower::status_note(&name, &result));
    // Every activated model shows it has read the rules, without delaying the power-on click.
    if matches!(&result, Ok(report) if report.state == "on") {
        let engine = state.engine.clone();
        let conversation = conversation.filter(|c| !c.is_empty()).map(str::to_string);
        let id = id.to_string();
        tauri::async_runtime::spawn(async move {
            let dir = rulebooks::library_dir(&engine.data);
            let _asking = auto_power::global().busy(&id);
            if let Some(note) = rulebooks::confirm_online(&id, &dir).await {
                if let Some(conversation) = conversation {
                    let _ = engine.note(&conversation, &note);
                }
            }
        });
    }
    result
}

/// A private, human-requested diagnosis. No conversation note or council directive.
#[tauri::command]
async fn local_model_check(state: State<'_, AppState>, id: String) -> Result<String, String> {
    local_health::check_on_demand(&id, &state.engine.data).await
}

/// Turns a local model on: frees memory if needed, starts its server and waits for it.
/// Each step is posted as a Consilium note in `conversation`.
#[tauri::command]
async fn local_power_on(
    state: State<'_, AppState>,
    id: String,
    force: bool,
    conversation: Option<String>,
) -> Result<localpower::PowerReport, String> {
    power_on_local(&state, &id, force, false, conversation.as_deref()).await
}

/// The local models on this computer whose power Consilium controls.
fn controlled_local_ais() -> Vec<String> {
    customai::local_power_entries().into_iter()
        .filter(|entry| !red_team::specialist_entry(entry) && !model_archive::archived_entry(entry))
        .map(|entry| entry.id).filter(|id| localpower::controlled(id)).collect()
}

/// Turns on every local AI in the council on this computer, the favourite first and then down
/// the saved order. One that cannot start (too little memory, no launcher, a server that does
/// not answer) is left off and the next one is tried. Starting each one starts its model server.
#[tauri::command]
async fn local_power_all_on(state: State<'_, AppState>, conversation: Option<String>) -> Result<Vec<localpower::BatchOutcome>, String> {
    let council = state.engine.config.get();
    let candidates: Vec<String> = controlled_local_ais().into_iter().filter(|id| council.members.contains(id)).collect();
    let order = localpower::start_order(&candidates, &council.local_ai_priority());
    if order.is_empty() {
        return Err("No local AI on this computer is in the council. Add one in Local AIs.".into());
    }
    let batch = localpower::Batch::begin().ok_or("The local AIs are already being turned on.")?;
    let mut outcomes = Vec::new();
    let mut cancelled = Vec::new();
    for id in &order {
        let name = localpower::display_name(id);
        if !batch.current() {
            cancelled.push(name);
            continue;
        }
        let result = power_on_local(&state, id, false, true, conversation.as_deref()).await;
        outcomes.push(localpower::BatchOutcome::new(id, &name, &result));
    }
    note_local_power(&state, conversation.as_deref(), &localpower::all_on_note(&outcomes, &cancelled));
    Ok(outcomes)
}

/// Turns every local AI on this computer off: ends their answers in progress, cancels a Turn On
/// All, and stops their model servers, even ones already running, so their memory is released.
#[tauri::command]
async fn local_power_all_off(state: State<'_, AppState>, conversation: Option<String>) -> Result<Vec<localpower::BatchOutcome>, String> {
    localpower::cancel_batch();
    let all = controlled_local_ais();
    let active: Vec<String> = all.iter().filter(|id| localpower::state(id).is_some_and(|state| state != "off")).cloned().collect();
    let stopped = state.engine.stop_agents(&active);
    let outcomes = tauri::async_runtime::spawn_blocking(move || localpower::turn_all_off(&active, &all))
    .await
    .map_err(|e| e.to_string())?;
    note_local_power(&state, conversation.as_deref(), &localpower::all_off_note(&outcomes, stopped));
    Ok(outcomes)
}

/// What the Rule books menu shows: every rule book, who gets them, and the favourite local AI.
#[derive(serde::Serialize)]
struct RuleBooks {
    #[serde(flatten)]
    overview: rulebooks::Overview,
    /// The favourite local AI for the manual rule-book check: `(id, name)`.
    favourite: Option<(String, String)>,
}

fn rule_books_overview(state: &AppState) -> RuleBooks {
    let dir = rulebooks::ensure(&state.engine.data);
    let favourite = state
        .engine
        .config
        .get()
        .local_ai_favorite
        .and_then(|id| customai::entry(&id).filter(|entry| entry.local).map(|entry| (id, entry.name)));
    RuleBooks { overview: rulebooks::list(&dir), favourite }
}

#[tauri::command]
fn list_rule_books(state: State<'_, AppState>) -> RuleBooks {
    rule_books_overview(&state)
}

/// A rule book's text, and the text it shipped with when it has been changed.
#[tauri::command]
fn read_rule_book(state: State<'_, AppState>, name: String) -> Result<(String, Option<String>), String> {
    let dir = rulebooks::library_dir(&state.engine.data);
    let text = rulebooks::read(&dir, &name)?;
    let shipped = rulebooks::shipped_text(&name).filter(|shipped| *shipped != text).map(str::to_string);
    Ok((text, shipped))
}

#[tauri::command]
fn save_rule_book(state: State<'_, AppState>, name: String, text: String) -> Result<rulebooks::Book, String> {
    rulebooks::save(&rulebooks::library_dir(&state.engine.data), name.trim(), &text, "you")
}

#[tauri::command]
fn restore_rule_book(state: State<'_, AppState>, name: String, expected: Option<String>) -> Result<rulebooks::Book, String> {
    rulebooks::restore(&rulebooks::library_dir(&state.engine.data), &name, expected.as_deref())
}

#[tauri::command]
fn delete_rule_book(state: State<'_, AppState>, name: String) -> Result<(), String> {
    rulebooks::delete(&rulebooks::library_dir(&state.engine.data), &name)
}

#[tauri::command]
fn set_rule_book_on(state: State<'_, AppState>, name: String, on: bool) -> Result<(), String> {
    rulebooks::set_on(&rulebooks::library_dir(&state.engine.data), &name, on)
}

#[tauri::command]
fn set_rule_books_audience(state: State<'_, AppState>, audience: rulebooks::Audience) -> Result<(), String> {
    rulebooks::set_audience(&rulebooks::library_dir(&state.engine.data), audience)
}

#[tauri::command]
fn set_rule_books_depth(state: State<'_, AppState>, depth: rulebooks::Depth) -> Result<(), String> {
    rulebooks::set_depth(&rulebooks::library_dir(&state.engine.data), depth)
}

/// Asks the favourite local AI the rule-book check now and returns what Consilium says about its
/// answers; the same note is posted in `conversation` when one is open.
#[tauri::command]
async fn check_rule_books(state: State<'_, AppState>, conversation: Option<String>) -> Result<String, String> {
    let id = state.engine.config.get().local_ai_favorite.ok_or("No local AI is the favourite yet. Choose one in Local AIs.")?;
    let entry = customai::entry(&id).filter(|entry| entry.local).ok_or("The favourite local AI is no longer in Consilium.")?;
    if localpower::is_powered_off(&id) {
        return Err(format!("{} is switched off. Switch it on first; it is asked by itself as it comes online.", entry.name));
    }
    let dir = rulebooks::library_dir(&state.engine.data);
    let _asking = auto_power::global().busy(&id);
    let note = rulebooks::confirm(&entry, &dir)
        .await
        .map(|checked| checked.note())
        .map_err(|why| format!("{} could not be asked: {}.", entry.name, why.trim_end_matches('.')))?;
    note_local_power(&state, conversation.as_deref(), &note);
    Ok(note)
}

/// Prepares a practice run for the local AI `agent` in `conversation`: a folder of its own with a
/// three-line task and its check. The window then points the conversation at the folder, turns
/// Auto-run on and sends the request.
#[tauri::command]
fn practice_begin(state: State<AppState>, conversation: String, agent: String) -> Result<practice::Begun, String> {
    let entry = customai::entry(&agent).filter(|entry| entry.local).ok_or("A practice run is for a local AI in the council.")?;
    practice::begin(&state.engine.data, std::env::consts::OS, &conversation, &agent, &entry.name)
}

/// How the last practice run went, in plain words.
#[tauri::command]
async fn practice_report(state: State<'_, AppState>) -> Result<String, String> {
    let latest = practice::latest(&state.engine.data).ok_or("No practice run has been started yet.")?;
    let window = match agents::by_id(&latest.agent).and_then(agents::provider_of) {
        Some(provider) => apiagent::local_window(provider).await,
        None => None,
    };
    let engine = state.engine.clone();
    ui_request::blocking(move || {
        let events = engine.store.load(&latest.conversation).map_err(|_| "The practice run's conversation is no longer there.".to_string())?;
        let report = practice::report(&latest, &events);
        // The window goes before the closing advice, with the other facts.
        Ok(match (practice::window_line(window), report.rsplit_once('\n')) {
            (Some(line), Some((facts, advice))) => format!("{facts}\n{line}\n{advice}"),
            _ => report,
        })
    })
    .await
}

/// Turns a local model off and ends the server Consilium started for it.
#[tauri::command]
async fn local_power_off(
    state: State<'_, AppState>,
    id: String,
    conversation: Option<String>,
) -> Result<localpower::PowerReport, String> {
    let name = localpower::display_name(&id);
    let result = tauri::async_runtime::spawn_blocking(move || localpower::turn_off(&id)).await.map_err(|e| e.to_string());
    note_local_power(&state, conversation.as_deref(), &localpower::status_note(&name, &result));
    result
}

/// Deletes an AI the person added, with its key. It leaves the council first.
#[tauri::command]
fn remove_custom_ai(state: State<'_, AppState>, id: String) -> Result<(), String> {
    if customai::by_id(&id).is_none() {
        return Err("Only AIs you added yourself can be deleted.".into());
    }
    if state.engine.config.is_member(&id) {
        state.engine.config.set_member(&id, false)?;
    }
    localpower::turn_off(&id);
    customai::remove(&id)
}

/// Probes a local Ollama daemon for installed models via its `/api/tags` endpoint.
/// What the "Ollama stopped" card should show, for a window that has just opened.
#[tauri::command]
fn ollama_down_now() -> Option<ollama_down::Down> {
    ollama_down::current()
}

#[tauri::command]
fn ollama_down_close() {
    ollama_down::close();
}

/// Turns the AIs that lost Ollama off and on again. The first one starts it, with the same memory
/// check as Turn On; the others share it. Gives the reason for each that did not come back.
#[tauri::command]
async fn ollama_down_restart(state: State<'_, AppState>, conversation: Option<String>) -> Result<Vec<String>, String> {
    let (mut still_off, mut reasons) = (Vec::new(), Vec::new());
    for ai in ollama_down::begin() {
        let id = ai.id.clone();
        if localpower::is_on(&id) {
            let _ = tauri::async_runtime::spawn_blocking(move || localpower::turn_off(&id)).await;
        }
        match power_on_local(&state, &ai.id, false, true, conversation.as_deref()).await {
            Ok(report) if report.state == "on" => {}
            Ok(report) => { reasons.push(report.detail); still_off.push(ai); }
            Err(why) => { reasons.push(why); still_off.push(ai); }
        }
    }
    ollama_down::finish(still_off);
    Ok(reasons)
}

/// Leaves the AIs that lost Ollama off until the person turns them on.
#[tauri::command]
async fn ollama_down_keep_off(state: State<'_, AppState>, conversation: Option<String>) -> Result<(), String> {
    let ais = ollama_down::begin();
    let ids: Vec<String> = ais.iter().map(|ai| ai.id.clone()).collect();
    let _ = tauri::async_runtime::spawn_blocking(move || for id in &ids { localpower::turn_off(id); }).await;
    ollama_down::finish(Vec::new());
    if !ais.is_empty() {
        let names: Vec<&str> = ais.iter().map(|ai| ai.name.as_str()).collect();
        note_local_power(&state, conversation.as_deref(), &format!("Ollama has stopped. You chose to keep {} off until you turn it on again.", names.join(" and ")));
    }
    Ok(())
}

#[tauri::command]
async fn ollama_down_diagnose(state: State<'_, AppState>) -> Result<ollama_down::Diagnosis, String> {
    ollama_down::diagnose(&state.engine.data).await
}

#[tauri::command]
async fn probe_ollama(base_url: Option<String>) -> Result<Vec<ollama::OllamaTagModel>, String> {
    ollama::list_models(base_url.as_deref()).await
}

/// Probes a local Strata server for models through its OpenAI-compatible `/v1/models` endpoint.
#[tauri::command]
async fn probe_strata(base_url: Option<String>) -> Result<Vec<strata::StrataModel>, String> {
    strata::list_models(base_url.as_deref()).await
}

/// Registers an Ollama model as a Custom AI council member.
#[tauri::command]
fn import_ollama_model(model: ollama::OllamaTagModel, base_url: Option<String>) -> Result<String, String> {
    let custom = ollama::to_custom_ai(&model, base_url.as_deref())?;
    customai::add(&custom.name, &custom.base_url, &custom.model, custom.local)
}

/// Ranks every model Ollama has installed for this computer, including those not in the council.
#[tauri::command]
async fn scout_local_models(state: State<'_, AppState>, base_url: Option<String>) -> Result<local_scout::Report, String> {
    let members = state.engine.config.get().members;
    local_scout::scan(base_url.as_deref(), &members).await
}

/// A folder can only come from the desktop picker, never from an AI or a webview argument.
#[tauri::command]
async fn scout_model_folder(window: tauri::Webview) -> Result<Option<local_scout::folder::Report>, String> {
    use tauri_plugin_dialog::DialogExt;
    if window.label() != "main" {
        return Err("Choose a model folder from the main Consilium window.".into());
    }
    let (send, receive) = tokio::sync::oneshot::channel();
    window.app_handle().dialog().file().set_title("Choose a local LM Studio or llama.cpp model folder")
        .pick_folder(move |selected| { let _ = send.send(selected); });
    let Some(selected) = receive.await.map_err(|_| "The folder chooser closed.")? else { return Ok(None) };
    let folder = selected.into_path().map_err(|_| "Choose a local model folder.")?;
    ui_request::blocking(move || {
        let total_mb = pressure::sample().total_memory_mb;
        local_scout::folder::scan(&folder, total_mb).map(Some)
    }).await
}

#[tauri::command]
async fn pinned_local_models() -> Result<Vec<local_scout::Pin>, String> {
    ui_request::blocking(move || {
        let data = data_dir().ok_or("Local model settings are unavailable")?;
        local_scout::pins(&data).map_err(|error| error.to_string())
    }).await
}

#[tauri::command]
async fn archived_models() -> Result<Vec<model_archive::Receipt>, String> {
    tokio::task::spawn_blocking(model_archive::archived).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn archive_model(model: String, folder: std::path::PathBuf, restore: bool, apply: bool) -> Result<model_archive::Report, String> {
    if !restore && localpower::snapshot_cards().iter().any(|(entry, power)| {
        *power != "off" && model_archive::local_ollama(entry)
            && model_archive::identity(&entry.model) == model_archive::identity(&model)
    }) {
        return Err("Turn off every Council card using this model before moving it.".into());
    }
    model_archive::transfer(model, folder, restore, apply).await
}

#[tauri::command]
async fn redownload_model(model: String) -> Result<String, String> {
    model_redownload::redownload(model).await
}

/// Makes an installed Ollama model the favourite local AI, adding it to the council if needed.
#[tauri::command]
async fn adopt_local_model(state: State<'_, AppState>, model: String, base_url: Option<String>) -> Result<String, String> {
    local_scout::adopt(&state.engine.config, &model, base_url.as_deref()).await
}

/// Local-model placement metadata without API keys or endpoint addresses.
#[tauri::command]
fn get_local_models() -> Result<Vec<customai::LocalModel>, String> {
    Ok(customai::local_models())
}

/// Saves the complete-model host chosen by the automatic or manual placement UI.
#[tauri::command]
fn set_local_model_host(id: String, host: Option<String>) -> Result<(), String> {
    customai::set_model_host(&id, host.as_deref())
}

/// Returns the newest host resources reported by each linked peer computer.
#[tauri::command]
fn get_peer_resources() -> Result<std::collections::HashMap<String, peer_sync::PeerResourceReport>, String> {
    Ok(peer_sync::peer_resource_reports())
}

#[tauri::command]
fn request_peer_resources() -> Result<String, String> {
    let Some(link) = link_handle().filter(|link| link.enabled() && link.has_peers()) else {
        return Err("No paired computers are available.".into());
    };
    link.send_connected(peer_protocol::PacketKind::Chat, serde_json::json!({
        "conversation": "",
        "title": "",
        "id": uuid::Uuid::new_v4().to_string(),
        "sender": "system",
        "kind": "resources_request",
        "to": [],
        "text": "",
    }))
}

/// Broadcasts this computer's host resources to linked peers.
#[tauri::command]
fn broadcast_host_resources() -> Result<(), String> {
    let data_dir = crate::data_dir();
    peer_sync::share_resources(data_dir.as_deref())
}

/// Runs block `index` of AI message `event_id` (the human clicked Run on its command box), then
/// sends the output to that AI as the human's message. The command text is read from the stored
/// message, never taken from the screen, and each block runs at most once.
#[tauri::command]
async fn run_command(window: tauri::Webview, state: State<'_, AppState>, id: String, event_id: String, index: usize) -> Result<Event, String> {
    let harm = command_guard::warning(&state.engine, &id, &event_id, index, &command_workspace(&state.engine, &id)?);
    let pages: Vec<String> = harm.into_iter().chain(isolation::warning(&state.engine, &id, &event_id, index)).collect();
    if !pages.is_empty() && !confirm_pages(&window, "Look at this command first", "Run it anyway", pages).await {
        return Err("You cancelled it. The command did not run.".into());
    }
    state.engine.let_go(&id);
    run_block(state.engine.clone(), &id, &event_id, index, None).await
}

/// Opens the native window picker for one stored request from this computer's AI.
#[tauri::command]
async fn run_computer_control(window: tauri::Webview, state: State<'_, AppState>, id: String, event_id: String, index: usize) -> Result<Event, String> {
    if !computer_control::AVAILABLE {
        return Err("Window control is available on Windows and macOS.".into());
    }
    if window.label() != "main" {
        return Err("Review window requests in the main Consilium window.".into());
    }
    if peer_sync::is_mirror(&id) {
        return Err("Review window requests in a conversation owned by this computer.".into());
    }
    let engine = state.engine.clone();
    let events = engine.store.load(&id)?;
    let (event, action) = computer_control::take(&events, &event_id, index)?;
    engine.let_go(&id);
    computer_control::mark_started(&engine.data.join("computer-control-started"), &id, &event_id, index)?;
    let reference = computer_control::reference(&event_id, index);
    let result = computer_control::perform(window.window(), action, prompt::label(&event.sender)).await
        .unwrap_or_else(|error| format!("The request could not be completed. {error}"));
    // Accessibility labels are app-controlled. A label containing an @mention must not widen
    // routing beyond the requesting agent. The JSON representation still decodes to the label.
    let result = result.replace('@', r"\u0040");
    engine.send_with(&id, &format!("{}\n{result}\n{reference}", held::WINDOW_RESULT), vec![], vec![event.sender], 1)
}

/// Shows each page in the system's own dialog. True only when the person confirmed every one.
async fn confirm_pages(window: &tauri::Webview, title: &str, run_label: &str, pages: Vec<String>) -> bool {
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind, MessageDialogResult};

    let total = pages.len();
    for (page, review) in pages.into_iter().enumerate() {
        let action = if page + 1 == total { run_label } else { "Next page" };
        let (decision, confirmed) = tokio::sync::oneshot::channel();
        window.app_handle().dialog()
            .message(review)
            .title(title)
            .kind(MessageDialogKind::Warning)
            .buttons(MessageDialogButtons::OkCancelCustom(action.to_owned(), "Cancel".into()))
            .parent(&window.window())
            .show_with_result(move |result| { let _ = decision.send(result); });
        if !matches!(confirmed.await, Ok(MessageDialogResult::Custom(button)) if button == action) {
            return false;
        }
    }
    total > 0
}

/// Runs a box a linked computer's AI wrote on this computer, for the person sitting here. The
/// stored command is reviewed in the native dialog every time; the window sends only its
/// position, and auto-run never comes this way. It also works in a linked computer's chat,
/// because the command, the review and the result all belong to this computer.
#[tauri::command]
async fn run_linked_command(
    window: tauri::Webview,
    state: State<'_, AppState>,
    id: String,
    event_id: String,
    index: usize,
) -> Result<Option<Event>, String> {
    if window.label() != "main" {
        return Err("Review linked commands in the main Consilium window.".into());
    }
    let engine = state.engine.clone();
    let events = engine.store.load(&id)?;
    let (source, block, guard) = runcmd::take_linked_command(&events, &event_id, index, peer_sync::author_os)?;
    if runcmd::was_started(&engine.data.join("run-started"), &id, &event_id, index) {
        return Err("this command already started and cannot be run again".into());
    }
    let cwd = command_workspace(&engine, &id)?
        .canonicalize()
        .map_err(|err| format!("couldn't resolve the command folder: {err}"))?;
    let mut pages = runcmd::edited_command_review(&block, &cwd)?;
    if let Some(first) = pages.first_mut() {
        *first = format!(
            "Written by {}.\n\n{first}",
            runcmd::linked_author(&source)
        );
    }
    if !confirm_pages(&window, "Run a linked AI's command on this computer?", "Run here", pages).await {
        return Ok(None);
    }
    runcmd::recheck_linked_command(&engine.store.load(&id)?, &source, index)?;
    if command_workspace(&engine, &id)?.canonicalize().ok().as_ref() != Some(&cwd) {
        return Err("the command folder changed; review the command again before running it".into());
    }
    engine.let_go(&id);
    run_claimed_block(&engine, &id, index, (source, block, guard), &cwd, false, None).await.map(Some)
}

/// A manual edit keeps the original command identity. Only the native confirmation can
/// authorize replacing its stored script, and auto-run never invokes this path.
#[tauri::command]
async fn run_edited_command(
    window: tauri::Webview,
    state: State<'_, AppState>,
    id: String,
    event_id: String,
    index: usize,
    edited_code: String,
) -> Result<Option<Event>, String> {
    if window.label() != "main" {
        return Err("Review edited commands in the main Consilium window.".into());
    }
    if peer_sync::is_mirror(&id) {
        return Err("Review edited commands in a conversation owned by this computer.".into());
    }
    let engine = state.engine.clone();
    let events = engine.store.load(&id)?;
    let (source, block, guard) = runcmd::take_edited_command(&events, &event_id, index, edited_code)?;
    if runcmd::was_started(&engine.data.join("run-started"), &id, &event_id, index) {
        return Err("this command already started and cannot be run again".into());
    }
    let cwd = command_workspace(&engine, &id)?
        .canonicalize()
        .map_err(|err| format!("couldn't resolve the command folder: {err}"))?;
    let pages = runcmd::edited_command_review(&block, &cwd)?;
    if !confirm_pages(&window, "Review edited command", "Run edited command", pages).await {
        return Ok(None);
    }
    if peer_sync::is_mirror(&id) {
        return Err("The conversation moved to another computer. Review the edit there.".into());
    }
    runcmd::recheck_edited_command(&engine.store.load(&id)?, &source, index)?;
    if command_workspace(&engine, &id)?.canonicalize().ok().as_ref() != Some(&cwd) {
        return Err("the command folder changed; review the edit again before running it".into());
    }
    engine.let_go(&id);
    run_claimed_block(&engine, &id, index, (source, block, guard), &cwd, true, None).await.map(Some)
}

/// Where Aurelia's scene bus is and the token to greet it with, when Aurelia is running on
/// this computer (aurelia_scene.rs). The window connects to it to hand over `scene` fences.
#[tauri::command]
fn aurelia_scene_bus() -> Option<aurelia_scene::SceneBus> {
    aurelia_scene::read_bus()
}

/// Which command boxes are running on this computer now (`{event_id}#{index}`), whether a Run
/// click or auto-run started them.
#[tauri::command]
fn running_commands(conversation: String) -> Vec<String> {
    runcmd::running_keys_for(&conversation)
}

/// "Always run" (Settings): once the human turned it on, command boxes in a reply from a
/// Whether an incoming event is a fresh local AI message whose command boxes may auto-run here.
/// Relayed events never qualify. A mirror also needs its own local project grant.
fn should_auto_run_event(e: &Event, now_ms: u64) -> bool {
    e.kind == "message"
        && e.sender != "human"
        && e.sender != "consilium"
        && e.via.is_none()
        && e.source_event.is_none()
        && e.text.contains("```")
        && now_ms.saturating_sub(e.ts) <= 120_000
}

/// Installs and elevation wait for human review. Local AIs and Night Shift have additional limits.
fn chat_auto_run_box_policy(strict: bool, off: bool, invalid_batch: bool, block: &runcmd::Block) -> bool {
    if strict {
        return !off && !invalid_batch && runcmd::local_auto_runnable(block);
    }
    !runcmd::needs_exact_approval(&block.code)
}

fn invalid_local_batch(blocks: &[runcmd::Block]) -> bool {
    blocks.iter().filter(|block| runcmd::closed_shell_box(block)).take(2).count() > 1
}

fn local_auto_run_allowed(engine: &Engine, event: &Event, blocks: &[runcmd::Block], block: &runcmd::Block) -> bool {
    let local = agents::is_local_id(&event.sender);
    let off = local && (!engine.config.is_member(&event.sender)
        || crate::switched::is_off(engine.store.dir(), &event.conversation, &event.sender));
    chat_auto_run_box_policy(local || night_shift::is_job(&engine.data, &event.conversation), off, local && invalid_local_batch(blocks), block)
}

enum AutomaticRun {
    Chat,
    LinkedChat(auto_run::ProjectGrant),
    Global,
}

fn chat_command_mode(engine: &Engine, conversation: &str, mirror: bool) -> Option<AutomaticRun> {
    if !mirror {
        return Some(AutomaticRun::Chat);
    }
    let project = engine.store.saved_workspace(conversation).ok().flatten()?;
    auto_run::active_project(&engine.store, conversation, Path::new(&project)).map(AutomaticRun::LinkedChat)
}

/// Run the eligible command boxes, each reporting back as a manual Run would.
fn auto_run_commands(engine: Arc<Engine>, e: &Event) {
    if !should_auto_run_event(e, store::now_ms()) || engine.held(&e.conversation) {
        return;
    }
    let mirror = peer_sync::is_mirror(&e.conversation);
    let Some(chat_mode) = chat_command_mode(&engine, &e.conversation, mirror) else { return };
    // A review turn is a decision about one pre-existing item, never a fresh command grant.
    if e.trigger.is_some() && !agents::is_local_id(&e.sender)
        && engine.store.load(&e.conversation).map_or(true, |events| cloud_review::is_review_reply(&events, e)) {
        return;
    }
    let local = agents::is_local_id(&e.sender);
    if local && (!engine.config.is_member(&e.sender) || crate::switched::is_off(engine.store.dir(), &e.conversation, &e.sender)) {
        return;
    }
    let blocks = runcmd::fenced_blocks(&e.text);
    // Preexisting local replies can contain a batch from before the one-box rule was enforced.
    if local && invalid_local_batch(&blocks) { return; }
    // Chat Auto-run retains its cloud behavior; local models wait for approval on risky and
    // publishing boxes just as they do on software installs and administrator commands.
    if auto_run::is_on(engine.store.dir(), &e.conversation) && engine.config.is_member(&e.sender) {
        // Nobody is watching a night shift: there, every AI is held to what a local model is.
        let night = night_shift::is_job(&engine.data, &e.conversation);
        let mut all = Vec::new();
        let mut held = 0;
        for (index, block) in blocks.iter().enumerate().filter(|(_, block)| runcmd::check(block).is_ok()) {
            if chat_auto_run_box_policy(local || night, false, false, block)
                && (!mirror || runcmd::auto_runnable(block))
            {
                all.push(index);
            } else {
                held += 1;
            }
        }
        if held > 0 {
            let _ = engine.note(&e.conversation, &format!("Auto-run held {held} command box(es) from {} for review.", prompt::label(&e.sender)));
        }
        if !local && !night && !mirror {
            mcp::run_unasked(engine.clone(), e);
        }
        run_in_turn(engine, e, all, chat_mode);
        return;
    }
    let config = engine.config.get();
    if mirror || !config.auto_run_commands || engine.config.access(&e.sender) != Access::Unrestricted {
        return;
    }
    let runnable: Vec<usize> = blocks.iter().enumerate().filter(|(_, b)| if local { runcmd::local_auto_runnable(b) } else { runcmd::auto_runnable(b) }).map(|(i, _)| i).collect();
    // A box that could do lasting damage waits for a click even with Always run on, so a Deny can
    // never come too late; a note says which one and why.
    for (i, b) in blocks.iter().enumerate() {
        if let Some(why) = runcmd::risky(&b.code).filter(|_| b.closed && runcmd::check(b).is_ok()) {
            let _ = engine.note(
                &e.conversation,
                &format!(
                    "Always run held back command box {} from {}: {why}. It runs only if you click Run.",
                    i + 1,
                    prompt::label(&e.sender)
                ),
            );
        }
    }
    run_in_turn(engine, e, runnable, AutomaticRun::Global);
}

/// Runs the chosen command boxes of `e` one after another, each reporting back as Run does.
fn run_in_turn(engine: Arc<Engine>, e: &Event, runnable: Vec<usize>, automatic: AutomaticRun) {
    if runnable.is_empty() {
        return;
    }
    let (conversation, event_id) = (e.conversation.clone(), e.id.clone());
    tauri::async_runtime::spawn(async move {
        for index in runnable {
            if let Err(err) = run_block(engine.clone(), &conversation, &event_id, index, Some(&automatic)).await {
                eprintln!("consilium: always-run skipped {event_id}#{index}: {err}");
            }
        }
    });
}

/// Catches up both waiting local command boxes and pending ordinary `REQUEST:` approvals
/// when Auto-run is enabled or when Consilium starts with Auto-run already on.
fn catch_up_chat_auto_run(engine: Arc<Engine>, conversation: String) {
    catch_up_auto_run(engine.clone(), conversation.clone());
    engine.schedule_auto_continue(&conversation);
}

/// Runs recent eligible boxes from this computer when Auto-run is enabled or Consilium starts.
/// A mirror can recover only boxes posted during its current local project grant. A note
/// lists the boxes before they start, so the human can deny any of them.
fn catch_up_auto_run(engine: Arc<Engine>, conversation: String) {
    if engine.held(&conversation) {
        return;
    }
    let mirror = peer_sync::is_mirror(&conversation);
    let Some(mode) = chat_command_mode(&engine, &conversation, mirror) else { return };
    reconcile_unknown_outcomes(&engine, &conversation);
    let started = engine.data.join("run-started");
    let Ok(events) = engine.store.load(&conversation) else {
        return;
    };
    let Ok(stopped) = engine.store.approval_stop_through(&conversation) else { return };
    let picks: Vec<(String, usize)> = crate::autocontinue::waiting_boxes_where(
        &events,
        0,
        crate::store::now_ms(),
        crate::autocontinue::CATCH_UP_MS,
        |event, blocks, block| {
            let within_grant = match &mode {
                AutomaticRun::LinkedChat(grant) => grant.covers_pending_box(event.ts) && runcmd::auto_runnable(block),
                _ => true,
            };
            within_grant
                && event.source_event.is_none()
                && stopped.is_none_or(|seq| event.seq > seq)
                && engine.config.is_member(&event.sender)
                && local_auto_run_allowed(&engine, event, blocks, block)
                && (event.trigger.is_none() || !cloud_review::is_review_reply(&events, event))
        },
    )
    .into_iter()
    // A receipt means it started before: it never runs again, even if its note wasn't saved.
    .filter(|(id, i)| !runcmd::was_started(&started, &conversation, id, *i))
    .collect();
    if picks.is_empty() {
        return;
    }
    let list = picks.iter().map(|(id, i)| format!("ref {}#{i}", &id[..id.len().min(8)])).collect::<Vec<_>>().join(", ");
    let _ = engine.note(
        &conversation,
        &format!(
            "Auto-run will run {} command box(es) that were waiting, in {} s: {list}. Click Deny on any you don't want run.",
            picks.len(),
            crate::autocontinue::DELAY_SECS
        ),
    );
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(crate::autocontinue::DELAY_SECS)).await;
        for (event_id, index) in picks {
            if !crate::auto_run::is_on(engine.store.dir(), &conversation) {
                return;
            }
            if let Err(err) = run_block(engine.clone(), &conversation, &event_id, index, Some(&mode)).await {
                eprintln!("consilium: auto-run catch-up skipped {event_id}#{index}: {err}");
            }
        }
    });
}

mod command_outcomes;

fn load_reconciled_conversation(engine: &Engine, conversation: &str) -> Result<Vec<Event>, String> {
    // Cloud-reviewed source-local commands can run in a mirror. Reconciliation only examines
    // this computer's own events and its durable start receipts, never relayed command boxes.
    command_outcomes::load_reconciled(
        &engine.store,
        &engine.data.join("run-started"),
        conversation,
        |id, index| runcmd::is_running(conversation, id, index),
        |text| engine.note(conversation, text).map(|_| ()),
    )
}

fn reconcile_unknown_outcomes(engine: &Engine, conversation: &str) {
    if let Err(err) = load_reconciled_conversation(engine, conversation) {
        eprintln!("consilium: couldn't reconcile {conversation}: {err}");
    }
}

fn check_automatic_box(engine: &Engine, id: &str, event: &Event, block: &runcmd::Block, mode: &AutomaticRun, mirror: bool) -> Result<(), String> {
    if event.via.is_some() || event.source_event.is_some() {
        return Err("This command box came from another computer. Review it on its originating computer.".into());
    }
    if engine.held(id) {
        return Err("the person stopped the AIs in this chat; the box waits for a click".into());
    }
    let enabled = match (mode, mirror) {
        (AutomaticRun::LinkedChat(grant), true) => {
            grant.is_current(&engine.store, id) && runcmd::auto_runnable(block)
                && engine.store.approval_stop_through(id).is_ok_and(|cutoff| cutoff.is_none_or(|seq| event.seq > seq))
        }
        (AutomaticRun::Chat, false) => auto_run::is_on(engine.store.dir(), id),
        (AutomaticRun::Global, false) => {
            let config = engine.config.get();
            config.auto_run_commands
                && config.access.get(&event.sender).copied().unwrap_or(config.default_access) == Access::Unrestricted
                && runcmd::auto_runnable(block)
        }
        _ => false,
    };
    if !enabled || !engine.config.is_member(&event.sender)
        || !local_auto_run_allowed(engine, event, &runcmd::fenced_blocks(&event.text), block)
    {
        return Err("current Auto-run settings require review of this command box".into());
    }
    Ok(())
}

async fn run_block(engine: Arc<Engine>, id: &str, event_id: &str, index: usize, automatic: Option<&AutomaticRun>) -> Result<Event, String> {
    let events = engine.store.load(id)?;
    let claim = runcmd::take(&events, event_id, index)?;
    if let Some(mode) = automatic {
        check_automatic_box(&engine, id, &claim.0, &claim.1, mode, peer_sync::is_mirror(id))?;
    }
    let cwd = match automatic {
        Some(AutomaticRun::LinkedChat(grant)) => grant.folder.clone(),
        _ => command_workspace(&engine, id)?,
    };
    if automatic.is_some() {
        command_guard::hold(&engine, id, index, &claim.0, &claim.1, &cwd)?;
    }
    run_claimed_block(&engine, id, index, claim, &cwd, false, automatic).await
}

/// The second value distinguishes Consilium's temporary workspace from an
/// explicitly selected project. Never replace an unavailable project with another cwd.
fn working_folder(store: &store::Store, id: &str, default: Option<String>) -> Result<(std::path::PathBuf, bool), String> {
    if let Some(selected) = store.saved_workspace(id)?.or(default) {
        let folder = std::path::PathBuf::from(selected);
        return if folder.is_dir() { Ok((folder, false)) } else { Err("The selected project folder is unavailable.".into()) };
    }
    chat_workspace::ensure(store.dir(), id).map(|folder| (folder, true))
}

fn command_workspace(engine: &Engine, id: &str) -> Result<std::path::PathBuf, String> {
    working_folder(&engine.store, id, engine.config.get().default_workspace).map(|(folder, _)| folder)
}

/// Only the conversation ID comes from the window. No caller-supplied paths
/// are eligible for automatic workspace creation or cleanup.
#[tauri::command]
async fn chat_work_folder(state: State<'_, AppState>, id: String) -> Result<Option<String>, String> {
    let engine = state.engine.clone();
    ui_request::blocking(move || {
        let (folder, temporary) = working_folder(&engine.store, &id, engine.config.get().default_workspace)?;
        Ok(temporary.then(|| folder.display().to_string()))
    }).await
}

async fn run_claimed_block(
    engine: &Arc<Engine>,
    id: &str,
    index: usize,
    (event, block, guard): (Event, runcmd::Block, runcmd::RunGuard),
    cwd: &std::path::Path,
    edited: bool,
    automatic: Option<&AutomaticRun>,
) -> Result<Event, String> {
    let scratch = engine.data.join("run");
    runcmd::check(&block)?;
    let cage = isolation::prepare(engine, id, &block, cwd).await?;
    let seen = council_changes::before(engine, cwd).await;
    if let Some(mode) = automatic {
        check_automatic_box(engine, id, &event, &block, mode, peer_sync::is_mirror(id))?;
        if command_workspace(engine, id)? != cwd {
            return Err("the project folder changed while preparing the command box".into());
        }
    }
    let code = block.code.clone();
    // Durable receipt before anything starts: a crash mid-run can't lead to a second run.
    runcmd::mark_started(&engine.data.join("run-started"), id, &event.id, index)?;
    let repair = repair_feedback::receipt::prepare(engine, cwd, &event, index, &block, edited);
    command_outcomes::run_and_record(
        guard,
        || async {
            let outcome = live_runs::command_box(&engine.data, id, &event.sender, cage.run(engine, id, &event.sender, cwd, |cwd| async move {
                if edited {
                    runcmd::run_edited_command(&block, &cwd, &scratch).await
                } else {
                    runcmd::run(&block, &cwd, &scratch).await
                }
            })).await;
            council_changes::after(engine, id, &event.id, index, &event.sender, &code, seen).await;
            outcome
        },
        |outcome| {
            if let Some(repair) = repair { repair.finish(cwd, &outcome); }
            let text = if event.via.is_some() {
                runcmd::linked_report(&event, index, outcome, &link::computer_name())
            } else {
                runcmd::report(&prompt::label(&event.sender), &event.id, index, &outcome, edited)
            };
            // A linked computer can have an AI this one doesn't; then everyone here may answer.
            let known = event.via.is_none() || engine.config.is_member(&event.sender);
            let targets = if known { vec![event.sender.clone()] } else { vec![] };
            engine.send_command_result(id, &text, targets, &event.id)
        },
        || reconcile_unknown_outcomes(engine, id),
    )
    .await
}

/// Clones a public GitHub repo into a private folder (running none of its code) and inspects it.
#[tauri::command]
async fn ingest_repo(url: String) -> Result<repo::RepoReport, String> {
    tauri::async_runtime::spawn_blocking(move || repo::ingest(&url))
        .await
        .map_err(|e| e.to_string())?
}

/// Versions of the projects being worked on in this folder: this PC's against GitHub's.
#[tauri::command]
async fn project_versions(workspace: Option<String>) -> Vec<projects::ProjectVersion> {
    let Some(folder) = workspace.filter(|w| !w.is_empty()) else { return Vec::new() };
    tauri::async_runtime::spawn_blocking(move || projects::active(std::path::Path::new(&folder)))
        .await
        .unwrap_or_default()
}

/// One level of folders in the workspace for the update button's project chooser.
#[tauri::command]
async fn project_tree(workspace: Option<String>, path: Option<String>) -> Result<Vec<project_tree::ProjectEntry>, String> {
    let Some(folder) = workspace.filter(|w| !w.is_empty()) else { return Ok(Vec::new()) };
    tauri::async_runtime::spawn_blocking(move || project_tree::list(std::path::Path::new(&folder), path.as_deref()))
        .await
        .map_err(|e| e.to_string())?
}

/// Reads one bounded project file for the conversation's read-only in-window workspace. The
/// native side resolves the effective project folder and confines the requested path beneath it;
/// the browser never supplies an authority root of its own.
#[tauri::command]
async fn project_workspace_preview(
    state: State<'_, AppState>,
    id: String,
    path: String,
    expected_workspace: Option<String>,
) -> Result<project_workspace::Preview, String> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if path.starts_with(project_workspace::LINKED_PREFIX) {
            return project_workspace::preview_linked(&engine.data, &engine.store, &id, &path);
        }
        project_workspace::preview_scoped(
            &engine.data, &id, expected_workspace.as_deref().map(std::path::Path::new), &path,
            || command_workspace(&engine, &id),
        )
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Saves a copy of an open workspace file where the human chose in the system dialog.
#[tauri::command]
async fn project_workspace_export(
    state: State<'_, AppState>,
    id: String,
    path: String,
    expected_workspace: Option<String>,
    destination: String,
) -> Result<(), String> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let destination = std::path::Path::new(&destination);
        if path.starts_with(project_workspace::LINKED_PREFIX) {
            return project_workspace::export_linked(&engine.data, &engine.store, &id, &path, destination);
        }
        project_workspace::export_scoped(
            &engine.data, &id, expected_workspace.as_deref().map(std::path::Path::new), &path, destination,
            || command_workspace(&engine, &id),
        )
    })
    .await
    .map_err(|error| error.to_string())?
}

/// A renderer may receive file bytes only after native navigation isolation attaches to its frame.
#[tauri::command]
fn project_workspace_module_guard(name: String) -> serde_json::Value {
    serde_json::json!({ "supported": project_workspace::windows_navigation::module_supported(), "ready": project_workspace::windows_navigation::module_ready(&name) })
}

#[tauri::command]
fn project_workspace_module_source(name: String, document: String) -> Result<String, String> {
    project_workspace::windows_navigation::stage_module(&name, document).map(|route| format!("http://consilium-workspace.localhost{route}"))
}

#[tauri::command]
fn project_workspace_release_module(name: String) {
    project_workspace::windows_navigation::release_module(&name);
}

/// Sends the open file and only its bounded project-local references to linked computers. The
/// receiver stores a read-only attachment-style copy instead of writing into its project folder.
#[tauri::command]
async fn project_workspace_share(
    state: State<'_, AppState>,
    id: String,
    path: String,
    expected_workspace: String,
) -> Result<usize, String> {
    if path.starts_with(project_workspace::LINKED_PREFIX) {
        return Ok(0);
    }
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _lock = project_workspace::lock_edits(&engine.data)?;
        let root = project_workspace::saved_effective_workspace(&engine.store, &engine.config, &id)?;
        let expected = std::fs::canonicalize(&expected_workspace).map_err(|error| error.to_string())?;
        let current = std::fs::canonicalize(&root).map_err(|error| error.to_string())?;
        if expected != current {
            return Err("The conversation's project folder changed. Open the file again before sharing.".into());
        }
        peer_sync::share_workspace(&id, &current, &path)
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Turns a verified linked bundle into a working copy in this conversation's project.
#[tauri::command]
async fn project_workspace_copy_linked(
    state: State<'_, AppState>,
    id: String,
    path: String,
    expected_workspace: String,
) -> Result<String, String> {
    let engine = state.engine.clone();
    ui_request::blocking(move || {
        project_workspace::copy_linked_to_project(
            &engine.data, &id, &path, std::path::Path::new(&expected_workspace),
            || project_workspace::saved_effective_workspace(&engine.store, &engine.config, &id),
        )
    }).await
}

/// Adds the site's home address to the linked chat using the normal durable transcript.
#[tauri::command]
fn project_workspace_share_site(
    webview: tauri::Webview,
    state: State<'_, AppState>,
    id: String,
    address: String,
) -> Result<(), String> {
    web_panes::from_main(&webview)?;
    let text = web_panes::site_share_message(&address)?;
    state.engine.send_with(&id, &text, vec![], vec![], 1).map(|_| ())
}

/// Saves an editable workspace file after a revision check under the Consilium edit lease.
#[tauri::command]
async fn project_workspace_save(
    state: State<'_, AppState>,
    id: String,
    path: String,
    content: String,
    base_revision: String,
    expected_root: String,
) -> Result<project_workspace::SaveResult, String> {
    if path.trim().starts_with(project_workspace::LINKED_PREFIX) {
        return Err("Linked workspace mirrors are read-only.".into());
    }
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || {
        project_workspace::save(
            &engine.data,
            &id,
            std::path::Path::new(&expected_root),
            &path,
            &content,
            &base_revision,
            || command_workspace(&engine, &id),
        )
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Publish one bounded, immutable in-memory HTML draft behind an existing project preview token.
#[tauri::command]
async fn project_workspace_stage_html_draft(
    state: State<'_, AppState>,
    id: String,
    path: String,
    content: String,
    expected_root: String,
    preview_token: String,
) -> Result<String, String> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || {
        project_workspace::stage_html_draft(
            &engine.data, &id, std::path::Path::new(&expected_root), &preview_token, &path, content,
            || command_workspace(&engine, &id),
        )
    }).await.map_err(|error| error.to_string())?
}

#[tauri::command]
fn project_workspace_release_html_draft(preview_token: String, draft_id: String) {
    project_workspace::release_html_draft(&preview_token, &draft_id);
}

/// GitHub checks for the projects the update menu's chooser is showing, for their status dots.
#[tauri::command]
async fn ci_status_of(workspace: Option<String>, paths: Vec<String>) -> Vec<ci::CiStatus> {
    let Some(folder) = workspace.filter(|w| !w.is_empty()) else { return Vec::new() };
    tauri::async_runtime::spawn_blocking(move || ci::for_paths(std::path::Path::new(&folder), &paths))
        .await
        .unwrap_or_default()
}

/// Every GitHub project under `root`, for the update button's "Update All".
#[tauri::command]
async fn github_projects(root: String) -> Result<Vec<project_tree::GithubProject>, String> {
    tauri::async_runtime::spawn_blocking(move || project_tree::github_projects(std::path::Path::new(&root)))
        .await
        .map_err(|e| e.to_string())?
}

/// All repositories owned by the signed-in GitHub user, with any matching local workspaces.
#[tauri::command]
async fn github_account_projects(
    state: State<'_, AppState>,
    workspace: Option<std::path::PathBuf>,
) -> Result<Vec<project_tree::GithubAccountProject>, String> {
    project_tree::github_account_projects(&state.engine.data, workspace).await
}

#[tauri::command]
async fn github_project_ci(
    state: State<'_, AppState>,
    github: String,
    branch: String,
) -> Result<ci::CiStatus, String> {
    ci::github_project_status(&state.engine.data, &github, &branch).await
}

/// GitHub checks for the active projects in this folder: passing, failing or still running.
#[tauri::command]
async fn ci_status(workspace: Option<String>) -> Vec<ci::CiStatus> {
    let Some(folder) = workspace.filter(|w| !w.is_empty()) else { return Vec::new() };
    tauri::async_runtime::spawn_blocking(move || ci::for_workspace(std::path::Path::new(&folder)))
        .await
        .unwrap_or_default()
}

/// Checks each third-party messaging connection (Signal for now) and reports whether it answers.
#[tauri::command]
async fn messaging_status() -> Vec<bridge::ConnectorStatus> {
    tauri::async_runtime::spawn_blocking(|| {
        let cfg = bridge::BridgeConfig::load(&bridge::config_path(None));
        vec![match cfg {
            Ok(c) => signal_setup::connector_status(&c, std::time::Duration::from_secs(2)),
            Err(_) => bridge::ConnectorStatus {
                id: "signal",
                name: "Signal",
                state: "down",
                detail: "messaging.json can't be read; fix or remove it".into(),
            },
        }]
    })
    .await
    .unwrap_or_default()
}

/// Cheap peer readiness snapshot; never probes a local Signal daemon.
#[tauri::command]
async fn signal_relay_status() -> Result<link::SignalRelayStatus, String> {
    Ok(the_link()?.signal_relay_status())
}

/// Messaging settings for the setup panel, with the phone number masked.
#[tauri::command]
fn messaging_config() -> Result<bridge::SetupView, String> {
    let path = bridge::config_path(None);
    Ok(bridge::view(&bridge::BridgeConfig::load(&path)?, &path))
}

/// Validates and saves messaging settings (file mode 0600, never in git).
#[tauri::command]
fn messaging_save(change: bridge::SetupChange) -> Result<bridge::SetupView, String> {
    let path = bridge::config_path(None);
    let current: bridge::BridgeConfig = saved::read_to_change(&path)?;
    let next = bridge::apply_change(&current, change)?;
    next.save(&path)?;
    Ok(bridge::view(&next, &path))
}

/// Opens a terminal for one fixed messaging setup step: "install", "link" or "start".
#[tauri::command]
fn messaging_setup(action: String) -> Result<String, String> {
    let cfg = bridge::BridgeConfig::load(&bridge::config_path(None))?;
    if action == "install" {
        if let Some(note) = bridge::start_install()? {
            return Ok(note.to_string());
        }
    }
    let (title, command) = bridge::setup_command(&action, &cfg)?;
    setup::open_in_terminal(&setup::Step { title, command })?;
    Ok(title.to_string())
}

/// Starts Signal setup: QR code, background daemon, then a round trip in the Consilium group.
#[tauri::command]
fn signal_setup_begin() -> Result<signal_setup::SetupState, String> {
    signal_setup::begin(bridge::config_path(None))
}

/// Where the in-app Signal setup has got to.
#[tauri::command]
fn signal_setup_state() -> signal_setup::SetupState {
    signal_setup::state()
}

/// Stops a Signal link in progress.
#[tauri::command]
fn signal_setup_cancel() {
    signal_setup::cancel()
}

/// Samples host PC CPU and memory pressure (0-100%, green to red).
/// Reading every process takes tens of milliseconds on a busy computer, and the window asks
/// every few seconds: it is done off the thread that draws the window.
#[tauri::command]
async fn system_pressure() -> Result<pressure::SystemPressure, String> {
    tokio::task::spawn_blocking(pressure::sample).await.map_err(|error| error.to_string())
}

/// Reads the cached local System Status process sample without refreshing OS processes.
#[tauri::command]
async fn process_inventory(window: tauri::Webview) -> Result<pressure::ProcessInventory, String> {
    if window.label() != "main" {
        return Err("Open the process inventory in the main Consilium window.".into());
    }
    tokio::task::spawn_blocking(pressure::process_inventory).await.map_err(|error| error.to_string())?
}

/// Requests a live process inventory snapshot from one authenticated, connected peer computer.
#[tauri::command]
async fn remote_process_inventory(
    window: tauri::Webview,
    node_id: String,
) -> Result<pressure::ProcessInventory, String> {
    if window.label() != "main" {
        return Err("Open the process inventory in the main Consilium window.".into());
    }
    peer_processes::fetch(&node_id).await
}

/// Opens native human review for an exact local or paired-host process instance.
#[tauri::command]
async fn request_process_stop(
    window: tauri::Webview,
    node_id: Option<String>,
    target: process_control_native::ProcessTarget,
) -> Result<process_actions::ActionResult, String> {
    if window.label() != "main" {
        return Err("Review process actions in the main Consilium window.".into());
    }
    process_actions::request_stop(window.window(), node_id, target).await
}

/// Reviews an executable policy change on its owning computer through native human consent.
#[tauri::command]
async fn request_process_policy(
    window: tauri::Webview,
    node_id: Option<String>,
    action: process_policy::PolicyAction,
    subject: process_actions::PolicySubject,
) -> Result<process_actions::ActionResult, String> {
    if window.label() != "main" {
        return Err("Review process actions in the main Consilium window.".into());
    }
    process_actions::request_policy(window.window(), node_id, action, subject).await
}

/// Samples Wi-Fi link quality (0-100%, red to green) for the bar under PC pressure.
#[tauri::command]
async fn wifi_status() -> Result<wifi::WifiStatus, String> {
    tokio::task::spawn_blocking(wifi::sample).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn ethernet_recovery_status() -> Result<ethernet_helper::Status, String> {
    tokio::task::spawn_blocking(ethernet_helper::status).await.map_err(|e| e.to_string())
}

/// Opens Windows' visible UAC prompt only after the person presses the Ethernet permission button.
#[tauri::command]
async fn ethernet_recovery_install(window: tauri::Webview, adapter_id: String) -> Result<ethernet_helper::Status, String> {
    if window.label() != "main" {
        return Err("Open Ethernet recovery permission in the main Consilium window.".into());
    }
    tokio::task::spawn_blocking(move || ethernet_helper::install(&adapter_id)).await.map_err(|e| e.to_string())?
}

/// Removes the fixed helper task and protected helper copy through the same visible UAC path.
#[tauri::command]
async fn ethernet_recovery_remove(window: tauri::Webview) -> Result<ethernet_helper::Status, String> {
    if window.label() != "main" {
        return Err("Remove Ethernet recovery permission in the main Consilium window.".into());
    }
    tokio::task::spawn_blocking(ethernet_helper::remove).await.map_err(|e| e.to_string())?
}

/// Fetches the Bing wallpaper from `index` days ago (0 or omitted = today) and caches it locally,
/// returning a base64 data URL. Offline, today's request falls back to the newest cached image;
/// older days have no reliable offline match, so they report nothing instead of a wrong picture.
#[tauri::command]
async fn get_daily_wallpaper(index: Option<u8>) -> Result<Option<wallpaper::DailyWallpaper>, String> {
    let index = index.unwrap_or(0).min(wallpaper::BING_MAX_INDEX);
    let client = reqwest::Client::builder()
        .user_agent("ConsiliumDesktopApp/1.0")
        .build()
        .map_err(|e| format!("failed to create HTTP client: {e}"))?;

    let dir = wallpaper::wallpaper_dir();
    match wallpaper::fetch_and_cache_wallpaper(&client, &dir, index).await {
        Ok(wp) => Ok(Some(wp)),
        Err(e) => {
            if let Some(fallback) = (index == 0).then(|| wallpaper::get_fallback_wallpaper(&dir)).flatten() {
                Ok(Some(fallback))
            } else {
                eprintln!("wallpaper fetch error: {e}");
                Ok(None)
            }
        }
    }
}

type RestartHook = Box<dyn Fn() -> Result<(), String> + Send + Sync>;
static RESTART_HOOK: std::sync::OnceLock<RestartHook> = std::sync::OnceLock::new();

/// Restarts Consilium on this computer, saving window state and relaunching.
pub fn restart_this_computer() -> Result<(), String> {
    RESTART_HOOK.get().ok_or("Consilium is still starting")?()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
static LINK: std::sync::OnceLock<link::Link> = std::sync::OnceLock::new();

/// Whether this computer should answer a phone message (see `link::answers_signal`). True if
/// the link never started.
pub fn link_answers_signal() -> bool {
    LINK.get().is_none_or(|l| l.answers_signal())
}

pub(crate) fn link_handle() -> Option<&'static link::Link> {
    LINK.get()
}

fn the_link() -> Result<&'static link::Link, String> {
    LINK.get().ok_or_else(|| "the computer link couldn't start; see the log".to_string())
}

// Link commands are async so they run on the runtime that the link's tasks need.
#[tauri::command]
async fn link_status() -> Result<link::LinkStatus, String> {
    Ok(the_link()?.status())
}

#[tauri::command]
async fn link_firewall_rules(
    window: tauri::Webview,
    allow: Option<bool>,
) -> Result<link_firewall::RuleState, String> {
    if window.label() != "main" {
        return Err("Open Windows Firewall permission in the main Consilium window.".into());
    }
    tokio::task::spawn_blocking(move || link_firewall::configure(allow))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn link_backup_wifi(
    window: tauri::Webview,
) -> Result<Option<wifi::BackupWifiProfile>, String> {
    if window.label() != "main" {
        return Err("Open the backup Wi-Fi settings in the main Consilium window.".into());
    }
    Ok(the_link()?.backup_wifi())
}

#[tauri::command]
async fn link_backup_wifi_profiles(
    window: tauri::Webview,
) -> Result<Vec<wifi::BackupWifiOption>, String> {
    if window.label() != "main" {
        return Err("Open the backup Wi-Fi settings in the main Consilium window.".into());
    }
    tokio::task::spawn_blocking(wifi::backup_wifi_profiles).await.map_err(|error| error.to_string())?
}

#[tauri::command]
async fn link_set_backup_wifi(
    window: tauri::Webview,
    profile: Option<wifi::BackupWifiProfile>,
) -> Result<(), String> {
    if window.label() != "main" || !cfg!(windows) {
        return Err("Set the backup Wi-Fi profile in the main Consilium window on Windows.".into());
    }
    if let Some(candidate) = &profile {
        let options = tokio::task::spawn_blocking(wifi::backup_wifi_profiles)
            .await.map_err(|error| error.to_string())??;
        if !options.into_iter().any(|option| option.profile == *candidate) {
            return Err("This backup Wi-Fi profile is no longer saved on the selected adapter.".into());
        }
    }
    the_link()?.set_backup_wifi(profile)
}

#[tauri::command]
async fn get_conversation_sync_status() -> HashMap<String, peer_sync::ConversationSyncStatus> {
    peer_sync::conversation_sync_status()
}

#[tauri::command]
fn bluetooth_status() -> bluetooth::Status {
    bluetooth::status()
}

#[tauri::command]
fn bluetooth_set_enabled(enabled: bool) -> Result<bluetooth::Status, String> {
    bluetooth::set_enabled(enabled)
}

#[tauri::command]
async fn bluetooth_pairing_begin(node_id: String) -> Result<bluetooth::pairing::PairingStatus, String> {
    if !cfg!(windows) {
        return Err("Start Bluetooth code comparison from the saved Mac's card on Windows. Confirm the matching Bluetooth prompt on the Mac.".into());
    }
    let target = the_link()?.bluetooth_pairing_target(&node_id)?;
    bluetooth::pairing::start(bluetooth::pairing::PairingTarget {
        node_id: target.node_id, peer_name: target.name, address: target.address, valid: target.valid,
    })
}

#[tauri::command]
fn bluetooth_pairing_status(attempt_id: String) -> Result<bluetooth::pairing::PairingStatus, String> {
    bluetooth::pairing::status(&attempt_id)
}

#[tauri::command]
fn bluetooth_pairing_confirm(attempt_id: String, challenge_id: String, code: String) -> Result<bluetooth::pairing::PairingStatus, String> {
    bluetooth::pairing::confirm(&attempt_id, &challenge_id, &code)
}

#[tauri::command]
fn bluetooth_pairing_cancel(attempt_id: String) -> Result<bluetooth::pairing::PairingStatus, String> {
    bluetooth::pairing::cancel(&attempt_id)
}

#[tauri::command]
async fn link_discover_lan(include_legacy: Option<bool>) -> Result<Vec<String>, String> {
    the_link()?.discover(include_legacy.unwrap_or(true)).await
}

#[tauri::command]
async fn link_set_enabled(on: bool) -> Result<link::LinkStatus, String> {
    let l = the_link()?;
    l.set_enabled(on)?;
    Ok(l.status())
}

#[tauri::command]
async fn link_pair_host() -> Result<link::PairingCode, String> {
    the_link()?.begin_pairing()
}

#[tauri::command]
async fn link_pair_cancel() -> Result<(), String> {
    the_link()?.cancel_pairing();
    Ok(())
}

#[tauri::command]
async fn link_pair_join(address: String, code: String) -> Result<link::PeerView, String> {
    the_link()?.join(&address, &code).await
}

#[tauri::command]
async fn link_unpair(node_id: String) -> Result<link::LinkStatus, String> {
    let l = the_link()?;
    l.unpair(&node_id)?;
    Ok(l.status())
}

#[tauri::command]
async fn link_test_peer(node_id: String, source: Option<std::net::IpAddr>, endpoints: Option<Vec<String>>) -> Result<link::PeerTestReport, String> {
    let endpoints = endpoints.unwrap_or_default();
    if endpoints.is_empty() {
        the_link()?.test_peer(&node_id, source).await
    } else {
        the_link()?.test_peer_selected(&node_id, source, &endpoints).await
    }
}

#[tauri::command]
async fn link_transfer_trial(node_id: String, paths: Vec<link::TransferPath>) -> Result<link::TransferTrial, String> {
    the_link()?.transfer_trial(&node_id, paths).await
}

#[tauri::command]
fn link_probe_sources() -> Result<Vec<link::ProbeSource>, String> {
    link::probe_sources()
}

#[tauri::command]
async fn link_test_ai_handshake(node_id: String) -> Result<Vec<link::AiHandshake>, String> {
    the_link()?.test_ai_handshake(&node_id).await
}

#[tauri::command]
async fn link_test_ai_handshake_selected(node_id: String, endpoint: String, source: Option<std::net::IpAddr>) -> Result<link::AiHandshakeTestReport, String> {
    the_link()?.test_ai_handshake_selected(&node_id, Some(&endpoint), source).await
}

#[tauri::command]
async fn link_add_peer_route(node_id: String, address: String) -> Result<Vec<String>, String> {
    the_link()?.add_peer_route(&node_id, &address)
}

#[tauri::command]
async fn link_refresh_routes(node_id: String) -> Result<Vec<String>, String> {
    the_link()?.refresh_routes(&node_id)
}

/// Everything received from paired computers, oldest first, saved before it was acknowledged.
#[tauri::command]
async fn link_inbox() -> Result<Vec<peer_protocol::PeerPacket>, String> {
    Ok(the_link()?.inbox())
}

/// Sends a chat payload to every paired computer; queued until each one acknowledges it.
#[tauri::command]
async fn link_send(payload: serde_json::Value) -> Result<String, String> {
    the_link()?.send(peer_protocol::PacketKind::Chat, payload)
}

#[tauri::command]
async fn link_lan_notes() -> Result<Vec<lan_notes::Note>, String> {
    tokio::task::spawn_blocking(peer_sync::lan_notes).await.map_err(|error| error.to_string())?
}

#[tauri::command]
async fn link_send_lan_note(node_id: String, text: String) -> Result<String, String> {
    peer_sync::send_lan_note(the_link()?, &node_id, &text)
}

struct QuickSummon(bool);

#[tauri::command]
fn quick_summon_available(shortcut: State<QuickSummon>) -> bool {
    shortcut.inner().0
}

fn quick_summon_shortcut(macos: bool) -> tauri_plugin_global_shortcut::Shortcut {
    use tauri_plugin_global_shortcut::{Code, Modifiers, Shortcut};

    // macOS can report successful registration while Finder also handles Command+Option+Space.
    let modifiers = if macos {
        Modifiers::SUPER | Modifiers::ALT | Modifiers::SHIFT
    } else {
        Modifiers::CONTROL | Modifiers::ALT
    };
    Shortcut::new(Some(modifiers), Code::Space)
}

fn register_quick_summon(app: &AppHandle) -> bool {
    use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

    let shortcut = quick_summon_shortcut(cfg!(target_os = "macos"));
    let plugin = tauri_plugin_global_shortcut::Builder::new()
        .with_handler(move |app, pressed, event| {
            if pressed != &shortcut || event.state() != ShortcutState::Pressed {
                return;
            }
            quick_prompt::summon(app);
        })
        .build();
    if app.plugin(plugin).is_err() {
        return false;
    }
    app.global_shortcut().register(shortcut).is_ok()
}

#[cfg(windows)]
impl tauri::Resource for profile_instance::Instance {}

#[cfg(not(windows))]
impl tauri::Resource for profile_instance::ProfileInstance {}

fn activate_main_window(handle: &AppHandle) {
    let app = handle.clone();
    let _ = handle.run_on_main_thread(move || {
        let Some(window) = app.get_window("main") else { return };
        let _ = window.show();
        #[cfg(windows)]
        if let Ok(hwnd) = window.hwnd() {
            use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, ShowWindow, SW_RESTORE};
            // SAFETY: this is our live main HWND and the callback is on its UI thread.
            unsafe {
                if IsIconic(hwnd.0) != 0 {
                    ShowWindow(hwnd.0, SW_RESTORE);
                }
            }
        }
        let _ = window.unminimize();
        let _ = window.set_focus();
    });
}

pub fn run() {
    #[cfg(windows)]
    windows_taskbar::set_app_id(IDENTIFIER);
    // Admit one GUI per physical folder before any assets or engine code touch it. The
    // default-profile Tauri guard below also interoperates with builds predating this lock.
    #[cfg(windows)]
    let mut profile_instance = {
        let result = data_dir()
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "couldn't locate Consilium's profile"))
            .and_then(|data| profile_instance::claim(&data));
        match result {
            Ok(profile_instance::Claim::Primary(instance)) => instance,
            Ok(profile_instance::Claim::Secondary) => return,
            Err(error) => {
                eprintln!("couldn't protect Consilium's profile from a second instance: {error}");
                return;
            }
        }
    };
    // The lock and all GUI reads and writes must refer to the same physical folder even
    // if CONSILIUM_DATA included a junction that was changed after admission.
    #[cfg(windows)]
    if ADMITTED_PROFILE.set(profile_instance.profile().to_path_buf()).is_err() {
        eprintln!("Consilium's profile was already selected for this process");
        return;
    }
    #[cfg(windows)]
    if GUI_DATA
        .set(profile_instance.profile().to_path_buf())
        .is_err()
    {
        eprintln!("Consilium's GUI profile was already selected for this process");
        return;
    }
    // Unix does not have the Windows activation mutex. Hold a file lock for the complete GUI
    // lifetime so an updater can prove the old process stopped before replacing its executable.
    #[cfg(not(windows))]
    let mut profile_instance = {
        let Some(selected) = data_dir() else {
            eprintln!("Couldn't locate Consilium's profile");
            return;
        };
        match profile_instance::ProfileInstance::acquire_for_gui(&selected) {
            Ok(profile_instance::Acquisition::Acquired(instance)) => instance,
            Ok(profile_instance::Acquisition::Busy { profile }) => {
                eprintln!(
                    "Consilium's profile is already open: {}",
                    profile.display()
                );
                return;
            }
            Err(error) => {
                eprintln!("Couldn't protect Consilium's profile from a second instance: {error}");
                return;
            }
        }
    };
    #[cfg(not(windows))]
    if GUI_DATA
        .set(profile_instance.profile().to_path_buf())
        .is_err()
    {
        eprintln!("Consilium's GUI profile was already selected for this process");
        return;
    }
    let Some(startup_data) = data_dir() else {
        eprintln!("Couldn't locate Consilium's admitted profile");
        return;
    };
    if let Err(error) = startup_receipt::record_starting(&startup_data) {
        eprintln!("Update startup identity: {error}");
        return;
    }
    #[cfg(target_os = "macos")]
    if let Err(error) = mac_update::migrate_legacy_staging(&startup_data) {
        // Cleanup failure must not prevent the healthy installed application from opening.
        eprintln!("Legacy update staging: {error}");
    }
    // Start arming recovery before webview work, without blocking the UI on WMI. Coverage
    // begins when the detached helper logs "armed"; normal and managed exits stay closed.
    #[cfg(windows)]
    {
        let data = profile_instance.profile().to_path_buf();
        let mutex = profile_instance.mutex_name();
        if let Err(error) = std::thread::Builder::new().name("crash-guardian-arm".into()).spawn(move || {
            if let Err(error) = crash_guardian::start(&data, &mutex) {
                eprintln!("Windows crash recovery: {error}");
            }
        }) {
            eprintln!("Windows crash recovery could not start: {error}");
        }
    }
    let mut context = tauri::generate_context!();
    if let Some(data) = data_dir() {
        // Read-only: a duplicate launch reaches this before the single-instance guard closes it,
        // so disk cleanup waits for the plugin setup immediately after that guard.
        let live = liveui::Live::resolve(&data);
        let built_in = context.set_assets(Box::new(NoAssets));
        context.set_assets(Box::new(liveui::LiveAssets { built_in, live: live.clone() }));
        let _ = LIVE.set(live);
    }
    let mut builder = tauri::Builder::<tauri::Wry>::default()
        .register_asynchronous_uri_scheme_protocol("consilium-workspace", |context, request, responder| {
            // Web pages beside the chat have web views of their own and never read project files.
            let engine = (context.webview_label() == "main")
                .then(|| context.app_handle().try_state::<AppState>().map(|state| state.engine.clone()))
                .flatten();
            tauri::async_runtime::spawn_blocking(move || {
                responder.respond(project_workspace::protocol(engine.as_deref(), request));
            });
        });
    // One app per profile: a second launch of the default profile (a toast or background
    // activation, a second double click) focuses the running window and exits, instead of
    // starting a second engine on the same store. The Windows folder guard above also protects
    // non-default profiles while permitting different folders, as `restart::app_pid` expects.
    #[cfg(windows)]
    let default_profile = match is_default_profile(&profile_instance) {
        Ok(matches) => matches,
        Err(error) => {
            eprintln!("couldn't identify Consilium's default profile: {error}");
            return;
        }
    };
    #[cfg(not(windows))]
    let default_profile = is_default_profile();
    if default_profile {
        builder = builder.plugin(tauri_plugin_single_instance::init(
            |app, _args, _cwd| activate_main_window(app),
        ));
    }
    builder
        // Plugin setup runs after the single-instance guard and before configured webviews.
        // Builder::setup runs after webview creation, too late to move the resolved live.old.
        .plugin(tauri::plugin::Builder::<tauri::Wry, ()>::new("live-ui-startup")
            .setup(|_app, _api| {
                if let (Some(live), Some(data)) = (LIVE.get(), data_dir()) {
                    live.tidy(&data);
                }
                Ok(())
            })
            .build())
        .plugin(process_audio::plugin())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        // Remembers the window's size, position, maximized and full-screen state across restarts.
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .setup(move |app| {
            materials::staged_export::tidy();
            #[cfg(windows)]
            {
                let window = app.get_webview_window("main").ok_or("main profile window is missing")?;
                project_workspace::windows_navigation::install(&window)?;
                profile_instance.publish_window(window.hwnd()?.0 as isize)?;
                let handle = app.handle().clone();
                profile_instance.on_activation(move || activate_main_window(&handle))?;
                // Cleanup stops the waiter before closing handles or releasing admission.
                app.resources_table().add(profile_instance);
            }
            #[cfg(not(windows))]
            {
                let handle = app.handle().clone();
                profile_instance.on_activation(move || activate_main_window(&handle))?;
                app.resources_table().add(profile_instance);
            }
            bluetooth::initialize(app.handle().clone());
            process_actions::initialize(app.handle().clone());
            app.manage(quick_prompt::QuickPrompt::default());
            app.manage(QuickSummon(register_quick_summon(app.handle())));
            #[cfg(windows)]
            let data = data_dir().ok_or("the admitted profile is missing")?;
            #[cfg(not(windows))]
            let data = match data_override() {
                Some(d) => d,
                None => app.path().app_data_dir()?,
            };
            #[cfg(windows)]
            if signal_watchdog::configured(&data) {
                let watchdog_data = data.clone();
                std::thread::spawn(move || {
                    let result = std::env::current_exe().map_err(|e| e.to_string())
                        .and_then(|target| signal_watchdog_host::start(&watchdog_data, &target));
                    if let Err(error) = result {
                        eprintln!("Signal watchdog: {error}");
                        signal_setup::autostart(bridge::config_path(None));
                    }
                });
            } else {
                signal_setup::autostart(bridge::config_path(None));
            }
            #[cfg(not(windows))]
            signal_setup::autostart(bridge::config_path(None));
            let handle = app.handle().clone();
            let restart_data = data.clone();
            let _ = RESTART_HOOK.set(Box::new(move || {
                use tauri_plugin_window_state::{AppHandleExt, StateFlags};
                let _ = handle.save_window_state(StateFlags::all());
                restart::request(&handle, &restart_data, false)
            }));
            let live = Arc::new(live_turns::LiveTurns::default());
            let ui = Arc::new(Window(app.handle().clone(), live.clone()));
            let spawn = Box::new(|task: engine::Task| {
                tauri::async_runtime::spawn(task);
            });
            let engine = Arc::new(Engine::open(&data, ui, spawn)?);
            // Which creative and game apps are installed, looked up once in the background.
            app_harness::warm(&data);
            // MCP servers the person switched on are started in the background.
            mcp::warm(&data);
            if let Err(error) = process_policy::initialize(&data) {
                eprintln!("Executable policy unavailable: {error}");
            }
            let transcription = Arc::new(transcription::Transcriber::open(&data));
            announce_update(&engine, &data);
            // End AI turns orphaned by a force-quit or freeze, then resume them. Off the setup
            // thread: checking processes (and the 1.5 s grace period when one is found) used to
            // hold the window back on every start.
            {
                let (engine, data) = (engine.clone(), data.clone());
                std::thread::spawn(move || {
                    workers::recover_programs(&data);
                    reaper::reap_orphans(&data);
                    engine.resume_interrupted(None);
                    // Browser recovery can wait for a reply. It must not delay chat resumption.
                    web_agent::recover_profiles(&data);
                });
            }
            // Keeps the window in step with the terminal command.
            tauri::async_runtime::spawn(engine.clone().watch(true));
            // Review the shared board without spending an AI turn. Only explicitly marked,
            // equivalent inactive duplicates can be consolidated automatically.
            {
                let engine = engine.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                    loop {
                        let e = engine.clone();
                        let result = tokio::task::spawn_blocking(move || -> Result<(), String> {
                            let Some(conv) = e.store.list().into_iter().find(|m| !peer_sync::is_mirror(&m.id)) else { return Ok(()) };
                            if let Some(note) = tasks::maintain_duplicates(e.store.dir())? {
                                e.ui.task_board_changed();
                                peer_sync::share_board(&conv.id);
                                e.note(&conv.id, &note)?;
                                e.board_changed(Some(&conv.id));
                            }
                            Ok(())
                        }).await;
                        match result {
                            Ok(Ok(())) => {},
                            Ok(Err(error)) => eprintln!("Task board review: {error}"),
                            Err(error) => eprintln!("Task board review: {error}"),
                        }
                        tokio::time::sleep(std::time::Duration::from_secs(30 * 60)).await;
                    }
                });
            }
            // Works through the person's list while they are away. Does nothing until it is set up.
            tauri::async_runtime::spawn(engine.clone().night_shift());
            // Reads each active project's GitHub checks and posts a note when they finish.
            tauri::async_runtime::spawn(ci::watch(engine.clone()));
            // Carries the newest conversation to and from Signal once setup is verified.
            signal_chat::run(engine.clone(), bridge::config_path(None));
            // Checks every connection once connections have had time to come up, then reports
            // the result in the newest conversation and to the phone.
            tauri::async_runtime::spawn(startup_check::run(engine.clone(), data.clone()));
            // Boxes posted while Consilium was closed: once connections have had time to come up,
            // catch up each Auto-run chat the same way turning Auto-run on does (note, delay, Deny).
            {
                let engine = engine.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_secs(15)).await;
                    for c in engine.store.list() {
                        if auto_run::is_on(engine.store.dir(), &c.id) {
                            catch_up_chat_auto_run(engine.clone(), c.id);
                        }
                    }
                });
            }
            // Finds messages by topic with a local embedding model. Idle unless it is turned on.
            let meaning = Arc::new(meaning::Meaning::new(&data, engine.store.clone(), engine.config.clone(), meaning::Manners::real()));
            tauri::async_runtime::spawn(meaning.clone().run(std::time::Duration::from_secs(20)));
            app.manage(meaning);
            library::lend(Arc::new(meaning::files::Files::new(&engine.data, engine.config.clone(), meaning::Manners::real())));
            app.manage(AppState { engine, transcription, live });
            // Publishes this computer's busy state for heartbeats and writes hivemind-status.json
            // (see `hivemind_status`). No link means no file, which readers treat as unknown.
            {
                let engine = app.state::<AppState>().engine.clone();
                std::thread::spawn(move || {
                    let mut writer = hivemind_status::Writer::default();
                    let mut power_writer = local_power_status::Writer::default();
                    loop {
                        if let Err(e) = power_writer.write(&engine.data) {
                            eprintln!("local power status: {e}");
                        }
                        let local = hivemind_status::gather(&engine.store);
                        hivemind_status::publish_local(local.state());
                        if let (Some(link), Some(dir)) = (link_handle(), data_dir()) {
                            let now = std::time::Instant::now();
                            let at = hivemind_status::now_ms();
                            let snap = hivemind_status::snapshot(&local, &link.hivemind_peers(), now, at);
                            if let Err(e) = writer.write(&dir, &snap, now, at) {
                                eprintln!("hivemind status: {e}");
                            }
                        }
                        std::thread::sleep(std::time::Duration::from_secs(2));
                    }
                });
            }
            // Direct link to the user's other paired computers. Off until they pair or turn it on.
            let emitter = app.handle().clone();
            let history_emitter = emitter.clone();
            peer_sync::set_history_notifier(Box::new(move |events| {
                let window = history_emitter.clone();
                let _ = history_emitter.run_on_main_thread(move || {
                    let _ = window.emit("consilium://history", &events);
                });
            }));
            let workspace_emitter = app.handle().clone();
            peer_sync::set_workspace_notifier(move |notice| {
                let handle = workspace_emitter.clone();
                let _ = workspace_emitter.run_on_main_thread(move || {
                    let _ = handle.emit("consilium://workspace", notice);
                });
            });
            let handler: link::Handler = Arc::new(move |p: &peer_protocol::PeerPacket| {
                // The conversation journal is authoritative. Queue the visual notification
                // without putting WebView dispatch on the serial peer delivery worker.
                // History batches already publish every recovered event. Keep their
                // final event out of live-message speech and other live side effects.
                if let Some(event) = peer_sync::receive(p)?.filter(|_| {
                    !matches!(p.payload.get("kind").and_then(|kind| kind.as_str()),
                        Some("history" | "chat_sync_page"))
                }) {
                    let window = emitter.clone();
                    let _ = emitter.run_on_main_thread(move || {
                        let _ = window.emit(EVENT, &event);
                    });
                }
                Ok(())
            });
            match link::Link::open(&data.join("link"), link::PORT, handler) {
                Ok(l) => {
                    if l.enabled() {
                        let started = l.clone();
                        tauri::async_runtime::spawn(async move {
                            started.start_with_radio_recovery().await
                        });
                    }
                    let _ = LINK.set(l);
                }
                Err(e) => {
                    eprintln!("link: {e}");
                    // Without the reason, which can quote a file that holds keys.
                    saved::problem(&data.join("link"), "Linked computers are off: what Consilium saved about them could not be read. It was left as it is. Restart Consilium to try again.");
                }
            }
            peer_sync::init(app.state::<AppState>().engine.clone(), &data.join("link"));
            let deleting = app.state::<AppState>().engine.clone();
            let retract_emitter = app.handle().clone();
            peer_sync::on_retracted(move |id, gone| {
                // Tell an open window first, so a queued history batch can't show it again.
                let window = retract_emitter.clone();
                let deleted = serde_json::json!({ "conversation": id, "id": gone.id });
                let _ = retract_emitter.run_on_main_thread(move || {
                    let _ = window.emit("consilium://retracted", &deleted);
                });                if let Err(error) = apply_deletion(&deleting, id, gone) { eprintln!("linked deletion: {error}"); }
            });
            let emitter = app.handle().clone();
            peer_sync::set_sync_notifier(Box::new(move || {
                let handle = emitter.clone();
                let _ = emitter.run_on_main_thread(move || {
                    let _ = handle.emit("conversation-sync-changed", ());
                });
            }));
            let emitter = app.handle().clone();
            peer_sync::set_replay_notifier(Box::new(move |conversations| {
                let handle = emitter.clone();
                let _ = emitter.run_on_main_thread(move || {
                    let _ = handle.emit("consilium://inbox-replayed", conversations);
                });
            }));
            // Only now: a message the replay files and then deletes must reach the deletion
            // handler registered above, which stops its turn and clears its unfinished tasks.
            peer_sync::start_inbox_replay();
            conversation_cleanup::start(&app.state::<AppState>().engine);
            let emitter = app.handle().clone();
            peer_sync::set_focus_notifier(Box::new(move |focus| {
                let handle = emitter.clone();
                let _ = emitter.run_on_main_thread(move || {
                    let _ = handle.emit("consilium://reconnect-focus", focus);
                });
            }));
            let emitter = app.handle().clone();
            peer_sync::set_reconnect_notifier(Box::new(move |status| {
                let handle = emitter.clone();
                let _ = emitter.run_on_main_thread(move || {
                    let _ = handle.emit("consilium://reconnect-sync", status);
                });
            }));
            // Frees disk held by installed or superseded builds and interrupted downloads,
            // before any new download can start.
            web_downloads::sweep();
            let swept = update::sweep_stale(&data);
            if !swept.is_empty() {
                eprintln!("update: removed {} stale update file(s)", swept.len());
            }
            // Keeps this computer on the newest build any linked computer runs.
            follow::start(app.state::<AppState>().engine.clone(), data.clone());
            // Locally tested builds made while offline are pushed as PRs once GitHub is reachable.
            offline_update::start(app.state::<AppState>().engine.clone(), data.clone());
            // Installs newer builds by itself and restarts, unless turned off in Settings.
            start_auto_install(app.handle().clone(), app.state::<AppState>().engine.clone());
            cli_updates::start(app.state::<AppState>().engine.clone());
            github_updates::start(app.state::<AppState>().engine.clone());
            // Keeps SwitchBlade on its newest release, apart from Consilium's own updates.
            super_harness::updates::start(app.state::<AppState>().engine.config.clone(), data.clone());
            // Restarts the app if it freezes (a lock that stays taken, a stalled runtime).
            stall::start(app.handle().clone(), app.state::<AppState>().engine.clone(), data.clone());
            // Keeps the council's local models (Ollama) loaded, so they answer without a cold start.
            ollama::keep_warm(app.state::<AppState>().engine.config.clone());
            // Asks what to do when Ollama stops while a local AI needs it.
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                ollama_down::run(move |down| { let _ = handle.emit("consilium://ollama", down); }).await;
            });
            // Turns on the top-ranked local model when every cloud AI is out, and off again after.
            tauri::async_runtime::spawn(engine::local_fallback_loop(app.state::<AppState>().engine.clone()));
            // What the optional features do by themselves. Each waits for its switch.
            background::start_all(&app.state::<AppState>().engine);
            // Starts Gemini's Antigravity for the most recent chat's folder, ready for its first answer.
            {
                let engine = app.state::<AppState>().engine.clone();
                tauri::async_runtime::spawn(async move {
                    let Some(gemini) = agents::by_id("gemini").filter(|_| engine.config.is_member("gemini")) else { return };
                    let folder = engine
                        .store
                        .list()
                        .into_iter()
                        .max_by_key(|m| m.updated)
                        .and_then(|m| m.workspace)
                        .or_else(|| engine.config.get().default_workspace)
                        .map(std::path::PathBuf::from)
                        .filter(|p| p.is_dir());
                    let Some(folder) = folder else { return };
                    // A waiting Antigravity process holds the lease the first update check needs.
                    cli_updates::wait_startup(&tokio_util::sync::CancellationToken::new()).await;
                    let access = agents::effective_access("gemini", engine.config.access("gemini"), true);
                    agents::prewarm_antigravity(gemini, access, &folder, engine.config.model("gemini").as_deref()).await;
                });
            }
            // Tests every route to the linked computers after each start and posts the result.
            stress_test_after_start(app.state::<AppState>().engine.clone());
            // Falls back to the built-in page if an instantly applied one never starts.
            let handle = app.handle().clone();
            std::thread::spawn(move || loop {
                std::thread::sleep(std::time::Duration::from_secs(2));
                let (Some(live), Some(data)) = (LIVE.get(), data_dir()) else { return };
                if live.check(&data) {
                    if let Some(w) = handle.get_webview("main") {
                        let _ = w.eval("location.reload()");
                    }
                }
            });
            Ok(())
        })
        // On macOS, closing the window hides it and the AIs keep working; the Dock icon brings it
        // back, and Quit (Cmd+Q) quits. Elsewhere closing quits, and the turn resumes next launch.
        .on_window_event(|window, event| {
            if matches!(event, WindowEvent::Destroyed) {
                web_downloads::view_closed(window.app_handle(), window.label());
            }
            if matches!(event, WindowEvent::Resized(_)) && window.label() == "main" {
                full_screen::follow(window);
            }
            if let WindowEvent::CloseRequested { api, .. } = event {
                if cfg!(target_os = "macos") && window.label() == "main" {
                    api.prevent_close();
                    let _ = window.hide();
                } else if window.label() == "main" {
                    // The app quits with its last window, so a page's own windows must not outlive it.
                    web_panes::close_popups(window.app_handle());
                    quick_prompt::close(window.app_handle());
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            aurelia_scene_bus,
            inbox_replay_result,
            transcription_status,
            transcription_install_model,
            transcribe_pcm,
            cancel_transcription,
            process_audio::start_app_audio_visualizer,
            process_audio::stop_app_audio_visualizer,
            running_commands,
            tasks_get,
            tasks_apply,
            tasks_stage_plan,
            agents_status,
            agents_usage,
            set_member,
            set_access,
            set_model,
            list_models,
            set_workspace,
            chat_work_folder,
            set_default_workspace,
            get_default_workspace,
            set_default_access,
            get_council,
            set_local_ai_preferences,
            get_memory,
            set_memory,
            scoped_memory::memory_search,
            scoped_memory::memory_write,
            scoped_memory::memory_pin,
            scoped_memory::memory_forget,
            scoped_memory::memory_promote,
            scoped_memory::memory_audit,
            training::training_status,
            training::training_set_enabled,
            training::training_approve,
            training::training_remove_trace,
            training::training_install,
            training::training_cancel,
            training::training_run,
            training::training_export,
            training::training_evaluate,
            training::training_activate,
            training::training_rollback,
            agent_roster::roster_list,
            agent_roster::roster_configure,
            agent_roster::roster_spawn,
            agent_roster::roster_wake,
            agent_roster::roster_clone,
            agent_roster::roster_edit,
            agent_roster::roster_promote,
            agent_roster::roster_terminate,
            voice_packs::voice_pack_status,
            voice_packs::voice_pack_set_storage,
            voice_packs::voice_pack_install,
            voice_packs::voice_pack_cancel,
            voice_packs::voice_pack_verify,
            voice_packs::voice_pack_uninstall,
            voice_packs::voice_pack_set_key,
            voice_packs::voice_synthesize,
            voice_packs::voice_synthesize_stream,
            voice_packs::voice_cancel,
            voice_packs::voice_briefing,
            voice_packs::voice_pack_set_persona,
            voice_packs::voice_pack_set_sharing,
            voice_packs::voice_pack_decline,
            voice_packs::voice_pack_set_options,
            list_conversations,
            search_conversations,
            waiting_approvals,
            catch_up_since,
            missions,
            start_mission,
            night_shift,
            night_items,
            night_settings,
            night_add,
            night_job,
            night_changes,
            night_run,
            night_forget_lessons,
            stop_mission,
            undo_mission,
            new_conversation,
            load_conversation,
            token_usage_report,
            rename_conversation,
            delete_conversation,
            delete_message,
            prepare_delete_all_conversations,
            delete_all_conversations,
            export_markdown,
            materials::save_material,
            materials::staged_export::export_open,
            materials::staged_export::export_write,
            materials::staged_export::export_save,
            materials::staged_export::export_discard,
            set_voice,
            send_message,
            run_council_harness,
            stop,
            stop_chat,
            chat_stop_state,
            running,
            live_turn,
            setup_agent,
            set_api_key,
            add_custom_ai,
            remove_custom_ai,
            probe_ollama,
            probe_strata,
            import_ollama_model,
            scout_local_models,
            scout_model_folder,
            archived_models,
            pinned_local_models,
            archive_model,
            redownload_model,
            adopt_local_model,
            list_rule_books,
            read_rule_book,
            save_rule_book,
            restore_rule_book,
            delete_rule_book,
            set_rule_book_on,
            set_rule_books_audience,
            set_rule_books_depth,
            check_rule_books,
            practice_begin,
            practice_report,
            get_local_models,
            set_local_model_host,
            system_pressure,
            process_inventory,
            remote_process_inventory,
            request_process_stop,
            request_process_policy,
            wifi_status,
            ethernet_recovery_status,
            ethernet_recovery_install,
            ethernet_recovery_remove,
            messaging_status,
            signal_relay_status,
            phone_launch::phone_launch_pending,
            phone_launch::phone_launch_decide,
            messaging_config,
            messaging_save,
            messaging_setup,
            signal_setup_begin,
            signal_setup_state,
            signal_setup_cancel,
            project_versions,
            project_tree,
            project_workspace_preview,
            project_workspace_export,
            project_workspace::notes::project_memory_note,
            web_panes::web_pane_place,
            web_panes::web_pane_go,
            web_panes::web_pane_close,
            full_screen::full_screen,
            project_workspace_save,
            project_workspace_share,
            project_workspace_copy_linked,
            project_workspace_share_site,
            project_workspace_module_guard,
            project_workspace_module_source,
            project_workspace_release_module,
            project_workspace_stage_html_draft,
            project_workspace_release_html_draft,
            github_projects,
            github_account_projects,
            github_project_ci,
            ci_status,
            ci_status_of,
            ingest_repo,
            run_command,
            run_computer_control,
            run_edited_command,
            run_linked_command,
            update_available,
            update_download_status,
            update_now,
            stage_release_update,
            get_update_repository,
            set_update_repository,
            request_draft_installers,
            linux_package_kind,
            ui_update_available,
            ui_update_apply,
            ui_loaded,
            self_check,
            unbench,
            quick_summon_available,
            quick_prompt::set_floating_prompt,
            quick_prompt::finish_quick_prompt,
            quick_prompt::quick_prompt_received,
            cli_status,
            install_cli,
            reset_forecast,
            claude_reset_history,
            set_reset_forecast,
            set_auto_continue,
            set_ai_on,
            set_linked_ai_on,
            linked_ai_switches,
            set_chat_auto_run,
            chat_auto_run,
            recheck_chat_auto_run,
            switched_off,
            set_isolate_agents,
            set_auto_run_commands,
            set_local_focus,
            set_super_harness,
            set_auto_update_switchblade,
            switchblade_status,
            check_switchblade_update,
            set_local_checks,
            set_project_memory,
            set_local_mode,
            set_handover_log,
            set_local_work_log,
            set_live_replies,
            set_guides_on_demand,
            set_short_history,
            set_local_shaped_replies,
            set_local_thinking,
            set_meaning_search,
            meaning_status,
            find_meaning_models,
            choose_meaning_model,
            pause_meaning_index,
            delete_meaning_index,
            search_by_meaning,
            read_local_work_log,
            clear_local_work_log,
            open_local_work_log_folder,
            read_scorecard,
            set_cloud_turn_log,
            clear_cloud_turn_log,
            set_auto_install_updates,
            set_auto_update_agent_clis,
            stress_test_link,
            release_check_requested,
            offline_update_status,
            cleanup_status,
            request_peer_update,
            restart_app,
            agent_branches,
            read_environment_audit,
            merge_agent_branch,
            discard_agent_branch,
            save_approval,
            tool_catalog,
            modules::modules_catalog,
            module_packages::module_publishers_list,
            module_packages::module_publisher_add,
            module_packages::module_publisher_remove,
            module_packages::inspect_module_package,
            module_packages::install_module_package,
            module_packages::remove_module,
            local_tool_inventory,
            app_harness::app_harness_list,
            app_harness::app_harness_refresh,
            app_harness::app_harness_open_folder,
            mcp::mcp_servers,
            mcp::mcp_server_save,
            mcp::mcp_server_remove,
            mcp::mcp_server_switch,
            mcp::mcp_show_file,
            mcp::mcp_call,
            mcp::run_mcp_call,
            mcp::deny_mcp_call,
            network_displays_list,
            network_display_add,
            network_display_remove,
            network_display_check,
            network_display_host,
            runbooks::list_runbooks,
            runbooks::read_runbook,
            forget_approval,
            attach_files,
            attach_data,
            attach_clipboard_image,
            finish_clipboard_image,
            open_attachment,
            preview_attachment,
            open_external_url,
            open_app,
            get_daily_wallpaper,
            link_status,
            link_firewall_rules,
            link_backup_wifi,
            link_backup_wifi_profiles,
            link_set_backup_wifi,
            get_conversation_sync_status,
            bluetooth_status,
            bluetooth_set_enabled,
            bluetooth_pairing_begin,
            bluetooth_pairing_status,
            bluetooth_pairing_confirm,
            bluetooth_pairing_cancel,
            link_discover_lan,
            link_set_enabled,
            link_pair_host,
            link_pair_cancel,
            link_pair_join,
            link_unpair,
            link_test_peer,
            link_transfer_trial,
            link_probe_sources,
            link_test_ai_handshake,
            link_test_ai_handshake_selected,
            link_add_peer_route,
            link_refresh_routes,
            link_inbox,
            link_send,
            link_lan_notes,
            link_send_lan_note,
            session_safety_status,
            session_safety_restore,
            get_peer_resources,
            request_peer_resources,
            broadcast_host_resources,
            azure_speech::azure_speech_region,
            azure_speech::set_azure_speech,
            azure_speech::synthesize_azure_speech,
            local_model_check,
            local_power_on,
            local_power_off,
            local_power_all_on,
            local_power_all_off,
            ollama_down_now,
            ollama_down_close,
            ollama_down_restart,
            ollama_down_keep_off,
            features::features_list,
            features::features_set,
            turn_facts::turn_facts_recent,
            turn_facts::turn_facts_clear,
            // The commands of new features go under their lane, one per line.
            // lane: safety-exec
            command_guard::command_guard_view,
            command_guard::command_guard_try,
            command_guard::command_guard_clear,
            freeze::freeze_act,
            freeze::freeze_still,
            live_runs::live_runs_view,
            oscillation::oscillation_view,
            oscillation::oscillation_back,
            isolation::isolation_view,
            isolation::isolation_check,
            isolation::isolation_save,
            isolation::isolation_patch,
            isolation::isolation_settle,
            // lane: deconstruct-agents
            deconstruct::deconstruct_list,
            deconstruct::deconstruct_read,
            deconstruct::deconstruct_run,
            deconstruct::deconstruct_command,
            deconstruct::deconstruct_plan,
            deconstruct::deconstruct_ask_copy,
            deconstruct::deconstruct_forget,
            github_updates::github_updates_view,
            github_updates::github_updates_check,
            github_updates::github_updates_enable,
            github_updates::github_updates_link,
            github_updates::github_updates_decide,
            skill_vault::skill_vault_view,
            skill_vault::skill_vault_read,
            skill_vault::skill_vault_save,
            skill_vault::skill_vault_change,
            skill_vault::skill_vault_index,
            skill_vault::skill_vault_handoff,
            skill_vault::skill_vault_ask_handoff,
            tool_wrapper::tool_wrapper_view,
            tool_wrapper::tool_wrapper_ask,
            tool_wrapper::tool_wrapper_read_project,
            tool_wrapper::tool_wrapper_files,
            tool_wrapper::tool_wrapper_save,
            tool_wrapper::tool_wrapper_forget,
            agent_shed::agent_shed_view,
            agent_shed::agent_shed_ask,
            ai_onboarding::ai_onboarding_view,
            ai_onboarding::ai_onboarding_start,
            ai_onboarding::ai_onboarding_change,
            ai_onboarding::project::onboarding_project,
            // lane: routing-eval
            prompt_bench::prompt_bench_view,
            prompt_bench::prompt_bench_run,
            edge_cases::edge_cases_make,
            mentor::mentor_view,
            mentor::mentor_rules,
            mentor::mentor_settle,
            mentor::mentor_forget,
            self_profile::self_profile_view,
            preflight::preflight_view,
            preflight::preflight_rules,
            preflight::preflight_run,
            evals::evals_view,
            evals::evals_plan,
            evals::evals_start,
            evals::evals_stop,
            evals::evals_clear,
            evals::evals_pair,
            ratings::ratings_view,
            ratings::ratings_rate,
            ratings::ratings_judge,
            ratings::ratings_clear,
            ballot::ballot_view,
            ballot::ballot_preview,
            limits::limits_view,
            limits::limits_save,
            decisions::decisions_view,
            decisions::decisions_clear,
            council_rounds::council_rounds_view,
            council_rounds::council_rounds_ideas,
            council_rounds::council_rounds_preset,
            council_rounds::council_rounds_stop,
            // lane: retrieval-proofs
            library::library_sources,
            library::library_search,
            library::library_prepare,
            library::library_read,
            library::library_show,
            library::library_vault_add,
            library::library_vault_remove,
            library::library_tick,
            library::library_forget,
            speculation::speculation_view,
            speculation::speculation_choose,
            speculation::speculation_measure,
            rehearsal::rehearsal_view,
            rehearsal::rehearsal_prepare,
            rehearsal::rehearsal_run,
            rehearsal::rehearsal_stop,
            rehearsal::rehearsal_take_over,
            rehearsal::rehearsal_forget,
            proofs::proofs_view,
            proofs::proofs_prepare,
            proofs::proofs_run,
            proofs::proofs_stop,
            peer_library::peer_library_computers,
            peer_library::peer_library_search,
            peer_library::peer_library_folders,
            peer_library::peer_library_compare,
            // lane: mesh-storage
            store::log_pages::chat_pages_read,
            fleet_votes::fleet_votes_start,
            fleet_votes::fleet_votes_view,
            mesh::mesh_settings,
            mesh::mesh_view,
            workers::workers_act,
            workers::workers_start,
            workers::workers_view,
            // lane: bridges-vault
            api_clients::api_clients_view,
            api_clients::api_clients_step,
            gateway::gateway_view,
            gateway::gateway_step,
            messenger::messenger_view,
            messenger::messenger_step,
            vault::vault_view,
            vault::vault_step,
            // lane: ui-browser-spatial
            screen_shot::screen_shot_take,
            spatial::spatial_code,
            spatial::spatial_history,
            web_agent::web_agent_view,
            web_agent::web_agent_check,
            web_agent::web_agent_save,
            web_agent::web_agent_delete,
            web_agent::web_agent_run,
            web_agent::web_agent_accept,
            web_agent::web_agent_stop,
            web_agent::web_agent_show,
            council_changes::council_changes_list,
            council_changes::council_changes_patch,
            // lane: security-compliance
            defence_drills::defence_drills_view,
            defence_drills::defence_drills_play,
            evidence_pack::evidence_pack_view,
            evidence_pack::evidence_pack_make,
            evidence_pack::evidence_pack_check,
            evidence_pack::evidence_pack_npm_inventory,
            evidence_pack::evidence_pack_copy,
            evidence_pack::evidence_pack_remove,
            link::hybrid::link_hybrid_view,
            repair_loop::repair_loop_view,
            repair_loop::repair_loop_ask,
            repair_loop::repair_loop_stop,
            repair_loop::repair_loop_patch,
            repair_loop::repair_loop_merge,
            repair_loop::repair_loop_forget,
            change_review::change_review_view,
            change_review::change_review_now,
            change_review::change_review_rule,
            change_review::change_review_own_rules,
            change_review::change_review_clear,
            review_readers::review_readers_begin,
            review_readers::review_readers_stop,
            // lane: self-improvement
            file_claims::file_claims_view,
            idle_maintenance::idle_maintenance_view,
            step_times::step_times_view,
            step_times::step_times_clear,
            release_times::release_times_view,
            release_times::release_times_github,
            handoff_check::handoff_check_view,
            handoff_check::handoff_check_ask,
            handoff_check::handoff_check_stop,
            stale_files::stale_files_look,
            stale_files::stale_files_ask,
            evolve::evolve_view,
            evolve::evolve_files,
            evolve::evolve_ask,
            evolve::evolve_stop,
            evolve::evolve_patch,
            evolve::evolve_merge,
            evolve::evolve_remove,
            update_proposal::update_proposal_view,
            update_proposal::update_proposal_ask,
            update_proposal::update_proposal_stop,
            update_proposal::update_proposal_patch,
            update_proposal::update_proposal_merge,
            update_proposal::update_proposal_remove,
            ollama_down_diagnose
        ])
        .build(context)
        .expect("error while starting Consilium")
        .run(|app, event| {
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = event {
                if let Some(w) = app.get_window("main") {
                    let _ = w.show();
                    let _ = w.set_focus();
                }
            }
            if let tauri::RunEvent::Exit = event {
                // Local model servers Consilium started end with it, so they hold no memory.
                localpower::stop_all();
                // So does what optional features started.
                background::stop_all();
                // So do the MCP servers it started.
                mcp::stop_all();
            }
            let _ = (app, event);
        });
}

