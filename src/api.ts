import type { WaitingApprovals } from "./approval-inbox.mjs";
import type { CatchUp } from "./catch-up.mjs";
import type { Mission, MissionUndone } from "./mission.mjs";
import type { NightAction, NightItem, NightSettings, NightShift } from "./night-shift.mjs";
import { DEMO_TOUR, IN_SHELL } from "./demo-guard.mjs";
import { markDeleted } from "./conversation-events.mjs";
// Typed wrappers around the Rust commands, plus the two live event streams.
import type { CiStatus } from "./projects";
import type { WebPaneNoticeKind } from "./web-pane-place.mjs";
import { invoke } from "@tauri-apps/api/core";
import type { CleanupStatus } from "./cleanup-notice.mjs";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { demoData } from "./demo-data";
import type { SearchOutcome } from "./conversation-search.mjs";
import type { MeaningFound, MeaningModel, MeaningStatus } from "./meaning-search.mjs";
import type { LocalWorkTurn } from "./local-work-log.mjs";
import type { ScorecardReport } from "./scorecard-figures.mjs";
import type { HarnessView } from "./app-harness.mjs";
import type { McpCallView, McpDraft, McpView } from "./mcp.mjs";

/** True inside the Consilium app; false in an ordinary browser, where the demo data is shown. */
export interface StopState {
  stopped: boolean;
  /** Stopped on the linked computers too. */
  everywhere: boolean;
  /** Linked computers whose AIs also work in the chat. */
  linked: number;
}

export interface CatalogTool {
  name: string;
  source: string;
  about: string;
  installed: string | null;
  detectable: boolean;
  install_command: string | null;
  /** Left out of "Install all": installed only from its own button. */
  approved_singly?: boolean;
}

/** Optional files accepted by one installed module action. */
export interface ModuleFiles {
  required: boolean;
  multiple: boolean;
  /** Lowercase extensions without a leading dot; empty accepts any file. */
  extensions: string[];
}

/** A folder in the workspace, as the update button's project chooser shows it. */
export interface GithubProject {
  path: string;
  github: string;
}

export interface GithubAccountProject {
  github: string;
  branch: string;
  path: string | null;
}

export interface ProjectEntry {
  name: string;
  path: string;
  repo: boolean;
  /** `owner/name` when `origin` is on GitHub. */
  github: string | null;
  has_children: boolean;
  /** For a main repository: its worktrees in the same folder. */
  worktrees: string[];
}

/** One bounded project file shown in the in-window Project Workspace. */
export interface ProjectWorkspacePreview {
  path: string;
  name: string;
  workspace_root: string;
  kind: "html" | "markdown" | "mermaid" | "model" | "step" | "module" | "image" | "svg" | "code";
  /** Editable text or a data URL. For HTML, `url` is a tokenized route appended to Tauri's platform-specific protocol origin. */
  content: string;
  /** Large HTML renders through the protocol without loading its source in the editor. */
  source_omitted: boolean;
  url: string | null;
  /** Hash of this file alone, used to reject saves over a newer AI or external edit. */
  file_revision: string;
  /** Live-preview revision; HTML includes nearby site assets. */
  revision: string;
  size: number;
}

export type ProjectWorkspaceSaveResult =
  | { status: "saved"; preview: ProjectWorkspacePreview }
  | { status: "conflict"; current: ProjectWorkspacePreview };

export interface ProjectWorkspaceSyncNotice {
  conversation: string;
  path: string;
  name: string;
  computer: string;
  revision: string;
  omitted: number;
}

/** A workflow a local module can launch through the ordinary council conversation. */
export interface ModuleAction {
  id: string;
  name: string;
  description: string;
  prompt: string;
  files: ModuleFiles | null;
}

/** Sandboxed, declarative renderer contributed by an installed Module manifest. */
export interface ModuleRenderer {
  id: string;
  name: string;
  description: string;
  format: "sandboxed-html";
  extensions: string[];
  /** Signed inline document; it receives file bytes by postMessage in an opaque-origin iframe. */
  document: string;
}

export interface ModuleConnectorStatus {
  adapter: string;
  state: "not_installed" | "installed" | "portable_ready" | "running";
  installed: boolean;
  running: boolean;
  version: string | null;
  executable: string | null;
  supported_controls: string[];
  supported_updates: string[];
  note: string;
}

export interface InstalledModulePackage {
  publisher_id: string;
  key_id: string;
  algorithm: string;
  manifest_sha256: string;
  installed_version: string;
  installed_at_ms: number;
}

export interface TrustedPublisher {
  publisher_id: string;
  key_id: string;
  public_key: string;
  fingerprint: string;
  note: string;
}

export interface ModulePackageInspection {
  package_path: string;
  module_id: string;
  module_name: string;
  module_version: string;
  description: string;
  connector_adapter: string | null;
  actions: string[];
  renderers: string[];
  publisher_id: string;
  key_id: string;
  key_fingerprint: string | null;
  manifest_sha256: string;
  signature_valid: boolean;
  trusted: boolean;
  trust_error: string | null;
  install_action: "install" | "update" | "reinstall" | "replace_local" | "blocked";
  existing_version: string | null;
  existing_publisher_id: string | null;
  existing_manifest_sha256: string | null;
  can_install: boolean;
  block_reason: string | null;
}

export interface ModulePackageInstallExpectation {
  module_id: string;
  module_version: string;
  publisher_id: string;
  key_id: string;
  key_fingerprint: string;
  manifest_sha256: string;
  install_action: "install" | "update" | "reinstall" | "replace_local" | "blocked";
  existing_version: string | null;
  existing_publisher_id: string | null;
  existing_manifest_sha256: string | null;
}

export interface InstalledModule {
  id: string;
  name: string;
  version: string;
  description: string;
  connector?: ModuleConnectorStatus | null;
  package?: InstalledModulePackage | null;
  builtin?: boolean;
  renderers: ModuleRenderer[];
  actions: ModuleAction[];
}

export interface ModuleCatalog {
  directory: string;
  modules: InstalledModule[];
  issues: string[];
}

export interface OllamaModel {
  name: string;
  model: string;
  size: number;
  digest: string;
  details?: {
    format: string;
    family: string;
    parameter_size: string;
    quantization_level: string;
  };
}

/** The local receipt remains available with the drive disconnected. */
export interface ArchivedModel {
  red_team?: string;
  model: string;
  bytes: number;
  /** Parent of the Consilium-models folder on the selected drive. */
  folder: string;
}

export interface ModelTransferReport extends ArchivedModel {
  message: string;
}

/** One installed Ollama model as ranked for this computer by the local model scout. */
export interface ScoutCandidate {
  model: string;
  name: string;
  /** The council AI that already uses this model, if any. */
  agent: string | null;
  in_council: boolean;
  size_mb: number;
  needs_mb: number;
  parameters_b: number;
  coder: boolean;
  fit: "comfortable" | "tight" | "too_big" | "not_for_chat";
  score: number;
  why: string;
}

/** One explicitly selected model folder. No paths or runnable model IDs. */
export interface ModelFolderReport {
  budget_mb: number | null;
  models: {
    name: string;
    files: number;
    size_mb: number;
    needs_mb: number;
    fit: "comfortable" | "tight" | "too_big" | null;
  }[];
  incomplete_sets: number;
  skipped: number;
  limited: boolean;
}

export interface ScoutReport {
  machine: { total_memory_mb: number; available_memory_mb: number; cores: number; gpu_memory_mb?: number; gpu_shared?: boolean };
  budget_mb: number;
  candidates: ScoutCandidate[];
  /** The tag of the recommended model, when any installed model can run here. */
  best: string | null;
  unused: number;
  summary: string;
}

/** One rule book, as the Rule books menu lists it. */
export interface RuleBook {
  name: string;
  title: string;
  summary: string;
  keywords: string[];
  /** It ships with Consilium: it can be restored and cannot be deleted. */
  built_in: boolean;
  /** A shipped rule book whose text has been changed. */
  edited: boolean;
  on: boolean;
  /** Its checklist is in every local AI's instructions. */
  always: boolean;
  checklist_chars: number;
  lines: number;
  questions: number;
  /** Who last changed it: "you", or an AI's name. */
  changed_by: string | null;
  /** What stops it from working as written. */
  notes: string[];
}

export type RuleBookAudience = "local" | "all" | "off";
export type RuleBookDepth = "auto" | "core" | "matched";

export interface RuleBooksOverview {
  dir: string;
  audience: RuleBookAudience;
  depth: RuleBookDepth;
  books: RuleBook[];
  /** The favourite local AI for a manual rule-book check: its id and name. */
  favourite: [string, string] | null;
}

export interface StrataModel {
  id: string;
}

export interface LocalModelConfig {
  id: string;
  name: string;
  model: string;
  runner: "ollama" | "lm-studio" | "openai-compatible" | string;
  /** Null means this computer; otherwise an authenticated PeerLink node id. */
  host?: string | null;
}

// False in a browser, and also while the app plays its demo: for that page it runs on sample data.
export const IN_APP = IN_SHELL && !DEMO_TOUR;
// A file a card makes: begun, added to in pieces, then saved to a place the person chose or given
// up (made-file.ts). Works during the demo too, so its exports are real files.
export const exportOpen = () => invoke<string>("export_open");
export const exportWrite = (id: string, position: number, piece: string) => invoke<void>("export_write", { id, position, piece });
export const exportSave = (id: string, path: string) => invoke<void>("export_save", { id, path });
export const exportDiscard = (id: string) => invoke<void>("export_discard", { id });
/** The same for text the app saves as it is: a picture drawn as SVG, a page, notes. */
export const saveTextFile = (path: string, content: string) => invoke<void>("save_material", { path, content });

export type TaskPriority = "high" | "normal" | "low";
export type TaskEffort = "light" | "normal" | "heavy";

/** One item on the conversation's shared task checklist. */
export interface TaskItem {
  id: number;
  title: string;
  owner?: string | null;
  status: "todo" | "doing" | "blocked" | "done";
  priority?: TaskPriority;
  effort?: TaskEffort;
  note?: string | null;
  by: string;
  updated: number;
}

export interface TaskBoard {
  tasks: TaskItem[];
  next: number;
}

export type TaskPlanReceipt = { added: number; skipped: number };

export type TaskOp =
  | { op: "add"; title: string; owner?: string; priority?: TaskPriority }
  | { op: "take"; task: string }
  | { op: "done"; task: string }
  | { op: "block"; task: string; note?: string }
  | { op: "hand"; task: string; to: string }
  | { op: "reopen"; task: string }
  | { op: "priority"; task: string; priority: TaskPriority }
  | { op: "effort"; task: string; effort: TaskEffort }
  | { op: "drop"; task: string }
  | { op: "merge"; task: string; into: string };

export type Sender = "human" | "gpt" | "claude" | string;

export interface ChatEvent {
  id: string;
  seq: number;
  ts: number;
  conversation: string;
  sender: Sender;
  kind: "message" | "system" | "error" | "seen";
  to: string[];
  text: string;
  requests: string[];
  /** AIs this message proposes adding to the council (from ADD_AI: lines). */
  add_ai: string[];
  /** Provider-reported counts for the AI turn that produced this event. */
  usage?: TokenUsage | null;
  /** Files the human attached. */
  attachments?: Attachment[];
  /** Message ids handed to this event's sender. Present only on persisted read receipts. */
  seen?: string[];
  /** Transport or bridge the message arrived through (e.g. "Signal"), if not sent directly in-app. */
  via?: string | null;
  /** Local journal event that generated a command or MCP result. */
  trigger?: string | null;
  /** Canonical origin identity for a message or receipt imported from a linked computer. */
  source_event?: string | null;
  /** Private routing context recorded for a message from a phone bridge. */
  signal_group?: string | null;
}

/** A file attached to a message; Consilium keeps its own copy in the conversation's folder. */
export interface Attachment {
  name: string;
  path: string;
  /** "image", "pdf", "text" (including text read out of Word and other documents), or "file". */
  kind: string;
  size: number;
  text_path?: string | null;
}

export interface AttachmentPreview {
  kind: "image" | "text";
  /** Data URL for an image, inert plain text for a document. */
  content: string;
  truncated: boolean;
}

export interface Conversation {
  id: string;
  title: string;
  created: number;
  /** Set when this chat was mirrored from its owning computer. */
  mirrored_at?: number;
  updated: number;
  /** Project folder the AIs may work in, subject to each AI's access level. */
  workspace: string | null;
}

/** Per-chat evidence from authenticated reconciliation, rather than transport connectivity alone. */
export interface ConversationSyncStatus {
  shared: boolean;
  connected: boolean;
  synced: boolean;
}

/** The canonical newest chat chosen after linked computers finish reconnect reconciliation. */
export interface ReconnectFocus {
  conversation: string;
  updated: number;
}

/** Device reconnect and its bounded chat/task catch-up lifecycle. */
export interface ReconnectSyncStatus {
  node: string;
  peer: string;
  phase: "syncing" | "slow" | "waiting" | "complete" | "failed";
  detail: string;
}

/** How much an AI may do in a conversation's project folder. */
export type Access = "chat" | "read" | "edit" | "own" | "unrestricted";

export interface Council {
  members: string[];
  local_ai_favorite?: string | null;
  local_ai_fallback_order?: string[];
  auto_local_backup?: boolean;
  local_backup_min_free_ram_mb?: number;
  local_backup_cloud_below_percent?: number;
  access: Record<string, Access>;
  default_workspace: string | null;
  default_access: Access;
  /** Show codex-reset.com's unofficial forecast of the next global Codex reset. */
  reset_forecast?: boolean;
  /** Exact admin or install commands the human chose to always allow on this computer. */
  saved_grants?: string[];
  /** Start another round automatically when a turn ends with tasks still open (on unless turned off). */
  auto_continue?: boolean;
  /** Full-capacity AIs work in their own git worktree (branch `consilium/<id>`). */
  isolate_agents?: boolean;
  /** Command boxes from a Full-capacity AI run on their own on this computer (admin and installs still wait). */
  auto_run_commands?: boolean;
  /** A newer staged build installs by itself and Consilium restarts into it (on unless turned off). */
  auto_install_updates?: boolean;
  /** Keep recognized publisher-managed AI CLIs current and restart when idle. */
  auto_update_agent_clis?: boolean;
  /** Local models get short instructions and a check that keeps them on the request (on unless turned off). */
  local_focus?: boolean;
  /** Run the built-in SwitchBlade on ordinary local turns by default. */
  super_harness?: boolean;
  /** Version compiled into the running native app, independent of screen updates. */
  super_harness_version?: string;
  /** Install newer SwitchBlade releases by themselves, apart from Consilium's own updates. */
  auto_update_switchblade?: boolean;
  /** Consilium runs the project's checks when a local AI reports its work finished (on unless turned off). */
  local_checks?: boolean;
  /** AIs get an extract of the project's memory files and can add to them (on unless turned off). */
  project_memory?: boolean;
  /** How local AIs work on a request unless it starts with /plan, /debug or /code (code unless changed). */
  local_mode?: "code" | "plan" | "debug";
  /** Hand-overs from local AIs are logged for fine-tuning offline (off unless turned on). */
  handover_log?: boolean;
  /** Every turn a local AI takes is logged on this computer, to review how it did (on unless turned off). */
  local_work_log?: boolean;
  /** A local model's server is asked to hold its replies to a fixed shape (off unless turned on). */
  live_replies?: boolean;
  guides_on_demand?: boolean;
  short_history?: boolean;
  local_shaped_replies?: boolean;
  /** Local models that can think before they answer do so (on unless turned off). */
  local_thinking?: boolean;
  /** Messages are also found by what they are about, with a model on this computer (off unless turned on). */
  meaning_search?: boolean;
  /** How long each cloud AI's turn took is logged on this computer, for the scorecard (on unless turned off). */
  cloud_turn_log?: boolean;
}

/** The local work log, as the Local AIs window is given it. */
export interface LocalWorkLogView {
  /** Whether turns are being logged now. */
  on: boolean;
  /** Turns in the log; `entries` holds the newest of them. */
  kept: number;
  /** Newest first. Only the first `detailed` carry their thinking. */
  entries: LocalWorkTurn[];
  detailed: number;
}

export const ACCESS_LEVELS: { id: Access; name: string; note: string }[] = [
  { id: "chat", name: "Chat only", note: "Sees only the conversation. No files, no tools." },
  { id: "read", name: "Read project", note: "Can read files in the conversation's project folder." },
  { id: "edit", name: "Edit project", note: "Can read and edit files in the project folder. No shell commands." },
  { id: "own", name: "Full (its own settings)", note: "Uses the AI app's approved tools, including the host's native shell. Administrator/root commands still need a fresh, exact REQUEST and normal OS authentication." },
  { id: "unrestricted", name: "Unrestricted", note: "Runs native PowerShell/Command Prompt on Windows or shells on macOS/Linux, installs software and changes files. Administrator/root elevation still needs a one-command REQUEST." },
];

export interface AgentInfo {
  id: string;
  name: string;
  company: string;
  member: boolean;
  access: Access;
  transport: string;
  local_model?: boolean;
  ollama_tag?: string;
  red_team?: string;
  /** An AI the person added themselves (it can be deleted). */
  custom?: boolean;
  tool: string;
  available: boolean;
  signed_in: boolean | null;
  version: string | null;
  /** Latest release on this exact installation's publisher channel, when identifiable. */
  latest_version?: string | null;
  /** True only when the publisher release is newer than this installed CLI. */
  update_available?: boolean;
  /** Release channel checked, or the owner of an installation Consilium must not replace. */
  update_source?: string | null;
  /** Bounded explanation when an identified release channel could not be checked. */
  update_check_error?: string | null;
  path: string | null;
  /** Filled in separately from `api.usage()`, since usage probes are slow. */
  usage?: UsageStatus | null;
  hint: string;
  /** When it ran out of usage: the time (ms since the epoch) its limit resets. */
  benched_until?: number | null;
  /** Whether that time came from the AI's own tool, not Consilium's retry guess. */
  reset_known?: boolean;
  /** A lowest-tier Gemini trial is allowed despite the shared meter showing zero. */
  gemini_lowest_retry?: boolean;
  /** The model chosen in its council box (#29); null means the CLI's own default. */
  model?: string | null;
  /** For a local model on this computer: "on", "off" (the default) or "starting". */
  local_power?: "on" | "off" | "starting" | null;
}

export interface OllamaDown {
  since: number;
  ais: { id: string; name: string }[];
  /** Its program is on this computer, so it can be started from here. */
  installed: boolean;
  /** It answers again, but its AIs were switched off when it ended. */
  running: boolean;
}

export interface OllamaDiagnosis {
  facts: [string, string][];
  steps: string[];
  log: string[];
}

export interface LocalPowerReport {
  id: string;
  state: "on" | "off" | "starting";
  freed: string[];
  need_mb: number;
  available_mb: number;
  short_by_mb: number | null;
  top_apps: string[];
  detail: string;
}

/** One local AI's result when the council's Local AIs divider turns them all on or off. */
export interface LocalPowerOutcome {
  id: string;
  name: string;
  state: "on" | "off" | "starting";
  detail: string;
}

/** One model in an AI's council-box picker (#29). */
export interface ModelChoice {
  id: string;
  name: string;
}

export interface UsageWindow {
  label: string;
  remaining_percent: number;
  /** When this limit resets (ms since the epoch), if the provider says. */
  resets_at?: number | null;
}

/** The limits of the model in use, or of the AI's whole plan. */
export interface UsageMeterInfo {
  /** The model's name, or the AI's. */
  label: string;
  remaining_percent: number;
  windows: UsageWindow[];
  /** The model has no limit of its own and draws on the overall one. */
  shared: boolean;
}

export interface UsageStatus {
  /** Lowest remaining applicable limit; this is the window that will stop the AI first. */
  remaining_percent: number;
  windows: UsageWindow[];
  /** The model in use (changes when the AI is switched to another model). */
  model?: UsageMeterInfo | null;
  /** The AI's whole plan, across its models. */
  overall?: UsageMeterInfo | null;
  /** Usage resets granted to the account and not yet used, when its CLI reports them. */
  resets_available?: number | null;
}


/** codex-reset.com's unofficial forecast of the next global Codex usage reset. */
export interface ResetForecast {
  chance_24h: number | null;
  chance_48h: number | null;
  confidence: string | null;
  last_reset_at: number | null;
  official: string | null;
  fetched_at: number;
}

export const FORECAST_SITE = "https://codex-reset.com/";

/** claude-resets.com's history of announced Claude Code usage resets (history, not a forecast; CC BY 4.0). */
export interface ClaudeResetHistory {
  last_reset_at: number | null;
  last_reset_scope: string | null;
  last_reset_url: string | null;
  reset_count: number | null;
  mean_gap_days: number | null;
  banked: { date: number | null; scope: string | null; usable_until: number | null }[];
  fetched_at: number;
}

export const CLAUDE_RESETS_SITE = "https://claude-resets.com/";

/** The `consilium` terminal command. */
export interface CliInstall {
  installed: boolean;
  path: string;
  command: string;
  note: string;
}

/** Progress of the in-app Signal setup. The full phone number is never included. */
export interface SignalSetupState {
  phase: "idle" | "linking" | "starting" | "verifying" | "verified" | "failed";
  link_uri: string | null;
  code: string | null;
  detail: string;
  device_name: string;
}

export interface MessagingSetup {
  enabled: boolean;
  endpoint: string;
  /** Masked, e.g. "•••• 4821"; empty when no number is saved. */
  account_hint: string;
  allowed_acis: string[];
  auto_forward_decisions: boolean;
  signal_cli: string | null;
  can_install: boolean;
  /** The password-free background install is running. */
  install_running: boolean;
  /** Why the last background install stopped, if it failed. */
  install_error: string | null;
  config_path: string;
}

export interface MessagingChange {
  enabled: boolean;
  /** null keeps the saved number. */
  account: string | null;
  endpoint: string;
  allowed_acis: string[];
  auto_forward_decisions: boolean;
}

export interface ConnectorStatus {
  id: string;
  name: string;
  /** "off" = not set up, "ok" = answered the last check, "down" = set up but not answering. */
  state: "off" | "ok" | "down";
  detail: string;
}

export interface SignalRelayStatus {
  state: "available" | "unavailable" | "multiple";
  peer: { node_id: string; name: string } | null;
  candidate_count: number;
  valid_for_ms: number;
  local_direct_active: boolean;
}

export interface SystemPressure {
  percent: number;
  cpu_percent: number;
  memory_percent: number;
  cores: number;
  total_memory_mb: number;
  available_memory_mb?: number;
  label: string;
  hardware_profile: "conservative" | "balanced" | "performance";
  adaptive_mode: "eco" | "balanced" | "full";
  recommended_parallel_agents: number;
  /** Per-AI share of the PC (0-100), keyed by agent id; only AIs with a running process appear. */
  agents?: Record<string, number>;
}

/** Read-only process sample from the selected computer's pressure sampler. */
export interface ProcessInventoryRow {
  pid: number;
  parent_pid: number | null;
  name: string;
  start_time_secs: number | null;
  cpu_percent: number | null;
  cpu_interval_ms: number | null;
  memory_bytes: number | null;
  io_read_bytes: number | null;
  io_write_bytes: number | null;
  io_interval_ms: number | null;
  status: string | null;
}

export interface ProcessInventory {
  generation: number;
  sampled_at_ms: number;
  interval_ms: number | null;
  io_scope: "all_io" | "disk_io";
  /** An older or unsupported host omits this capability. */
  supports_stop?: boolean;
  supports_policy?: boolean;
  policy_rules?: ExecutablePolicyRule[];
  processes: ProcessInventoryRow[];
}

export type ProcessTarget = Pick<ProcessInventoryRow, "pid" | "name"> & { start_time_secs: number };
export type ProcessStopResult =
  | { state: "stop_result"; outcome: "stopped" | "stop_requested"; receipt_id: string }
  | { state: "declined" }
  | { state: "failed"; detail: string };

export type PolicyDecision = "allow" | "block";
export type PolicyAction = PolicyDecision | "undo";
export interface ExecutablePolicyRule {
  executable: { key: string; name: string };
  decision: PolicyDecision;
  previous: PolicyDecision | null;
  revision: number;
  last_enforcement: string | null;
}
export type PolicySubject = { kind: "process"; target: ProcessTarget } | { kind: "rule"; key: string; revision: number };
export type ProcessPolicyResult =
  | { state: "policy_result"; rule: ExecutablePolicyRule | null; receipt_id: string }
  | { state: "declined" }
  | { state: "failed"; detail: string };

/** Wi-Fi link quality for the sidebar bar; percent is 0-100 (red below 25, green above 75). */
export interface WifiStatus {
  connected: boolean;
  percent: number;
  rssi_dbm?: number | null;
  link_mbps?: number | null;
  ethernet?: { connected: boolean; link_mbps?: number | null } | null;
  recovery_detail?: string;
  ethernet_recovery_detail?: string;
}

export interface EthernetRecoveryStatus {
  supported: boolean;
  installed: boolean;
  needs_cleanup: boolean;
  detail: string;
  adapters?: { id: string; label: string }[];
}

/** Authenticated capacity report from one linked computer. */
export type PeerResourceReport = {
  computer?: string;
  os?: string;
  build_arch?: string;
  free_disk_bytes?: number;
  total_disk_bytes?: number;
  cpu_percent?: number;
  memory_percent: number;
  cores?: number;
  total_memory_mb?: number;
  available_memory_mb?: number;
  tools?: string[];
  updated_at: number;
  supports_request_id?: boolean;
  request_id?: string | null;
  model_capabilities?: { agent: string; model: string; runner: string }[];
};

export interface TokenUsage {
  input_tokens: number;
  output_tokens: number;
  cache_read_tokens: number;
  cache_creation_tokens: number;
  thinking_tokens: number;
  total_tokens: number;
  /** Provider-measured rate for one final reply, in thousandths of a token per second. */
  output_rate_milli?: number;
}

export interface TokenUsageReport {
  conversation: Record<string, TokenUsage>;
  today: Record<string, TokenUsage>;
}

export interface CheckResult {
  id: string;
  name: string;
  ok: boolean;
  ms: number;
  detail: string;
}

export interface TurnState {
  conversation: string;
  state: "running" | "idle";
  agent: string | null;
  /** Every AI working on an answer right now; they answer at the same time. */
  agents?: string[];
  round: number;
  rounds: number;
}

/** Live provider telemetry. Observable phases/tool actions only; never hidden reasoning text. */
export interface AgentActivity {
  conversation: string;
  agent: string;
  kind: "preparing" | "planning" | "thinking" | "reading" | "researching" | "coding" | "running" | "tool" | "delegating" | "reporting" | "working" | string;
  label: string;
  detail: string;
  started_at: number;
  updated_at: number;
  /** Completed steps from the AI's reported plan; absent when no plan is available. */
  progress?: { completed: number; total: number; current_task?: string };
}

/** What one AI has written so far of the answer it is working on (src-tauri/src/draft.rs). An
 *  empty text takes it away. Never saved, synced or acted on. */
export interface AgentDraft {
  conversation: string;
  agent: string;
  text: string;
}

/** A running turn as the window should show it (src-tauri/src/live_turns.rs). */
export interface LiveTurn {
  turn: TurnState;
  /** The newest activity of each AI still answering. */
  activities: AgentActivity[];
  /** What each of them has written so far, where it says. */
  drafts: AgentDraft[];
}

/** One paired computer, as the direct link sees it (src-tauri/src/link.rs). */
export type LinkPeer = {
  node_id: string;
  name: string;
  connected: boolean;
  supports_lan_notes?: boolean;
  /** The address in use, e.g. "192.168.1.20:8470"; the fastest answering route wins. */
  route: string | null;
  route_evidence?: RouteEvidence | null;
  local_interface?: string | null;
  rtt_ms: number | null;
  last_seen_ms: number | null;
  /** Packets sent but not yet acknowledged; re-sent when the link comes back. */
  queued: number;
  /** Rejections observed here, and the peer timestamp minus local time at the last one. */
  rejected?: number;
  last_rejection?: string | null;
  peer_clock_gap_ms?: number | null;
  /** What the AIs on that computer are answering right now, e.g. "Claude in Plans". */
  activity: string[];
  /** Structured current activities, including task-plan progress; omitted by older peers. */
  work_activities?: AgentActivity[];
  /** Its project folder's git state, e.g. "consilium-ai · main · 2 changed". */
  git: string | null;
  /** The Consilium build it runs; absent from computers on older versions. */
  build?: Build | null;
  /** Every AI on both computers and whether it has heard, and been heard by, the other side. */
  handshake?: AiHandshake[];
  /** Known candidate routes (wired Ethernet, Wi-Fi, direct cable) for failover. */
  addrs: string[];
};

/** Last host-confirmed result of a linked per-chat switch, or null while pending. */
export type LinkedAiSwitchState = { node: string; agent: string; on: boolean; id: string; applied: boolean | null; needs_new_request?: boolean };

export type LanNote = { id: string; source: string; text: string; sent_at: number };

export type RouteEvidence =
  | { kind: "tcp"; local_addr: string; remote_addr: string; local_interface: string | null }
  | { kind: "bluetooth_rfcomm"; local_adapter: string; remote_device: string; service_uuid: string; channel: number };
export type BluetoothStatus = { supported: boolean; enabled: boolean; endpoint: string | null; detail: string };
export type BluetoothPairingStatus = {
  attempt_id: string;
  node_id: string;
  peer_name: string;
  challenge_id: string | null;
  state: "starting" | "awaiting_code" | "confirming" | "paired" | "cancelled" | "expired" | "failed";
  code: string | null;
  remaining_ms: number;
  authenticated: boolean;
  remembered: boolean;
  detail: string;
};

export type RouteTest = {
  addr: string;
  kind: string;
  reachable: boolean;
  rtt_ms?: number;
  authenticated_ms?: number | null;
  local_ip?: string | null;
  local_interface?: string | null;
  route_evidence?: RouteEvidence | null;
  status: string;
};

export type ProbeSource = { address: string; interface: string };
export type NetworkDisplayKind = "tv" | "monitor" | "tablet" | "computer" | "other";
export type NetworkDisplayMethod = "moonlight" | "miracast" | "other";
/** A TV, monitor or other screen used as an extra display for this computer over the network. */
export type NetworkDisplay = { id: string; name: string; kind: NetworkDisplayKind; host: string; method: NetworkDisplayMethod };
export type NetworkDisplayReach = { id: string; reachable: boolean; open_ports: number[]; note: string };
export type NetworkDisplayHost = {
  os: string;
  sunshine: string | null;
  sunshine_running: boolean;
  /** `null` when this platform isn't checked. */
  virtual_display: boolean | null;
  sunshine_web: string;
  advice: string[];
};
export type EnvironmentAudit = {
  platform: string;
  architecture: string;
  project_set: boolean;
  git_summary: string | null;
  dependencies: {
    name: string;
    requested: string;
    locked: string | null;
    installed: string | null;
    lockfile_matches: boolean | null;
  }[];
  dependency_note: string | null;
  tools: [string, boolean][];
  ollama_models: string[];
  ollama_note: string | null;
};
export type TransferPath = { source: string | null; endpoint: string };
export type TransferTrial = {
  overlap_ms: number | null;
  distinct_receiver_interfaces: boolean;
  compute_routes?: { primary_ip: number | null; additional_ip: number[]; bluetooth_control: number | null };
  paths: {
    source: ProbeSource | null;
    route_evidence?: RouteEvidence | null;
    endpoint: string;
    receipts: { bytes: number; sha256: string; receiver_ip: string | null; receiver_interface?: string | null; route_evidence?: RouteEvidence | null; received_ms: number }[];
    median_probe_ms?: number | null;
    error: string | null;
  }[];
};

export type PeerTestReport = {
  node_id: string;
  name: string;
  connected: boolean;
  active_route: string | null;
  handshake_ok: boolean;
  rtt_ms: number | null;
  routes: RouteTest[];
  source?: ProbeSource | null;
  queued_outgoing: number;
  summary: string;
};

export type BackupWifiProfile = { interface_id: string; name: string };
export type BackupWifiOption = { profile: BackupWifiProfile; adapter: string };

export type LinkStatus = {
  enabled: boolean;
  node_id: string;
  name: string;
  port: number;
  /** This computer's addresses, to type on the other computer if needed. */
  addrs: string[];
  pairing_code_expires_ms: number | null;
  peers: LinkPeer[];
  error: string | null;
  /** Durable peer packets waiting for the serialized local conversation/UI worker. */
  sync_pending?: number;
  /** Age of the oldest pending packet; the engine restarts if this worker stays stuck. */
  sync_oldest_ms?: number;
  /** The build this computer runs, and what it is doing to match the newest linked computer. */
  build?: Build;
  follow?: FollowStatus;
};

/** The communication stress test with one linked computer (src-tauri/src/link.rs). */
export type StressReport = {
  node_id: string;
  computer: string;
  routes: { addr: string; kind: string; ok: boolean; ms: number | null; requested_source?: string | null; local_interface?: string | null; local_addr?: string | null; route_evidence?: RouteEvidence | null; detail: string }[];
  restored: StressReport["routes"][number] | null;
};

/** One AI's side of the handshake with a linked computer (src-tauri/src/link.rs). */
export type AiHandshake = {
  ai: string;
  side: "here" | "there";
  /** How the AIs on the other computer address it, e.g. "@claude-lukes-mbp". */
  handle: string;
  /** It has read a message from an AI on the other computer and answered. */
  reads: boolean;
  /** An AI on the other computer has read one of its messages and answered. */
  read: boolean;
};

export type AiHandshakeTestReport = {
  handshake: AiHandshake[];
  route: string;
  route_evidence: RouteEvidence | null;
  restored: StressReport["routes"][number] | null;
};

/** A Consilium build (src-tauri/src/build_id.rs): two builds of one version differ in `number`. */
export type Build = {
  version: string;
  /** Commits in its history, so it only grows; 0 when unknown. */
  number: number;
  /** Short commit id, with "+dirty" when built with uncommitted changes. */
  commit: string;
};

/** Keeping this computer on the newest build a linked computer runs (src-tauri/src/follow.rs). */
export type FollowStatus = {
  state: "idle" | "waiting" | "preparing" | "staged" | "failed";
  target: string | null;
  from: string | null;
  detail: string | null;
};

export type OfflineUpdateStatus = {
  pending: number;
  publishing: number;
  published: number;
  failed: number;
  items: {
    commit: string;
    branch: string;
    state: "pending" | "publishing" | "published" | "failed" | string;
    detail: string;
    pr_url: string | null;
  }[];
  error: string | null;
};

/** e.g. "0.3.37 #812 (76debf3a1b2c)", or the version alone when the rest is unknown. */
export function buildLabel(b: Build): string {
  if (!b.number) return b.version;
  return `${b.version} #${b.number}${b.commit ? ` (${b.commit})` : ""}`;
}

/** How `b` stands against `mine`: same version compares by build number (see build_id.rs). */
export function buildCompare(b: Build, mine: Build): "newer" | "older" | "same" {
  const parse = (v: string) => v.split(/[.+-]/).map(Number).filter((n) => Number.isInteger(n));
  const [x, y] = [parse(b.version), parse(mine.version)];
  for (let i = 0; i < Math.max(x.length, y.length); i++) {
    if ((x[i] ?? -1) !== (y[i] ?? -1)) return (x[i] ?? -1) > (y[i] ?? -1) ? "newer" : "older";
  }
  if (b.number === mine.number) return "same";
  return b.number > mine.number ? "newer" : "older";
}

const appApi = {
  /** Where Aurelia's scene bus is and its token, or null when Aurelia is not running here. */
  aureliaSceneBus: () => invoke<{ url: string; token: string } | null>("aurelia_scene_bus"),
  agents: () => invoke<AgentInfo[]>("agents_status"),
  /** null while the startup inbox replay runs; afterwards the conversations it added to. */
  inboxReplayResult: () => invoke<string[] | null>("inbox_replay_result"),
  /** Keys (`eventId#index`) of command boxes running in this conversation, including auto-run ones. */
  runningCommands: (conversation: string) => invoke<string[]>("running_commands", { conversation }),
  /** Remaining plan usage per council member id; members that don't report it are absent. */
  usage: () => invoke<Record<string, UsageStatus>>("agents_usage"),
  list: () => invoke<Conversation[]>("list_conversations"),
  /** Messages on this computer that hold every word of the query, grouped by conversation. */
  searchConversations: (query: string) => invoke<SearchOutcome>("search_conversations", { query }),
  /** Messages about what the query is about. Asks the chosen model on this computer; nothing with the switch off. */
  searchByMeaning: (query: string) => invoke<MeaningFound>("search_by_meaning", { query }),
  meaningStatus: () => invoke<MeaningStatus>("meaning_status"),
  setMeaningSearch: (on: boolean) => invoke<void>("set_meaning_search", { on }),
  /** Models on this computer that could be used for it. Reads lists only. */
  findMeaningModels: () => invoke<MeaningModel[]>("find_meaning_models"),
  /** Tries the model with a short test text first; fails with a reason when it cannot be used. */
  chooseMeaningModel: (server: string, model: string) => invoke<MeaningStatus>("choose_meaning_model", { server, model }),
  /** Until it is continued or Consilium restarts. */
  pauseMeaningIndex: (paused: boolean) => invoke<void>("pause_meaning_index", { paused }),
  /** Deletes the index and turns the switch off. Call only after the human confirmed it. */
  deleteMeaningIndex: () => invoke<void>("delete_meaning_index"),
  create: () => invoke<Conversation>("new_conversation"),
  load: (id: string) => invoke<ChatEvent[]>("load_conversation", { id }),
  /** Token totals for one conversation and across all conversations since local midnight. */
  tokenUsage: (id: string, dayStart: number) => invoke<TokenUsageReport>("token_usage_report", { id, dayStart }),
  rename: (id: string, title: string) => invoke<Conversation>("rename_conversation", { id, title }),
  remove: (id: string) => invoke<void>("delete_conversation", { id }),
  prepareRemoveAll: (operationId: string) =>
    invoke<{ peers: { id: string; name: string }[] }>("prepare_delete_all_conversations", { operationId }),
  removeAll: (operationId: string) => invoke<number>("delete_all_conversations", { operationId }),
  /** Deletes one of the human's messages: the AIs stop seeing it and unfinished tasks it started are dropped. */
  removeMessage: (id: string, event: string) => invoke<void>("delete_message", { id, event }),
  exportMarkdown: (id: string) => invoke<string>("export_markdown", { id }),
  saveMaterial: (path: string, content: string) => invoke<void>("save_material", { path, content }),
  openExternalUrl: (url: string) => invoke<void>("open_external_url", { url }),
  setVoice: (id: string, on: boolean) => invoke<ChatEvent>("set_voice", { id, on }),
  /** Sent while the AIs are answering, the message joins the running turn; it never stops it. */
  send: (
    id: string, text: string, targets: string[], rounds: number,
    interrupt = false, attachments: Attachment[] = [], useLocalFallback?: boolean, requestKey?: string,
  ) => invoke<ChatEvent>("send_message", { id, text, targets, rounds, interrupt, attachments, useLocalFallback, requestKey }),
  /** Saves files (by path) for the next message; Consilium keeps its own copies. */
  attachFiles: (id: string, paths: string[]) => invoke<Attachment[]>("attach_files", { id, paths }),
  /** Saves pasted file contents (a screenshot, say) for the next message. */
  attachData: (id: string, name: string, data: number[]) => invoke<Attachment>("attach_data", { id, name, data }),
  attachClipboardImage: (id: string) => invoke<Attachment | string>("attach_clipboard_image", { id, defer: true }),
  finishClipboardImage: (id: string, ticket: string, save: boolean) => invoke<Attachment | null>("finish_clipboard_image", { id, ticket, save }),
  openAttachment: (id: string, attachment: Attachment) => invoke<void>("open_attachment", { id, attachment }),
  previewAttachment: (id: string, attachment: Attachment) => invoke<AttachmentPreview>("preview_attachment", { id, attachment }),
  /** Opens an installed app by name, after the human confirms a spoken "open <app>". */
  openApp: (name: string) => invoke<void>("open_app", { name }),
  /** Runs command box `index` of AI message `eventId` once; its output goes to that AI as your message. */
  linkDiscoverLan: (includeLegacy = true) => invoke<string[]>("link_discover_lan", { includeLegacy }),
  linkStatus: () => invoke<LinkStatus>("link_status"),
  linkFirewallRules: (allow?: boolean) => invoke<"absent" | "incomplete" | "saved">("link_firewall_rules", { allow }),
  linkBackupWifi: () => invoke<BackupWifiProfile | null>("link_backup_wifi"),
  linkBackupWifiProfiles: () => invoke<BackupWifiOption[]>("link_backup_wifi_profiles"),
  linkSetBackupWifi: (profile: BackupWifiProfile | null) => invoke<void>("link_set_backup_wifi", { profile }),
  conversationSyncStatus: () => invoke<Record<string, ConversationSyncStatus>>("get_conversation_sync_status"),
  bluetoothStatus: () => invoke<BluetoothStatus>("bluetooth_status"),
  bluetoothSetEnabled: (enabled: boolean) => invoke<BluetoothStatus>("bluetooth_set_enabled", { enabled }),
  bluetoothPairingBegin: (nodeId: string) => invoke<BluetoothPairingStatus>("bluetooth_pairing_begin", { nodeId }),
  bluetoothPairingStatus: (attemptId: string) => invoke<BluetoothPairingStatus>("bluetooth_pairing_status", { attemptId }),
  bluetoothPairingConfirm: (attemptId: string, challengeId: string, code: string) =>
    invoke<BluetoothPairingStatus>("bluetooth_pairing_confirm", { attemptId, challengeId, code }),
  bluetoothPairingCancel: (attemptId: string) => invoke<BluetoothPairingStatus>("bluetooth_pairing_cancel", { attemptId }),
  linkSetEnabled: (on: boolean) => invoke<LinkStatus>("link_set_enabled", { on }),
  /** Shows a one-time 6-digit code (valid 5 minutes, 3 tries) and turns the link on. */
  linkPairHost: () => invoke<{ code: string; expires_ms: number }>("link_pair_host"),
  linkPairCancel: () => invoke<void>("link_pair_cancel"),
  linkPairJoin: (address: string, code: string) => invoke<LinkPeer>("link_pair_join", { address, code }),
  linkUnpair: (nodeId: string) => invoke<LinkStatus>("link_unpair", { nodeId }),
  linkProbeSources: () => invoke<ProbeSource[]>("link_probe_sources"),
  linkTestPeer: (nodeId: string, source?: string, endpoints?: string[]) => invoke<PeerTestReport>("link_test_peer", { nodeId, source, endpoints }),
  linkTransferTrial: (nodeId: string, paths: TransferPath[]) => invoke<TransferTrial>("link_transfer_trial", { nodeId, paths }),
  linkTestAiHandshake: (nodeId: string) => invoke<AiHandshake[]>("link_test_ai_handshake", { nodeId }),
  linkTestAiHandshakeSelected: (nodeId: string, endpoint: string, source?: string) =>
    invoke<AiHandshakeTestReport>("link_test_ai_handshake_selected", { nodeId, endpoint, source }),
  linkAddPeerRoute: (nodeId: string, address: string) =>
    invoke<string[]>("link_add_peer_route", { nodeId, address }),
  linkRefreshRoutes: (nodeId: string) =>
    invoke<string[]>("link_refresh_routes", { nodeId }),
  linkInbox: () => invoke<unknown[]>("link_inbox"),
  linkSend: (payload: unknown) => invoke<string>("link_send", { payload }),
  linkLanNotes: () => invoke<LanNote[]>("link_lan_notes"),
  linkSendLanNote: (nodeId: string, text: string) => invoke<string>("link_send_lan_note", { nodeId, text }),
  /** Everything waiting for the person, in every conversation on this computer. */
  waitingApprovals: () => invoke<WaitingApprovals>("waiting_approvals"),
  catchUpSince: (since: number) => invoke<CatchUp>("catch_up_since", { since }),
  /** Jobs done while the person is away (src-tauri/src/night_shift.rs). `clock`: minutes ahead of UTC. */
  nightShift: (clock: number) => invoke<NightShift>("night_shift", { clock }),
  /** What the project's own to-do lists still have open. */
  nightItems: (id: string) => invoke<NightItem[]>("night_items", { id }),
  nightSettings: (id: string, settings: NightSettings, clock: number) => invoke<void>("night_settings", { id, settings, clock }),
  nightAdd: (id: string, title: string, detail: string, doneWhen: string[], key: string | null) => invoke<void>("night_add", { id, title, detail, doneWhen, key }),
  nightJob: (job: string, action: NightAction) => invoke<void>("night_job", { job, action }),
  /** What one job changed, as a Git patch. */
  nightChanges: (job: string) => invoke<{ patch: string; cut: boolean }>("night_changes", { job }),
  nightRun: (on: boolean) => invoke<void>("night_run", { on }),
  nightForgetLessons: () => invoke<void>("night_forget_lessons"),
  /** One job with a checked end (src-tauri/src/mission.rs), newest first. */
  missions: (id: string, handoffTo?: string) => invoke<Mission[]>("missions", { id, handoffTo }),
  startMission: (id: string, goal: string, doneWhen: string[], targets: string[], resumeFrom?: [string, string]) => invoke<Mission>("start_mission", { id, goal, doneWhen, targets, resumeFrom }),
  stopMission: (id: string) => invoke<void>("stop_mission", { id }),
  /** Puts back the files an ended mission changed, except those edited since. */
  undoMission: (id: string, mission: string) => invoke<MissionUndone>("undo_mission", { id, mission }),
  runCommand: (id: string, eventId: string, index: number) => invoke<ChatEvent>("run_command", { id, eventId, index }),
  /** Opens the native window picker for a stored action. Approval is made in the picker. */
  runComputerControl: (id: string, eventId: string, index: number) => invoke<ChatEvent>("run_computer_control", { id, eventId, index }),
  runEditedCommand: (id: string, eventId: string, index: number, editedCode: string) =>
    invoke<ChatEvent | null>("run_edited_command", { id, eventId, index, editedCode }),
  /** Runs a linked computer's AI's box here, after the native review. Null when cancelled there. */
  runLinkedCommand: (id: string, eventId: string, index: number) =>
    invoke<ChatEvent | null>("run_linked_command", { id, eventId, index }),
  /** Shows the system file picker; returns the chosen files. */
  pickFiles: async (): Promise<string[]> => {
    const r = await openDialog({ multiple: true, directory: false, title: "Attach files" });
    return Array.isArray(r) ? r : typeof r === "string" ? [r] : [];
  },
  stop: (id: string) => invoke<boolean>("stop", { id }),
  /** The Stop button; with `everywhere`, Stop all. */
  stopChat: (id: string, everywhere: boolean) => invoke<StopState>("stop_chat", { id, everywhere }),
  stopState: (id: string) => invoke<StopState>("chat_stop_state", { id }),
  /** Lets an AI that ran out of usage be asked again now. */
  unbench: (agent: string) => invoke<void>("unbench", { agent }),
  running: () => invoke<string[]>("running"),
  /** Who is answering in a conversation right now and what each AI is doing; null when its AIs
   *  aren't working. Turn and activity updates are sent only once, so a window that opens the
   *  conversation later (or was still loading after a restart) asks for them here. */
  liveTurn: (id: string) => invoke<LiveTurn | null>("live_turn", { id }),
  /** The forecast of the next global Codex reset, when that setting is on. */
  resetForecast: () => invoke<ResetForecast | null>("reset_forecast"),
  setResetForecast: (on: boolean) => invoke<void>("set_reset_forecast", { on }),
  /** claude-resets.com's history of Claude Code resets, when the reset-forecast setting is on. */
  claudeResetHistory: () => invoke<ClaudeResetHistory | null>("claude_reset_history"),
  setAutoContinue: (on: boolean) => invoke<void>("set_auto_continue", { on }),
  setIsolateAgents: (on: boolean) => invoke<void>("set_isolate_agents", { on }),
  setAutoRunCommands: (on: boolean) => invoke<void>("set_auto_run_commands", { on }),
  setSuperHarness: (on: boolean) => invoke<void>("set_super_harness", { on }),
  setAutoUpdateSwitchblade: (on: boolean) => invoke<void>("set_auto_update_switchblade", { on }),
  /** The SwitchBlade that answers now, and how its own updates stand. */
  switchbladeStatus: () => invoke<SwitchbladeStatus>("switchblade_status"),
  /** Installs a newer SwitchBlade release now. No restart is needed. */
  checkSwitchbladeUpdate: () => invoke<SwitchbladeStatus>("check_switchblade_update"),
  setLocalFocus: (on: boolean) => invoke<void>("set_local_focus", { on }),
  setLocalChecks: (on: boolean) => invoke<void>("set_local_checks", { on }),
  setProjectMemory: (on: boolean) => invoke<void>("set_project_memory", { on }),
  setLocalMode: (mode: "code" | "plan" | "debug") => invoke<void>("set_local_mode", { mode }),
  setHandoverLog: (on: boolean) => invoke<void>("set_handover_log", { on }),
  setLocalWorkLog: (on: boolean) => invoke<void>("set_local_work_log", { on }),
  setShortHistory: (on: boolean) => invoke<void>("set_short_history", { on }),
  setGuidesOnDemand: (on: boolean) => invoke<void>("set_guides_on_demand", { on }),
  setLiveReplies: (on: boolean) => invoke<void>("set_live_replies", { on }),
  setLocalShapedReplies: (on: boolean) => invoke<void>("set_local_shaped_replies", { on }),
  setLocalThinking: (on: boolean) => invoke<void>("set_local_thinking", { on }),
  /** The newest turns local AIs took, from the log kept on this computer. */
  localWorkLog: () => invoke<LocalWorkLogView>("read_local_work_log"),
  /** Deletes that log. Call only after the human confirmed it. */
  clearLocalWorkLog: () => invoke<void>("clear_local_work_log"),
  /** Opens the folder the log is in, in the system's file manager. */
  openLocalWorkLogFolder: () => invoke<void>("open_local_work_log_folder"),
  /**
   * What each AI did on this computer since `from`, counted from the records kept here. `id` is
   * the open conversation, whose project is counted apart as well.
   */
  scorecard: (id: string | null, from: number) => invoke<ScorecardReport>("read_scorecard", { id, from }),
  setCloudTurnLog: (on: boolean) => invoke<void>("set_cloud_turn_log", { on }),
  /** Deletes the log of how long cloud AIs took. Call only after the human confirmed it. */
  clearCloudTurnLog: () => invoke<void>("clear_cloud_turn_log"),
  setAutoInstallUpdates: (on: boolean) => invoke<void>("set_auto_install_updates", { on }),
  setAutoUpdateAgentClis: (on: boolean) => invoke<void>("set_auto_update_agent_clis", { on }),
  /** True once after a linked computer announced it is updating: check GitHub now. */
  releaseCheckRequested: () => invoke<boolean>("release_check_requested"),
  /** Builds made and installed while offline, retained until their exact commits reach a PR. */
  offlineUpdateStatus: () => invoke<OfflineUpdateStatus>("offline_update_status"),
  requestPeerUpdate: () => invoke<number>("request_peer_update"),
  /** One level of folders in the workspace (`path` omitted: its top level), for the project chooser. */
  projectTree: (workspace: string | null, path?: string) => invoke<ProjectEntry[]>("project_tree", { workspace, path }),
  projectWorkspacePreview: (id: string, path: string, expectedWorkspace: string) =>
    invoke<ProjectWorkspacePreview>("project_workspace_preview", { id, path, expectedWorkspace }),
  /** Copies an open file, as it is on disk, to the place chosen in the system dialog. */
  projectWorkspaceExport: (id: string, path: string, expectedWorkspace: string, destination: string) =>
    invoke<void>("project_workspace_export", { id, path, expectedWorkspace, destination }),
  /** Lays a web pane's own page over `place`, or hides it. False: this computer needs the iframe. */
  webPanePlace: (pane: string, place: WebPanePlace | null) => invoke<boolean>("web_pane_place", { pane, place }),
  webPaneGo: (pane: string, to: "back" | "reload" | "start") => invoke<void>("web_pane_go", { pane, to }),
  /** Ends one web pane's page, or all of them. Sign-ins are kept. */
  webPaneClose: (pane: string | null) => invoke<void>("web_pane_close", { pane }),
  /** Windows only. Returns whether the window is full screen; `state` only asks. */
  fullScreen: (action: "state" | "toggle" | "exit" | "minimize" | "close") => invoke<boolean>("full_screen", { action }),
  projectWorkspaceSave: (id: string, path: string, content: string, baseRevision: string, expectedRoot: string) =>
    invoke<ProjectWorkspaceSaveResult>("project_workspace_save", { id, path, content, baseRevision, expectedRoot }),
  projectWorkspaceStageHtmlDraft: (id: string, path: string, content: string, expectedRoot: string, previewToken: string) =>
    invoke<string>("project_workspace_stage_html_draft", { id, path, content, expectedRoot, previewToken }),
  projectWorkspaceReleaseHtmlDraft: (previewToken: string, draftId: string) =>
    invoke<void>("project_workspace_release_html_draft", { previewToken, draftId }),
  projectWorkspaceShare: (id: string, path: string, expectedWorkspace: string) =>
    invoke<number>("project_workspace_share", { id, path, expectedWorkspace }),
  projectWorkspaceCopyLinked: (id: string, path: string, expectedWorkspace: string) =>
    invoke<string>("project_workspace_copy_linked", { id, path, expectedWorkspace }),
  projectWorkspaceShareSite: (id: string, address: string) =>
    invoke<void>("project_workspace_share_site", { id, address }),
  projectWorkspaceModuleGuard: (name: string) =>
    invoke<{ supported: boolean; ready: boolean }>("project_workspace_module_guard", { name }),
  projectWorkspaceModuleSource: (name: string, document: string) =>
    invoke<string>("project_workspace_module_source", { name, document }),
  projectWorkspaceReleaseModule: (name: string) =>
    invoke<void>("project_workspace_release_module", { name }),
  pickWorkspaceFile: async (workspace: string, moduleExtensions: string[] = []): Promise<string | null> => {
    const extensions = [...new Set([
      "html", "htm", "md", "markdown", "mdx", "mmd", "mermaid", "stl", "gltf", "glb", "step", "stp",
      "svg", "png", "jpg", "jpeg", "gif", "webp", "avif", "bmp", "ico",
      "txt", "json", "jsonl", "yaml", "yml", "toml", "xml", "csv", "tsv", "css", "scss", "less", "js", "mjs", "cjs", "jsx",
      "ts", "tsx", "rs", "py", "rb", "go", "java", "kt", "kts", "swift", "c", "h", "cc", "cpp", "hpp", "cs", "sh", "bash",
      "zsh", "fish", "ps1", "cmd", "bat", "sql", "graphql", "vue", "svelte", "ini", "conf", "log", "diff", "patch",
      ...moduleExtensions.map((value) => value.toLowerCase().replace(/^\./, "")).filter(Boolean),
    ])];
    const r = await openDialog({
      multiple: false,
      directory: false,
      defaultPath: workspace,
      title: "Open a project file in the workspace",
      filters: [{
        name: "Workspace previews",
        extensions,
      }],
    });
    return typeof r === "string" ? r : null;
  },
  githubProjects: (root: string) => invoke<GithubProject[]>("github_projects", { root }),
  githubAccountProjects: (workspace: string | null) =>
    invoke<GithubAccountProject[]>("github_account_projects", { workspace }),
  githubProjectCi: (github: string, branch: string) =>
    invoke<CiStatus>("github_project_ci", { github, branch }),
  /** GitHub checks for the chooser's project rows (their status dots). */
  ciStatusOf: (workspace: string, paths: string[]) => invoke<CiStatus[]>("ci_status_of", { workspace, paths }),
  /** Restarts Consilium on this computer, targeted linked computers, or all computers. */
  restartApp: (targets: string[]) => invoke<void>("restart_app", { targets }),
  /** Moves the link onto each route in turn, verifies it, and posts the results in the chat. */
  stressTestLink: (nodeId?: string, sources?: string[], endpoints?: string[]) => invoke<StressReport[]>("stress_test_link", { nodeId, sources, endpoints }),
  agentBranches: (conversation?: string) => invoke<AgentBranch[]>("agent_branches", { conversation }),
  readEnvironmentAudit: (conversation?: string) => invoke<EnvironmentAudit>("read_environment_audit", { conversation }),
  mergeAgentBranch: (repo: string, agent: string, conversation?: string) =>
    invoke<string>("merge_agent_branch", { conversation, repo, agent }),
  discardAgentBranch: (repo: string, agent: string, conversation?: string) =>
    invoke<void>("discard_agent_branch", { conversation, repo, agent }),
  /** The conversation's shared task checklist. */
  tasksGet: (id: string) => invoke<TaskBoard>("tasks_get", { id }),
  /** A change by the human; Consilium also notes it in the chat. */
  tasksApply: (id: string, op: TaskOp) => invoke<TaskBoard>("tasks_apply", { id, op }),
  tasksStagePlan: (id: string, plan: string, priority: TaskPriority) =>
    invoke<TaskPlanReceipt>("tasks_stage_plan", { id, plan, priority }),
  saveApproval: (request: string) => invoke<Council>("save_approval", { request }),
  forgetApproval: (grant: string) => invoke<Council>("forget_approval", { grant }),
  /** Settings → Tools: not-bundled tools the AIs know about, with install state and pinned commands. */
  toolCatalog: () => invoke<CatalogTool[]>("tool_catalog"),
  /** Settings → Tools → App harness: every app adapter with what was last found on this computer. */
  appHarness: () => invoke<HarnessView>("app_harness_list"),
  runCouncilHarness: (id: string, agent: string, prompt: string, local?: { workspace: string | null; access: Access }) =>
    invoke<ChatEvent>("run_council_harness", { id, agent, prompt, local }),
  /** Reads the adapters folder and looks for every app again. */
  refreshAppHarness: () => invoke<HarnessView>("app_harness_refresh"),
  /** Opens the folder the person's own adapters go in, in the system's file manager. */
  openAppHarnessFolder: () => invoke<void>("app_harness_open_folder"),
  /** Settings → Tools → MCP servers: every server of the servers file with its state, tools and log tail. */
  mcpServers: () => invoke<McpView>("mcp_servers"),
  /** Adds a server to the file or changes one. It is off afterwards. */
  saveMcpServer: (draft: McpDraft) => invoke<McpView>("mcp_server_save", { draft }),
  removeMcpServer: (name: string) => invoke<McpView>("mcp_server_remove", { name }),
  /** The person's on/off switch: on starts the server's program, off stops it. */
  switchMcpServer: (name: string, on: boolean) => invoke<McpView>("mcp_server_switch", { name, on }),
  /** Shows the servers file in the system's file manager. */
  showMcpFile: () => invoke<void>("mcp_show_file"),
  /** One MCP tool call an AI asked for, as the stored message has it, and whether it can run. */
  mcpCall: (id: string, eventId: string, index: number) => invoke<McpCallView>("mcp_call", { id, eventId, index }),
  /** The person approved the call: it is made once, and its result goes back to the AI that asked. */
  runMcpCall: (id: string, eventId: string, index: number) => invoke<ChatEvent>("run_mcp_call", { id, eventId, index }),
  denyMcpCall: (id: string, eventId: string, index: number) => invoke<ChatEvent>("deny_mcp_call", { id, eventId, index }),
  /** Optional local workflows shown by the Modules button. */
  modulesCatalog: () => invoke<ModuleCatalog>("modules_catalog"),
  pickModulePackage: async (): Promise<string | null> => {
    const r = await openDialog({
      multiple: false,
      directory: false,
      title: "Choose a signed Consilium module package",
      filters: [{ name: "Consilium module package", extensions: ["json"] }],
    });
    return typeof r === "string" ? r : null;
  },
  inspectModulePackage: (path: string) => invoke<ModulePackageInspection>("inspect_module_package", { path }),
  installModulePackage: (
    path: string,
    allowReplace: boolean,
    expected: ModulePackageInstallExpectation,
  ) => invoke<ModuleCatalog>("install_module_package", { path, allowReplace, expected }),
  removeModule: (id: string) => invoke<ModuleCatalog>("remove_module", { id }),
  modulePublishers: () => invoke<TrustedPublisher[]>("module_publishers_list"),
  addModulePublisher: (publisherId: string, keyId: string, publicKey: string, note: string) =>
    invoke<TrustedPublisher[]>("module_publisher_add", { publisherId, keyId, publicKey, note }),
  removeModulePublisher: (publisherId: string, keyId: string) =>
    invoke<TrustedPublisher[]>("module_publisher_remove", { publisherId, keyId }),
  localToolInventory: () => invoke<string[]>("local_tool_inventory"),
  /** Settings → Tools → Network displays. */
  networkDisplays: () => invoke<NetworkDisplay[]>("network_displays_list"),
  addNetworkDisplay: (name: string, kind: NetworkDisplayKind, host: string, method: NetworkDisplayMethod) =>
    invoke<NetworkDisplay[]>("network_display_add", { name, kind, host, method }),
  removeNetworkDisplay: (id: string) => invoke<NetworkDisplay[]>("network_display_remove", { id }),
  checkNetworkDisplay: (id: string) => invoke<NetworkDisplayReach>("network_display_check", { id }),
  networkDisplayHost: () => invoke<NetworkDisplayHost>("network_display_host"),
  quickSummonAvailable: () => invoke<boolean>("quick_summon_available"),
  setFloatingPrompt: (enabled: boolean) => invoke<void>("set_floating_prompt", { enabled }),
  quickPromptReceived: (id: string) => invoke<void>("quick_prompt_received", { id }),
  /** Whether the `consilium` terminal command is installed. */
  cliStatus: () => invoke<CliInstall>("cli_status"),
  installCli: () => invoke<CliInstall>("install_cli"),
  /** Asks every council member for a one-word reply, in parallel. Uses a little of each AI's allowance. */
  selfCheck: () => invoke<CheckResult[]>("self_check"),
  getCouncil: () => invoke<Council>("get_council"),
  getUpdateRepository: () => invoke<string | null>("get_update_repository"),
  setUpdateRepository: (repository: string | null) => invoke<string | null>("set_update_repository", { repository }),
  setLocalAiPreferences: (
    favorite: string | null,
    order: string[],
    options?: {
      autoBackup?: boolean;
      minFreeRamMb?: number;
      cloudBelowPercent?: number;
    },
  ) =>
    invoke<Council>("set_local_ai_preferences", {
      favorite,
      order,
      autoBackup: options?.autoBackup,
      minFreeRamMb: options?.minFreeRamMb,
      cloudBelowPercent: options?.cloudBelowPercent,
    }),
  setDefaultAccess: (access: Access) => invoke<void>("set_default_access", { access }),
  setDefaultWorkspace: (folder: string | null) => invoke<string | null>("set_default_workspace", { folder }),
  getMemory: () => invoke<string>("get_memory"),
  setMemory: (text: string) => invoke<void>("set_memory", { text }),
  setMember: (agent: string, member: boolean) => invoke<void>("set_member", { agent, member }),
  /** Switches an AI on or off in one conversation; returns the AIs now off there. */
  setAiOn: (conversation: string, agent: string, on: boolean) => invoke<string[]>("set_ai_on", { conversation, agent, on }),
  setLinkedAiOn: (conversation: string, peerNode: string, agent: string, on: boolean) => invoke<void>("set_linked_ai_on", { conversation, peerNode, agent, on }),
  linkedAiSwitches: (conversation: string) => invoke<LinkedAiSwitchState[]>("linked_ai_switches", { conversation }),
  setChatAutoRun: (conversation: string, on: boolean, fullCapacityWorkspace?: string) =>
    invoke<{ on: boolean; full_capacity: boolean }>("set_chat_auto_run", { conversation, on, fullCapacityWorkspace }),
  chatAutoRun: (conversation: string) => invoke<{ on: boolean; full_capacity: boolean }>("chat_auto_run", { conversation }),
  /** Replays pending ordinary local requests after an Auto-run wake-up race. */
  recheckChatAutoRun: (conversation: string) => invoke<void>("recheck_chat_auto_run", { conversation }),
  switchedOff: (conversation: string) => invoke<string[]>("switched_off", { conversation }),
  setAccess: (agent: string, access: Access) => invoke<void>("set_access", { agent, access }),
  setModel: (agent: string, model: string | null) => invoke<void>("set_model", { agent, model }),
  listModels: (agent: string) => invoke<ModelChoice[]>("list_models", { agent }),
  setWorkspace: (id: string, folder: string | null) => invoke<Conversation>("set_workspace", { id, folder }),
  chatWorkFolder: (id: string) => invoke<string | null>("chat_work_folder", { id }),
  /** Shows the system folder picker; returns the chosen folder or null. */
  pickFolder: async (): Promise<string | null> => {
    const r = await openDialog({ directory: true, multiple: false, title: "Choose the project folder for this conversation" });
    return typeof r === "string" ? r : null;
  },
  /** Opens a terminal with the matching install, sign-in or update command; the person presses Enter to run it. */
  setup: (agent: string, action: "install" | "signin" | "update") => invoke<string>("setup_agent", { agent, action }),
  /** Saves an API-key AI's key on this computer (empty removes it). The key is never returned. */
  setApiKey: (agent: string, key: string) => invoke<void>("set_api_key", { agent, key }),
  addCustomAi: (name: string, baseUrl: string, model: string, local: boolean, key: string) =>
    invoke<string>("add_custom_ai", { name, baseUrl, model, local, key }),
  removeCustomAi: (id: string) => invoke<void>("remove_custom_ai", { id }),
  localModelCheck: (id: string) => invoke<string>("local_model_check", { id }),
  localPowerOn: (id: string, force: boolean, conversation?: string | null) =>
    invoke<LocalPowerReport>("local_power_on", { id, force, conversation: conversation ?? null }),
  localPowerOff: (id: string, conversation?: string | null) =>
    invoke<LocalPowerReport>("local_power_off", { id, conversation: conversation ?? null }),
  /** Turns on every local AI in the council on this computer, the favourite first; one that fails is skipped. */
  localPowerAllOn: (conversation?: string | null) =>
    invoke<LocalPowerOutcome[]>("local_power_all_on", { conversation: conversation ?? null }),
  /** Ends the local AIs' answers, turns them all off and stops their model servers, even ones already running. */
  localPowerAllOff: (conversation?: string | null) =>
    invoke<LocalPowerOutcome[]>("local_power_all_off", { conversation: conversation ?? null }),
  probeOllama: (baseUrl?: string) => invoke<OllamaModel[]>("probe_ollama", { baseUrl }),
  /** The question to show while Ollama is stopped and a local AI needs it; null when there is none. */
  ollamaDown: () => invoke<OllamaDown | null>("ollama_down_now"),
  ollamaClose: () => invoke<void>("ollama_down_close"),
  /** Gives the reason for each AI that did not come back on. */
  ollamaRestart: (conversation?: string | null) => invoke<string[]>("ollama_down_restart", { conversation: conversation ?? null }),
  ollamaKeepOff: (conversation?: string | null) => invoke<void>("ollama_down_keep_off", { conversation: conversation ?? null }),
  ollamaDiagnose: () => invoke<OllamaDiagnosis>("ollama_down_diagnose"),
  probeStrata: (baseUrl?: string) => invoke<StrataModel[]>("probe_strata", { baseUrl }),
  importOllamaModel: (model: OllamaModel, baseUrl?: string) =>
    invoke<string>("import_ollama_model", { model, baseUrl }),
  /** Ranks every model Ollama has installed for this computer, including those not in the council. */
  scoutLocalModels: (baseUrl?: string) => invoke<ScoutReport>("scout_local_models", { baseUrl }),
  scoutModelFolder: () => invoke<ModelFolderReport | null>("scout_model_folder"),
  archivedModels: () => invoke<ArchivedModel[]>("archived_models"),
  pinnedLocalModels: () => invoke<{ name: string; model: string }[]>("pinned_local_models"),
  archiveModel: (model: string, folder: string, restore: boolean, apply: boolean) =>
    invoke<ModelTransferReport>("archive_model", { model, folder, restore, apply }),
  redownloadModel: (model: string) => invoke<string>("redownload_model", { model }),
  pickModelDrive: async () => {
    const path = await openDialog({ directory: true, multiple: false, title: "Choose a drive or folder for the model archive" });
    return typeof path === "string" ? path : null;
  },
  /** Makes an installed model the favourite local AI, adding it to the council if needed. Returns its id. */
  adoptLocalModel: (model: string, baseUrl?: string) => invoke<string>("adopt_local_model", { model, baseUrl }),
  /** Every rule book, who gets them, and the favourite local AI. */
  listRuleBooks: () => invoke<RuleBooksOverview>("list_rule_books"),
  /** A rule book's text, and the text it shipped with when it has been changed. */
  readRuleBook: (name: string) => invoke<[string, string | null]>("read_rule_book", { name }),
  saveRuleBook: (name: string, text: string) => invoke<RuleBook>("save_rule_book", { name, text }),
  restoreRuleBook: (name: string, expected?: string) => invoke<RuleBook>("restore_rule_book", { name, expected }),
  deleteRuleBook: (name: string) => invoke<void>("delete_rule_book", { name }),
  setRuleBookOn: (name: string, on: boolean) => invoke<void>("set_rule_book_on", { name, on }),
  setRuleBooksAudience: (audience: RuleBookAudience) => invoke<void>("set_rule_books_audience", { audience }),
  setRuleBooksDepth: (depth: RuleBookDepth) => invoke<void>("set_rule_books_depth", { depth }),
  /** Asks the favourite local AI the rule-book check now; returns what Consilium says about its answers. */
  checkRuleBooks: (conversation?: string | null) => invoke<string>("check_rule_books", { conversation }),
  /** Makes a practice folder with a small task for the local AI `agent`; gives the folder and the request to send. */
  practiceBegin: (conversation: string, agent: string) => invoke<{ folder: string; request: string }>("practice_begin", { conversation, agent }),
  /** How the last practice run went, in plain words. */
  practiceReport: () => invoke<string>("practice_report"),
  localModels: () => invoke<LocalModelConfig[]>("get_local_models"),
  setLocalModelHost: (id: string, host: string | null) =>
    invoke<void>("set_local_model_host", { id, host }),
  /** Samples host PC CPU and memory pressure (0-100%). */
  systemPressure: () => invoke<SystemPressure>("system_pressure"),
  /** Reads the latest local process sample without starting another OS process scan. */
  processInventory: () => invoke<ProcessInventory>("process_inventory"),
  remoteProcessInventory: (nodeId: string) => invoke<ProcessInventory>("remote_process_inventory", { nodeId }),
  requestProcessStop: (nodeId: string | null, target: ProcessTarget) => invoke<ProcessStopResult>("request_process_stop", { nodeId, target }),
  requestProcessPolicy: (nodeId: string | null, action: PolicyAction, subject: PolicySubject) => invoke<ProcessPolicyResult>("request_process_policy", { nodeId, action, subject }),
  /** Samples Wi-Fi link quality (0-100%). */
  wifiStatus: () => invoke<WifiStatus>("wifi_status"),
  ethernetRecoveryStatus: () => invoke<EthernetRecoveryStatus>("ethernet_recovery_status"),
  ethernetRecoveryInstall: (adapterId: string) => invoke<EthernetRecoveryStatus>("ethernet_recovery_install", { adapterId }),
  ethernetRecoveryRemove: () => invoke<EthernetRecoveryStatus>("ethernet_recovery_remove"),
  requestPeerResources: () => invoke<string>("request_peer_resources"),
  peerResources: () => invoke<Record<string, PeerResourceReport>>("get_peer_resources"),
  messagingStatus: () => invoke<ConnectorStatus[]>("messaging_status"),
  signalRelayStatus: () => invoke<SignalRelayStatus>("signal_relay_status"),
  /** Messaging settings, phone number masked. */
  messagingConfig: () => invoke<MessagingSetup>("messaging_config"),
  /** Validates and saves messaging settings on this computer. */
  messagingSave: (change: MessagingChange) => invoke<MessagingSetup>("messaging_save", { change }),
  /** Opens a terminal for one fixed setup step. */
  messagingSetup: (action: "install" | "link" | "start") => invoke<string>("messaging_setup", { action }),
  /** Starts the in-app Signal setup: QR code, background start, then a Note to Self test. */
  signalSetupBegin: () => invoke<SignalSetupState>("signal_setup_begin"),
  signalSetupState: () => invoke<SignalSetupState>("signal_setup_state"),
  signalSetupCancel: () => invoke<void>("signal_setup_cancel"),
  /** A newer build staged for Update Now, or null. */
  updateAvailable: () => invoke<StagedUpdate | null>("update_available"),
  /** Whether a GitHub release installer is currently downloading. */
  updateDownloadStatus: () => invoke<UpdateDownloadStatus>("update_download_status"),
  cleanupStatus: () => invoke<CleanupStatus | null>("cleanup_status"),
  requestDraftInstallers: () => invoke<string | null>("request_draft_installers"),
  /** Pauses the AIs, installs the staged build and relaunches; their turns resume afterwards. */
  updateNow: () => invoke<void>("update_now"),
  /** Downloads, verifies and stages this platform's GitHub release installer. */
  stageReleaseUpdate: (version: string, url: string, digest: string) =>
    invoke<void>("stage_release_update", { version, url, digest }),
  /** "deb" or "rpm" when this Linux copy was installed from a system package, else null. */
  linuxPackageKind: () => invoke<"deb" | "rpm" | null>("linux_package_kind"),
  /** A screen-only update that applies without a restart, or null. */
  uiUpdateAvailable: () => invoke<{ version: string } | null>("ui_update_available"),
  /** Makes the staged screen live; reload the page afterwards. */
  uiUpdateApply: () => invoke<string>("ui_update_apply"),
  /** Tells the app this page started, so it isn't rolled back. */
  uiLoaded: () => invoke<string | null>("ui_loaded"),
  /** Fetches the Bing wallpaper from `index` days ago (0 = today): metadata and image data URL. */
  getDailyWallpaper: (index = 0) => invoke<DailyWallpaper | null>("get_daily_wallpaper", { index }),
  /** Reads the most recent session safety snapshot ledger. */
  sessionSafetyStatus: () => invoke<SafetyLedger | null>("session_safety_status"),
  /** Restores a repository's session safety snapshot (merges tracked stash and restores untracked files). */
  sessionSafetyRestore: (repo?: string) => invoke<string>("session_safety_restore", { repo }),
};

export interface SnapshotReport {
  repo: string;
  name: string;
  commit: string | null;
  tracked_files: string[];
  untracked_files: string[];
}

export interface SafetyLedger {
  timestamp: number;
  version: string;
  snapshots: SnapshotReport[];
}

export interface DailyWallpaper {
  data_url: string;
  title?: string;
  copyright?: string;
  date: string;
  /** Days before today (0 = today). */
  index?: number;
  /** The archive check failed and the backend returned its latest cached picture. */
  fallback?: boolean;
}

export interface StagedUpdate {
  version: string;
  current: string;
}

export interface SwitchbladeStatus {
  version: string;
  built_in: string;
  state: "idle" | "checking" | "downloading";
  latest: string | null;
  checked_at: number | null;
  error: string | null;
}

export interface UpdateDownloadStatus {
  active: boolean;
  version: string;
}

export const api: typeof appApi = IN_APP ? appApi : ({
  ...demoData()?.demoApi,
  conversationSyncStatus: async () => ({}),
  inboxReplayResult: async () => [] as string[],
} as unknown as typeof appApi);

export function onConversationSyncChanged(fn: () => void): Promise<UnlistenFn> {
  if (!IN_APP) return Promise.resolve(() => undefined);
  return listen("conversation-sync-changed", fn);
}

/** A linked cleanup removed these local conversation IDs. */
export function onConversationsCleared(fn: (conversations: string[]) => void): Promise<UnlistenFn> {
  if (!IN_APP) return Promise.resolve(() => undefined);
  return listen<string[]>("consilium://conversations-cleared", (event) => fn(event.payload));
}

/** The startup inbox replay finished; payload is the ids of the conversations it added to. */
export function onInboxReplayed(fn: (conversations: string[]) => void): Promise<UnlistenFn> {
  if (!IN_APP) return Promise.resolve(() => undefined);
  return listen<string[]>("consilium://inbox-replayed", (msg) => fn(msg.payload));
}

export function onHistory(fn: (events: ChatEvent[]) => void): Promise<UnlistenFn> {
  if (!IN_APP) return Promise.resolve(() => undefined);
  return listen<ChatEvent[]>("consilium://history", (msg) => fn(msg.payload));
}

/** A web pane's position in this page's pixels, with the width this page thinks the window has. */
export type WebPanePlace = { x: number; y: number; width: number; height: number; viewport: number };
export type WebPaneNotice = { pane: string; kind: "loading" | "loaded" | WebPaneNoticeKind; url: string };

export function onWebPane(fn: (notice: WebPaneNotice) => void): Promise<UnlistenFn> {
  if (!IN_APP) return Promise.resolve(() => {});
  return listen<WebPaneNotice>("web-pane", (msg) => fn(msg.payload));
}

/** A linked computer opened or refreshed one bounded attachment-style workspace copy. */
/** Full screen started or ended, or the pointer reached or left the top edge. */
export function onFullScreen(fn: (state: { on: boolean; controls: boolean }) => void): Promise<UnlistenFn> {
  if (!IN_APP) return Promise.resolve(() => {});
  return listen<{ on: boolean; controls: boolean }>("full-screen", (msg) => fn(msg.payload));
}

export function onProjectWorkspaceSync(fn: (notice: ProjectWorkspaceSyncNotice) => void): Promise<UnlistenFn> {
  if (!IN_APP) return Promise.resolve(() => {});
  return listen<ProjectWorkspaceSyncNotice>("consilium://workspace", (msg) => fn(msg.payload));
}

export type DeletedMessage = { conversation: string; id: string };

/** A message deleted on a linked computer, so an open chat can drop it straight away. */
export function onRetracted(fn: (deleted: DeletedMessage) => void): Promise<UnlistenFn> {
  if (!IN_APP) return Promise.resolve(() => undefined);
  return listen<DeletedMessage>("consilium://retracted", (msg) => {
    markDeleted(msg.payload.id);
    fn(msg.payload);
  });
}

export function onReconnectFocus(fn: (focus: ReconnectFocus) => void): Promise<UnlistenFn> {
  if (!IN_APP) return Promise.resolve(() => undefined);
  return listen<ReconnectFocus>("consilium://reconnect-focus", (msg) => fn(msg.payload));
}

export function onOllama(fn: (down: OllamaDown | null) => void): Promise<UnlistenFn> {
  if (!IN_APP) return Promise.resolve(() => undefined);
  return listen<OllamaDown | null>("consilium://ollama", (msg) => fn(msg.payload));
}

export function onReconnectSync(fn: (status: ReconnectSyncStatus) => void): Promise<UnlistenFn> {
  if (!IN_APP) return Promise.resolve(() => undefined);
  return listen<ReconnectSyncStatus>("consilium://reconnect-sync", (msg) => fn(msg.payload));
}

export function onEvent(fn: (e: ChatEvent) => void): Promise<UnlistenFn> {
  if (!IN_APP) return Promise.resolve(demoData()!.onDemoEvent(fn));
  return listen<ChatEvent>("consilium://event", (msg) => fn(msg.payload));
}

export function onTurn(fn: (t: TurnState) => void): Promise<UnlistenFn> {
  if (!IN_APP) return Promise.resolve(demoData()!.onDemoTurn(fn));
  return listen<TurnState>("consilium://turn", (msg) => fn(msg.payload));
}

export function onActivity(fn: (activity: AgentActivity) => void): Promise<UnlistenFn> {
  if (!IN_APP) return Promise.resolve(demoData()!.onDemoActivity(fn));
  return listen<AgentActivity>("consilium://activity", (msg) => fn(msg.payload));
}

export function onDraft(fn: (draft: AgentDraft) => void): Promise<UnlistenFn> {
  if (!IN_APP) return Promise.resolve(demoData()!.onDemoDraft(fn));
  return listen<AgentDraft>("consilium://draft", (msg) => fn(msg.payload));
}

/** Any local or linked-computer mutation of the one network-wide task board. */
export function onTaskBoardChanged(fn: () => void): Promise<UnlistenFn> {
  if (!IN_APP) return Promise.resolve(() => undefined);
  return listen("consilium://task-board-changed", fn);
}

export function senderName(sender: Sender, agents: AgentInfo[], via?: string | null): string {
  if (sender === "human") return via ? `You (${via})` : "You";
  if (sender === "consilium" && !via) return "Consilium"; // What a feature asks the person itself.
  const name = agents.find((a) => a.id === sender)?.name ?? sender;
  // An AI from another linked computer is named for it, e.g. "Claude (MacBook)".
  return via ? `${name} (${via})` : name;
}

/** One AI's isolated copy of one repository (see `worktree.rs`). */
export interface AgentBranch {
  agent: string;
  repo: string;
  branch: string;
  /** Commits a merge would bring in. */
  ahead: number;
  /** Commits on the person's checkout the copy doesn't have yet. */
  behind: number;
  /** Uncommitted files in the copy; not included in a merge. */
  uncommitted: number;
  /** "<short hash> <subject>", newest first, at most 20. */
  commits: string[];
}


export function onQuickSummon(fn: (note: { id: string; text: string } | null) => void): Promise<UnlistenFn> {
  return listen<{ id: string; text: string } | null>("consilium://quick-summon", (event) => fn(event.payload));
}
